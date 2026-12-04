use std::{mem::size_of, sync::Arc};

use rgv_model::{
    AlignmentMateAlignment, AlignmentMateOverlapCollapser, CigarOpKind, PileupBin, PileupBuilder,
    SequenceView, aligned_observation, base_observation_is_counted, bisulfite_strand_is_reverse,
};
use thiserror::Error;

use crate::{
    AlignmentSourceRevision, AlleleSummaryContract, AlleleSummaryDetail, AllocationClass,
    AllocationLease, AllocationLedger, CanonicalGenomicTile, CanonicalTileError,
    CapabilityRequirement, ContractFingerprint, EvidenceRevision, EvidenceRoot,
    EvidenceSelectionError, LedgerError, PinnedAllocationLease, ReservationKind,
    TransientResourceClass,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ExactAlleleSummaryKey {
    source_revision: AlignmentSourceRevision,
    record_contract: ContractFingerprint,
    allele_contract: ContractFingerprint,
    tile: CanonicalGenomicTile,
}

impl ExactAlleleSummaryKey {
    #[must_use]
    pub fn new(
        source_revision: AlignmentSourceRevision,
        record_contract: ContractFingerprint,
        contract: AlleleSummaryContract,
        tile: CanonicalGenomicTile,
    ) -> Self {
        Self {
            source_revision,
            record_contract,
            allele_contract: contract.fingerprint(),
            tile,
        }
    }
}

/// Independently owned exact per-base allele and indel evidence for one canonical tile.
#[derive(Debug)]
pub struct ExactAlleleSummaryTile {
    source_revision: AlignmentSourceRevision,
    evidence_revision: EvidenceRevision,
    record_contract: ContractFingerprint,
    contract: AlleleSummaryContract,
    tile: CanonicalGenomicTile,
    interval_start: u64,
    sites: Vec<PileupBin>,
    eligible_records: usize,
    collapsed_mate_bases: u64,
    /// The inserted sequences counted as the tile's reads were loaded. `None` for a tile
    /// counted from reads held in memory, which can be asked themselves.
    inserted: Option<InsertedSequences>,
    allocation: AllocationLease,
}

/// Per position, the sequences reads insert on the boundary after it and how many reads insert
/// each, most common first (ties in sequence order).
pub type InsertedSequences = std::collections::BTreeMap<u64, Vec<(Vec<u8>, u32)>>;

/// The bases a read inserts on the boundary after `anchor`, if any, in upper case. `bases` may
/// be empty when the read has no stored sequence; the insertion is then given by length only,
/// as that many `N`.
#[must_use]
pub fn inserted_bases_after(
    start: u64,
    cigar: &[rgv_model::CigarOp],
    bases: &[u8],
    anchor: u64,
) -> Option<Vec<u8>> {
    let mut found = None;
    for_each_insertion(start, cigar, bases, |at, inserted| {
        if at == anchor && found.is_none() {
            found = Some(inserted);
        }
    });
    found
}

/// Visits each insertion of a read as (the position it follows, its bases): the first at each
/// boundary, which is the one a lookup by position reports.
fn for_each_insertion(
    start: u64,
    cigar: &[rgv_model::CigarOp],
    bases: &[u8],
    mut visit: impl FnMut(u64, Vec<u8>),
) {
    let mut reference = start;
    let mut read = 0_usize;
    let mut last = None;
    for operation in cigar {
        let length = operation.len as usize;
        match operation.kind {
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                reference = reference.saturating_add(u64::from(operation.len));
                read = read.saturating_add(length);
            }
            CigarOpKind::Deletion | CigarOpKind::ReferenceSkip => {
                reference = reference.saturating_add(u64::from(operation.len));
            }
            CigarOpKind::Insertion => {
                if let Some(anchor) = reference.checked_sub(1)
                    && last != Some(anchor)
                {
                    last = Some(anchor);
                    let inserted = bases
                        .get(read..read.saturating_add(length))
                        .map_or_else(|| vec![b'N'; length], <[u8]>::to_vec);
                    visit(anchor, inserted.to_ascii_uppercase());
                }
                read = read.saturating_add(length);
            }
            CigarOpKind::SoftClip => read = read.saturating_add(length),
            CigarOpKind::HardClip | CigarOpKind::Padding => {}
        }
    }
}

/// The finished per-base counts of one tile, taken as its reads were loaded. The store files it
/// where the summary stage looks, in place of counting from reads held in memory.
#[derive(Debug)]
pub struct TalliedAlleleTile {
    tile: CanonicalGenomicTile,
    contract: AlleleSummaryContract,
    view_filter: ContractFingerprint,
    interval_start: u64,
    sites: Vec<PileupBin>,
    eligible_records: usize,
    collapsed_mate_bases: u64,
    inserted: InsertedSequences,
}

impl TalliedAlleleTile {
    #[must_use]
    pub const fn tile(&self) -> CanonicalGenomicTile {
        self.tile
    }

    #[must_use]
    pub const fn contract(&self) -> AlleleSummaryContract {
        self.contract
    }

    #[must_use]
    pub const fn view_filter(&self) -> ContractFingerprint {
        self.view_filter
    }
}

/// A read waiting for every read that shares its start, so that it is counted in the order
/// memory lists reads in.
struct PendingRead {
    start: u64,
    end: u64,
    position: rgv_model::AlignmentSourcePosition,
    block: Arc<rgv_model::AlignmentBatch>,
    index: usize,
}

/// Per-base counts taken as the reads of one load go by, for every summary tile the load
/// covers whole.
///
/// The result equals what [`ExactAlleleSummaryTile`] counts from the same reads held in
/// memory. That needs the same reads in the same order, because which mate of an overlapping
/// pair is counted depends on which is met first. Memory lists reads by start, end and file
/// position; a file lists them by start alone. So a read is held back until every read
/// sharing its start has arrived, and the group is then counted in memory's order.
pub struct LoadAlleleTally {
    spec: crate::AlleleTallySpec,
    tiles: Vec<LoadTile>,
    pending: Vec<PendingRead>,
}

/// One tile being counted as reads load.
struct LoadTile {
    tile: CanonicalGenomicTile,
    interval: rgv_core::GenomicInterval,
    tally: AlleleTally,
    records: usize,
    /// Per position of the tile, the sequences inserted after it. The reads that would be
    /// asked for them later may no longer hold their bases.
    inserted: std::collections::HashMap<u64, std::collections::HashMap<Vec<u8>, u32>>,
}

impl LoadAlleleTally {
    /// Tallies for the tiles `target` covers whole. A tile it covers in part is left out: its
    /// counts would be short.
    pub fn new(
        spec: crate::AlleleTallySpec,
        target: rgv_core::GenomicInterval,
    ) -> Result<Self, ExactAlleleSummaryError> {
        let mut tiles = Vec::new();
        for tile in CanonicalGenomicTile::covering(target, spec.tile_bases, spec.contig_length)? {
            let interval = tile.interval(spec.contig_length)?;
            if !target.contains_interval(interval) {
                continue;
            }
            let bins = usize::try_from(interval.len())
                .map_err(|_| ExactAlleleSummaryError::TileTooWide(interval.len()))?;
            tiles.push(LoadTile {
                tile,
                interval,
                tally: AlleleTally::new(interval, bins, spec.contract, CigarWalk::EnterAtTile),
                records: 0,
                inserted: std::collections::HashMap::new(),
            });
        }
        Ok(Self {
            spec,
            tiles,
            pending: Vec::new(),
        })
    }

    /// Adds the reads of the next block of a coordinate-ordered load. `counts(index)` says
    /// whether a read is one memory would list: eligible, and passing the view's filter.
    pub fn add_block(
        &mut self,
        block: &Arc<rgv_model::AlignmentBatch>,
        counts: impl Fn(usize) -> bool,
    ) -> Result<(), ExactAlleleSummaryError> {
        let mut latest_start = None::<u64>;
        for index in 0..block.len() {
            let (Some(start), Some(end), Some(position)) = (
                block.start(index),
                block.end(index),
                block.source_position(index),
            ) else {
                continue;
            };
            latest_start = Some(latest_start.map_or(start, |latest| latest.max(start)));
            if counts(index) {
                self.pending.push(PendingRead {
                    start,
                    end,
                    position,
                    block: Arc::clone(block),
                    index,
                });
            }
        }
        // No later read starts before the latest start seen, so every group before it is whole.
        match latest_start {
            Some(latest) => self.count_pending_before(latest),
            None => Ok(()),
        }
    }

    fn count_pending_before(&mut self, start: u64) -> Result<(), ExactAlleleSummaryError> {
        let (mut ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|read| read.start < start);
        self.pending = waiting;
        ready.sort_unstable_by_key(|read| (read.start, read.end, read.position));
        for read in ready {
            let record = read
                .block
                .record_view(read.index)
                .ok_or(ExactAlleleSummaryError::MissingSequenceCapability)?;
            let sequence = read
                .block
                .sequence(read.index)
                .ok_or(ExactAlleleSummaryError::MissingSequenceCapability)?;
            let bases = match sequence {
                SequenceView::Present { bases, .. } => bases,
                SequenceView::Missing | SequenceView::NotLoaded => &[][..],
            };
            for tile in &mut self.tiles {
                if read.start < tile.interval.end() && read.end > tile.interval.start() {
                    tile.tally.add(record, sequence)?;
                    tile.records += 1;
                    // Filed with the tile holding the position the insertion follows, and
                    // only where the read covers that position: a lookup asks the reads
                    // over a position what they insert after it.
                    for_each_insertion(read.start, record.cigar(), bases, |anchor, inserted| {
                        if anchor >= read.start && tile.interval.contains(anchor) {
                            *tile
                                .inserted
                                .entry(anchor)
                                .or_default()
                                .entry(inserted)
                                .or_default() += 1;
                        }
                    });
                }
            }
        }
        Ok(())
    }

    /// The finished tiles, once the load has delivered its last block.
    pub fn finish(mut self) -> Result<Vec<TalliedAlleleTile>, ExactAlleleSummaryError> {
        self.count_pending_before(u64::MAX)?;
        self.tiles
            .into_iter()
            .map(|tile| {
                let (sites, collapsed_mate_bases) = tile.tally.finish()?;
                let inserted = tile
                    .inserted
                    .into_iter()
                    .map(|(anchor, counts)| {
                        let mut counts = counts.into_iter().collect::<Vec<_>>();
                        counts.sort_unstable_by(|left, right| {
                            right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0))
                        });
                        (anchor, counts)
                    })
                    .collect();
                Ok(TalliedAlleleTile {
                    tile: tile.tile,
                    contract: self.spec.contract,
                    view_filter: self.spec.view_filter,
                    interval_start: tile.interval.start(),
                    sites,
                    eligible_records: tile.records,
                    collapsed_mate_bases,
                    inserted,
                })
            })
            .collect()
    }
}

/// How a summary builder walks each overlapping read's CIGAR.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CigarWalk {
    /// Visit only what can reach the tile and stop once past it.
    EnterAtTile,
    /// Visit every operation and base of the read. The former behaviour, kept as an oracle.
    #[cfg_attr(not(test), allow(dead_code))]
    Whole,
}

impl ExactAlleleSummaryTile {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        evidence: &Arc<EvidenceRoot>,
        tile: CanonicalGenomicTile,
        contig_length: u64,
        contract: AlleleSummaryContract,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, ExactAlleleSummaryError> {
        Self::build_with_selection(
            None,
            CigarWalk::EnterAtTile,
            evidence,
            tile,
            contig_length,
            contract,
            ledger,
            reservation_kind,
            publication_revision,
        )
    }

    /// The former builder, which visited every aligned base of every overlapping read whether
    /// or not it lay in the tile. Kept as the oracle for the tile-clipped walk.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_walking_whole_cigars(
        evidence: &Arc<EvidenceRoot>,
        tile: CanonicalGenomicTile,
        contig_length: u64,
        contract: AlleleSummaryContract,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, ExactAlleleSummaryError> {
        Self::build_with_selection(
            None,
            CigarWalk::Whole,
            evidence,
            tile,
            contig_length,
            contract,
            ledger,
            reservation_kind,
            publication_revision,
        )
    }

    /// [`Self::build`] over a selection of the tile already made for another summary family.
    /// One tile's families all read the same complete selection, so the store selects once per
    /// tile. A selection of another root or interval is ignored and the tile selects its own.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(crate) fn build_with_selection(
        shared: Option<&crate::EvidenceSelection>,
        walk: CigarWalk,
        evidence: &Arc<EvidenceRoot>,
        tile: CanonicalGenomicTile,
        contig_length: u64,
        contract: AlleleSummaryContract,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, ExactAlleleSummaryError> {
        if contract.detail() == AlleleSummaryDetail::None {
            return Err(ExactAlleleSummaryError::NotRequested);
        }
        if evidence.payload().sequence() != CapabilityRequirement::Required {
            return Err(ExactAlleleSummaryError::MissingSequenceCapability);
        }
        let qualities_required = contract.minimum_base_quality() > 0
            || contract.detail() == AlleleSummaryDetail::QualityWeighted;
        if qualities_required && evidence.payload().qualities() != CapabilityRequirement::Required {
            return Err(ExactAlleleSummaryError::MissingQualityCapability);
        }
        let interval = tile.interval(contig_length)?;
        let bins = usize::try_from(interval.len())
            .map_err(|_| ExactAlleleSummaryError::TileTooWide(interval.len()))?;
        let owned_selection;
        let selection = if let Some(shared) =
            shared.filter(|shared| shared.is_over(evidence, interval))
        {
            shared
        } else {
            owned_selection = evidence.select_with_reservation_kind(interval, reservation_kind)?;
            &owned_selection
        };
        let maximum_bytes = size_of::<Self>().saturating_add(
            bins.saturating_mul(2)
                .saturating_mul(size_of::<PileupBin>()),
        );
        let mut reservation = ledger.reserve(
            AllocationClass::ExactSummary,
            maximum_bytes,
            reservation_kind,
        )?;
        let _scratch = ledger.reserve_transient(
            TransientResourceClass::ExactSummaryBuilder,
            maximum_bytes.saturating_add(selection.len().saturating_mul(64)),
            reservation_kind,
        )?;
        let mut tally = AlleleTally::new(interval, bins, contract, walk);

        for index in 0..selection.len() {
            let record = selection
                .record_view(index)
                .ok_or(EvidenceSelectionError::InvalidChunkIndex)?;
            let sequence = selection
                .sequence(index)
                .ok_or(ExactAlleleSummaryError::MissingSequenceCapability)?;
            tally.add(record, sequence)?;
        }
        let (sites, collapsed_mate_bases) = tally.finish()?;
        let retained_bytes = size_of::<Self>()
            .saturating_add(sites.capacity().saturating_mul(size_of::<PileupBin>()));
        let allocation = reservation.register(retained_bytes, publication_revision)?;
        Ok(Arc::new(Self {
            source_revision: evidence.source_revision(),
            evidence_revision: evidence.revision(),
            record_contract: evidence.record_contract(),
            contract,
            tile,
            interval_start: interval.start(),
            sites,
            eligible_records: selection.len(),
            collapsed_mate_bases,
            inserted: None,
            allocation,
        }))
    }

    /// A tile from counts taken as its reads were loaded.
    pub(crate) fn from_tally(
        tallied: TalliedAlleleTile,
        source_revision: AlignmentSourceRevision,
        evidence_revision: EvidenceRevision,
        record_contract: ContractFingerprint,
        ledger: &AllocationLedger,
        reservation_kind: ReservationKind,
        publication_revision: u64,
    ) -> Result<Arc<Self>, ExactAlleleSummaryError> {
        let inserted_bytes = tallied
            .inserted
            .values()
            .flatten()
            .fold(0_usize, |total, entry| {
                total
                    .saturating_add(entry.0.capacity())
                    .saturating_add(size_of::<(Vec<u8>, u32)>())
            });
        let retained_bytes = size_of::<Self>()
            .saturating_add(
                tallied
                    .sites
                    .capacity()
                    .saturating_mul(size_of::<PileupBin>()),
            )
            .saturating_add(inserted_bytes);
        let allocation = ledger
            .reserve(
                AllocationClass::ExactSummary,
                retained_bytes,
                reservation_kind,
            )?
            .register(retained_bytes, publication_revision)?;
        Ok(Arc::new(Self {
            source_revision,
            evidence_revision,
            record_contract,
            contract: tallied.contract,
            tile: tallied.tile,
            interval_start: tallied.interval_start,
            sites: tallied.sites,
            eligible_records: tallied.eligible_records,
            collapsed_mate_bases: tallied.collapsed_mate_bases,
            inserted: Some(tallied.inserted),
            allocation,
        }))
    }

    #[must_use]
    pub fn key(&self) -> ExactAlleleSummaryKey {
        ExactAlleleSummaryKey::new(
            self.source_revision,
            self.record_contract,
            self.contract,
            self.tile,
        )
    }

    #[must_use]
    pub const fn evidence_revision(&self) -> EvidenceRevision {
        self.evidence_revision
    }

    #[must_use]
    pub const fn contract(&self) -> AlleleSummaryContract {
        self.contract
    }

    #[must_use]
    pub const fn tile(&self) -> CanonicalGenomicTile {
        self.tile
    }

    #[must_use]
    pub fn sites(&self) -> &[PileupBin] {
        &self.sites
    }

    #[must_use]
    pub fn site_at(&self, position: u64) -> Option<PileupBin> {
        let index = usize::try_from(position.checked_sub(self.interval_start)?).ok()?;
        self.sites.get(index).copied()
    }

    /// The sequences reads insert after `anchor` and how many reads insert each, most common
    /// first, where this tile counted them as its reads were loaded (empty where no read
    /// inserts there). `None` for a tile counted from reads held in memory.
    #[must_use]
    pub fn tallied_inserted_sequences_at(&self, anchor: u64) -> Option<&[(Vec<u8>, u32)]> {
        self.inserted
            .as_ref()
            .map(|inserted| inserted.get(&anchor).map_or(&[][..], Vec::as_slice))
    }

    #[must_use]
    pub const fn eligible_records(&self) -> usize {
        self.eligible_records
    }

    #[must_use]
    pub const fn collapsed_mate_bases(&self) -> u64 {
        self.collapsed_mate_bases
    }

    #[must_use]
    pub const fn allocation(&self) -> &AllocationLease {
        &self.allocation
    }

    pub fn pin(&self) -> Result<PinnedAllocationLease, LedgerError> {
        self.allocation.pin()
    }

    #[must_use]
    pub fn estimated_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.sites.capacity().saturating_mul(size_of::<PileupBin>()))
    }
}

#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum ExactAlleleSummaryError {
    #[error(transparent)]
    Tile(#[from] CanonicalTileError),
    #[error(transparent)]
    Evidence(#[from] EvidenceSelectionError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error("allele detail is not requested by this contract")]
    NotRequested,
    #[error("exact allele summary requires a complete sequence payload")]
    MissingSequenceCapability,
    #[error("exact quality-aware allele summary requires complete quality payload")]
    MissingQualityCapability,
    #[error("canonical allele tile width {0} cannot be represented on this platform")]
    TileTooWide(u64),
    #[error("exact count-once alleles exceeded the bounded mate-overlap working set")]
    MateOverlapCapacityExceeded,
}

/// The per-base counts of one tile, built one read at a time.
///
/// Reads are added in the order the source lists them, which is what lets the overlap of two
/// mates be counted once as the reads go by: the later mate is masked by what the earlier one
/// showed. Nothing here needs a read again once it has been added, so the reads can be counted
/// as they are loaded and need not all be held at once.
pub(crate) struct AlleleTally {
    interval: rgv_core::GenomicInterval,
    walk: CigarWalk,
    minimum_base_quality: u8,
    alleles: PileupBuilder,
    collapser: AlignmentMateOverlapCollapser,
}

impl AlleleTally {
    pub(crate) fn new(
        interval: rgv_core::GenomicInterval,
        bins: usize,
        contract: AlleleSummaryContract,
        walk: CigarWalk,
    ) -> Self {
        Self {
            interval,
            walk,
            minimum_base_quality: contract.minimum_base_quality(),
            alleles: PileupBuilder::new(interval, bins, contract.minimum_base_quality()),
            collapser: AlignmentMateOverlapCollapser::new(contract.overlapping_mate_policy()),
        }
    }

    /// Counts one read. `sequence` is the read's bases and qualities as the evidence holds
    /// them; a read whose sequence was not loaded cannot be counted and is an error.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn add(
        &mut self,
        record: rgv_model::AlignmentRecordView<'_>,
        sequence: SequenceView<'_>,
    ) -> Result<(), ExactAlleleSummaryError> {
        let Self {
            interval,
            walk,
            minimum_base_quality,
            alleles,
            collapser,
        } = self;
        let (interval, walk) = (*interval, *walk);
        let (bases, qualities) = match sequence {
            SequenceView::Present { bases, qualities } => (bases, qualities.unwrap_or(&[])),
            SequenceView::Missing => (&[][..], &[][..]),
            SequenceView::NotLoaded => {
                return Err(ExactAlleleSummaryError::MissingSequenceCapability);
            }
        };
        // A read stored without qualities (`*` in SAM, 0xFF in BAM) is not an error: each of
        // its bases passes the quality threshold and counts at the standard weight, as a
        // base with a missing quality does and as IGV counts it. Failing here made a whole
        // region unloadable because of one such read.
        let qualities = if qualities.len() == bases.len() {
            qualities
        } else {
            &[]
        };
        let flags = record.flags();
        let reverse = flags.is_reverse();
        let bisulfite_reverse = bisulfite_strand_is_reverse(flags);
        // The mask follows the earlier mate's own CIGAR and base-quality eligibility, exactly
        // as the direct rgv-hts pileup query does: a deletion, `N` skip or rejected base in
        // the earlier mate must not hide the later mate's evidence.
        let minimum_base_quality = *minimum_base_quality;
        let overlap_mask = collapser.mask_for_alignment(
            AlignmentMateAlignment {
                read_name: record.read_name(),
                contig: record.contig(),
                start: record.start(),
                end: record.end(),
                flags,
                mate_contig: record.mate_contig(),
                mate_start: record.mate_start(),
            },
            record.cigar().iter().copied(),
            |read_position| {
                base_observation_is_counted(
                    bases.len(),
                    qualities,
                    read_position,
                    minimum_base_quality,
                )
            },
        );
        let overlap_mask = overlap_mask.as_ref();
        let mut reference_position = record.start();
        let mut read_position = 0_usize;
        let mut collapsed = 0_u64;
        for operation in record.cigar() {
            // An insertion at the tile's end is still owned by the tile's last base, so
            // only an operation starting beyond the end proves the rest is irrelevant.
            if walk == CigarWalk::EnterAtTile && reference_position > interval.end() {
                break;
            }
            match operation.kind {
                CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                    let end = reference_position.saturating_add(u64::from(operation.len));
                    // Only the bases inside the tile can be counted here; a long read
                    // crossing many tiles must not be re-read base by base for each.
                    let offsets = match walk {
                        CigarWalk::Whole => 0..operation.len as usize,
                        CigarWalk::EnterAtTile => {
                            let first = interval.start().saturating_sub(reference_position);
                            let last = interval.end().min(end).saturating_sub(reference_position);
                            usize::try_from(first).unwrap_or(usize::MAX)
                                ..usize::try_from(last).unwrap_or(usize::MAX)
                        }
                    };
                    for offset in offsets {
                        let position = reference_position.saturating_add(offset as u64);
                        if !interval.contains(position)
                            || overlap_mask.is_some_and(|mask| mask.masks_base(position))
                        {
                            continue;
                        }
                        let sequence_index = read_position.saturating_add(offset);
                        let Some((base, quality)) =
                            aligned_observation(bases, qualities, sequence_index)
                        else {
                            continue;
                        };
                        alleles.add_base_with_bisulfite_strand(
                            position,
                            base,
                            quality,
                            reverse,
                            bisulfite_reverse,
                        );
                    }
                    let clipped_start = reference_position.max(interval.start());
                    let clipped_end = end.min(interval.end());
                    if clipped_start < clipped_end {
                        collapsed = collapsed.saturating_add(overlap_mask.map_or(0, |mask| {
                            mask.add_unmasked_depth_range(clipped_start, clipped_end, |_, _| {})
                        }));
                    }
                    read_position = read_position.saturating_add(operation.len as usize);
                    reference_position = end;
                }
                CigarOpKind::Deletion => {
                    let end = reference_position.saturating_add(u64::from(operation.len));
                    let clipped_start = reference_position.max(interval.start());
                    let clipped_end = end.min(interval.end());
                    if clipped_start < clipped_end {
                        if let Some(mask) = overlap_mask {
                            collapsed = collapsed.saturating_add(mask.add_unmasked_deletion_range(
                                clipped_start,
                                clipped_end,
                                |start, end| alleles.add_deletion(start, end, reverse),
                            ));
                        } else {
                            alleles.add_deletion(clipped_start, clipped_end, reverse);
                        }
                    }
                    reference_position = end;
                }
                CigarOpKind::ReferenceSkip => {
                    reference_position =
                        reference_position.saturating_add(u64::from(operation.len));
                }
                CigarOpKind::Insertion => {
                    // Pileup insertion evidence is globally owned by the preceding reference
                    // base (position zero owns a leading insertion at zero). Test ownership
                    // against that canonical anchor, not the right-hand CIGAR cursor. Calling
                    // `add_insertion` from both adjacent tiles would otherwise either omit the
                    // event from the left tile or duplicate it through the builder's local
                    // boundary fallback.
                    let insertion_anchor = reference_position.saturating_sub(1);
                    if interval.contains(insertion_anchor)
                        && !overlap_mask.is_some_and(|mask| mask.masks_indel(reference_position))
                    {
                        alleles.add_insertion(reference_position, reverse);
                    }
                    read_position = read_position.saturating_add(operation.len as usize);
                }
                CigarOpKind::SoftClip => {
                    read_position = read_position.saturating_add(operation.len as usize);
                }
                CigarOpKind::HardClip | CigarOpKind::Padding => {}
            }
        }
        collapser.note_collapsed(collapsed);
        Ok(())
    }

    /// The counts, one bin per base of the tile, and how many bases were left out as the
    /// second sight of a mate overlap.
    pub(crate) fn finish(self) -> Result<(Vec<PileupBin>, u64), ExactAlleleSummaryError> {
        if !self.collapser.complete() {
            return Err(ExactAlleleSummaryError::MateOverlapCapacityExceeded);
        }
        let collapsed = self.collapser.collapsed_mate_bases();
        Ok((self.alleles.finish_alleles(), collapsed))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use rgv_core::{ContigId, GenomicInterval, OverlappingMatePolicy};
    use rgv_model::{
        AlignmentBatch, AlignmentFlags, AlignmentPayloadBatch, AlignmentRecord,
        AlignmentSourcePosition, CigarOp, SequenceData,
    };

    use super::*;
    use crate::{
        CanonicalRecordChunk, CompleteCoverage, EvidenceAcquisition, EvidenceChunk,
        EvidenceRootBuilder, FilteredRecordProvenance, PayloadContract, PayloadSidecar,
        RevisionFingerprint, SourceChunkId, SourceFingerprint,
    };

    fn source_revision() -> AlignmentSourceRevision {
        AlignmentSourceRevision::new(
            SourceFingerprint::new(RevisionFingerprint::new(1, 2)),
            RevisionFingerprint::new(3, 4),
        )
    }

    fn record(
        name: &[u8],
        start: u64,
        bases: &[u8],
        qualities: &[u8],
        flags: u16,
        mate_start: Option<u64>,
    ) -> AlignmentRecord {
        AlignmentRecord {
            contig: ContigId::new(0),
            start,
            end: start.saturating_add(bases.len() as u64),
            flags: AlignmentFlags::from_bits(flags),
            mapping_quality: Some(60),
            mate_contig: mate_start.map(|_| ContigId::new(0)),
            mate_start,
            template_length: 0,
            read_name: name.to_vec(),
            cigar: vec![CigarOp {
                kind: CigarOpKind::Match,
                len: u32::try_from(bases.len()).unwrap(),
            }],
            sequence: SequenceData::Present {
                bases: bases.to_vec(),
                qualities: Some(qualities.to_vec()),
            },
            auxiliary_fields: Vec::new(),
        }
    }

    fn evidence(records: &[AlignmentRecord], ledger: &AllocationLedger) -> Arc<EvidenceRoot> {
        let mut decoded = AlignmentBatch::default();
        for (ordinal, record) in records.iter().enumerate() {
            decoded
                .push_with_source_position(
                    record,
                    AlignmentSourcePosition::bam_virtual_offset(
                        (9 << 16) | u64::try_from(ordinal + 1).unwrap(),
                    ),
                )
                .unwrap();
        }
        let payload =
            Arc::new(AlignmentPayloadBatch::from_batch(&decoded, true, true, Some(&[])).unwrap());
        let core = CanonicalRecordChunk::new(
            source_revision(),
            SourceChunkId::BamBlock {
                compressed_offset: 9,
            },
            Arc::new(decoded.copy_core().unwrap()),
            ContractFingerprint::new(7),
        )
        .unwrap();
        let payload_contract = PayloadContract::new(
            CapabilityRequirement::Required,
            CapabilityRequirement::Required,
            [],
            None,
        );
        let payload_bytes = payload.estimated_bytes();
        let mut payload_reservation = ledger
            .reserve(
                AllocationClass::PayloadSidecar,
                payload_bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let payload_allocation = payload_reservation.register(payload_bytes, 1).unwrap();
        let payload = Arc::new(
            PayloadSidecar::new(&core, payload_contract.clone(), payload, payload_allocation)
                .unwrap(),
        );
        let footprint = EvidenceChunk::footprint(&core);
        let mut core_reservation = ledger
            .reserve(
                AllocationClass::CoreChunk,
                footprint.core_bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let core_allocation = core_reservation.register(footprint.core_bytes, 1).unwrap();
        let mut overlap_reservation = ledger
            .reserve(
                AllocationClass::OverlapIndex,
                footprint.overlap_index_bytes,
                ReservationKind::Normal,
            )
            .unwrap();
        let overlap_allocation = overlap_reservation
            .register(footprint.overlap_index_bytes, 1)
            .unwrap();
        let chunk = Arc::new(
            EvidenceChunk::new_with_payload(core, core_allocation, overlap_allocation, payload)
                .unwrap(),
        );
        let acquisition = EvidenceAcquisition::new(
            CompleteCoverage::new(
                source_revision(),
                ContractFingerprint::new(7),
                GenomicInterval::new(ContigId::new(0), 0, 100).unwrap(),
                FilteredRecordProvenance {
                    records_seen: records.len() as u64,
                    eligible_records: records.len() as u64,
                    ..FilteredRecordProvenance::default()
                },
            )
            .unwrap(),
            [chunk],
        )
        .unwrap();
        let mut builder = EvidenceRootBuilder::new(
            EvidenceRevision::new(RevisionFingerprint::new(5, 6)),
            source_revision(),
            ContractFingerprint::new(7),
            payload_contract,
            1,
            1,
            ledger,
            ReservationKind::Normal,
        )
        .unwrap();
        builder.insert_acquisition(&acquisition).unwrap();
        builder.build(2).unwrap()
    }

    fn tile() -> CanonicalGenomicTile {
        CanonicalGenomicTile::new(ContigId::new(0), 0, NonZeroU64::new(100).unwrap())
    }

    /// One read stored without qualities used to fail the whole tile with
    /// `MissingQualityCapability`, so the region could not be shown at all.
    #[test]
    fn a_read_without_qualities_is_counted_beside_reads_that_have_them() {
        let ledger = AllocationLedger::new(2 << 20, 0);
        let mut without = record(b"without", 10, b"ACGT", &[], 0, None);
        without.sequence = SequenceData::Present {
            bases: b"ACGT".to_vec(),
            qualities: None,
        };
        let root = evidence(
            &[
                record(b"with", 10, b"ACGT", &[30, 10, 40, 40], 0, None),
                without,
            ],
            &ledger,
        );
        let summary = ExactAlleleSummaryTile::build(
            &root,
            tile(),
            100,
            AlleleSummaryContract::new(
                OverlappingMatePolicy::CountBoth,
                20,
                AlleleSummaryDetail::QualityWeighted,
            ),
            &ledger,
            ReservationKind::Normal,
            3,
        )
        .unwrap();
        // Both reads at position 10; at 11 only the read without qualities, whose bases all
        // pass the threshold (the other read's C has quality 10).
        assert_eq!(summary.site_at(10).unwrap().alleles.a, 2);
        assert_eq!(summary.site_at(11).unwrap().alleles.c, 1);
        assert_eq!(summary.site_at(12).unwrap().alleles.g, 2);
    }

    #[test]
    fn exact_sites_apply_base_quality_and_are_charged_by_capacity() {
        let ledger = AllocationLedger::new(2 << 20, 0);
        let root = evidence(
            &[record(b"alleles", 10, b"ACGT", &[30, 10, 40, 40], 0, None)],
            &ledger,
        );
        let summary = ExactAlleleSummaryTile::build(
            &root,
            tile(),
            100,
            AlleleSummaryContract::new(
                OverlappingMatePolicy::CountBoth,
                20,
                AlleleSummaryDetail::QualityWeighted,
            ),
            &ledger,
            ReservationKind::Normal,
            3,
        )
        .unwrap();

        assert_eq!(summary.site_at(10).unwrap().alleles.a, 1);
        assert_eq!(summary.site_at(11).unwrap().alleles.c, 0);
        assert_eq!(summary.site_at(12).unwrap().alleles.g, 1);
        assert_eq!(
            summary.allocation().snapshot().unwrap().charged_capacity,
            summary.estimated_bytes()
        );
    }

    #[test]
    fn count_once_removes_overlapping_mate_alleles() {
        let ledger = AllocationLedger::new(2 << 20, 0);
        let first = record(b"pair", 10, b"AAAA", &[30; 4], 0x1 | 0x40, Some(12));
        let second = record(b"pair", 12, b"AAAA", &[30; 4], 0x1 | 0x80 | 0x10, Some(10));
        let root = evidence(&[first, second], &ledger);
        let once = ExactAlleleSummaryTile::build(
            &root,
            tile(),
            100,
            AlleleSummaryContract::new(
                OverlappingMatePolicy::CountOnce,
                0,
                AlleleSummaryDetail::Counts,
            ),
            &ledger,
            ReservationKind::Normal,
            3,
        )
        .unwrap();
        let both = ExactAlleleSummaryTile::build(
            &root,
            tile(),
            100,
            AlleleSummaryContract::new(
                OverlappingMatePolicy::CountBoth,
                0,
                AlleleSummaryDetail::Counts,
            ),
            &ledger,
            ReservationKind::Normal,
            4,
        )
        .unwrap();

        assert_eq!(once.site_at(12).unwrap().alleles.a, 1);
        assert_eq!(both.site_at(12).unwrap().alleles.a, 2);
        assert_eq!(once.collapsed_mate_bases(), 2);
    }

    /// Earlier mate `10: 4M2D4M` (bases at 10..14 and 16..20, deletion over 14..16) whose
    /// read index 4 (reference 16) fails base quality; later mate `12: 10M` (12..22).
    fn overlapping_mates_with_a_deletion_and_a_low_quality_base() -> [AlignmentRecord; 2] {
        let op = |kind, len| CigarOp { kind, len };
        let mut earlier = record(
            b"pair",
            10,
            b"AAAAAAAA",
            &[30, 30, 30, 30, 5, 30, 30, 30],
            0x1 | 0x20 | 0x40,
            Some(12),
        );
        earlier.cigar = vec![
            op(CigarOpKind::Match, 4),
            op(CigarOpKind::Deletion, 2),
            op(CigarOpKind::Match, 4),
        ];
        earlier.end = 20;
        let later = record(
            b"pair",
            12,
            b"CCCCCCCCCC",
            &[30; 10],
            0x1 | 0x10 | 0x80,
            Some(10),
        );
        [earlier, later]
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn count_once_follows_the_earlier_mates_deletion_and_base_quality() {
        let ledger = AllocationLedger::new(2 << 20, 0);
        let records = overlapping_mates_with_a_deletion_and_a_low_quality_base();
        let root = evidence(&records, &ledger);
        let alleles = ExactAlleleSummaryTile::build(
            &root,
            tile(),
            100,
            AlleleSummaryContract::new(
                OverlappingMatePolicy::CountOnce,
                10,
                AlleleSummaryDetail::Counts,
            ),
            &ledger,
            ReservationKind::Normal,
            3,
        )
        .unwrap();
        let depth = crate::ExactDepthSummaryTile::build(
            &root,
            tile(),
            100,
            crate::DepthSummaryContract::new(OverlappingMatePolicy::CountOnce),
            &ledger,
            ReservationKind::Normal,
            4,
        )
        .unwrap();

        // (position, A, C, deletion, depth), computed by hand:
        //  10,11  only the earlier mate.
        //  12,13  both aligned: the later mate's C and depth collapse.
        //  14,15  the earlier mate's deletion is the template's observation, so the later
        //         mate's C is not an allele; but only the later mate has an aligned base, so
        //         it supplies the depth (the legacy single-range mask reported depth 0 here).
        //  16     the earlier A fails base quality, so the later C is counted; depth collapses.
        //  17..20 both aligned: collapsed onto the earlier mate.
        //  20,21  only the later mate.
        let expected = [
            (10, 1, 0, 0, 1),
            (11, 1, 0, 0, 1),
            (12, 1, 0, 0, 1),
            (13, 1, 0, 0, 1),
            (14, 0, 0, 1, 1),
            (15, 0, 0, 1, 1),
            (16, 0, 1, 0, 1),
            (17, 1, 0, 0, 1),
            (18, 1, 0, 0, 1),
            (19, 1, 0, 0, 1),
            (20, 0, 1, 0, 1),
            (21, 0, 1, 0, 1),
        ];
        let mut scene_depth = vec![0_u32; 100];
        for run in depth.depth().runs() {
            for position in run.start..run.end {
                scene_depth[usize::try_from(position).unwrap()] += run.depth;
            }
        }
        for (position, a, c, deletion, expected_depth) in expected {
            let site = alleles.site_at(position).unwrap().alleles;
            assert_eq!(
                (site.a, site.c, site.deletion),
                (a, c, deletion),
                "alleles at {position}"
            );
            assert_eq!(site.base_observations() + site.deletion, 1, "{position}");
            assert_eq!(
                scene_depth[usize::try_from(position).unwrap()],
                expected_depth,
                "depth at {position}"
            );
        }
        assert_eq!(scene_depth.iter().sum::<u32>(), 12);
        // Aligned in both mates: 12, 13 and 16..20.
        assert_eq!(depth.collapsed_mate_bases(), 6);
        assert_eq!(alleles.collapsed_mate_bases(), 6);

        // The direct rgv-hts query over the same reads must report exactly the same thing.
        let mut batch = AlignmentBatch::default();
        for record in &records {
            batch.push(record).unwrap();
        }
        let whole = GenomicInterval::new(ContigId::new(0), 0, 100).unwrap();
        let resident = rgv_model::AlignmentQuery {
            interval: whole,
            header: Arc::new(rgv_model::AlignmentHeaderMetadata::default()),
            batch,
            pileup: rgv_model::PileupSummary::default(),
            junctions: rgv_model::JunctionSummary::default(),
            pairs: rgv_model::PairSummary::default(),
            reference: None,
            stats: rgv_model::QueryStats {
                records_seen: 2,
                records_eligible: 2,
                records_emitted: 2,
                complete_read_limit: 100,
                ..rgv_model::QueryStats::default()
            },
        };
        let options = rgv_model::QueryOptions {
            detail: rgv_model::QueryDetail::Full,
            max_records: std::num::NonZeroUsize::new(100).unwrap(),
            coverage_bins: std::num::NonZeroUsize::new(100).unwrap(),
            collect_alleles: true,
            overlapping_mate_policy: OverlappingMatePolicy::CountOnce,
            minimum_base_quality: 10,
            ..rgv_model::QueryOptions::default()
        };
        let direct = rgv_hts::derive_alignment_query(
            &resident,
            &rgv_model::AlignmentOverlapIndex::new(&resident.batch),
            whole,
            &options,
            None,
            &|| true,
        )
        .unwrap();
        assert_eq!(direct.pileup.len(), 100);
        for position in 0..100_u64 {
            let (_, bin) = direct.pileup.bin_at(whole, position).unwrap();
            let site = alleles.site_at(position).unwrap();
            assert_eq!(site.alleles, bin.alleles, "direct alleles at {position}");
            assert_eq!(site.forward_alleles, bin.forward_alleles, "{position}");
            assert_eq!(site.reverse_alleles, bin.reverse_alleles, "{position}");
            assert_eq!(
                scene_depth[usize::try_from(position).unwrap()],
                bin.depth,
                "direct depth at {position}"
            );
        }
        assert_eq!(
            direct.pileup.provenance.collapsed_mate_bases,
            alleles.collapsed_mate_bases()
        );
    }

    #[test]
    fn insertion_is_owned_once_by_its_left_anchor_across_tile_boundaries() {
        let ledger = AllocationLedger::new(2 << 20, 0);
        let insertion = AlignmentRecord {
            contig: ContigId::new(0),
            start: 5,
            end: 15,
            flags: AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: b"boundary-insertion".to_vec(),
            cigar: vec![
                CigarOp {
                    kind: CigarOpKind::Match,
                    len: 5,
                },
                CigarOp {
                    kind: CigarOpKind::Insertion,
                    len: 2,
                },
                CigarOp {
                    kind: CigarOpKind::Match,
                    len: 5,
                },
            ],
            sequence: SequenceData::Present {
                bases: b"ACGTACGTACGT".to_vec(),
                qualities: Some(vec![30; 12]),
            },
            auxiliary_fields: Vec::new(),
        };
        let root = evidence(&[insertion], &ledger);
        let contract = AlleleSummaryContract::new(
            OverlappingMatePolicy::CountBoth,
            0,
            AlleleSummaryDetail::Counts,
        );
        let left = ExactAlleleSummaryTile::build(
            &root,
            CanonicalGenomicTile::new(ContigId::new(0), 0, NonZeroU64::new(10).unwrap()),
            100,
            contract,
            &ledger,
            ReservationKind::Normal,
            3,
        )
        .unwrap();
        let right = ExactAlleleSummaryTile::build(
            &root,
            CanonicalGenomicTile::new(ContigId::new(0), 1, NonZeroU64::new(10).unwrap()),
            100,
            contract,
            &ledger,
            ReservationKind::Normal,
            4,
        )
        .unwrap();

        assert_eq!(left.site_at(9).unwrap().alleles.insertion, 1);
        assert!(right.sites().iter().all(|site| site.alleles.insertion == 0));
    }
    /// A small deterministic generator, so a failure names its case.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % bound
        }
    }

    /// Counts taken as reads load equal counts taken from the same reads held in memory:
    /// whatever the mate rule, however the file splits its blocks, and where mates share a
    /// start so that which is counted depends on the order they are met in.
    #[test]
    fn counts_taken_as_reads_load_equal_counts_from_reads_held() {
        for case in 0..60_u64 {
            let mut random = Lcg(case + 1);
            // Reads in file order: by start alone, mates among them, many sharing a start.
            let mut reads = Vec::new();
            for template in 0..(8 + random.below(20)) {
                let name = format!("t{template}").into_bytes();
                let bases = |random: &mut Lcg, length: u64| -> (Vec<u8>, Vec<u8>) {
                    (0..length)
                        .map(|_| {
                            (
                                b"ACGT"[random.below(4) as usize],
                                [5_u8, 25, 40][random.below(3) as usize],
                            )
                        })
                        .unzip()
                };
                let first_start = 5 + random.below(12) * 5;
                let first_length = 4 + random.below(20);
                let (first_bases, first_qualities) = bases(&mut random, first_length);
                if random.below(3) == 0 {
                    reads.push(record(
                        &name,
                        first_start,
                        &first_bases,
                        &first_qualities,
                        0,
                        None,
                    ));
                    continue;
                }
                // The mate starts where the first does, or a little after it.
                let second_start = first_start + [0, 0, 5, 10][random.below(4) as usize];
                let second_length = 4 + random.below(20);
                let (second_bases, second_qualities) = bases(&mut random, second_length);
                reads.push(record(
                    &name,
                    first_start,
                    &first_bases,
                    &first_qualities,
                    0x1 | 0x40,
                    Some(second_start),
                ));
                reads.push(record(
                    &name,
                    second_start,
                    &second_bases,
                    &second_qualities,
                    0x1 | 0x80 | 0x10,
                    Some(first_start),
                ));
            }
            reads.sort_by_key(|read| read.start);
            let contract = AlleleSummaryContract::new(
                [
                    OverlappingMatePolicy::CountOnce,
                    OverlappingMatePolicy::CountBoth,
                ][(case % 2) as usize],
                [0, 20][((case / 2) % 2) as usize],
                [
                    AlleleSummaryDetail::Counts,
                    AlleleSummaryDetail::QualityWeighted,
                ][((case / 4) % 2) as usize],
            );

            let ledger = AllocationLedger::new(8 << 20, 0);
            let held = ExactAlleleSummaryTile::build_with_selection(
                None,
                CigarWalk::EnterAtTile,
                &evidence(&reads, &ledger),
                tile(),
                100,
                contract,
                &ledger,
                ReservationKind::Normal,
                3,
            )
            .unwrap();

            let mut tally = LoadAlleleTally::new(
                crate::AlleleTallySpec {
                    tile_bases: NonZeroU64::new(100).unwrap(),
                    contig_length: 100,
                    contract,
                    view_filter: ContractFingerprint::new(0),
                },
                GenomicInterval::new(ContigId::new(0), 0, 100).unwrap(),
            )
            .unwrap();
            // The same positions the held reads were given, in blocks of a few reads each,
            // each block ordered as a loader orders it (by name before file position).
            let positioned = reads
                .iter()
                .enumerate()
                .map(|(ordinal, read)| {
                    (
                        read,
                        AlignmentSourcePosition::bam_virtual_offset(
                            (9 << 16) | u64::try_from(ordinal + 1).unwrap(),
                        ),
                    )
                })
                .collect::<Vec<_>>();
            let block_reads = 1 + random.below(6) as usize;
            for block in positioned.chunks(block_reads) {
                let mut block = block.to_vec();
                block.sort_by(|left, right| {
                    (left.0.start, left.0.end, &left.0.read_name, left.1).cmp(&(
                        right.0.start,
                        right.0.end,
                        &right.0.read_name,
                        right.1,
                    ))
                });
                let mut decoded = AlignmentBatch::default();
                for (read, position) in block {
                    decoded.push_with_source_position(read, position).unwrap();
                }
                tally.add_block(&Arc::new(decoded), |_| true).unwrap();
            }
            let tiles = tally.finish().unwrap();
            assert_eq!(tiles.len(), 1, "case {case}");
            let loaded = ExactAlleleSummaryTile::from_tally(
                tiles.into_iter().next().unwrap(),
                source_revision(),
                EvidenceRevision::new(RevisionFingerprint::new(5, 6)),
                ContractFingerprint::new(7),
                &ledger,
                ReservationKind::Normal,
                4,
            )
            .unwrap();
            assert_eq!(loaded.key(), held.key(), "case {case}");
            assert_eq!(loaded.sites(), held.sites(), "case {case}");
            assert_eq!(
                (loaded.eligible_records(), loaded.collapsed_mate_bases()),
                (held.eligible_records(), held.collapsed_mate_bases()),
                "case {case}"
            );
        }
    }
    /// The inserted sequences counted as reads load are what the reads over each position
    /// would answer if asked: the same sequences, the same counts, most common first.
    #[test]
    fn inserted_sequences_counted_at_load_are_what_the_reads_over_a_position_insert() {
        let mut inserting = 0_usize;
        for case in 0..40_u64 {
            let mut random = Lcg(case + 101);
            let mut reads = Vec::new();
            for read in 0..(20 + random.below(40)) {
                // Matches broken by insertions and deletions at a few shared places, so that
                // several reads insert the same thing after the same base.
                let start = 10 + random.below(6) * 5;
                let mut cigar = Vec::new();
                let mut bases = Vec::new();
                let mut reference = start;
                for _ in 0..(1 + random.below(4)) {
                    let matched = 5 * (1 + random.below(3));
                    cigar.push(CigarOp {
                        kind: CigarOpKind::Match,
                        len: matched as u32,
                    });
                    bases.extend(std::iter::repeat_n(b'A', matched as usize));
                    reference += matched;
                    match random.below(4) {
                        0 => {
                            let inserted =
                                [&b"c"[..], b"GT", b"gt", b"TTT"][random.below(4) as usize];
                            cigar.push(CigarOp {
                                kind: CigarOpKind::Insertion,
                                len: inserted.len() as u32,
                            });
                            bases.extend_from_slice(inserted);
                        }
                        1 => {
                            cigar.push(CigarOp {
                                kind: CigarOpKind::Deletion,
                                len: 5,
                            });
                            reference += 5;
                        }
                        _ => {}
                    }
                }
                // A read does not end on an insertion or a deletion.
                cigar.push(CigarOp {
                    kind: CigarOpKind::Match,
                    len: 5,
                });
                bases.extend_from_slice(b"AAAAA");
                reference += 5;
                let qualities = vec![30; bases.len()];
                let mut record = record(
                    format!("r{read}").as_bytes(),
                    start,
                    &bases,
                    &qualities,
                    0,
                    None,
                );
                record.end = reference.min(100);
                record.cigar = cigar;
                if reference <= 100 {
                    reads.push(record);
                }
            }
            reads.sort_by_key(|read| read.start);
            let contract = AlleleSummaryContract::new(
                OverlappingMatePolicy::CountBoth,
                0,
                AlleleSummaryDetail::Counts,
            );
            let mut tally = LoadAlleleTally::new(
                crate::AlleleTallySpec {
                    tile_bases: NonZeroU64::new(100).unwrap(),
                    contig_length: 100,
                    contract,
                    view_filter: ContractFingerprint::new(0),
                },
                GenomicInterval::new(ContigId::new(0), 0, 100).unwrap(),
            )
            .unwrap();
            for (ordinal, block) in reads.chunks(3).enumerate() {
                let mut decoded = AlignmentBatch::default();
                for (index, read) in block.iter().enumerate() {
                    decoded
                        .push_with_source_position(
                            read,
                            AlignmentSourcePosition::bam_virtual_offset(
                                (9 << 16) | u64::try_from(ordinal * 3 + index + 1).unwrap(),
                            ),
                        )
                        .unwrap();
                }
                tally.add_block(&Arc::new(decoded), |_| true).unwrap();
            }
            let ledger = AllocationLedger::new(8 << 20, 0);
            let tile = ExactAlleleSummaryTile::from_tally(
                tally.finish().unwrap().into_iter().next().unwrap(),
                source_revision(),
                EvidenceRevision::new(RevisionFingerprint::new(5, 6)),
                ContractFingerprint::new(7),
                &ledger,
                ReservationKind::Normal,
                4,
            )
            .unwrap();
            for anchor in 0..100_u64 {
                // What the reads over the position answer, counted as the inspector counts.
                let mut counts = std::collections::HashMap::<Vec<u8>, u32>::new();
                for read in reads
                    .iter()
                    .filter(|read| read.start <= anchor && anchor < read.end)
                {
                    let SequenceData::Present { bases, .. } = &read.sequence else {
                        unreachable!()
                    };
                    if let Some(inserted) =
                        inserted_bases_after(read.start, &read.cigar, bases, anchor)
                    {
                        *counts.entry(inserted).or_default() += 1;
                    }
                }
                let mut expected = counts.into_iter().collect::<Vec<_>>();
                expected.sort_unstable_by(|left, right| {
                    right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0))
                });
                inserting += expected.len();
                assert_eq!(
                    tile.tallied_inserted_sequences_at(anchor).unwrap(),
                    expected.as_slice(),
                    "case {case} anchor {anchor}"
                );
            }
        }
        // Vacuous unless reads inserted something.
        assert!(inserting > 100, "{inserting}");
    }
}
