use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
    mem::size_of,
    num::NonZeroUsize,
    ops::Range,
    sync::Arc,
};

use rgv_core::{
    AlignmentGroupMode, AlignmentOrderDirection, AlignmentSortMode, GenomicInterval,
    ReadStackingMode,
};
use rgv_model::AlignmentSourcePosition;
use thiserror::Error;

use crate::{
    AlignmentHandle, AlignmentSourceRevision, AllocationClass, AllocationLease, AllocationLedger,
    AllocationReservation, ContractFingerprint, EvidenceRevision, EvidenceRoot,
    EvidenceSelectionError, LayoutContract, LedgerError, PinnedAllocationLease, ReservationKind,
    RowAtlasRevision, RowCoordinateSpaceRevision,
    fingerprint::StableHasher,
    row_oracle::{
        AlignmentRowGroup, OracleRowExtent, RowOracleError, build_row_oracle, extend_row_order,
        row_accepts,
    },
    sampling::{
        SamplingCandidate, retained_by_sampling, sampling_priority, sampling_window,
        sampling_window_starts,
    },
};

/// A sampling window in which fewer reads are drawn than were eligible: `start..end` on the
/// atlas's contig, counting reads by where they start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SamplingShortfall {
    pub start: u64,
    pub end: u64,
    pub drawn: u32,
    pub eligible: u32,
}

/// One immutable row assignment addressed by physical source identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowAtlasRecord {
    handle: AlignmentHandle,
    row: u32,
    start: u64,
    end: u64,
}

impl RowAtlasRecord {
    #[must_use]
    pub const fn handle(self) -> AlignmentHandle {
        self.handle
    }

    #[must_use]
    pub const fn row(self) -> u32 {
        self.row
    }

    #[must_use]
    pub const fn start(self) -> u64 {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> u64 {
        self.end
    }
}

/// Ordered picking result. `layer` and `record` are stable only inside this atlas root; the
/// physical alignment handle is stable across compatible roots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowAtlasRecordHit {
    pub record: RowAtlasRecord,
    pub layer: u32,
    pub record_index: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowExtent {
    minimum_start: u64,
    maximum_end: u64,
    record_count: u32,
}

/// One immutable pair-view connector in genomic/row coordinates. It is owned by the row atlas so
/// pages covering the gap between mates do not depend on either read overlapping that page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlignmentRowConnector {
    template: u64,
    left: AlignmentHandle,
    right: Option<AlignmentHandle>,
    row: u32,
    start: u64,
    end: u64,
}

impl AlignmentRowConnector {
    #[must_use]
    pub const fn template(self) -> u64 {
        self.template
    }

    #[must_use]
    pub const fn left(self) -> AlignmentHandle {
        self.left
    }

    #[must_use]
    pub const fn right(self) -> Option<AlignmentHandle> {
        self.right
    }

    #[must_use]
    pub const fn row(self) -> u32 {
        self.row
    }

    #[must_use]
    pub const fn start(self) -> u64 {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> u64 {
        self.end
    }
}

impl RowExtent {
    #[must_use]
    pub const fn minimum_start(self) -> u64 {
        self.minimum_start
    }

    #[must_use]
    pub const fn maximum_end(self) -> u64 {
        self.maximum_end
    }

    #[must_use]
    pub const fn record_count(self) -> u32 {
        self.record_count
    }
}

impl From<OracleRowExtent> for RowExtent {
    fn from(value: OracleRowExtent) -> Self {
        Self {
            minimum_start: value.minimum_start,
            maximum_end: value.maximum_end,
            record_count: value.record_count,
        }
    }
}

/// Activity in one equal-row-space segment of a camera-local row profile.
///
/// Counts are exact for the profile interval. Rows keep their absolute canonical coordinates;
/// bins summarize those coordinates and never compact or reindex them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AlignmentRowActivityBin {
    row_start: usize,
    row_end: usize,
    occupied_rows: usize,
    record_count: usize,
    connector_count: usize,
}

impl AlignmentRowActivityBin {
    #[must_use]
    pub const fn row_start(self) -> usize {
        self.row_start
    }

    #[must_use]
    pub const fn row_end(self) -> usize {
        self.row_end
    }

    #[must_use]
    pub const fn row_range(self) -> Range<usize> {
        self.row_start..self.row_end
    }

    #[must_use]
    pub const fn occupied_rows(self) -> usize {
        self.occupied_rows
    }

    #[must_use]
    pub const fn record_count(self) -> usize {
        self.record_count
    }

    #[must_use]
    pub const fn connector_count(self) -> usize {
        self.connector_count
    }
}

/// Immutable camera-local activity projected from one canonical row atlas.
///
/// `stable_row_count` describes the complete atlas coordinate space while `active_row_end`
/// describes the smallest canonical prefix containing activity in this exact interval. A sparse
/// camera therefore gets an appropriately short scrollbar without changing any row assignment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlignmentRowActivityProfile {
    atlas_revision: RowAtlasRevision,
    row_coordinate_space: RowCoordinateSpaceRevision,
    interval: GenomicInterval,
    stable_row_count: usize,
    active_row_end: usize,
    occupied_rows: usize,
    visible_record_count: usize,
    visible_connector_count: usize,
    bins: Arc<[AlignmentRowActivityBin]>,
}

impl AlignmentRowActivityProfile {
    #[must_use]
    pub const fn atlas_revision(&self) -> RowAtlasRevision {
        self.atlas_revision
    }

    #[must_use]
    pub const fn row_coordinate_space(&self) -> RowCoordinateSpaceRevision {
        self.row_coordinate_space
    }

    #[must_use]
    pub const fn interval(&self) -> GenomicInterval {
        self.interval
    }

    #[must_use]
    pub const fn stable_row_count(&self) -> usize {
        self.stable_row_count
    }

    #[must_use]
    pub const fn active_row_end(&self) -> usize {
        self.active_row_end
    }

    #[must_use]
    pub const fn occupied_rows(&self) -> usize {
        self.occupied_rows
    }

    #[must_use]
    pub const fn visible_record_count(&self) -> usize {
        self.visible_record_count
    }

    #[must_use]
    pub const fn visible_connector_count(&self) -> usize {
        self.visible_connector_count
    }

    #[must_use]
    pub fn bins(&self) -> &[AlignmentRowActivityBin] {
        &self.bins
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RowActivityKind {
    Record,
    Connector,
}

/// One compact entry in the immutable atlas-wide activity index. Entries are stored in genomic
/// start order; `end_order` provides the second independently movable interval boundary.
#[derive(Clone, Copy, Debug)]
struct RowActivityInterval {
    start: u64,
    end: u64,
    row: u32,
    kind: RowActivityKind,
}

/// Immutable interval-boundary index shared by every camera projection of one row atlas.
///
/// A camera cursor maintains the active set. Moving either camera edge visits only entries whose
/// start/end predicate changed, rather than asking every canonical row whether it overlaps the
/// new exact viewport.
///
/// The index is a directory of segments, one per atlas layer plus one for pair connectors. Each
/// layer owns its own boundary orders, so extending an atlas shares every incumbent segment and
/// sorts only the reads it admits.
#[derive(Debug)]
struct RowActivityIndex {
    layers: Arc<[Arc<RowAtlasLayer>]>,
    connectors: Arc<ConnectorIndex>,
    /// First item id of each segment, then the total. The connector segment is last.
    offsets: Box<[usize]>,
}

impl RowActivityIndex {
    fn new(layers: Arc<[Arc<RowAtlasLayer>]>, connectors: Arc<ConnectorIndex>) -> Arc<Self> {
        let mut offsets = Vec::with_capacity(layers.len().saturating_add(2));
        let mut total = 0_usize;
        for layer in layers.iter() {
            offsets.push(total);
            total = total.saturating_add(layer.records.len());
        }
        offsets.push(total);
        offsets.push(total.saturating_add(connectors.by_row.len()));
        Arc::new(Self {
            layers,
            connectors,
            offsets: offsets.into(),
        })
    }

    fn len(&self) -> usize {
        self.offsets.last().copied().unwrap_or_default()
    }

    fn segment_count(&self) -> usize {
        self.layers.len().saturating_add(1)
    }

    fn segment_offset(&self, segment: usize) -> usize {
        self.offsets[segment]
    }

    /// Entry at `position` of the segment's start-ordered sequence.
    fn entry(&self, segment: usize, position: usize) -> RowActivityInterval {
        if let Some(layer) = self.layers.get(segment) {
            let record = layer.records[layer.start_order[position] as usize];
            RowActivityInterval {
                start: record.start,
                end: record.end,
                row: record.row,
                kind: RowActivityKind::Record,
            }
        } else {
            let connector = self.connectors.by_row[self.connectors.start_order[position] as usize];
            RowActivityInterval {
                start: connector.start,
                end: connector.end,
                row: connector.row,
                kind: RowActivityKind::Connector,
            }
        }
    }

    /// Position in the start-ordered sequence of the `order`th entry by end.
    fn end_ordered(&self, segment: usize, order: usize) -> usize {
        self.layers.get(segment).map_or_else(
            || self.connectors.end_order[order] as usize,
            |layer| layer.end_order[order] as usize,
        )
    }

    fn segment_len(&self, segment: usize) -> usize {
        self.offsets[segment.saturating_add(1)].saturating_sub(self.offsets[segment])
    }

    /// Number of the segment's entries starting before `end`.
    fn start_partition(&self, segment: usize, end: u64) -> usize {
        partition(self.segment_len(segment), |position| {
            self.entry(segment, position).start < end
        })
    }

    /// Number of the segment's entries, in end order, ending at or before `start`.
    fn end_partition(&self, segment: usize, start: u64) -> usize {
        partition(self.segment_len(segment), |order| {
            self.entry(segment, self.end_ordered(segment, order)).end <= start
        })
    }
}

/// `partition_point` over `0..len` for a predicate on positions.
fn partition(len: usize, predicate: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0_usize, len);
    while low < high {
        let middle = low + (high - low) / 2;
        if predicate(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

/// Pair connectors of one atlas with the orders its queries need.
#[derive(Debug)]
struct ConnectorIndex {
    /// Ordered by `(row, start, end, template, left)`, so one row block is one slice.
    by_row: Arc<[AlignmentRowConnector]>,
    /// Indices into `by_row` ordered by `(start, end, row)`.
    start_order: Arc<[u32]>,
    /// Positions in `start_order` ordered by `(end, start, row)`.
    end_order: Arc<[u32]>,
}

impl ConnectorIndex {
    fn new(
        mut connectors: Vec<AlignmentRowConnector>,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        connectors.sort_by_key(|connector| {
            (
                connector.row,
                connector.start,
                connector.end,
                connector.template,
                connector.left,
            )
        });
        connectors.shrink_to_fit();
        let (start_order, end_order) = boundary_orders(connectors.len(), |index| {
            let connector = connectors[index];
            (connector.start, connector.end, connector.row)
        })?;
        Ok(Arc::new(Self {
            by_row: connectors.into(),
            start_order,
            end_order,
        }))
    }

    /// Connectors in `rows`, which are contiguous because the directory is row ordered.
    fn in_rows(&self, rows: &Range<u32>) -> &[AlignmentRowConnector] {
        let start = self
            .by_row
            .partition_point(|connector| connector.row < rows.start);
        let end = self
            .by_row
            .partition_point(|connector| connector.row < rows.end);
        &self.by_row[start..end.max(start)]
    }
}

/// Start order over some items and, over positions in it, end order.
type BoundaryOrders = (Arc<[u32]>, Arc<[u32]>);

/// Start order over `0..len` and, over positions in it, end order.
fn boundary_orders(
    len: usize,
    key: impl Fn(usize) -> (u64, u64, u32),
) -> Result<BoundaryOrders, AlignmentRowAtlasError> {
    let mut start_order = (0..len)
        .map(|index| u32::try_from(index).map_err(|_| AlignmentRowAtlasError::IndexOverflow))
        .collect::<Result<Vec<_>, _>>()?;
    start_order.sort_unstable_by_key(|index| {
        let (start, end, row) = key(*index as usize);
        (start, end, row, *index)
    });
    let mut end_order = (0..len as u32).collect::<Vec<_>>();
    end_order.sort_unstable_by_key(|position| {
        let (start, end, row) = key(start_order[*position as usize] as usize);
        (end, start, row, *position)
    });
    Ok((start_order.into(), end_order.into()))
}

/// Work performed by the most recent exact camera-activity update.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AlignmentRowActivityUpdateStats {
    examined_intervals: usize,
    changed_intervals: usize,
    rebuilt: bool,
}

impl AlignmentRowActivityUpdateStats {
    #[must_use]
    pub const fn examined_intervals(self) -> usize {
        self.examined_intervals
    }

    #[must_use]
    pub const fn changed_intervals(self) -> usize {
        self.changed_intervals
    }

    #[must_use]
    pub const fn rebuilt(self) -> bool {
        self.rebuilt
    }
}

#[derive(Clone, Debug)]
struct ActivityFenwick {
    tree: Vec<usize>,
}

impl ActivityFenwick {
    fn new(rows: usize) -> Self {
        Self {
            tree: vec![0; rows.saturating_add(1)],
        }
    }

    fn add(&mut self, row: usize, value: usize) {
        let mut index = row.saturating_add(1);
        while index < self.tree.len() {
            self.tree[index] = self.tree[index].saturating_add(value);
            index = index.saturating_add(index & index.wrapping_neg());
        }
    }

    fn subtract(&mut self, row: usize, value: usize) {
        let mut index = row.saturating_add(1);
        while index < self.tree.len() {
            self.tree[index] = self.tree[index]
                .checked_sub(value)
                .expect("row activity Fenwick counts remain balanced");
            index = index.saturating_add(index & index.wrapping_neg());
        }
    }

    fn prefix(&self, end: usize) -> usize {
        let mut index = end.min(self.tree.len().saturating_sub(1));
        let mut total = 0_usize;
        while index != 0 {
            total = total.saturating_add(self.tree[index]);
            index &= index - 1;
        }
        total
    }

    fn range(&self, range: Range<usize>) -> usize {
        self.prefix(range.end)
            .saturating_sub(self.prefix(range.start))
    }

    /// Returns the zero-based row containing the one-based `rank`th value.
    fn select(&self, rank: usize) -> Option<usize> {
        if rank == 0 || self.prefix(self.tree.len().saturating_sub(1)) < rank {
            return None;
        }
        let mut index = 0_usize;
        let mut accumulated = 0_usize;
        let mut step = self.tree.len().saturating_sub(1).next_power_of_two() >> 1;
        while step != 0 {
            let candidate = index.saturating_add(step);
            if candidate < self.tree.len()
                && accumulated.saturating_add(self.tree[candidate]) < rank
            {
                index = candidate;
                accumulated = accumulated.saturating_add(self.tree[candidate]);
            }
            step >>= 1;
        }
        Some(index)
    }
}

/// Camera-local exact activity state over one immutable row atlas.
///
/// The cursor is deliberately separate from the atlas's semantic identity. Its active bitset and
/// prefix sums are disposable presentation derivatives; updating it cannot repack rows or mutate
/// evidence.
#[derive(Clone, Debug)]
pub struct AlignmentRowActivityCursor {
    atlas_revision: RowAtlasRevision,
    row_coordinate_space: RowCoordinateSpaceRevision,
    atlas_interval: GenomicInterval,
    stable_row_count: usize,
    index: Arc<RowActivityIndex>,
    interval: GenomicInterval,
    active: Vec<u64>,
    record_counts: Vec<u32>,
    connector_counts: Vec<u32>,
    occupied_rows: ActivityFenwick,
    records_by_row: ActivityFenwick,
    connectors_by_row: ActivityFenwick,
    visible_record_count: usize,
    visible_connector_count: usize,
    last_update: AlignmentRowActivityUpdateStats,
}

impl AlignmentRowActivityCursor {
    fn new(atlas: &AlignmentRowAtlas, interval: GenomicInterval) -> Option<Self> {
        if interval.contig() != atlas.interval.contig()
            || !atlas.interval.contains_interval(interval)
        {
            return None;
        }
        let index = Arc::clone(&atlas.activity_index);
        let mut cursor = Self {
            atlas_revision: atlas.revision,
            row_coordinate_space: atlas.row_coordinate_space,
            atlas_interval: atlas.interval,
            stable_row_count: atlas.row_extents.len(),
            active: vec![0; index.len().saturating_add(63) / 64],
            record_counts: vec![0; atlas.row_extents.len()],
            connector_counts: vec![0; atlas.row_extents.len()],
            occupied_rows: ActivityFenwick::new(atlas.row_extents.len()),
            records_by_row: ActivityFenwick::new(atlas.row_extents.len()),
            connectors_by_row: ActivityFenwick::new(atlas.row_extents.len()),
            index,
            interval,
            visible_record_count: 0,
            visible_connector_count: 0,
            last_update: AlignmentRowActivityUpdateStats::default(),
        };
        let mut examined = 0_usize;
        for segment in 0..cursor.index.segment_count() {
            let offset = cursor.index.segment_offset(segment);
            let end = cursor.index.start_partition(segment, interval.end());
            examined = examined.saturating_add(end);
            for position in 0..end {
                let entry = cursor.index.entry(segment, position);
                if entry.end > interval.start() {
                    cursor.set_active(offset.saturating_add(position), entry, true);
                }
            }
        }
        cursor.last_update = AlignmentRowActivityUpdateStats {
            examined_intervals: examined,
            changed_intervals: cursor
                .visible_record_count
                .saturating_add(cursor.visible_connector_count),
            rebuilt: true,
        };
        Some(cursor)
    }

    #[must_use]
    pub const fn interval(&self) -> GenomicInterval {
        self.interval
    }

    #[must_use]
    pub const fn last_update_stats(&self) -> AlignmentRowActivityUpdateStats {
        self.last_update
    }

    /// Advances both interval predicates and revisits only entries whose predicate boundary moved.
    pub fn update(&mut self, interval: GenomicInterval) -> bool {
        if interval.contig() != self.atlas_interval.contig()
            || !self.atlas_interval.contains_interval(interval)
        {
            return false;
        }
        if interval == self.interval {
            self.last_update = AlignmentRowActivityUpdateStats::default();
            return true;
        }
        let mut examined = 0_usize;
        let mut changed = 0_usize;
        let index = Arc::clone(&self.index);
        for segment in 0..index.segment_count() {
            let offset = index.segment_offset(segment);
            let old_start_partition = index.start_partition(segment, self.interval.end());
            let new_start_partition = index.start_partition(segment, interval.end());
            let old_end_partition = index.end_partition(segment, self.interval.start());
            let new_end_partition = index.end_partition(segment, interval.start());
            let start_range = old_start_partition.min(new_start_partition)
                ..old_start_partition.max(new_start_partition);
            for position in start_range {
                examined = examined.saturating_add(1);
                let entry = index.entry(segment, position);
                changed = changed.saturating_add(usize::from(self.refresh_item(
                    offset.saturating_add(position),
                    entry,
                    interval,
                )));
            }
            let end_range =
                old_end_partition.min(new_end_partition)..old_end_partition.max(new_end_partition);
            for order in end_range {
                examined = examined.saturating_add(1);
                let position = index.end_ordered(segment, order);
                let entry = index.entry(segment, position);
                changed = changed.saturating_add(usize::from(self.refresh_item(
                    offset.saturating_add(position),
                    entry,
                    interval,
                )));
            }
        }
        self.interval = interval;
        self.last_update = AlignmentRowActivityUpdateStats {
            examined_intervals: examined,
            changed_intervals: changed,
            rebuilt: false,
        };
        true
    }

    #[must_use]
    pub fn profile(&self, max_bins: NonZeroUsize) -> AlignmentRowActivityProfile {
        let occupied_rows = self.occupied_rows.prefix(self.stable_row_count);
        let active_row_end = self
            .occupied_rows
            .select(occupied_rows)
            .map_or(0, |row| row.saturating_add(1));
        let bins = row_activity_bins_from_prefixes(
            active_row_end,
            max_bins,
            &self.occupied_rows,
            &self.records_by_row,
            &self.connectors_by_row,
        );
        AlignmentRowActivityProfile {
            atlas_revision: self.atlas_revision,
            row_coordinate_space: self.row_coordinate_space,
            interval: self.interval,
            stable_row_count: self.stable_row_count,
            active_row_end,
            occupied_rows,
            visible_record_count: self.visible_record_count,
            visible_connector_count: self.visible_connector_count,
            bins: bins.into(),
        }
    }

    fn refresh_item(
        &mut self,
        item: usize,
        entry: RowActivityInterval,
        interval: GenomicInterval,
    ) -> bool {
        let should_be_active = entry.start < interval.end() && entry.end > interval.start();
        let is_active = self.is_active(item);
        if should_be_active == is_active {
            return false;
        }
        self.set_active(item, entry, should_be_active);
        true
    }

    fn is_active(&self, item: usize) -> bool {
        self.active
            .get(item / 64)
            .is_some_and(|word| word & (1_u64 << (item % 64)) != 0)
    }

    fn set_active(&mut self, item: usize, entry: RowActivityInterval, active: bool) {
        let word = &mut self.active[item / 64];
        let mask = 1_u64 << (item % 64);
        let was_active = *word & mask != 0;
        if was_active == active {
            return;
        }
        if active {
            *word |= mask;
        } else {
            *word &= !mask;
        }
        let row = entry.row as usize;
        let before = self.record_counts[row].saturating_add(self.connector_counts[row]);
        match (entry.kind, active) {
            (RowActivityKind::Record, true) => {
                self.record_counts[row] = self.record_counts[row].saturating_add(1);
                self.records_by_row.add(row, 1);
                self.visible_record_count = self.visible_record_count.saturating_add(1);
            }
            (RowActivityKind::Record, false) => {
                self.record_counts[row] = self.record_counts[row]
                    .checked_sub(1)
                    .expect("active record counts remain balanced");
                self.records_by_row.subtract(row, 1);
                self.visible_record_count = self
                    .visible_record_count
                    .checked_sub(1)
                    .expect("visible record counts remain balanced");
            }
            (RowActivityKind::Connector, true) => {
                self.connector_counts[row] = self.connector_counts[row].saturating_add(1);
                self.connectors_by_row.add(row, 1);
                self.visible_connector_count = self.visible_connector_count.saturating_add(1);
            }
            (RowActivityKind::Connector, false) => {
                self.connector_counts[row] = self.connector_counts[row]
                    .checked_sub(1)
                    .expect("active connector counts remain balanced");
                self.connectors_by_row.subtract(row, 1);
                self.visible_connector_count = self
                    .visible_connector_count
                    .checked_sub(1)
                    .expect("visible connector counts remain balanced");
            }
        }
        let after = self.record_counts[row].saturating_add(self.connector_counts[row]);
        if before == 0 && after != 0 {
            self.occupied_rows.add(row, 1);
        } else if before != 0 && after == 0 {
            self.occupied_rows.subtract(row, 1);
        }
    }
}

#[derive(Debug)]
pub(crate) struct RowAtlasLayer {
    /// Source-handle order makes lookup deterministic and logarithmic.
    records: Arc<[RowAtlasRecord]>,
    /// Indices into `records`, ordered by `(row, start, end, handle)`.
    row_order: Arc<[u32]>,
    /// Running maximum end within each row in `row_order`. This permits interval queries to stop
    /// before scanning the entire prefix when a row contains long reads.
    row_prefix_max_end: Arc<[u64]>,
    /// Indices into `records` ordered by `(start, end, row)`: this layer's segment of the
    /// atlas activity index, and the order read sampling counts window occupancy in.
    start_order: Arc<[u32]>,
    /// Positions in `start_order` ordered by `(end, start, row)`.
    end_order: Arc<[u32]>,
    /// This layer's order-independent share of the atlas assignment fingerprint.
    fingerprint_xor: u64,
    fingerprint_sum: u64,
    allocation: AllocationLease,
}

impl RowAtlasLayer {
    fn new(
        mut records: Vec<RowAtlasRecord>,
        mut reservation: AllocationReservation,
        publication_revision: u64,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        records.sort_unstable_by_key(|record| record.handle);
        if records
            .windows(2)
            .any(|pair| pair[0].handle == pair[1].handle)
        {
            return Err(AlignmentRowAtlasError::DuplicateHandle);
        }
        let mut row_order = (0..records.len())
            .map(|index| u32::try_from(index).map_err(|_| AlignmentRowAtlasError::IndexOverflow))
            .collect::<Result<Vec<_>, _>>()?;
        row_order.sort_unstable_by_key(|index| {
            let record = records[*index as usize];
            (record.row, record.start, record.end, record.handle)
        });
        let mut row_prefix_max_end = Vec::with_capacity(row_order.len());
        let mut previous_row = None;
        let mut maximum_end = 0_u64;
        for index in &row_order {
            let record = records[*index as usize];
            if previous_row != Some(record.row) {
                previous_row = Some(record.row);
                maximum_end = 0;
            }
            maximum_end = maximum_end.max(record.end);
            row_prefix_max_end.push(maximum_end);
        }
        records.shrink_to_fit();
        row_order.shrink_to_fit();
        row_prefix_max_end.shrink_to_fit();
        let (start_order, end_order) = boundary_orders(records.len(), |index| {
            let record = records[index];
            (record.start, record.end, record.row)
        })?;
        let (mut fingerprint_xor, mut fingerprint_sum) = (0_u64, 0_u64);
        for record in &records {
            let mut hash = StableHasher::default();
            write_handle(&mut hash, record.handle);
            hash.write(&record.row.to_le_bytes());
            hash.write(&record.start.to_le_bytes());
            hash.write(&record.end.to_le_bytes());
            let value = hash.finish().get();
            fingerprint_xor ^= value.rotate_left((record.row % 63).saturating_add(1));
            fingerprint_sum =
                fingerprint_sum.wrapping_add(value.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        }
        let retained_bytes = layer_bytes(records.len());
        let allocation = reservation.register(retained_bytes, publication_revision)?;
        Ok(Arc::new(Self {
            records: records.into(),
            row_order: row_order.into(),
            row_prefix_max_end: row_prefix_max_end.into(),
            start_order,
            end_order,
            fingerprint_xor,
            fingerprint_sum,
            allocation,
        }))
    }

    /// Records whose alignment starts in `starts`.
    fn count_starting_in(&self, starts: Range<u64>) -> usize {
        let before = |bound: u64| {
            self.start_order
                .partition_point(|index| self.records[*index as usize].start < bound)
        };
        before(starts.end).saturating_sub(before(starts.start))
    }

    pub(crate) const fn allocation(&self) -> &AllocationLease {
        &self.allocation
    }

    fn record(&self, handle: AlignmentHandle) -> Option<(u32, RowAtlasRecord)> {
        let index = self
            .records
            .binary_search_by_key(&handle, |record| record.handle)
            .ok()?;
        Some((u32::try_from(index).ok()?, self.records[index]))
    }

    fn row_range(&self, row: u32) -> Range<usize> {
        let start = self
            .row_order
            .partition_point(|index| self.records[*index as usize].row < row);
        let end = self
            .row_order
            .partition_point(|index| self.records[*index as usize].row <= row);
        start..end
    }

    fn overlapping_count(&self, row: u32, interval: GenomicInterval) -> usize {
        let mut count = 0_usize;
        self.visit_overlapping(row, interval, 0, |_| count = count.saturating_add(1));
        count
    }

    fn visit_overlapping(
        &self,
        row: u32,
        interval: GenomicInterval,
        layer: u32,
        mut visit: impl FnMut(RowAtlasRecordHit),
    ) {
        let row_range = self.row_range(row);
        let end = self.row_order[row_range.clone()]
            .partition_point(|index| self.records[*index as usize].start < interval.end())
            + row_range.start;
        let mut cursor = end;
        while cursor > row_range.start {
            let previous = cursor - 1;
            if self.row_prefix_max_end[previous] <= interval.start() {
                break;
            }
            let record_index = self.row_order[previous];
            let record = self.records[record_index as usize];
            if record.end > interval.start() {
                visit(RowAtlasRecordHit {
                    record,
                    layer,
                    record_index,
                });
            }
            cursor = previous;
        }
    }
}

/// Geometric tail compaction starts once an atlas holds more than this many layers. Up to here
/// an extension only appends; beyond it the two newest layers merge while the older of them is
/// no more than twice the newer, which keeps the layer count logarithmic in the record count
/// and the amortised merge work per record logarithmic too.
const UNCOMPACTED_ROW_ATLAS_LAYERS: usize = 4;

/// Work done to construct one atlas root, counted in record slots rather than time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AlignmentRowAtlasConstructionWork {
    /// Record slots visited: selected from evidence, sorted into a new layer, merged by layer
    /// compaction, or rewritten by a row reshuffle. A layered extension visits the reads of
    /// the newly certified strip and whatever compaction merges; it never visits the rest.
    pub records_visited: u64,
    /// Records which received a row in this construction.
    pub records_admitted: u64,
    /// Layers merged into another by compaction.
    pub layers_compacted: u32,
    /// Incumbent rows changed: the atlas was rebuilt from evidence, or an ordered extension
    /// had to permute rows. Either way the root has a new row-coordinate space.
    pub rows_reassigned: bool,
}

/// Immutable, viewport-independent row authority.
///
/// Extensions append private immutable layers and share every incumbent layer. No published map
/// is registered or mutated when a camera moves or a query is projected.
#[derive(Debug)]
pub struct AlignmentRowAtlas {
    revision: RowAtlasRevision,
    row_coordinate_space: RowCoordinateSpaceRevision,
    derived_from_evidence: EvidenceRevision,
    source_revision: AlignmentSourceRevision,
    record_contract: ContractFingerprint,
    view_filter: ContractFingerprint,
    layout_contract: LayoutContract,
    interval: GenomicInterval,
    layers: Arc<[Arc<RowAtlasLayer>]>,
    row_extents: Arc<[RowExtent]>,
    groups: Arc<[AlignmentRowGroup]>,
    connectors: Arc<ConnectorIndex>,
    activity_index: Arc<RowActivityIndex>,
    /// Ordered layouts only (empty otherwise). Per row: the lane it was packed as within its
    /// group, and the read that gives the row its sort priority. Together they let a rightward
    /// extension keep packing and re-rank rows without consulting any other incumbent read.
    row_packing: Arc<[u32]>,
    row_best: Arc<[AlignmentHandle]>,
    construction_work: AlignmentRowAtlasConstructionWork,
    record_count: usize,
    /// Eligible reads considered for rows, including any declined by read sampling.
    eligible_record_count: usize,
    /// The sampling windows in which reads were left out, once counted.
    sampling_shortfalls: std::sync::OnceLock<Arc<[SamplingShortfall]>>,
    assignment_fingerprint: ContractFingerprint,
    metadata_allocation: AllocationLease,
}

impl AlignmentRowAtlas {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        revision: RowAtlasRevision,
        evidence: &Arc<EvidenceRoot>,
        interval: GenomicInterval,
        layout_contract: LayoutContract,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        let maximum_records = maximum_selected_records(evidence, interval);
        let layer_reservation = ledger.reserve(
            AllocationClass::RowAtlas,
            layer_bytes(maximum_records),
            reservation_kind,
        )?;
        let oracle = build_row_oracle(evidence, interval, layout_contract)?;
        let retained_group_bytes = oracle
            .groups
            .iter()
            .map(crate::row_oracle::OracleGroup::retained_bytes)
            .sum::<usize>();
        let retains_order = retains_row_order(layout_contract);
        let metadata_reservation = ledger.reserve(
            AllocationClass::RowAtlas,
            atlas_metadata_bytes(oracle.extents.len(), 1)
                .saturating_add(retained_group_bytes)
                .saturating_add(connector_bytes(oracle.connectors.len()))
                .saturating_add(activity_index_bytes(1, oracle.connectors.len()))
                .saturating_add(if retains_order {
                    ordered_rows_bytes(oracle.extents.len())
                } else {
                    0
                }),
            reservation_kind,
        )?;
        let record_count = oracle.assignments.len();
        let eligible_record_count = oracle.eligible_records;
        let records = oracle
            .assignments
            .into_iter()
            .map(|record| RowAtlasRecord {
                handle: record.handle,
                row: record.row,
                start: record.start,
                end: record.end,
            })
            .collect();
        let row_extents = oracle.extents.into_iter().map(RowExtent::from).collect();
        let groups = oracle
            .groups
            .into_iter()
            .map(crate::row_oracle::OracleGroup::into_retained)
            .collect();
        let connectors = ConnectorIndex::new(
            oracle
                .connectors
                .into_iter()
                .map(|connector| AlignmentRowConnector {
                    template: connector.template,
                    left: connector.left,
                    right: connector.right,
                    row: connector.row,
                    start: connector.start,
                    end: connector.end,
                })
                .collect(),
        )?;
        let (row_packing, row_best) = if retains_order {
            (oracle.row_packing, oracle.row_best)
        } else {
            (Vec::new(), Vec::new())
        };
        let layer = RowAtlasLayer::new(records, layer_reservation, publication_revision)?;
        Self::from_parts(
            revision,
            RowCoordinateSpaceRevision::new(revision.fingerprint()),
            evidence.revision(),
            evidence.source_revision(),
            evidence.record_contract(),
            evidence.view_filter().fingerprint(),
            layout_contract,
            interval,
            vec![layer],
            row_extents,
            groups,
            connectors,
            row_packing,
            row_best,
            record_count,
            eligible_record_count,
            AlignmentRowAtlasConstructionWork {
                records_visited: (eligible_record_count as u64).saturating_add(record_count as u64),
                records_admitted: record_count as u64,
                layers_compacted: 0,
                rows_reassigned: true,
            },
            metadata_reservation,
            publication_revision,
        )
    }

    /// Extends a canonical atlas without selecting or repacking incumbent records.
    ///
    /// The cost is proportional to the reads of the newly certified strip plus a bounded layer
    /// merge ([`AlignmentRowAtlasConstructionWork`] reports it). Which layouts extend in place:
    ///
    /// * **Default order** (no grouping, sorted by start, not paired). Rightwards always;
    ///   leftwards under stable stacking, which freezes incumbent rows. Compact left extension
    ///   is rebuilt canonically because inserting a prefix can change every compact row.
    /// * **Sorted and/or grouped, not paired.** Rightwards only. New reads start after every
    ///   incumbent read of their group, so the incumbent interval colouring is a prefix of the
    ///   new one and only the new reads are packed. Rows are then ranked by their best read
    ///   exactly as a clean build ranks them, so the result equals a clean build. Incumbent row
    ///   indices are kept, and the row-coordinate space with them, unless that ranking moves
    ///   one, which happens exactly when
    ///   1. a new row ranks before an incumbent row (a new read that fits no incumbent lane
    ///      and outranks some row's best read, or one that opens or grows a group which is not
    ///      last in group order), or
    ///   2. a new read placed in an incumbent lane outranks that row's best read by enough to
    ///      pass a neighbouring row.
    ///
    ///   In those cases the sort contract itself requires the move: incumbent records are
    ///   rewritten with their new rows (no evidence is re-read and nothing is re-sorted
    ///   except the row ranking) and the root gets a new row-coordinate space. A leftward
    ///   extension of an ordered layout is rebuilt.
    /// * **View as pairs.** Always rebuilt: a mate arriving in the new strip joins an
    ///   incumbent template, changing that template's extent and connector, so the incumbent
    ///   packing is not a prefix of the new one.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn extend(
        self: &Arc<Self>,
        revision: RowAtlasRevision,
        evidence: &Arc<EvidenceRoot>,
        target: GenomicInterval,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        self.validate_extension(evidence, target)?;
        if target == self.interval {
            return Ok(Arc::clone(self));
        }
        let ordered = !supports_layered_extension(self.layout_contract);
        let extends_left = target.start() < self.interval.start();
        if (ordered
            && (extends_left
                || !retains_row_order(self.layout_contract)
                || self.row_packing.len() != self.row_extents.len()))
            || (self.layout_contract.stacking == ReadStackingMode::Compact && extends_left)
        {
            return Self::build(
                revision,
                evidence,
                target,
                self.layout_contract,
                ledger,
                reservation_kind,
                publication_revision,
            );
        }

        let maximum_records =
            maximum_selected_records(evidence, target).saturating_sub(self.record_count);
        let layer_reservation = ledger.reserve(
            AllocationClass::RowAtlas,
            layer_bytes(maximum_records),
            reservation_kind,
        )?;
        let maximum_rows = self.row_extents.len().saturating_add(maximum_records);
        let metadata_reservation = ledger.reserve(
            AllocationClass::RowAtlas,
            atlas_metadata_bytes(maximum_rows, self.layers.len().saturating_add(1))
                .saturating_add(row_group_bytes(&self.groups))
                .saturating_add(if ordered {
                    // Every new read may open a group of its own, labelled by a tag value.
                    maximum_records
                        .saturating_mul(size_of::<AlignmentRowGroup>() + MAXIMUM_GROUP_LABEL_BYTES)
                } else {
                    size_of::<AlignmentRowGroup>()
                })
                .saturating_add(connector_bytes(self.connectors.by_row.len()))
                .saturating_add(activity_index_bytes(
                    self.layers.len().saturating_add(1),
                    self.connectors.by_row.len(),
                ))
                .saturating_add(if ordered {
                    ordered_rows_bytes(maximum_rows)
                } else {
                    0
                }),
            reservation_kind,
        )?;

        let mut work = AlignmentRowAtlasConstructionWork::default();
        let mut novel = Vec::<RowInput>::new();
        if extends_left {
            let left = GenomicInterval::new(target.contig(), target.start(), self.interval.start())
                .map_err(|_| AlignmentRowAtlasError::InvalidExtensionInterval)?;
            self.collect_novel(evidence, left, target, &mut novel, &mut work)?;
        }
        if target.end() > self.interval.end() {
            let right = GenomicInterval::new(target.contig(), self.interval.end(), target.end())
                .map_err(|_| AlignmentRowAtlasError::InvalidExtensionInterval)?;
            self.collect_novel(evidence, right, target, &mut novel, &mut work)?;
        }
        novel.sort_unstable_by_key(|record| (record.start, record.end, record.handle));
        novel.dedup_by_key(|record| record.handle);
        let eligible_record_count = self.eligible_record_count.saturating_add(novel.len());
        let novel = self.sample_novel(novel);
        for record in &novel {
            if record.start < self.interval.end() && record.end > self.interval.start() {
                return Err(AlignmentRowAtlasError::NovelRecordInsideIncumbent {
                    handle: record.handle,
                    start: record.start,
                    end: record.end,
                    incumbent: self.interval,
                });
            }
        }
        work.records_admitted = novel.len() as u64;
        work.records_visited = work.records_visited.saturating_add(novel.len() as u64);

        if ordered {
            return self.extend_ordered(
                revision,
                evidence,
                target,
                &novel,
                eligible_record_count,
                work,
                layer_reservation,
                metadata_reservation,
                ledger,
                reservation_kind,
                publication_revision,
            );
        }

        let mut extents = self.row_extents.to_vec();
        let records = assign_extension_rows(
            &novel,
            &mut extents,
            self.interval,
            self.layout_contract.one_per_row,
        )?;
        let mut layers = self.layers.to_vec();
        if !records.is_empty() {
            layers.push(RowAtlasLayer::new(
                records,
                layer_reservation,
                publication_revision,
            )?);
            compact_layers(
                &mut layers,
                ledger,
                reservation_kind,
                publication_revision,
                &mut work,
            )?;
        }
        let row_count =
            u32::try_from(extents.len()).map_err(|_| AlignmentRowAtlasError::IndexOverflow)?;
        Self::from_parts(
            revision,
            self.row_coordinate_space,
            evidence.revision(),
            self.source_revision,
            self.record_contract,
            self.view_filter,
            self.layout_contract,
            target,
            layers,
            extents,
            vec![AlignmentRowGroup::all(row_count)],
            Arc::clone(&self.connectors),
            Vec::new(),
            Vec::new(),
            self.record_count.saturating_add(novel.len()),
            eligible_record_count,
            work,
            metadata_reservation,
            publication_revision,
        )
    }

    /// Rightward extension of a sorted and/or grouped, unpaired layout. See [`Self::extend`].
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn extend_ordered(
        self: &Arc<Self>,
        revision: RowAtlasRevision,
        evidence: &Arc<EvidenceRoot>,
        target: GenomicInterval,
        novel: &[RowInput],
        eligible_record_count: usize,
        mut work: AlignmentRowAtlasConstructionWork,
        layer_reservation: AllocationReservation,
        metadata_reservation: AllocationReservation,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        for record in novel {
            validate_record(*record)?;
        }
        let incumbent_extents = self
            .row_extents
            .iter()
            .map(|extent| OracleRowExtent {
                minimum_start: extent.minimum_start,
                maximum_end: extent.maximum_end,
                record_count: extent.record_count,
            })
            .collect::<Vec<_>>();
        let extension = extend_row_order(
            evidence,
            target,
            self.layout_contract,
            &self.groups,
            &incumbent_extents,
            &self.row_packing,
            &self.row_best,
            &novel
                .iter()
                .map(|record| (record.handle, record.start, record.end))
                .collect::<Vec<_>>(),
            reservation_kind,
        )?;
        // The ranking read the new reads and one priority read per row.
        work.records_visited = work
            .records_visited
            .saturating_add(novel.len().saturating_add(self.row_best.len()) as u64);
        let novel_records = novel
            .iter()
            .zip(&extension.novel_rows)
            .map(|(record, row)| RowAtlasRecord {
                handle: record.handle,
                row: *row,
                start: record.start,
                end: record.end,
            })
            .collect::<Vec<_>>();
        let (layers, row_coordinate_space) = if let Some(remap) = &extension.remap {
            // The sort contract moved incumbent rows. Rewrite their row numbers in one pass;
            // this reads no evidence and re-sorts nothing but the new layer's own indices.
            drop(layer_reservation);
            let total = self.record_count.saturating_add(novel_records.len());
            let reservation = ledger.reserve(
                AllocationClass::RowAtlas,
                layer_bytes(total),
                reservation_kind,
            )?;
            let mut records = Vec::with_capacity(total);
            for layer in self.layers.iter() {
                records.extend(layer.records.iter().map(|record| RowAtlasRecord {
                    row: remap[record.row as usize],
                    ..*record
                }));
            }
            records.extend(novel_records);
            work.records_visited = work.records_visited.saturating_add(total as u64);
            work.layers_compacted = work
                .layers_compacted
                .saturating_add(u32::try_from(self.layers.len()).unwrap_or(u32::MAX));
            work.rows_reassigned = true;
            (
                vec![RowAtlasLayer::new(
                    records,
                    reservation,
                    publication_revision,
                )?],
                RowCoordinateSpaceRevision::new(revision.fingerprint()),
            )
        } else {
            let mut layers = self.layers.to_vec();
            if !novel_records.is_empty() {
                layers.push(RowAtlasLayer::new(
                    novel_records,
                    layer_reservation,
                    publication_revision,
                )?);
                compact_layers(
                    &mut layers,
                    ledger,
                    reservation_kind,
                    publication_revision,
                    &mut work,
                )?;
            }
            (layers, self.row_coordinate_space)
        };
        Self::from_parts(
            revision,
            row_coordinate_space,
            evidence.revision(),
            self.source_revision,
            self.record_contract,
            self.view_filter,
            self.layout_contract,
            target,
            layers,
            extension.extents.into_iter().map(RowExtent::from).collect(),
            extension
                .groups
                .into_iter()
                .map(crate::row_oracle::OracleGroup::into_retained)
                .collect(),
            Arc::clone(&self.connectors),
            extension.row_packing,
            extension.row_best,
            self.record_count.saturating_add(novel.len()),
            eligible_record_count,
            work,
            metadata_reservation,
            publication_revision,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        revision: RowAtlasRevision,
        row_coordinate_space: RowCoordinateSpaceRevision,
        derived_from_evidence: EvidenceRevision,
        source_revision: AlignmentSourceRevision,
        record_contract: ContractFingerprint,
        view_filter: ContractFingerprint,
        layout_contract: LayoutContract,
        interval: GenomicInterval,
        layers: Vec<Arc<RowAtlasLayer>>,
        mut row_extents: Vec<RowExtent>,
        mut groups: Vec<AlignmentRowGroup>,
        connectors: Arc<ConnectorIndex>,
        mut row_packing: Vec<u32>,
        mut row_best: Vec<AlignmentHandle>,
        record_count: usize,
        eligible_record_count: usize,
        construction_work: AlignmentRowAtlasConstructionWork,
        mut metadata_reservation: AllocationReservation,
        publication_revision: u64,
    ) -> Result<Arc<Self>, AlignmentRowAtlasError> {
        row_extents.shrink_to_fit();
        groups.shrink_to_fit();
        row_packing.shrink_to_fit();
        row_best.shrink_to_fit();
        let layers: Arc<[Arc<RowAtlasLayer>]> = layers.into();
        let assignment_fingerprint = assignment_fingerprint(layout_contract, &layers, record_count);
        let retained_bytes = atlas_metadata_bytes(row_extents.len(), layers.len())
            .saturating_add(row_group_bytes(&groups))
            .saturating_add(connector_bytes(connectors.by_row.len()))
            .saturating_add(activity_index_bytes(layers.len(), connectors.by_row.len()))
            .saturating_add(ordered_rows_bytes(row_packing.len()));
        let metadata_allocation =
            metadata_reservation.register(retained_bytes, publication_revision)?;
        let activity_index = RowActivityIndex::new(Arc::clone(&layers), Arc::clone(&connectors));
        Ok(Arc::new(Self {
            revision,
            row_coordinate_space,
            derived_from_evidence,
            source_revision,
            record_contract,
            view_filter,
            layout_contract,
            interval,
            layers,
            row_extents: row_extents.into(),
            groups: groups.into(),
            connectors,
            activity_index,
            row_packing: row_packing.into(),
            row_best: row_best.into(),
            construction_work,
            record_count,
            eligible_record_count,
            sampling_shortfalls: std::sync::OnceLock::new(),
            assignment_fingerprint,
            metadata_allocation,
        }))
    }

    fn validate_extension(
        &self,
        evidence: &EvidenceRoot,
        target: GenomicInterval,
    ) -> Result<(), AlignmentRowAtlasError> {
        if evidence.source_revision() != self.source_revision {
            return Err(AlignmentRowAtlasError::SourceRevisionMismatch);
        }
        if evidence.record_contract() != self.record_contract {
            return Err(AlignmentRowAtlasError::RecordContractMismatch);
        }
        if evidence.view_filter().fingerprint() != self.view_filter {
            return Err(AlignmentRowAtlasError::RecordContractMismatch);
        }
        if target.contig() != self.interval.contig() || !target.contains_interval(self.interval) {
            return Err(AlignmentRowAtlasError::NonContainingExtension);
        }
        if !evidence.coverage().covers(target) {
            return Err(AlignmentRowAtlasError::UncertifiedInterval(target));
        }
        Ok(())
    }

    fn collect_novel(
        &self,
        evidence: &Arc<EvidenceRoot>,
        interval: GenomicInterval,
        extension: GenomicInterval,
        target: &mut Vec<RowInput>,
        work: &mut AlignmentRowAtlasConstructionWork,
    ) -> Result<(), AlignmentRowAtlasError> {
        let sampled = self.layout_contract.sampling.is_downsampled();
        let keep_templates_whole = self.layout_contract.joins_reads();
        let only_reads_holding_payload = evidence.payload().scope().is_drawn_reads();
        let selection = evidence.select(interval)?;
        work.records_visited = work.records_visited.saturating_add(selection.len() as u64);
        // Novel reads whose mate may overlap the incumbent interval: (position in `target`,
        // template priority, mate start). Such a mate was already given or declined a row.
        let mut incumbent_mates = Vec::<(usize, u64, u64)>::new();
        for (index, reference) in selection.records().iter().enumerate() {
            if self.record(reference.handle).is_some() {
                continue;
            }
            let view = selection
                .record_view(index)
                .ok_or(AlignmentRowAtlasError::InvalidEvidenceRecord)?;
            let sought = self
                .layout_contract
                .sought_template
                .is_some_and(|sought| rgv_model::template_id(view.read_name()).get() == sought);
            // A read overlapping the incumbent interval which holds no row was already declined
            // by sampling. That decision is final for this row-coordinate space, except for a
            // read asked for by name, which is always drawn.
            if sampled
                && !sought
                && view.start() < self.interval.end()
                && view.end() > self.interval.start()
            {
                continue;
            }
            let priority = if sampled {
                sampling_priority(view.read_name())
            } else {
                0
            };
            if sampled
                && keep_templates_whole
                && view.flags().is_paired()
                && view.mate_contig() == Some(self.interval.contig())
                && let Some(mate_start) = view.mate_start()
                && mate_start < self.interval.end()
            {
                incumbent_mates.push((target.len(), priority, mate_start));
            }
            target.push(RowInput {
                handle: reference.handle,
                start: view.start(),
                end: view.end(),
                priority,
                decided: if sought {
                    Some(true)
                } else if sampled && only_reads_holding_payload && !selection.holds_payload(index) {
                    Some(false)
                } else {
                    None
                },
            });
        }
        self.resolve_incumbent_mate_decisions(evidence, extension, &incumbent_mates, target, work)
    }

    /// Carries the incumbent atlas's sampling decision across an extension seam. A novel read
    /// whose mate already holds a row must receive one too, and one whose mate was declined must
    /// stay out; otherwise extending a downsampled atlas shows pairs with one mate missing.
    fn resolve_incumbent_mate_decisions(
        &self,
        evidence: &Arc<EvidenceRoot>,
        extension: GenomicInterval,
        incumbent_mates: &[(usize, u64, u64)],
        target: &mut [RowInput],
        work: &mut AlignmentRowAtlasConstructionWork,
    ) -> Result<(), AlignmentRowAtlasError> {
        let (Some(first), Some(last)) = (
            incumbent_mates.iter().map(|(_, _, start)| *start).min(),
            incumbent_mates.iter().map(|(_, _, start)| *start).max(),
        ) else {
            return Ok(());
        };
        // One selection over the band of mate starts finds every such mate. A mate starting
        // left of the certified extension can only reach the incumbent by spanning the
        // extension's first base, so clamping the band there still selects it.
        let band_start = first.max(extension.start());
        let band_end = last
            .saturating_add(1)
            .min(self.interval.end())
            .max(band_start.saturating_add(1));
        let band = GenomicInterval::new(self.interval.contig(), band_start, band_end)
            .map_err(|_| AlignmentRowAtlasError::InvalidExtensionInterval)?;
        let wanted = incumbent_mates
            .iter()
            .map(|(_, priority, start)| (*priority, *start))
            .collect::<HashSet<_>>();
        let selection = evidence.select(band)?;
        work.records_visited = work.records_visited.saturating_add(selection.len() as u64);
        let mut decisions = HashMap::<(u64, u64), bool>::with_capacity(wanted.len());
        for (index, reference) in selection.records().iter().enumerate() {
            let view = selection
                .record_view(index)
                .ok_or(AlignmentRowAtlasError::InvalidEvidenceRecord)?;
            if view.start() >= self.interval.end() || view.end() <= self.interval.start() {
                // Not an incumbent read: it is novel too and is sampled with its mate.
                continue;
            }
            let key = (sampling_priority(view.read_name()), view.start());
            if wanted.contains(&key) {
                *decisions.entry(key).or_default() |= self.record(reference.handle).is_some();
            }
        }
        for (position, priority, mate_start) in incumbent_mates {
            target[*position].decided = decisions.get(&(*priority, *mate_start)).copied();
        }
        Ok(())
    }

    /// Applies the layout's read sampling to extension candidates. Incumbent rows keep their
    /// place and consume the capacity of the sampling windows they start in.
    fn sample_novel(&self, novel: Vec<RowInput>) -> Vec<RowInput> {
        let sampling = self.layout_contract.sampling;
        if !sampling.is_downsampled() || novel.is_empty() {
            return novel;
        }
        let mut occupied = novel
            .iter()
            .filter_map(|record| sampling_window(sampling, record.start))
            .map(|window| (window, 0_u32))
            .collect::<HashMap<_, _>>();
        // Incumbent occupancy of just the windows the new reads start in, read off each
        // layer's start order instead of scanning every incumbent record.
        for (window, count) in &mut occupied {
            let Some(starts) = sampling_window_starts(sampling, *window) else {
                continue;
            };
            let incumbents = self
                .layers
                .iter()
                .map(|layer| layer.count_starting_in(starts.clone()))
                .sum::<usize>();
            *count = u32::try_from(incumbents).unwrap_or(u32::MAX);
        }
        let candidates = novel
            .iter()
            .map(|record| SamplingCandidate {
                handle: record.handle,
                start: record.start,
                priority: record.priority,
                decided: record.decided,
            })
            .collect::<Vec<_>>();
        let retained = retained_by_sampling(
            sampling,
            &candidates,
            &occupied,
            self.layout_contract.joins_reads(),
        );
        novel
            .into_iter()
            .zip(retained)
            .filter_map(|(record, retained)| retained.then_some(record))
            .collect()
    }

    #[must_use]
    pub const fn revision(&self) -> RowAtlasRevision {
        self.revision
    }

    /// Identifies the stable canonical row-coordinate space shared by compatible layered
    /// extensions. A rebuild or repack receives a new identity even when its assignments happen
    /// to be equal.
    #[must_use]
    pub const fn row_coordinate_space(&self) -> RowCoordinateSpaceRevision {
        self.row_coordinate_space
    }

    #[must_use]
    pub const fn derived_from_evidence(&self) -> EvidenceRevision {
        self.derived_from_evidence
    }

    #[must_use]
    pub const fn source_revision(&self) -> AlignmentSourceRevision {
        self.source_revision
    }

    #[must_use]
    pub const fn record_contract(&self) -> ContractFingerprint {
        self.record_contract
    }

    /// Whether this immutable row coordinate space can be used with an evidence publication.
    ///
    /// Alignment handles are physical, source-stable identities. A containing atlas can therefore
    /// remain authoritative across newer compatible evidence roots; `derived_from_evidence` is
    /// provenance, not an equality requirement. Every consumer must use this predicate instead of
    /// independently tightening the compatibility rule to one historical evidence revision.
    #[must_use]
    pub fn shares_stable_record_authority(&self, evidence: &EvidenceRoot) -> bool {
        self.source_revision == evidence.source_revision()
            && self.record_contract == evidence.record_contract()
            && self.view_filter == evidence.view_filter().fingerprint()
    }

    #[must_use]
    pub const fn view_filter(&self) -> ContractFingerprint {
        self.view_filter
    }

    #[must_use]
    pub const fn layout_contract(&self) -> LayoutContract {
        self.layout_contract
    }

    #[must_use]
    pub const fn interval(&self) -> GenomicInterval {
        self.interval
    }

    #[must_use]
    pub const fn record_count(&self) -> usize {
        self.record_count
    }

    /// Reads holding rows and eligible reads considered, when read sampling declined at least
    /// one read. `None` means every eligible read in the atlas interval holds a row.
    #[must_use]
    pub const fn downsampled_read_counts(&self) -> Option<(usize, usize)> {
        if self.record_count < self.eligible_record_count {
            Some((self.record_count, self.eligible_record_count))
        } else {
            None
        }
    }

    /// Counts, window by window, where sampling drew fewer reads than were eligible. Done once
    /// for an atlas, by whoever builds it, so that showing it costs nothing. `evidence` is the
    /// root the atlas was built from. A count that cannot be made leaves none reported.
    pub fn note_sampling_shortfalls(&self, evidence: &Arc<EvidenceRoot>) {
        if self.sampling_shortfalls.get().is_some() {
            return;
        }
        let counted = self.count_sampling_shortfalls(evidence).unwrap_or_default();
        let _ = self.sampling_shortfalls.set(counted.into());
    }

    fn count_sampling_shortfalls(
        &self,
        evidence: &Arc<EvidenceRoot>,
    ) -> Option<Vec<SamplingShortfall>> {
        let crate::ReadSampling::Downsampled { window_bases, .. } = self.layout_contract.sampling
        else {
            return Some(Vec::new());
        };
        if self.downsampled_read_counts().is_none() {
            return Some(Vec::new());
        }
        let window = u64::from(window_bases.get());
        let mut drawn = HashMap::<u64, u32>::new();
        for layer in self.layers.iter() {
            for record in layer.records.iter() {
                *drawn.entry(record.start / window).or_default() += 1;
            }
        }
        let selection = evidence.select(self.interval).ok()?;
        let mut eligible = HashMap::<u64, u32>::new();
        for index in 0..selection.len() {
            let start = selection.record_view(index)?.start();
            *eligible.entry(start / window).or_default() += 1;
        }
        let mut shortfalls = eligible
            .into_iter()
            .filter_map(|(index, eligible)| {
                let drawn = drawn.get(&index).copied().unwrap_or(0);
                (drawn < eligible).then(|| SamplingShortfall {
                    start: index.saturating_mul(window),
                    end: index.saturating_add(1).saturating_mul(window),
                    drawn,
                    eligible,
                })
            })
            .collect::<Vec<_>>();
        shortfalls.sort_unstable_by_key(|shortfall| shortfall.start);
        Some(shortfalls)
    }

    /// The sampling windows in which reads were left out, in order of position: reads are
    /// counted by where they start. Empty until [`Self::note_sampling_shortfalls`] has run,
    /// and where sampling left none out.
    #[must_use]
    pub fn sampling_shortfalls(&self) -> Arc<[SamplingShortfall]> {
        self.sampling_shortfalls
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::from([]))
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.row_extents.len()
    }

    /// Summarizes exact read and pair-connector activity in one contained camera interval.
    ///
    /// This walks the atlas's retained row extents and per-layer overlap indices directly. It does
    /// not materialize records, read GPU state, allocate ledger residency, or alter canonical row
    /// assignments. Bins partition `0..active_row_end` into at most `max_bins` equal row-space
    /// segments (their widths differ by at most one row).
    #[must_use]
    pub fn activity_profile(
        &self,
        interval: GenomicInterval,
        max_bins: NonZeroUsize,
    ) -> Option<AlignmentRowActivityProfile> {
        Some(self.activity_cursor(interval)?.profile(max_bins))
    }

    /// Creates one disposable exact camera cursor over the immutable atlas activity index.
    /// Callers which retain the cursor can advance adjacent cameras without re-examining the
    /// complete row coordinate space.
    #[must_use]
    pub fn activity_cursor(&self, interval: GenomicInterval) -> Option<AlignmentRowActivityCursor> {
        AlignmentRowActivityCursor::new(self, interval)
    }

    #[must_use]
    pub fn row_extent(&self, row: u32) -> Option<RowExtent> {
        self.row_extents.get(row as usize).copied()
    }

    #[must_use]
    pub fn groups(&self) -> &[AlignmentRowGroup] {
        &self.groups
    }

    /// Connectors crossing `interval` in `rows`, in `(row, start, end)` order. The directory
    /// is row ordered, so this reads one row block's slice rather than every connector.
    #[must_use]
    pub fn connectors_for_rows(
        &self,
        rows: Range<u32>,
        interval: GenomicInterval,
    ) -> Vec<AlignmentRowConnector> {
        if interval.contig() != self.interval.contig() {
            return Vec::new();
        }
        self.connectors
            .in_rows(&rows)
            .iter()
            .filter(|connector| {
                connector.start < interval.end() && connector.end > interval.start()
            })
            .copied()
            .collect()
    }

    #[must_use]
    pub fn connector_count_for_rows(&self, rows: Range<u32>, interval: GenomicInterval) -> usize {
        if interval.contig() != self.interval.contig() {
            return 0;
        }
        self.connectors
            .in_rows(&rows)
            .iter()
            .filter(|connector| {
                connector.start < interval.end() && connector.end > interval.start()
            })
            .count()
    }

    /// Work done to construct this root. An extension reports only what it visited.
    #[must_use]
    pub const fn construction_work(&self) -> AlignmentRowAtlasConstructionWork {
        self.construction_work
    }

    #[must_use]
    pub const fn assignment_fingerprint(&self) -> ContractFingerprint {
        self.assignment_fingerprint
    }

    #[must_use]
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    pub(crate) fn layers(&self) -> &[Arc<RowAtlasLayer>] {
        &self.layers
    }

    pub(crate) const fn metadata_allocation(&self) -> &AllocationLease {
        &self.metadata_allocation
    }

    #[must_use]
    pub fn record(&self, handle: AlignmentHandle) -> Option<RowAtlasRecordHit> {
        self.layers
            .iter()
            .enumerate()
            .rev()
            .find_map(|(layer, records)| {
                let layer = u32::try_from(layer).ok()?;
                records
                    .record(handle)
                    .map(|(record_index, record)| RowAtlasRecordHit {
                        record,
                        layer,
                        record_index,
                    })
            })
    }

    /// Returns deterministic draw/pick order for one row and genomic interval without projecting
    /// the complete atlas into a query-local array.
    #[must_use]
    pub fn records_overlapping(
        &self,
        row: u32,
        interval: GenomicInterval,
    ) -> Vec<RowAtlasRecordHit> {
        if interval.contig() != self.interval.contig() {
            return Vec::new();
        }
        let maximum = self
            .layers
            .iter()
            .map(|records| records.overlapping_count(row, interval))
            .sum();
        let mut hits = Vec::with_capacity(maximum);
        for (layer, records) in self.layers.iter().enumerate() {
            if let Ok(layer) = u32::try_from(layer) {
                records.visit_overlapping(row, interval, layer, |hit| hits.push(hit));
            }
        }
        hits.sort_unstable_by_key(|hit| {
            (
                hit.record.start,
                hit.record.end,
                hit.record.handle,
                hit.layer,
            )
        });
        hits
    }

    #[must_use]
    pub fn records_at(&self, row: u32, position: u64) -> Vec<RowAtlasRecordHit> {
        let Some(end) = position.checked_add(1) else {
            return Vec::new();
        };
        let Ok(interval) = GenomicInterval::new(self.interval.contig(), position, end) else {
            return Vec::new();
        };
        self.records_overlapping(row, interval)
    }

    /// Selects only visible row blocks and genomic spans. This is the semantic-page input path;
    /// camera containment never changes row assignments.
    #[must_use]
    pub fn records_for_rows(
        &self,
        rows: Range<u32>,
        interval: GenomicInterval,
    ) -> Vec<RowAtlasRecordHit> {
        if interval.contig() != self.interval.contig() {
            return Vec::new();
        }
        let mut records = Vec::with_capacity(self.record_count_for_rows(rows.clone(), interval));
        for row in rows {
            for (layer, layer_records) in self.layers.iter().enumerate() {
                if let Ok(layer) = u32::try_from(layer) {
                    layer_records.visit_overlapping(row, interval, layer, |hit| records.push(hit));
                }
            }
        }
        records.sort_unstable_by_key(|hit| {
            (
                hit.record.row,
                hit.record.start,
                hit.record.end,
                hit.record.handle,
            )
        });
        records
    }

    #[must_use]
    pub fn record_count_for_rows(&self, rows: Range<u32>, interval: GenomicInterval) -> usize {
        if interval.contig() != self.interval.contig() {
            return 0;
        }
        rows.fold(0_usize, |total, row| {
            self.layers.iter().fold(total, |total, records| {
                total.saturating_add(records.overlapping_count(row, interval))
            })
        })
    }

    pub fn pin(&self) -> Result<AlignmentRowAtlasPins, LedgerError> {
        let mut allocations = Vec::with_capacity(self.layers.len().saturating_add(1));
        allocations.push(self.metadata_allocation.pin()?);
        for layer in self.layers.iter() {
            allocations.push(layer.allocation.pin()?);
        }
        Ok(AlignmentRowAtlasPins { allocations })
    }

    /// Every allocation this atlas owns: its metadata and each row layer.
    pub(crate) fn allocation_leases(&self) -> impl Iterator<Item = &AllocationLease> {
        std::iter::once(&self.metadata_allocation)
            .chain(self.layers.iter().map(|layer| &layer.allocation))
    }

    pub(crate) fn touch(
        &self,
        ledger: &AllocationLedger,
        revision: u64,
    ) -> Result<(), LedgerError> {
        ledger.touch(self.metadata_allocation.id(), revision)?;
        for layer in self.layers.iter() {
            ledger.touch(layer.allocation.id(), revision)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct AlignmentRowAtlasPins {
    allocations: Vec<PinnedAllocationLease>,
}

impl AlignmentRowAtlasPins {
    #[must_use]
    pub fn len(&self) -> usize {
        self.allocations.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.allocations.is_empty()
    }

    pub(crate) fn allocations(&self) -> &[PinnedAllocationLease] {
        &self.allocations
    }
}

fn row_activity_bins_from_prefixes(
    active_row_end: usize,
    max_bins: NonZeroUsize,
    occupied_rows: &ActivityFenwick,
    records_by_row: &ActivityFenwick,
    connectors_by_row: &ActivityFenwick,
) -> Vec<AlignmentRowActivityBin> {
    let bin_count = max_bins.get().min(active_row_end);
    if bin_count == 0 {
        return Vec::new();
    }

    let base_width = active_row_end / bin_count;
    let wider_bins = active_row_end % bin_count;
    let mut bins = Vec::with_capacity(bin_count);
    let mut row_start = 0_usize;
    for index in 0..bin_count {
        let width = base_width + usize::from(index < wider_bins);
        let row_end = row_start + width;
        bins.push(AlignmentRowActivityBin {
            row_start,
            row_end,
            occupied_rows: occupied_rows.range(row_start..row_end),
            record_count: records_by_row.range(row_start..row_end),
            connector_count: connectors_by_row.range(row_start..row_end),
        });
        row_start = row_end;
    }
    bins
}

#[derive(Clone, Copy, Debug)]
struct RowInput {
    handle: AlignmentHandle,
    start: u64,
    end: u64,
    /// Sampling priority; zero when the layout is not downsampled.
    priority: u64,
    /// Sampling decision inherited from a mate inside the incumbent atlas, when there is one.
    decided: Option<bool>,
}

fn assign_extension_rows(
    records: &[RowInput],
    extents: &mut Vec<RowExtent>,
    incumbent: GenomicInterval,
    one_per_row: bool,
) -> Result<Vec<RowAtlasRecord>, AlignmentRowAtlasError> {
    let split = records.partition_point(|record| record.start < incumbent.start());
    let (left, right) = records.split_at(split);
    let mut assigned = Vec::with_capacity(records.len());
    if !left.is_empty() {
        // A read retained by the incumbent atlas may begin far before the atlas interval (for
        // example, a long spliced RNA alignment). Preserve those incumbent assignments while
        // placing left-extension reads: a conflicting low-numbered row is skipped, not treated as
        // proof that the complete evidence is inconsistent. Keep the original incumbent starts
        // separate because `extents` is updated as new left records are appended.
        let mut incumbent_minimum_starts = extents
            .iter()
            .map(|extent| extent.minimum_start)
            .collect::<Vec<_>>();
        let mut active_by_end = BinaryHeap::<Reverse<(u64, u32)>>::new();
        let mut available_rows = (0..extents.len())
            .map(|row| {
                u32::try_from(row)
                    .map(Reverse)
                    .map_err(|_| AlignmentRowAtlasError::IndexOverflow)
            })
            .collect::<Result<BinaryHeap<_>, _>>()?;
        for record in left {
            validate_record(*record)?;
            while active_by_end
                .peek()
                .is_some_and(|Reverse((end, _))| row_accepts(*end, record.start, one_per_row))
            {
                let Reverse((_, row)) = active_by_end
                    .pop()
                    .expect("a reusable stable left row was observed");
                available_rows.push(Reverse(row));
            }
            let mut blocked = Vec::new();
            let mut compatible = None;
            while let Some(Reverse(row)) = available_rows.pop() {
                // The new read lies left of the row's first incumbent read: the same spacing
                // applies with the roles of the two reads swapped.
                if row_accepts(
                    record.end,
                    incumbent_minimum_starts[row as usize],
                    one_per_row,
                ) {
                    compatible = Some(row);
                    break;
                }
                blocked.push(Reverse(row));
            }
            available_rows.extend(blocked);
            let row = if let Some(row) = compatible {
                row
            } else {
                let row = u32::try_from(extents.len())
                    .map_err(|_| AlignmentRowAtlasError::IndexOverflow)?;
                extents.push(empty_extent());
                incumbent_minimum_starts.push(u64::MAX);
                row
            };
            update_extent(&mut extents[row as usize], *record)?;
            active_by_end.push(Reverse((record.end, row)));
            assigned.push(RowAtlasRecord {
                handle: record.handle,
                row,
                start: record.start,
                end: record.end,
            });
        }
    }
    if !right.is_empty() {
        let mut active_by_end = extents
            .iter()
            .enumerate()
            .map(|(row, extent)| {
                Ok(Reverse((
                    extent.maximum_end,
                    u32::try_from(row).map_err(|_| AlignmentRowAtlasError::IndexOverflow)?,
                )))
            })
            .collect::<Result<BinaryHeap<_>, AlignmentRowAtlasError>>()?;
        let mut available_rows = BinaryHeap::<Reverse<u32>>::new();
        for record in right {
            validate_record(*record)?;
            while active_by_end
                .peek()
                .is_some_and(|Reverse((end, _))| row_accepts(*end, record.start, one_per_row))
            {
                let Reverse((_, row)) = active_by_end
                    .pop()
                    .expect("a reusable stable right row was observed");
                available_rows.push(Reverse(row));
            }
            let row = if let Some(Reverse(row)) = available_rows.pop() {
                row
            } else {
                let row = u32::try_from(extents.len())
                    .map_err(|_| AlignmentRowAtlasError::IndexOverflow)?;
                extents.push(empty_extent());
                row
            };
            update_extent(&mut extents[row as usize], *record)?;
            active_by_end.push(Reverse((record.end, row)));
            assigned.push(RowAtlasRecord {
                handle: record.handle,
                row,
                start: record.start,
                end: record.end,
            });
        }
    }
    Ok(assigned)
}

const fn empty_extent() -> RowExtent {
    RowExtent {
        minimum_start: u64::MAX,
        maximum_end: 0,
        record_count: 0,
    }
}

fn update_extent(extent: &mut RowExtent, record: RowInput) -> Result<(), AlignmentRowAtlasError> {
    extent.minimum_start = extent.minimum_start.min(record.start);
    extent.maximum_end = extent.maximum_end.max(record.end);
    extent.record_count = extent
        .record_count
        .checked_add(1)
        .ok_or(AlignmentRowAtlasError::IndexOverflow)?;
    Ok(())
}

fn validate_record(record: RowInput) -> Result<(), AlignmentRowAtlasError> {
    if record.start >= record.end {
        return Err(AlignmentRowAtlasError::InvalidRecordSpan {
            start: record.start,
            end: record.end,
        });
    }
    Ok(())
}

const fn supports_layered_extension(contract: LayoutContract) -> bool {
    matches!(contract.grouping, AlignmentGroupMode::None)
        && matches!(contract.group_order, AlignmentOrderDirection::Natural)
        && matches!(contract.sorting, AlignmentSortMode::Start)
        && matches!(contract.sort_order, AlignmentOrderDirection::Natural)
        && contract.sort_anchor.is_none()
        && !contract.joins_reads()
        && contract.promoted_template.is_none()
        && !packs_as_igv(contract)
}

/// IGV's packing fills each row from the far left, so a read arriving anywhere can change
/// every row: such a layout is rebuilt whole when the evidence grows, as a paired one is.
const fn packs_as_igv(contract: LayoutContract) -> bool {
    matches!(contract.stacking, ReadStackingMode::Igv)
}

/// Ordered layouts whose rightward extension is incremental: everything but view-as-pairs.
const fn retains_row_order(contract: LayoutContract) -> bool {
    !supports_layered_extension(contract) && !contract.joins_reads() && !packs_as_igv(contract)
}

/// Reserved per potential new group label. A SAM tag value can be longer; the metadata
/// registration then fails cleanly rather than under-charging.
const MAXIMUM_GROUP_LABEL_BYTES: usize = 64;

/// Merges the two newest layers while the atlas is past its uncompacted allowance and the
/// older of the two is no more than twice the newer. Compaction is an optimisation: when the
/// ledger cannot admit the merged layer the atlas simply keeps its layers.
fn compact_layers(
    layers: &mut Vec<Arc<RowAtlasLayer>>,
    ledger: &AllocationLedger,
    reservation_kind: ReservationKind,
    publication_revision: u64,
    work: &mut AlignmentRowAtlasConstructionWork,
) -> Result<(), AlignmentRowAtlasError> {
    while layers.len() > UNCOMPACTED_ROW_ATLAS_LAYERS {
        let newer = &layers[layers.len() - 1];
        let older = &layers[layers.len() - 2];
        if older.records.len() > newer.records.len().saturating_mul(2) {
            break;
        }
        let merged = older.records.len().saturating_add(newer.records.len());
        let Ok(reservation) = ledger.reserve(
            AllocationClass::RowAtlas,
            layer_bytes(merged),
            reservation_kind,
        ) else {
            break;
        };
        let mut records = Vec::with_capacity(merged);
        records.extend_from_slice(&older.records);
        records.extend_from_slice(&newer.records);
        let layer = RowAtlasLayer::new(records, reservation, publication_revision)?;
        work.records_visited = work.records_visited.saturating_add(merged as u64);
        work.layers_compacted = work.layers_compacted.saturating_add(1);
        layers.truncate(layers.len() - 2);
        layers.push(layer);
    }
    Ok(())
}

fn maximum_selected_records(evidence: &EvidenceRoot, interval: GenomicInterval) -> usize {
    evidence
        .exact_filter_provenance(interval)
        .and_then(|provenance| usize::try_from(provenance.eligible_records).ok())
        .unwrap_or_else(|| evidence.record_count_upper_bound())
}

/// Retained bytes of one layer: its records, the row order and running maximum end, and the
/// two activity boundary orders.
const fn layer_bytes(records: usize) -> usize {
    size_of::<RowAtlasLayer>().saturating_add(
        records
            .saturating_mul(size_of::<RowAtlasRecord>() + size_of::<u32>() * 3 + size_of::<u64>()),
    )
}

const fn atlas_metadata_bytes(rows: usize, layers: usize) -> usize {
    size_of::<AlignmentRowAtlas>()
        .saturating_add(rows.saturating_mul(size_of::<RowExtent>()))
        .saturating_add(layers.saturating_mul(size_of::<Arc<RowAtlasLayer>>()))
}

fn row_group_bytes(groups: &[AlignmentRowGroup]) -> usize {
    groups.iter().map(AlignmentRowGroup::retained_bytes).sum()
}

const fn connector_bytes(connectors: usize) -> usize {
    connectors.saturating_mul(size_of::<AlignmentRowConnector>())
}

/// Retained bytes of the activity directory and the connector orders. Each layer's activity
/// orders are part of [`layer_bytes`].
const fn activity_index_bytes(layers: usize, connectors: usize) -> usize {
    size_of::<RowActivityIndex>()
        .saturating_add(size_of::<ConnectorIndex>())
        .saturating_add(layers.saturating_add(2).saturating_mul(size_of::<usize>()))
        .saturating_add(connectors.saturating_mul(size_of::<u32>() * 2))
}

/// Retained bytes of the per-row packing lane and priority read kept by ordered layouts.
const fn ordered_rows_bytes(rows: usize) -> usize {
    rows.saturating_mul(size_of::<u32>() + size_of::<AlignmentHandle>())
}

/// Combines each layer's order-independent share, computed once when the layer was built, so
/// an extension hashes only the reads it admits.
fn assignment_fingerprint(
    contract: LayoutContract,
    layers: &[Arc<RowAtlasLayer>],
    record_count: usize,
) -> ContractFingerprint {
    let mut xor = 0_u64;
    let mut sum = 0_u64;
    for layer in layers {
        xor ^= layer.fingerprint_xor;
        sum = sum.wrapping_add(layer.fingerprint_sum);
    }
    let mut hash = StableHasher::default();
    hash.write(b"alignment-row-atlas-v1\0");
    hash.write(&contract.fingerprint().get().to_le_bytes());
    hash.write(&record_count.to_le_bytes());
    hash.write(&xor.to_le_bytes());
    hash.write(&sum.to_le_bytes());
    hash.finish()
}

fn write_handle(hash: &mut StableHasher, handle: AlignmentHandle) {
    let source = handle.source_revision();
    hash.write(&source.source().fingerprint().high().to_le_bytes());
    hash.write(&source.source().fingerprint().low().to_le_bytes());
    hash.write(&source.revision().high().to_le_bytes());
    hash.write(&source.revision().low().to_le_bytes());
    match handle.source_position() {
        AlignmentSourcePosition::BamVirtualOffset(offset) => {
            hash.write(&[0]);
            hash.write(&offset.to_le_bytes());
        }
        AlignmentSourcePosition::CramRecord {
            container_offset,
            slice_landmark,
            record_index,
        } => {
            hash.write(&[1]);
            hash.write(&container_offset.to_le_bytes());
            hash.write(&slice_landmark.to_le_bytes());
            hash.write(&record_index.to_le_bytes());
        }
    }
}

#[derive(Debug, Error)]
pub enum AlignmentRowAtlasError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    EvidenceSelection(#[from] EvidenceSelectionError),
    #[error(transparent)]
    RowOracle(#[from] RowOracleError),
    #[error("row atlas evidence belongs to a different source revision")]
    SourceRevisionMismatch,
    #[error("row atlas evidence belongs to a different record contract")]
    RecordContractMismatch,
    #[error("row atlas target is not a containing same-contig extension")]
    NonContainingExtension,
    #[error("row atlas target {0:?} is not covered by complete evidence")]
    UncertifiedInterval(GenomicInterval),
    #[error("row atlas record {start}..{end} has an invalid span")]
    InvalidRecordSpan { start: u64, end: u64 },
    #[error("row atlas evidence contains an invalid record reference")]
    InvalidEvidenceRecord,
    #[error("row atlas compact index capacity was exceeded")]
    IndexOverflow,
    #[error("a physical record handle occurs more than once in one atlas layer")]
    DuplicateHandle,
    #[error(
        "new complete evidence introduced record {handle:?} at {start}..{end} inside incumbent atlas interval {incumbent:?}"
    )]
    NovelRecordInsideIncumbent {
        handle: AlignmentHandle,
        start: u64,
        end: u64,
        incumbent: GenomicInterval,
    },
    #[error("row atlas extension interval could not be represented")]
    InvalidExtensionInterval,
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rgv_core::{ContigId, ReadStackingMode};
    use rgv_model::{
        AlignmentBatch, AlignmentFlags, AlignmentPayloadBatch, AlignmentRecord,
        AlignmentSourcePosition, AuxField, AuxValue, CigarOp, CigarOpKind, SequenceData,
        TemplateLengthBounds,
    };

    use super::*;
    use crate::{
        AllocationClass, CanonicalRecordChunk, CapabilityRequirement, CompleteCoverage,
        EvidenceAcquisition, EvidenceChunk, EvidenceRootBuilder, FilteredRecordProvenance,
        PayloadContract, PayloadSidecar, RevisionFingerprint, SourceChunkId, SourceFingerprint,
    };

    const RECORD_CONTRACT: ContractFingerprint = ContractFingerprint::new(91);

    fn source_revision() -> AlignmentSourceRevision {
        AlignmentSourceRevision::new(
            SourceFingerprint::new(RevisionFingerprint::new(1, 2)),
            RevisionFingerprint::new(3, 4),
        )
    }

    fn contract(stacking: ReadStackingMode) -> LayoutContract {
        LayoutContract {
            stacking,
            sought_template: None,
            igv_interval: None,
            grouping: AlignmentGroupMode::None,
            group_order: AlignmentOrderDirection::Natural,
            sorting: AlignmentSortMode::Start,
            sort_order: AlignmentOrderDirection::Natural,
            sort_anchor: None,
            view_as_pairs: false,
            pair_length_bounds: TemplateLengthBounds::default(),
            promoted_template: None,
            sampling: crate::ReadSampling::Complete,
            one_per_row: false,
            linking: rgv_core::ReadLinking::None,
            marked_names: None,
        }
    }

    fn record(name: &[u8], start: u64, end: u64) -> AlignmentRecord {
        AlignmentRecord {
            contig: ContigId::new(0),
            start,
            end,
            flags: AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: name.to_vec(),
            cigar: Vec::new(),
            sequence: SequenceData::NotLoaded,
            auxiliary_fields: Vec::new(),
        }
    }

    fn evidence_chunk(
        ledger: &AllocationLedger,
        records: &[(&[u8], u64, u64, u64)],
    ) -> Arc<EvidenceChunk> {
        let mut batch = AlignmentBatch::default();
        for (name, start, end, in_block) in records {
            batch
                .push_with_source_position(
                    &record(name, *start, *end),
                    AlignmentSourcePosition::bam_virtual_offset((7 << 16) | in_block),
                )
                .unwrap();
        }
        let chunk = CanonicalRecordChunk::new(
            source_revision(),
            SourceChunkId::BamBlock {
                compressed_offset: 7,
            },
            Arc::new(batch),
            RECORD_CONTRACT,
        )
        .unwrap();
        let footprint = EvidenceChunk::footprint(&chunk);
        let mut core = ledger
            .reserve(
                AllocationClass::CoreChunk,
                footprint.core_bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let core = core.register(footprint.core_bytes, 1).unwrap();
        let mut overlap = ledger
            .reserve(
                AllocationClass::OverlapIndex,
                footprint.overlap_index_bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let overlap = overlap.register(footprint.overlap_index_bytes, 1).unwrap();
        Arc::new(EvidenceChunk::new(chunk, core, overlap).unwrap())
    }

    fn evidence_root(
        ledger: &AllocationLedger,
        chunk: Arc<EvidenceChunk>,
        interval: GenomicInterval,
        revision: u64,
    ) -> Arc<EvidenceRoot> {
        let eligible = chunk.overlapping_record_indices(interval).len() as u64;
        let coverage = CompleteCoverage::new(
            source_revision(),
            RECORD_CONTRACT,
            interval,
            FilteredRecordProvenance {
                records_seen: eligible,
                eligible_records: eligible,
                ..FilteredRecordProvenance::default()
            },
        )
        .unwrap();
        let acquisition = EvidenceAcquisition::new(coverage, [chunk]).unwrap();
        let payload = PayloadContract::new(
            CapabilityRequirement::NotRequired,
            CapabilityRequirement::NotRequired,
            [],
            None,
        );
        let mut builder = EvidenceRootBuilder::new(
            EvidenceRevision::new(RevisionFingerprint::new(0, revision)),
            source_revision(),
            RECORD_CONTRACT,
            payload,
            1,
            1,
            ledger,
            ReservationKind::Normal,
        )
        .unwrap();
        builder.insert_acquisition(&acquisition).unwrap();
        builder.build(revision).unwrap()
    }

    fn revision(value: u64) -> RowAtlasRevision {
        RowAtlasRevision::new(RevisionFingerprint::new(0, value))
    }

    fn rich_record(
        name: &[u8],
        start: u64,
        flags: u16,
        mate_start: Option<u64>,
        template_length: i64,
        group: &str,
        haplotype: i64,
        chimeric: bool,
    ) -> AlignmentRecord {
        let mut auxiliary_fields = vec![
            AuxField {
                tag: *b"RG",
                value: AuxValue::String(group.to_owned()),
            },
            AuxField {
                tag: *b"HP",
                value: AuxValue::Signed(haplotype),
            },
            AuxField {
                tag: *b"ZZ",
                value: AuxValue::String(format!("tag-{group}")),
            },
        ];
        if chimeric {
            auxiliary_fields.push(AuxField {
                tag: *b"SA",
                value: AuxValue::String("chr1,100,+,4M,60,0;".to_owned()),
            });
        }
        AlignmentRecord {
            contig: ContigId::new(0),
            start,
            end: start + 4,
            flags: AlignmentFlags::from_bits(flags),
            mapping_quality: Some(60_u8.saturating_sub(start as u8)),
            mate_contig: mate_start.map(|_| ContigId::new(0)),
            mate_start,
            template_length,
            read_name: name.to_vec(),
            cigar: vec![CigarOp {
                kind: CigarOpKind::Match,
                len: 4,
            }],
            sequence: SequenceData::Present {
                bases: b"ACGT".to_vec(),
                qualities: Some(vec![30; 4]),
            },
            auxiliary_fields,
        }
    }

    fn rich_evidence_root(ledger: &AllocationLedger) -> Arc<EvidenceRoot> {
        let records = [
            rich_record(b"pair", 10, 0x63, Some(30), 24, "alpha", 1, false),
            rich_record(b"supp", 16, 0x810, None, 0, "beta", 2, true),
            rich_record(b"pair", 30, 0x93, Some(10), -24, "alpha", 1, false),
            rich_record(b"single", 50, 0, None, 0, "beta", 2, false),
        ];
        let mut decoded = AlignmentBatch::default();
        for (index, record) in records.iter().enumerate() {
            decoded
                .push_with_source_position(
                    record,
                    AlignmentSourcePosition::bam_virtual_offset(
                        (9 << 16) | u64::try_from(index + 1).unwrap(),
                    ),
                )
                .unwrap();
        }
        let payload_contract = PayloadContract::new_all_auxiliary(
            CapabilityRequirement::Required,
            CapabilityRequirement::Required,
            None,
        );
        let payload =
            Arc::new(AlignmentPayloadBatch::from_batch(&decoded, true, true, None).unwrap());
        let core = CanonicalRecordChunk::new(
            source_revision(),
            SourceChunkId::BamBlock {
                compressed_offset: 9,
            },
            Arc::new(decoded.copy_core().unwrap()),
            RECORD_CONTRACT,
        )
        .unwrap();
        let payload_bytes = payload.estimated_bytes();
        let payload_allocation = ledger
            .reserve(
                AllocationClass::PayloadSidecar,
                payload_bytes,
                ReservationKind::Normal,
            )
            .unwrap()
            .register(payload_bytes, 1)
            .unwrap();
        let payload = Arc::new(
            PayloadSidecar::new(&core, payload_contract.clone(), payload, payload_allocation)
                .unwrap(),
        );
        let footprint = EvidenceChunk::footprint(&core);
        let core_allocation = ledger
            .reserve(
                AllocationClass::CoreChunk,
                footprint.core_bytes,
                ReservationKind::Normal,
            )
            .unwrap()
            .register(footprint.core_bytes, 1)
            .unwrap();
        let overlap_allocation = ledger
            .reserve(
                AllocationClass::OverlapIndex,
                footprint.overlap_index_bytes,
                ReservationKind::Normal,
            )
            .unwrap()
            .register(footprint.overlap_index_bytes, 1)
            .unwrap();
        let chunk = Arc::new(
            EvidenceChunk::new_with_payload(core, core_allocation, overlap_allocation, payload)
                .unwrap(),
        );
        let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let coverage = CompleteCoverage::new(
            source_revision(),
            RECORD_CONTRACT,
            interval,
            FilteredRecordProvenance {
                records_seen: 4,
                eligible_records: 4,
                ..FilteredRecordProvenance::default()
            },
        )
        .unwrap();
        let acquisition = EvidenceAcquisition::new(coverage, [chunk]).unwrap();
        let mut builder = EvidenceRootBuilder::new(
            EvidenceRevision::new(RevisionFingerprint::new(0, 100)),
            source_revision(),
            RECORD_CONTRACT,
            payload_contract,
            1,
            1,
            ledger,
            ReservationKind::Normal,
        )
        .unwrap();
        builder.insert_acquisition(&acquisition).unwrap();
        builder.build(100).unwrap()
    }

    #[test]
    fn canonical_rows_and_interval_picker_use_stable_handles() {
        let ledger = AllocationLedger::new(1 << 20, 0);
        let chunk = evidence_chunk(
            &ledger,
            &[
                (b"a", 5, 15, 1),
                (b"b", 10, 20, 2),
                (b"c", 15, 25, 3),
                (b"long", 18, 60, 4),
            ],
        );
        let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();

        assert_eq!(atlas.record_count(), 4);
        assert_eq!(atlas.row_count(), 3);
        let row_zero = atlas.records_at(0, 19);
        assert_eq!(row_zero.len(), 1);
        let row_one = atlas.records_at(1, 19);
        assert_eq!(row_one.len(), 1);
        let row_two = atlas.records_at(2, 19);
        assert_eq!(row_two.len(), 1);
        assert_ne!(row_zero[0].record.handle(), row_one[0].record.handle());
        assert_eq!(atlas.record(row_zero[0].record.handle()), Some(row_zero[0]));
        assert_eq!(atlas.pin().unwrap().len(), 2);
    }

    #[test]
    fn contained_camera_selection_neither_repacks_nor_allocates_residency() {
        let ledger = AllocationLedger::new(1 << 20, 0);
        let chunk = evidence_chunk(
            &ledger,
            &[(b"a", 5, 15, 1), (b"b", 10, 20, 2), (b"c", 30, 35, 3)],
        );
        let interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let fingerprint = atlas.assignment_fingerprint();
        let before = ledger.snapshot().unwrap();
        let camera = GenomicInterval::new(ContigId::new(0), 8, 16).unwrap();
        let expected = atlas.records_for_rows(0..2, camera);
        assert_eq!(atlas.record_count_for_rows(0..2, camera), expected.len());
        assert_eq!(
            atlas.connector_count_for_rows(0..2, camera),
            atlas.connectors_for_rows(0..2, camera).len()
        );
        for _ in 0..10_000 {
            let _ = atlas.records_for_rows(0..2, camera);
        }
        let after = ledger.snapshot().unwrap();

        assert_eq!(atlas.assignment_fingerprint(), fingerprint);
        assert_eq!(atlas.layer_count(), 1);
        assert_eq!(after.charged, before.charged);
        assert_eq!(after.records, before.records);
    }

    #[test]
    fn camera_activity_uses_absolute_rows_without_inheriting_off_camera_depth() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let mut records = (0..101_u64)
            .map(|index| (b"crowd".as_slice(), 0, 10, index + 1))
            .collect::<Vec<_>>();
        records.extend([
            (b"near-a".as_slice(), 20, 30, 102),
            (b"near-b".as_slice(), 20, 30, 103),
        ]);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let evidence = evidence_root(&ledger, evidence_chunk(&ledger, &records), interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let before = ledger.snapshot().unwrap();
        let assignment = atlas.assignment_fingerprint();

        let sparse_camera = GenomicInterval::new(ContigId::new(0), 20, 30).unwrap();
        let sparse = atlas
            .activity_profile(sparse_camera, NonZeroUsize::new(128).unwrap())
            .unwrap();
        assert_eq!(sparse.atlas_revision(), revision(20));
        assert_eq!(sparse.row_coordinate_space(), atlas.row_coordinate_space());
        assert_eq!(sparse.interval(), sparse_camera);
        assert_eq!(sparse.stable_row_count(), 101);
        assert_eq!(sparse.active_row_end(), 2);
        assert_eq!(sparse.occupied_rows(), 2);
        assert_eq!(sparse.visible_record_count(), 2);
        assert_eq!(sparse.visible_connector_count(), 0);
        assert_eq!(sparse.bins().len(), 2);
        assert_eq!(sparse.bins()[0].row_range(), 0..1);
        assert_eq!(sparse.bins()[1].row_range(), 1..2);
        assert!(sparse.bins().iter().all(|bin| bin.record_count() == 1));

        let dense_camera = GenomicInterval::new(ContigId::new(0), 0, 10).unwrap();
        let dense = atlas
            .activity_profile(dense_camera, NonZeroUsize::new(8).unwrap())
            .unwrap();
        assert_eq!(dense.stable_row_count(), 101);
        assert_eq!(dense.active_row_end(), 101);
        assert_eq!(dense.occupied_rows(), 101);
        assert_eq!(dense.visible_record_count(), 101);
        assert_eq!(dense.bins().len(), 8);
        assert_eq!(dense.bins().first().unwrap().row_start(), 0);
        assert_eq!(dense.bins().last().unwrap().row_end(), 101);
        assert_eq!(
            dense
                .bins()
                .iter()
                .map(|bin| bin.record_count())
                .sum::<usize>(),
            101
        );
        assert!(
            dense
                .bins()
                .windows(2)
                .all(|pair| pair[0].row_end() == pair[1].row_start())
        );
        assert!(
            dense
                .bins()
                .iter()
                .map(|bin| bin.row_end() - bin.row_start())
                .max()
                .unwrap()
                - dense
                    .bins()
                    .iter()
                    .map(|bin| bin.row_end() - bin.row_start())
                    .min()
                    .unwrap()
                <= 1
        );

        // An exact repeat is purely derived: no assignment, residency, or profile drift.
        assert_eq!(
            atlas
                .activity_profile(sparse_camera, NonZeroUsize::new(128).unwrap())
                .unwrap(),
            sparse
        );
        let after = ledger.snapshot().unwrap();
        assert_eq!(atlas.assignment_fingerprint(), assignment);
        assert_eq!(after.charged, before.charged);
        assert_eq!(after.records, before.records);
    }

    #[test]
    fn adjacent_dense_camera_activity_advances_only_crossed_boundaries() {
        let ledger = AllocationLedger::new(32 << 20, 0);
        let records = (0..4_096_u64)
            .map(|index| (b"dense".as_slice(), 0, 100, index + 1))
            .collect::<Vec<_>>();
        let interval = GenomicInterval::new(ContigId::new(0), 0, 120).unwrap();
        let evidence = evidence_root(&ledger, evidence_chunk(&ledger, &records), interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let first = GenomicInterval::new(ContigId::new(0), 10, 20).unwrap();
        let second = GenomicInterval::new(ContigId::new(0), 11, 21).unwrap();
        let mut cursor = atlas.activity_cursor(first).unwrap();
        assert!(cursor.last_update_stats().rebuilt());
        assert_eq!(
            cursor
                .profile(NonZeroUsize::new(128).unwrap())
                .visible_record_count(),
            4_096
        );

        assert!(cursor.update(second));
        let stats = cursor.last_update_stats();
        assert!(!stats.rebuilt());
        assert_eq!(stats.examined_intervals(), 0);
        assert_eq!(stats.changed_intervals(), 0);
        let incremental = cursor.profile(NonZeroUsize::new(128).unwrap());
        let clean = atlas
            .activity_profile(second, NonZeroUsize::new(128).unwrap())
            .unwrap();
        assert_eq!(incremental, clean);
    }

    #[test]
    fn activity_cursor_boundary_updates_match_clean_exact_profiles() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let records = [
            (b"a".as_slice(), 0, 10, 1),
            (b"b".as_slice(), 5, 15, 2),
            (b"c".as_slice(), 10, 20, 3),
            (b"d".as_slice(), 15, 25, 4),
            (b"e".as_slice(), 20, 30, 5),
        ];
        let interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let evidence = evidence_root(&ledger, evidence_chunk(&ledger, &records), interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let first = GenomicInterval::new(ContigId::new(0), 0, 12).unwrap();
        let mut cursor = atlas.activity_cursor(first).unwrap();
        for camera in [
            GenomicInterval::new(ContigId::new(0), 4, 14).unwrap(),
            GenomicInterval::new(ContigId::new(0), 12, 22).unwrap(),
            GenomicInterval::new(ContigId::new(0), 1, 6).unwrap(),
            GenomicInterval::new(ContigId::new(0), 25, 35).unwrap(),
        ] {
            assert!(cursor.update(camera));
            assert_eq!(
                cursor.profile(NonZeroUsize::new(3).unwrap()),
                atlas
                    .activity_profile(camera, NonZeroUsize::new(3).unwrap())
                    .unwrap(),
            );
        }
    }

    #[test]
    fn empty_activity_profile_has_no_active_prefix_or_bins() {
        let ledger = AllocationLedger::new(1 << 20, 0);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let chunk = evidence_chunk(&ledger, &[(b"left", 0, 10, 1), (b"right", 30, 40, 2)]);
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let atlas = AlignmentRowAtlas::build(
            revision(20),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();

        let camera = GenomicInterval::new(ContigId::new(0), 15, 25).unwrap();
        let profile = atlas
            .activity_profile(camera, NonZeroUsize::new(128).unwrap())
            .unwrap();
        assert_eq!(profile.stable_row_count(), 1);
        assert_eq!(profile.active_row_end(), 0);
        assert_eq!(profile.occupied_rows(), 0);
        assert_eq!(profile.visible_record_count(), 0);
        assert_eq!(profile.visible_connector_count(), 0);
        assert!(profile.bins().is_empty());

        let outside = GenomicInterval::new(ContigId::new(0), 40, 50).unwrap();
        assert!(
            atlas
                .activity_profile(outside, NonZeroUsize::new(1).unwrap())
                .is_none()
        );
    }

    #[test]
    fn incremental_right_extension_matches_clean_canonical_atlas() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let chunk = evidence_chunk(
            &ledger,
            &[
                (b"a", 5, 15, 1),
                (b"b", 10, 20, 2),
                (b"long", 25, 60, 3),
                (b"right-a", 42, 50, 4),
                (b"right-b", 50, 55, 5),
                (b"right-c", 61, 70, 6),
            ],
        );
        let narrow_interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let narrow = evidence_root(&ledger, Arc::clone(&chunk), narrow_interval, 10);
        let wide = evidence_root(&ledger, chunk, wide_interval, 11);
        let narrow_atlas = AlignmentRowAtlas::build(
            revision(20),
            &narrow,
            narrow_interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let extended = narrow_atlas
            .extend(
                revision(21),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                21,
            )
            .unwrap();
        let clean = AlignmentRowAtlas::build(
            revision(22),
            &wide,
            wide_interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            22,
        )
        .unwrap();

        assert_eq!(extended.record_count(), 6);
        assert_eq!(extended.layer_count(), 2);
        assert_eq!(
            extended.row_coordinate_space(),
            narrow_atlas.row_coordinate_space()
        );
        assert_ne!(
            clean.row_coordinate_space(),
            extended.row_coordinate_space()
        );
        assert_eq!(extended.row_count(), clean.row_count());
        assert_eq!(
            extended.assignment_fingerprint(),
            clean.assignment_fingerprint()
        );
        for reference in wide.select(wide_interval).unwrap().records() {
            assert_eq!(
                extended.record(reference.handle).unwrap().record.row(),
                clean.record(reference.handle).unwrap().record.row()
            );
        }
    }

    #[test]
    fn stable_left_extension_preserves_every_incumbent_assignment() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let chunk = evidence_chunk(
            &ledger,
            &[
                (b"left-a", 5, 15, 1),
                (b"left-b", 10, 20, 2),
                (b"middle-a", 45, 55, 3),
                (b"middle-b", 48, 60, 4),
            ],
        );
        let middle_interval = GenomicInterval::new(ContigId::new(0), 40, 80).unwrap();
        let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let middle = evidence_root(&ledger, Arc::clone(&chunk), middle_interval, 10);
        let wide = evidence_root(&ledger, chunk, wide_interval, 11);
        let incumbent = AlignmentRowAtlas::build(
            revision(20),
            &middle,
            middle_interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let incumbent_rows = middle
            .select(middle_interval)
            .unwrap()
            .records()
            .iter()
            .map(|record| {
                (
                    record.handle,
                    incumbent.record(record.handle).unwrap().record.row(),
                )
            })
            .collect::<Vec<_>>();
        let extended = incumbent
            .extend(
                revision(21),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                21,
            )
            .unwrap();

        for (handle, row) in incumbent_rows {
            assert_eq!(extended.record(handle).unwrap().record.row(), row);
        }
        assert_eq!(extended.layer_count(), 2);
    }

    #[test]
    fn stable_left_extension_allocates_around_long_incumbent_spans() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let chunk = evidence_chunk(
            &ledger,
            &[
                (b"incumbent-long", 0, 100, 1),
                (b"left-a", 5, 10, 2),
                (b"left-b", 15, 20, 3),
            ],
        );
        let middle_interval = GenomicInterval::new(ContigId::new(0), 40, 80).unwrap();
        let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 100).unwrap();
        let middle = evidence_root(&ledger, Arc::clone(&chunk), middle_interval, 10);
        let wide = evidence_root(&ledger, chunk, wide_interval, 11);
        let incumbent = AlignmentRowAtlas::build(
            revision(20),
            &middle,
            middle_interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let incumbent_handle = middle.select(middle_interval).unwrap().records()[0].handle;
        let incumbent_row = incumbent.record(incumbent_handle).unwrap().record.row();

        let extended = incumbent
            .extend(
                revision(21),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                21,
            )
            .unwrap();
        let wide_selection = wide.select(wide_interval).unwrap();
        let left_rows = wide_selection
            .records()
            .iter()
            .filter(|record| record.handle != incumbent_handle)
            .map(|record| extended.record(record.handle).unwrap().record.row())
            .collect::<Vec<_>>();

        assert_eq!(
            extended.record(incumbent_handle).unwrap().record.row(),
            incumbent_row
        );
        assert_eq!(left_rows, vec![1, 1]);
        assert_eq!(extended.row_count(), 2);
    }

    #[test]
    fn row_allocations_are_exactly_charged_and_shared_between_roots() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let chunk = evidence_chunk(&ledger, &[(b"a", 5, 15, 1), (b"b", 45, 55, 2)]);
        let narrow_interval = GenomicInterval::new(ContigId::new(0), 0, 40).unwrap();
        let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let narrow = evidence_root(&ledger, Arc::clone(&chunk), narrow_interval, 10);
        let wide = evidence_root(&ledger, chunk, wide_interval, 11);
        let incumbent = AlignmentRowAtlas::build(
            revision(20),
            &narrow,
            narrow_interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        let extended = incumbent
            .extend(
                revision(21),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                21,
            )
            .unwrap();
        let pins = extended.pin().unwrap();
        let snapshot = ledger.snapshot().unwrap();
        let row_allocations = snapshot
            .records
            .iter()
            .filter(|record| record.class == AllocationClass::RowAtlas)
            .collect::<Vec<_>>();

        assert_eq!(pins.len(), 3);
        assert_eq!(row_allocations.len(), 4);
        assert_eq!(
            row_allocations
                .iter()
                .filter(|record| record.pins == 1)
                .count(),
            3
        );
        assert!(
            row_allocations
                .iter()
                .all(|record| record.charged_capacity > 0)
        );
        assert_eq!(NonZeroUsize::new(extended.record_count()).unwrap().get(), 2);
    }

    #[test]
    fn every_group_and_sort_mode_is_scene_native_and_deterministic() {
        let ledger = AllocationLedger::new(64 << 20, 0);
        let evidence = rich_evidence_root(&ledger);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let group_modes = [
            AlignmentGroupMode::None,
            AlignmentGroupMode::Strand,
            AlignmentGroupMode::ReadGroup,
            AlignmentGroupMode::Haplotype,
            AlignmentGroupMode::Chimeric,
            AlignmentGroupMode::Supplementary,
            AlignmentGroupMode::LeftClip,
            AlignmentGroupMode::RightClip,
            AlignmentGroupMode::PairOrientation,
            AlignmentGroupMode::UnexpectedPair,
            AlignmentGroupMode::MateContig,
            AlignmentGroupMode::ReadOrder,
            AlignmentGroupMode::FirstOfPairStrand,
            AlignmentGroupMode::Base,
            AlignmentGroupMode::Insertion,
            AlignmentGroupMode::Tag(*b"ZZ"),
        ];
        let sort_modes = [
            AlignmentSortMode::Start,
            AlignmentSortMode::Strand,
            AlignmentSortMode::FirstOfPairStrand,
            AlignmentSortMode::MappingQuality,
            AlignmentSortMode::ReadName,
            AlignmentSortMode::ReadGroup,
            AlignmentSortMode::Haplotype,
            AlignmentSortMode::AlignedLength,
            AlignmentSortMode::LeftClip,
            AlignmentSortMode::RightClip,
            AlignmentSortMode::TemplateLength,
            AlignmentSortMode::PairOrientation,
            AlignmentSortMode::MateContig,
            AlignmentSortMode::PairStatus,
            AlignmentSortMode::ReadOrder,
            AlignmentSortMode::Base,
            AlignmentSortMode::Tag(*b"ZZ"),
        ];

        for (index, grouping) in group_modes.into_iter().enumerate() {
            let mut layout = contract(ReadStackingMode::Compact);
            layout.grouping = grouping;
            layout.group_order = if index % 2 == 0 {
                AlignmentOrderDirection::Natural
            } else {
                AlignmentOrderDirection::Reverse
            };
            layout.sort_anchor = matches!(
                grouping,
                AlignmentGroupMode::Base | AlignmentGroupMode::Insertion
            )
            .then_some(12);
            let first = AlignmentRowAtlas::build(
                revision(200 + index as u64 * 2),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                200 + index as u64 * 2,
            )
            .unwrap();
            let second = AlignmentRowAtlas::build(
                revision(201 + index as u64 * 2),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                201 + index as u64 * 2,
            )
            .unwrap();
            assert_eq!(first.record_count(), 4, "grouping {grouping:?}");
            assert_eq!(
                first.assignment_fingerprint(),
                second.assignment_fingerprint(),
                "grouping {grouping:?}"
            );
            assert!(!first.groups().is_empty());
        }

        for (index, sorting) in sort_modes.into_iter().enumerate() {
            let mut layout = contract(ReadStackingMode::Compact);
            layout.sorting = sorting;
            layout.sort_order = if index % 2 == 0 {
                AlignmentOrderDirection::Natural
            } else {
                AlignmentOrderDirection::Reverse
            };
            layout.sort_anchor = (sorting == AlignmentSortMode::Base).then_some(12);
            let atlas = AlignmentRowAtlas::build(
                revision(300 + index as u64),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                300 + index as u64,
            )
            .unwrap();
            assert_eq!(atlas.record_count(), 4, "sorting {sorting:?}");
            assert_eq!(
                atlas
                    .records_for_rows(0..u32::try_from(atlas.row_count()).unwrap(), interval)
                    .len(),
                4,
                "sorting {sorting:?}"
            );
        }
    }

    #[test]
    fn pair_view_shares_rows_and_promotion_is_a_typed_layout_decision() {
        let ledger = AllocationLedger::new(16 << 20, 0);
        let evidence = rich_evidence_root(&ledger);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let selection = evidence.select(interval).unwrap();
        let pair_handles = selection
            .records()
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                (selection.record_view(index).unwrap().read_name() == b"pair")
                    .then_some(record.handle)
            })
            .collect::<Vec<_>>();
        assert_eq!(pair_handles.len(), 2);

        let mut layout = contract(ReadStackingMode::Stable);
        layout.view_as_pairs = true;
        let paired = AlignmentRowAtlas::build(
            revision(400),
            &evidence,
            interval,
            layout,
            &ledger,
            ReservationKind::Normal,
            400,
        )
        .unwrap();
        assert_eq!(
            paired.record(pair_handles[0]).unwrap().record.row(),
            paired.record(pair_handles[1]).unwrap().record.row()
        );
        let connectors =
            paired.connectors_for_rows(0..u32::try_from(paired.row_count()).unwrap(), interval);
        assert_eq!(connectors.len(), 1);
        assert_eq!((connectors[0].start(), connectors[0].end()), (14, 30));
        assert_eq!(connectors[0].right(), Some(pair_handles[1]));
        let connector_camera = GenomicInterval::new(ContigId::new(0), 20, 25).unwrap();
        let connector_profile = paired
            .activity_profile(connector_camera, NonZeroUsize::new(128).unwrap())
            .unwrap();
        assert_eq!(connector_profile.visible_record_count(), 0);
        assert_eq!(connector_profile.visible_connector_count(), 1);
        assert_eq!(connector_profile.occupied_rows(), 1);
        assert_eq!(connector_profile.active_row_end(), 1);
        assert_eq!(connector_profile.bins().len(), 1);
        assert_eq!(connector_profile.bins()[0].record_count(), 0);
        assert_eq!(connector_profile.bins()[0].connector_count(), 1);
        assert_eq!(connector_profile.bins()[0].occupied_rows(), 1);

        layout.promoted_template = Some(rgv_model::template_id(b"supp").get());
        let promoted = AlignmentRowAtlas::build(
            revision(401),
            &evidence,
            interval,
            layout,
            &ledger,
            ReservationKind::Normal,
            401,
        )
        .unwrap();
        let supplementary = selection
            .records()
            .iter()
            .enumerate()
            .find_map(|(index, record)| {
                (selection.record_view(index).unwrap().read_name() == b"supp")
                    .then_some(record.handle)
            })
            .unwrap();
        assert_eq!(promoted.record(supplementary).unwrap().record.row(), 0);
    }

    #[test]
    fn row_modes_refuse_missing_payload_instead_of_faking_missing_values() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
        let chunk = evidence_chunk(&ledger, &[(b"a", 5, 15, 1)]);
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let mut layout = contract(ReadStackingMode::Stable);
        layout.grouping = AlignmentGroupMode::ReadGroup;
        assert!(matches!(
            AlignmentRowAtlas::build(
                revision(500),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                500,
            ),
            Err(AlignmentRowAtlasError::RowOracle(
                RowOracleError::AuxiliaryPayloadRequired(tag)
            )) if tag == *b"RG"
        ));
    }

    fn downsampled(window: u32, maximum: u32) -> LayoutContract {
        LayoutContract {
            sampling: crate::ReadSampling::Downsampled {
                window_bases: std::num::NonZeroU32::new(window).unwrap(),
                maximum_reads: std::num::NonZeroU32::new(maximum).unwrap(),
            },
            ..contract(ReadStackingMode::Stable)
        }
    }

    #[test]
    fn downsampled_atlas_caps_each_window_and_is_reproducible() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let names = (0..12)
            .map(|index| format!("deep-{index}").into_bytes())
            .collect::<Vec<_>>();
        let mut records = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_slice(), 100 + index as u64, 180, index as u64 + 1))
            .collect::<Vec<_>>();
        records.push((b"sparse", 210, 260, 40));
        let chunk = evidence_chunk(&ledger, &records);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 400).unwrap();
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let build = |revision_value| {
            AlignmentRowAtlas::build(
                revision(revision_value),
                &evidence,
                interval,
                downsampled(50, 3),
                &ledger,
                ReservationKind::Normal,
                revision_value,
            )
            .unwrap()
        };
        let first = build(20);
        let second = build(21);
        let kept = |atlas: &AlignmentRowAtlas| {
            evidence
                .select(interval)
                .unwrap()
                .records()
                .iter()
                .filter_map(|record| atlas.record(record.handle).map(|_| record.handle))
                .collect::<Vec<_>>()
        };
        // Twelve reads start in window 2 (100..150); one read starts in window 4.
        assert_eq!(first.record_count, 4);
        assert_eq!(first.downsampled_read_counts(), Some((4, 13)));
        assert_eq!(kept(&first), kept(&second));
        assert_eq!(evidence.select(interval).unwrap().records().len(), 13);

        let complete = AlignmentRowAtlas::build(
            revision(22),
            &evidence,
            interval,
            contract(ReadStackingMode::Stable),
            &ledger,
            ReservationKind::Normal,
            22,
        )
        .unwrap();
        assert_eq!(complete.record_count, 13);
        assert_eq!(complete.downsampled_read_counts(), None);
    }

    #[test]
    fn a_read_asked_for_by_name_is_drawn_however_deep_its_window() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let names = (0..12)
            .map(|index| format!("deep-{index}").into_bytes())
            .collect::<Vec<_>>();
        let records = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_slice(), 100 + index as u64, 180, index as u64 + 1))
            .collect::<Vec<_>>();
        let chunk = evidence_chunk(&ledger, &records);
        let interval = GenomicInterval::new(ContigId::new(0), 0, 400).unwrap();
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let drawn = |layout: LayoutContract, revision_value| {
            let atlas = AlignmentRowAtlas::build(
                revision(revision_value),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                revision_value,
            )
            .unwrap();
            let selection = evidence.select(interval).unwrap();
            (0..selection.len())
                .filter(|index| atlas.record(selection.records()[*index].handle).is_some())
                .map(|index| selection.record_view(index).unwrap().read_name().to_vec())
                .collect::<Vec<_>>()
        };
        // Three of the twelve reads in the window are drawn; find one that is not.
        let sampled = drawn(downsampled(50, 3), 20);
        assert_eq!(sampled.len(), 3);
        let left_out = names
            .iter()
            .find(|name| !sampled.contains(name))
            .expect("nine reads are left out");
        // Asked for by name, it is drawn, and it takes one of the window's three places.
        let sought = drawn(
            LayoutContract {
                sought_template: Some(rgv_model::template_id(left_out).get()),
                ..downsampled(50, 3)
            },
            21,
        );
        assert!(sought.contains(left_out));
        assert_eq!(sought.len(), 3);
        // Nothing else about the sample is decided by it: the other two are from the first.
        assert!(
            sought
                .iter()
                .filter(|name| *name != left_out)
                .all(|name| sampled.contains(name))
        );
    }

    #[test]
    fn downsampled_extension_keeps_incumbents_and_never_readmits_declined_reads() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        let names = (0..10)
            .map(|index| format!("edge-{index}").into_bytes())
            .collect::<Vec<_>>();
        // Ten reads start in window 0 and reach into the incumbent interval; four more start in
        // the same window but end before it, and are first seen by the left extension.
        let mut records = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_slice(), 30 + index as u64, 70, index as u64 + 1))
            .collect::<Vec<_>>();
        records.extend([
            (b"novel-a".as_slice(), 2, 20, 20),
            (b"novel-b".as_slice(), 4, 22, 21),
            (b"novel-c".as_slice(), 6, 24, 22),
            (b"novel-d".as_slice(), 8, 26, 23),
        ]);
        let chunk = evidence_chunk(&ledger, &records);
        let narrow_interval = GenomicInterval::new(ContigId::new(0), 50, 120).unwrap();
        let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 120).unwrap();
        let narrow = evidence_root(&ledger, Arc::clone(&chunk), narrow_interval, 10);
        let wide = evidence_root(&ledger, chunk, wide_interval, 11);
        let incumbent = AlignmentRowAtlas::build(
            revision(20),
            &narrow,
            narrow_interval,
            downsampled(50, 4),
            &ledger,
            ReservationKind::Normal,
            20,
        )
        .unwrap();
        assert_eq!(incumbent.record_count, 4);
        let incumbent_rows = narrow
            .select(narrow_interval)
            .unwrap()
            .records()
            .iter()
            .filter_map(|record| {
                incumbent
                    .record(record.handle)
                    .map(|hit| (record.handle, hit.record.row()))
            })
            .collect::<Vec<_>>();
        let extended = incumbent
            .extend(
                revision(21),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                21,
            )
            .unwrap();
        // The window was already full, so no novel read is admitted and no declined read returns.
        assert_eq!(extended.record_count, 4);
        for (handle, row) in incumbent_rows {
            assert_eq!(extended.record(handle).unwrap().record.row(), row);
        }

        let roomy = AlignmentRowAtlas::build(
            revision(22),
            &narrow,
            narrow_interval,
            downsampled(50, 12),
            &ledger,
            ReservationKind::Normal,
            22,
        )
        .unwrap();
        assert_eq!(roomy.record_count, 10);
        let roomy_extended = roomy
            .extend(
                revision(23),
                &wide,
                wide_interval,
                &ledger,
                ReservationKind::Normal,
                23,
            )
            .unwrap();
        // Two places remain in the window; two of the four novel reads take them.
        assert_eq!(roomy_extended.record_count, 12);
        assert_eq!(roomy_extended.downsampled_read_counts(), Some((12, 14)));
    }

    /// Layouts covering every packing path: the layered default order under both stackings, an
    /// ordered (sorted) layout, a grouped layout and view-as-pairs.
    fn spacing_layouts() -> [LayoutContract; 5] {
        [
            contract(ReadStackingMode::Compact),
            contract(ReadStackingMode::Stable),
            LayoutContract {
                sorting: AlignmentSortMode::MappingQuality,
                ..contract(ReadStackingMode::Compact)
            },
            LayoutContract {
                grouping: AlignmentGroupMode::Strand,
                sort_order: AlignmentOrderDirection::Reverse,
                ..contract(ReadStackingMode::Compact)
            },
            LayoutContract {
                view_as_pairs: true,
                ..contract(ReadStackingMode::Compact)
            },
        ]
    }

    /// Rows of `left` (10..20) and `right` (starting `gap` bases after `left` ends).
    fn spaced_pair_rows(atlas: &AlignmentRowAtlas, evidence: &Arc<EvidenceRoot>) -> (u32, u32) {
        let interval = atlas.interval();
        let selection = evidence.select(interval).unwrap();
        let mut rows = selection
            .records()
            .iter()
            .map(|reference| {
                let hit = atlas.record(reference.handle).unwrap().record;
                (hit.start(), hit.row())
            })
            .collect::<Vec<_>>();
        rows.sort_unstable();
        assert_eq!(rows.len(), 2);
        (rows[0].1, rows[1].1)
    }

    #[test]
    fn reads_closer_than_the_minimum_spacing_never_share_a_row() {
        assert_eq!(crate::row_oracle::READ_ROW_SPACING_BASES, 3);
        for layout in spacing_layouts() {
            for gap in 0..6_u64 {
                let ledger = AllocationLedger::new(8 << 20, 0);
                let chunk = evidence_chunk(
                    &ledger,
                    &[(b"left", 10, 20, 1), (b"right", 20 + gap, 30 + gap, 2)],
                );
                let interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
                let evidence = evidence_root(&ledger, chunk, interval, 10);
                let atlas = AlignmentRowAtlas::build(
                    revision(20),
                    &evidence,
                    interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    20,
                )
                .unwrap();
                let (left, right) = spaced_pair_rows(&atlas, &evidence);
                let shared = gap >= crate::row_oracle::READ_ROW_SPACING_BASES;
                assert_eq!(left == right, shared, "gap {gap} {layout:?}");
                assert_eq!(atlas.row_count(), if shared { 1 } else { 2 });
            }
        }
    }

    /// With one alignment per row no two reads share a row however far apart they are, in a
    /// clean build and when the atlas is extended in either direction, in every packing path.
    #[test]
    fn one_alignment_per_row_never_shares_a_row() {
        for packed in spacing_layouts() {
            let layout = LayoutContract {
                one_per_row: true,
                ..packed
            };
            assert_ne!(layout.fingerprint(), packed.fingerprint(), "{layout:?}");
            for gap in [0_u64, 3, 10, 40] {
                let ledger = AllocationLedger::new(8 << 20, 0);
                let chunk = evidence_chunk(
                    &ledger,
                    &[(b"left", 10, 20, 1), (b"right", 20 + gap, 30 + gap, 2)],
                );
                let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
                let wide = evidence_root(&ledger, Arc::clone(&chunk), wide_interval, 11);
                let clean = AlignmentRowAtlas::build(
                    revision(30),
                    &wide,
                    wide_interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    30,
                )
                .unwrap();
                let (left, right) = spaced_pair_rows(&clean, &wide);
                assert_ne!(left, right, "clean gap {gap} {layout:?}");
                assert_eq!(clean.row_count(), 2);

                // Rightwards: the incumbent holds `left`; `right` arrives in the new strip.
                let narrow_interval = GenomicInterval::new(ContigId::new(0), 0, 20).unwrap();
                let narrow = evidence_root(&ledger, Arc::clone(&chunk), narrow_interval, 10);
                let extended = AlignmentRowAtlas::build(
                    revision(20),
                    &narrow,
                    narrow_interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    20,
                )
                .unwrap()
                .extend(
                    revision(21),
                    &wide,
                    wide_interval,
                    &ledger,
                    ReservationKind::Normal,
                    21,
                )
                .unwrap();
                let (left, right) = spaced_pair_rows(&extended, &wide);
                assert_ne!(left, right, "right extension gap {gap} {layout:?}");

                // Leftwards: the incumbent holds `right`; `left` arrives before it.
                let middle_interval = GenomicInterval::new(ContigId::new(0), 20, 80).unwrap();
                let middle = evidence_root(&ledger, Arc::clone(&chunk), middle_interval, 12);
                let extended = AlignmentRowAtlas::build(
                    revision(22),
                    &middle,
                    middle_interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    22,
                )
                .unwrap()
                .extend(
                    revision(23),
                    &wide,
                    wide_interval,
                    &ledger,
                    ReservationKind::Normal,
                    23,
                )
                .unwrap();
                let (left, right) = spaced_pair_rows(&extended, &wide);
                assert_ne!(left, right, "left extension gap {gap} {layout:?}");
            }
        }
    }

    /// Linked by read name, every alignment of a read shares a row with a connector across
    /// each gap; other reads are packed around them as usual, and the linked grouping tells the
    /// two kinds apart.
    #[test]
    fn reads_linked_by_name_share_a_row_with_connectors() {
        let ledger = AllocationLedger::new(8 << 20, 0);
        // Three parts of one split read, far enough apart to pack with others in between, and
        // two unrelated reads: one overlapping the middle part, one clear of everything.
        let chunk = evidence_chunk(
            &ledger,
            &[
                (b"split", 10, 20, 1),
                (b"split", 40, 50, 2),
                (b"split", 70, 80, 3),
                (b"other", 42, 55, 4),
                (b"apart", 90, 99, 5),
            ],
        );
        let interval = GenomicInterval::new(ContigId::new(0), 0, 120).unwrap();
        let evidence = evidence_root(&ledger, chunk, interval, 10);
        let rows = |layout: LayoutContract| {
            let atlas = AlignmentRowAtlas::build(
                revision(20),
                &evidence,
                interval,
                layout,
                &ledger,
                ReservationKind::Normal,
                20,
            )
            .unwrap();
            let selection = evidence.select(interval).unwrap();
            let mut placed = selection
                .records()
                .iter()
                .map(|reference| {
                    let hit = atlas.record(reference.handle).unwrap().record;
                    (hit.start(), hit.row())
                })
                .collect::<Vec<_>>();
            placed.sort_unstable();
            let connectors = atlas.connectors_for_rows(0..atlas.row_count() as u32, interval);
            let groups = atlas
                .groups()
                .iter()
                .map(|group| (format!("{:?}", group.key()), group.row_range()))
                .collect::<Vec<_>>();
            (placed, connectors.len(), groups)
        };
        let packed = contract(ReadStackingMode::Stable);
        let linked = LayoutContract {
            linking: rgv_core::ReadLinking::ReadName,
            ..packed
        };
        assert_ne!(linked.fingerprint(), packed.fingerprint());
        assert!(linked.joins_reads() && !packed.joins_reads());

        // Unlinked: no connectors.
        assert_eq!(rows(packed).1, 0);
        // Linked: the three parts on one row, joined across their two gaps; the read that
        // overlaps the middle part is on another row.
        let (placed, connectors, _) = rows(linked);
        let row_of = |start: u64| placed.iter().find(|(at, _)| *at == start).unwrap().1;
        assert_eq!(row_of(10), row_of(40));
        assert_eq!(row_of(40), row_of(70));
        assert_ne!(row_of(42), row_of(40));
        assert_eq!(connectors, 2);

        // Grouped by linked: the split read's row in one group, the single reads in another.
        let (placed, _, groups) = rows(LayoutContract {
            grouping: AlignmentGroupMode::Linked,
            ..linked
        });
        assert_eq!(groups.len(), 2, "{groups:?}");
        assert!(groups[0].0.contains("Linked") && groups[1].0.contains("Not linked"));
        let row_of = |start: u64| placed.iter().find(|(at, _)| *at == start).unwrap().1;
        assert!(groups[0].1.contains(&row_of(10)));
        assert!(groups[1].1.contains(&row_of(42)) && groups[1].1.contains(&row_of(90)));
    }

    #[test]
    fn extension_applies_the_minimum_spacing_across_the_seam_like_a_clean_build() {
        for layout in spacing_layouts() {
            for gap in 0..6_u64 {
                let shared = gap >= crate::row_oracle::READ_ROW_SPACING_BASES;
                let ledger = AllocationLedger::new(8 << 20, 0);
                let chunk = evidence_chunk(
                    &ledger,
                    &[(b"left", 10, 20, 1), (b"right", 20 + gap, 30 + gap, 2)],
                );
                let wide_interval = GenomicInterval::new(ContigId::new(0), 0, 80).unwrap();
                let wide = evidence_root(&ledger, Arc::clone(&chunk), wide_interval, 11);
                let clean = AlignmentRowAtlas::build(
                    revision(30),
                    &wide,
                    wide_interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    30,
                )
                .unwrap();
                let clean_rows = spaced_pair_rows(&clean, &wide);

                // Rightwards: the incumbent holds `left`; `right` arrives in the new strip.
                let narrow_interval = GenomicInterval::new(ContigId::new(0), 0, 20).unwrap();
                let narrow = evidence_root(&ledger, Arc::clone(&chunk), narrow_interval, 10);
                let incumbent = AlignmentRowAtlas::build(
                    revision(20),
                    &narrow,
                    narrow_interval,
                    layout,
                    &ledger,
                    ReservationKind::Normal,
                    20,
                )
                .unwrap();
                let extended = incumbent
                    .extend(
                        revision(21),
                        &wide,
                        wide_interval,
                        &ledger,
                        ReservationKind::Normal,
                        21,
                    )
                    .unwrap();
                let (left, right) = spaced_pair_rows(&extended, &wide);
                assert_eq!((left, right), clean_rows, "right gap {gap} {layout:?}");
                assert_eq!(left == right, shared, "right gap {gap} {layout:?}");

                // Leftwards under stable stacking: the incumbent holds `right` and `left`
                // arrives against the incumbent row's first read.
                if layout.stacking == ReadStackingMode::Stable {
                    let middle_interval = GenomicInterval::new(ContigId::new(0), 20, 80).unwrap();
                    let middle = evidence_root(&ledger, Arc::clone(&chunk), middle_interval, 12);
                    let incumbent = AlignmentRowAtlas::build(
                        revision(22),
                        &middle,
                        middle_interval,
                        layout,
                        &ledger,
                        ReservationKind::Normal,
                        22,
                    )
                    .unwrap();
                    let extended = incumbent
                        .extend(
                            revision(23),
                            &wide,
                            wide_interval,
                            &ledger,
                            ReservationKind::Normal,
                            23,
                        )
                        .unwrap();
                    assert_eq!(extended.layer_count(), 2, "left gap {gap}");
                    let (left, right) = spaced_pair_rows(&extended, &wide);
                    assert_eq!(left == right, shared, "left gap {gap} {layout:?}");
                }
            }
        }
    }
}
