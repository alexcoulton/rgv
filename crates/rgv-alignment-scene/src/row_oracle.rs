use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BinaryHeap, HashMap},
    sync::Arc,
};

use rgv_core::{AlignmentGroupMode, AlignmentOrderDirection, AlignmentSortMode, GenomicInterval};
use rgv_model::{
    AlignmentFlags, CigarOp, CigarOpKind, PairClassification, PairEvidence, PairOrientation,
    ReadOrder, SequenceView, pair_evidence_view, template_id,
};
use thiserror::Error;

use crate::read_key::{ReadKey, read_key_label};
use crate::{
    AlignmentHandle, CapabilityRequirement, EvidenceRoot, EvidenceSelection,
    EvidenceSelectionError, LayoutContract, ReadSampling,
    sampling::{SamplingCandidate, retained_by_sampling, sampling_priority},
};

/// Minimum number of empty reference bases between consecutive reads (or, viewed as pairs,
/// templates) packed into one row, as IGV's minimum alignment spacing. Without it a read ending
/// at base N and the next starting at N abut and read as one alignment. Packing compares the
/// aligned reference span (`start..end`), the same span every row extent records; soft-clip
/// ghosts are not part of it.
///
/// This is a fixed property of the packing algorithm, not a layout-contract knob: every atlas a
/// process builds or extends uses it, so it needs no place in the layout fingerprint.
pub(crate) const READ_ROW_SPACING_BASES: u64 = 3;

/// Whether a row whose last read ends at `row_end` (exclusive) can take a read starting at
/// `start`. Every packing path (clean build, ordered and layered extension) asks this.
///
/// With `one_per_row` no row ever takes a second read: each read (or pair) gets its own.
pub(crate) const fn row_accepts(row_end: u64, start: u64, one_per_row: bool) -> bool {
    !one_per_row && row_end.saturating_add(READ_ROW_SPACING_BASES) <= start
}

/// Stable semantic identity for a contiguous row group. Dynamic tag values are retained as
/// immutable strings and are part of the row-atlas allocation, never camera-local UI labels.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum AlignmentRowGroupKey {
    All,
    Forward,
    Reverse,
    Tagged(Arc<str>),
    Missing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlignmentRowGroup {
    key: AlignmentRowGroupKey,
    row_start: u32,
    row_end: u32,
}

impl AlignmentRowGroup {
    pub(crate) fn all(row_end: u32) -> Self {
        Self {
            key: AlignmentRowGroupKey::All,
            row_start: 0,
            row_end,
        }
    }

    #[must_use]
    pub const fn key(&self) -> &AlignmentRowGroupKey {
        &self.key
    }

    #[must_use]
    pub const fn row_range(&self) -> std::ops::Range<u32> {
        self.row_start..self.row_end
    }

    #[must_use]
    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>().saturating_add(match &self.key {
            AlignmentRowGroupKey::Tagged(label) => label.len(),
            _ => 0,
        })
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum OracleGroupKey {
    All,
    Forward,
    Reverse,
    Tagged(String),
    Missing,
}

#[derive(Clone, Debug)]
pub(crate) struct OracleGroup {
    key: OracleGroupKey,
    row_start: u32,
    row_end: u32,
}

impl OracleGroup {
    #[must_use]
    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<AlignmentRowGroup>().saturating_add(match &self.key {
            OracleGroupKey::Tagged(label) => label.len(),
            _ => 0,
        })
    }

    pub(crate) fn into_retained(self) -> AlignmentRowGroup {
        AlignmentRowGroup {
            key: match self.key {
                OracleGroupKey::All => AlignmentRowGroupKey::All,
                OracleGroupKey::Forward => AlignmentRowGroupKey::Forward,
                OracleGroupKey::Reverse => AlignmentRowGroupKey::Reverse,
                OracleGroupKey::Tagged(label) => AlignmentRowGroupKey::Tagged(Arc::from(label)),
                OracleGroupKey::Missing => AlignmentRowGroupKey::Missing,
            },
            row_start: self.row_start,
            row_end: self.row_end,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OracleAssignment {
    pub handle: AlignmentHandle,
    pub row: u32,
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OracleRowExtent {
    pub minimum_start: u64,
    pub maximum_end: u64,
    pub record_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OraclePairConnector {
    pub template: u64,
    pub left: AlignmentHandle,
    pub right: Option<AlignmentHandle>,
    pub row: u32,
    pub start: u64,
    pub end: u64,
}

pub(crate) struct RowOracleOutput {
    pub assignments: Vec<OracleAssignment>,
    pub extents: Vec<OracleRowExtent>,
    pub groups: Vec<OracleGroup>,
    pub connectors: Vec<OraclePairConnector>,
    /// Eligible reads overlapping the interval before read sampling.
    pub eligible_records: usize,
    /// Per row: the interval-colouring lane it was packed as, within its group. Rows are then
    /// permuted by sort priority, so this is the order an extension must keep filling them in.
    pub row_packing: Vec<u32>,
    /// Per row: the read which gives the row its sort priority.
    pub row_best: Vec<AlignmentHandle>,
}

/// Layout scratch for one read. Read name and CIGAR are borrowed from the packed evidence;
/// cloning them per candidate dominated layout scratch at deep loci.
#[derive(Clone, Debug)]
struct Candidate<'a> {
    handle: AlignmentHandle,
    /// Where the read lies in its file: the order IGV lists reads in.
    source: Option<rgv_model::AlignmentSourcePosition>,
    start: u64,
    end: u64,
    contig: rgv_core::ContigId,
    flags: AlignmentFlags,
    mapping_quality: Option<u8>,
    mate_contig: Option<rgv_core::ContigId>,
    mate_start: Option<u64>,
    template_length: i64,
    read_name: &'a [u8],
    cigar: &'a [CigarOp],
    group_tag: Option<String>,
    sort_tag: Option<String>,
    /// The value reads are linked by, when they are linked by a tag.
    link_tag: Option<String>,
    has_sa: bool,
    pair: PairEvidence,
    base_sort: (u8, u8),
    /// The Fiber-seq annotation at the anchor; see [`crate::fiberseq::annotation_sort_key`].
    annotation_sort: (u8, u8),
    position_group: Option<String>,
}

#[derive(Clone, Debug)]
struct RowUnit {
    representative: usize,
    members: Vec<usize>,
    start: u64,
    end: u64,
    paired: bool,
}

/// Runs the complete deterministic group/sort/pair oracle directly over immutable evidence.
/// Query-local indices are scratch only and never escape into the atlas.
pub(crate) fn build_row_oracle(
    evidence: &Arc<EvidenceRoot>,
    interval: GenomicInterval,
    contract: LayoutContract,
) -> Result<RowOracleOutput, RowOracleError> {
    validate_capabilities(evidence, contract)?;
    let selection = evidence.select(interval)?;
    let retained = sampled_selection(
        &selection,
        contract.sampling,
        contract.sought_template,
        contract.joins_reads(),
        evidence.payload().scope().is_drawn_reads(),
    )?;
    let mut candidates = build_candidates(&selection, interval, contract, retained.as_deref())?;
    let igv = contract.stacking == rgv_core::ReadStackingMode::Igv;
    if let Some((start, end)) = contract.igv_interval.filter(|_| igv) {
        // IGV packs the reads it loaded: those overlapping its loaded stretch.
        candidates.retain(|candidate| candidate.start < end && candidate.end > start);
    }
    let units = build_units(&candidates, contract.view_as_pairs, contract.linking);
    let marked = contract.marked_names.and_then(crate::name_set);
    let mut grouped = BTreeMap::<OracleGroupKey, Vec<usize>>::new();
    for (unit_index, unit) in units.iter().enumerate() {
        // Whether a read is linked is a fact about its row unit, not about the read alone.
        let key = if contract.grouping == AlignmentGroupMode::Linked {
            tagged(if unit.members.len() > 1 {
                "Linked"
            } else {
                "Not linked"
            })
        } else {
            group_key(
                &candidates[unit.representative],
                contract.grouping,
                marked.as_deref(),
            )
        };
        grouped.entry(key).or_default().push(unit_index);
    }

    if grouped.is_empty() {
        grouped.insert(OracleGroupKey::All, Vec::new());
    }
    for group in grouped.values_mut() {
        group.sort_by(|left, right| {
            compare_units(&units[*left], &units[*right], &candidates, contract.sorting)
        });
        if contract.sort_order == AlignmentOrderDirection::Reverse {
            group.reverse();
        }
        if let Some(promoted) = contract.promoted_template {
            group.sort_by_key(|unit| {
                template_id(candidates[units[*unit].representative].read_name).get() != promoted
            });
        }
    }

    let ordered_groups = match contract.group_order {
        AlignmentOrderDirection::Natural => grouped.into_iter().collect::<Vec<_>>(),
        AlignmentOrderDirection::Reverse => grouped.into_iter().rev().collect::<Vec<_>>(),
    };
    let mut output = pack_groups(
        &candidates,
        &units,
        ordered_groups,
        contract.one_per_row,
        igv,
    )?;
    output.eligible_records = selection.records().len();
    Ok(output)
}

/// Result of extending an ordered (sorted and/or grouped, unpaired) layout rightwards.
pub(crate) struct OrderedExtension {
    /// Final row of each new read, in the order the reads were supplied.
    pub novel_rows: Vec<u32>,
    /// Final row of each incumbent row, or `None` when every incumbent row kept its index.
    pub remap: Option<Vec<u32>>,
    pub extents: Vec<OracleRowExtent>,
    pub groups: Vec<OracleGroup>,
    pub row_packing: Vec<u32>,
    pub row_best: Vec<AlignmentHandle>,
}

struct ExtensionRow {
    packing: u32,
    /// Candidate index of the read which ranks first in this row.
    best: usize,
    extent: OracleRowExtent,
    incumbent: Option<u32>,
}

fn oracle_group_key(key: &AlignmentRowGroupKey) -> OracleGroupKey {
    match key {
        AlignmentRowGroupKey::All => OracleGroupKey::All,
        AlignmentRowGroupKey::Forward => OracleGroupKey::Forward,
        AlignmentRowGroupKey::Reverse => OracleGroupKey::Reverse,
        AlignmentRowGroupKey::Tagged(label) => OracleGroupKey::Tagged(label.to_string()),
        AlignmentRowGroupKey::Missing => OracleGroupKey::Missing,
    }
}

/// Places `novel` reads, all starting at or after the incumbent interval's end and supplied in
/// `(start, end, handle)` order, into an ordered layout and ranks the rows as
/// [`build_row_oracle`] would for the union.
///
/// This is exact, not an approximation, for an unpaired layout:
///
/// * the oracle colours each group's reads in coordinate order, and every new read follows
///   every incumbent read of its group in that order, so the incumbent colouring is a prefix
///   of the union's and the same greedy step continues from the retained lanes
///   (`incumbent_packing`) and lane ends (`incumbent_extents`);
/// * the oracle then orders a group's rows by their best-ranked read. A row's best read after
///   the extension is the better of its incumbent best (`incumbent_best`) and the new reads
///   placed in it, so comparing those few reads reproduces the ranking without consulting any
///   other incumbent read.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn extend_row_order(
    evidence: &Arc<EvidenceRoot>,
    interval: GenomicInterval,
    contract: LayoutContract,
    incumbent_groups: &[AlignmentRowGroup],
    incumbent_extents: &[OracleRowExtent],
    incumbent_packing: &[u32],
    incumbent_best: &[AlignmentHandle],
    novel: &[(AlignmentHandle, u64, u64)],
    reservation_kind: crate::ReservationKind,
) -> Result<OrderedExtension, RowOracleError> {
    validate_capabilities(evidence, contract)?;
    let handles = novel
        .iter()
        .map(|(handle, _, _)| *handle)
        .chain(incumbent_best.iter().copied())
        .collect::<Vec<_>>();
    let selection =
        evidence.select_handles_with_reservation_kind(interval, handles, reservation_kind)?;
    let candidates = build_candidates(&selection, interval, contract, None)?;
    let units = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| RowUnit {
            representative: index,
            members: Vec::new(),
            start: candidate.start,
            end: candidate.end,
            paired: false,
        })
        .collect::<Vec<_>>();
    // The oracle's final priority order: sort order, optionally reversed, then the promoted
    // template stably first.
    let promoted = |index: usize| {
        contract
            .promoted_template
            .is_some_and(|promoted| template_id(candidates[index].read_name).get() == promoted)
    };
    let rank = |left: usize, right: usize| {
        (!promoted(left)).cmp(&!promoted(right)).then_with(|| {
            let ordering =
                compare_units(&units[left], &units[right], &candidates, contract.sorting);
            if contract.sort_order == AlignmentOrderDirection::Reverse {
                ordering.reverse()
            } else {
                ordering
            }
        })
    };

    let mut rows = Vec::<ExtensionRow>::with_capacity(incumbent_extents.len());
    let mut rows_by_group = BTreeMap::<OracleGroupKey, Vec<usize>>::new();
    for group in incumbent_groups {
        let range = group.row_range();
        if range.is_empty() {
            // The placeholder group of an atlas with no reads.
            continue;
        }
        let members = rows_by_group
            .entry(oracle_group_key(group.key()))
            .or_default();
        for row in range {
            let index = row as usize;
            members.push(rows.len());
            rows.push(ExtensionRow {
                packing: *incumbent_packing
                    .get(index)
                    .ok_or(RowOracleError::IndexOverflow)?,
                best: novel.len().saturating_add(index),
                extent: *incumbent_extents
                    .get(index)
                    .ok_or(RowOracleError::IndexOverflow)?,
                incumbent: Some(row),
            });
        }
    }
    if rows.len() != incumbent_extents.len() || incumbent_best.len() != incumbent_extents.len() {
        return Err(RowOracleError::IndexOverflow);
    }

    let marked = contract.marked_names.and_then(crate::name_set);
    let mut novel_by_group = BTreeMap::<OracleGroupKey, Vec<usize>>::new();
    for (index, candidate) in candidates.iter().enumerate().take(novel.len()) {
        novel_by_group
            .entry(group_key(candidate, contract.grouping, marked.as_deref()))
            .or_default()
            .push(index);
    }
    let mut row_of_novel = vec![usize::MAX; novel.len()];
    for (key, members) in novel_by_group {
        let group_rows = rows_by_group.entry(key).or_default();
        let mut active = group_rows
            .iter()
            .map(|row| Reverse((rows[*row].extent.maximum_end, rows[*row].packing, *row)))
            .collect::<BinaryHeap<_>>();
        let mut available = BinaryHeap::<Reverse<(u32, usize)>>::new();
        let mut next_packing =
            u32::try_from(group_rows.len()).map_err(|_| RowOracleError::IndexOverflow)?;
        for index in members {
            let unit = &units[index];
            while active.peek().is_some_and(|Reverse((end, _, _))| {
                row_accepts(*end, unit.start, contract.one_per_row)
            }) {
                let Reverse((_, packing, row)) = active.pop().expect("observed reusable row");
                available.push(Reverse((packing, row)));
            }
            let row = if let Some(Reverse((_, row))) = available.pop() {
                if rank(index, rows[row].best) == Ordering::Less {
                    rows[row].best = index;
                }
                row
            } else {
                let row = rows.len();
                rows.push(ExtensionRow {
                    packing: next_packing,
                    best: index,
                    extent: empty_extent(),
                    incumbent: None,
                });
                next_packing = next_packing
                    .checked_add(1)
                    .ok_or(RowOracleError::IndexOverflow)?;
                group_rows.push(row);
                row
            };
            let extent = &mut rows[row].extent;
            extent.minimum_start = extent.minimum_start.min(unit.start);
            extent.maximum_end = extent.maximum_end.max(unit.end);
            extent.record_count = extent
                .record_count
                .checked_add(1)
                .ok_or(RowOracleError::IndexOverflow)?;
            active.push(Reverse((unit.end, rows[row].packing, row)));
            row_of_novel[index] = row;
        }
    }

    let ordered_groups = match contract.group_order {
        AlignmentOrderDirection::Natural => rows_by_group.into_iter().collect::<Vec<_>>(),
        AlignmentOrderDirection::Reverse => rows_by_group.into_iter().rev().collect::<Vec<_>>(),
    };
    let mut final_row = vec![0_u32; rows.len()];
    let mut remap = vec![0_u32; incumbent_extents.len()];
    let mut extents = Vec::with_capacity(rows.len());
    let mut row_packing = Vec::with_capacity(rows.len());
    let mut row_best = Vec::with_capacity(rows.len());
    let mut groups = Vec::with_capacity(ordered_groups.len());
    for (key, mut members) in ordered_groups {
        if members.is_empty() {
            continue;
        }
        members.sort_by(|left, right| rank(rows[*left].best, rows[*right].best));
        let row_start = u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
        for member in members {
            let row = u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
            final_row[member] = row;
            if let Some(incumbent) = rows[member].incumbent {
                remap[incumbent as usize] = row;
            }
            extents.push(rows[member].extent);
            row_packing.push(rows[member].packing);
            row_best.push(candidates[rows[member].best].handle);
        }
        let row_end = u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
        groups.push(OracleGroup {
            key,
            row_start,
            row_end,
        });
    }
    if groups.is_empty() {
        groups.push(OracleGroup {
            key: OracleGroupKey::All,
            row_start: 0,
            row_end: 0,
        });
    }
    let unmoved = remap
        .iter()
        .enumerate()
        .all(|(incumbent, row)| *row as usize == incumbent);
    Ok(OrderedExtension {
        novel_rows: row_of_novel.into_iter().map(|row| final_row[row]).collect(),
        remap: (!unmoved).then_some(remap),
        extents,
        groups,
        row_packing,
        row_best,
    })
}

fn build_candidates<'a>(
    selection: &'a EvidenceSelection,
    interval: GenomicInterval,
    contract: LayoutContract,
    retained: Option<&[bool]>,
) -> Result<Vec<Candidate<'a>>, RowOracleError> {
    let group_key = group_read_key(contract.grouping);
    let sort_key = sort_read_key(contract.sorting);
    selection
        .records()
        .iter()
        .enumerate()
        .filter(|(index, _)| retained.is_none_or(|retained| retained[*index]))
        .map(|(index, reference)| {
            let record = selection
                .record_view(index)
                .ok_or(RowOracleError::InvalidEvidenceRecord)?;
            let group_tag = group_key
                .map(|key| read_key_label(selection, index, record, key))
                .transpose()?
                .flatten();
            let sort_tag = sort_key
                .map(|key| read_key_label(selection, index, record, key))
                .transpose()?
                .flatten();
            let link_tag = match contract.linking {
                rgv_core::ReadLinking::Tag(tag) => {
                    read_key_label(selection, index, record, ReadKey::Tag(tag))?
                }
                _ => None,
            };
            let has_sa = if contract.grouping == AlignmentGroupMode::Chimeric {
                selection.auxiliary_field(index, *b"SA")?.is_some()
            } else {
                false
            };
            let position_base_key = if contract.sorting == AlignmentSortMode::Base
                || contract.grouping == AlignmentGroupMode::Base
            {
                alignment_base_sort_key(
                    record.start(),
                    record.end(),
                    record.cigar(),
                    selection.sequence(index),
                    contract.sort_anchor,
                )
            } else {
                (7, 0)
            };
            let annotation_sort = if contract.sorting == AlignmentSortMode::MolecularAnnotation
                || contract.grouping == AlignmentGroupMode::MolecularAnnotation
            {
                crate::fiberseq::annotation_sort_key(
                    crate::fiberseq::record_molecular_annotations(selection, index, record)?
                        .as_ref(),
                    contract.sort_anchor,
                )
            } else {
                (3, 0)
            };
            let position_group = match contract.grouping {
                AlignmentGroupMode::MolecularAnnotation => {
                    Some(crate::fiberseq::annotation_group_label(annotation_sort).to_owned())
                }
                AlignmentGroupMode::Base => {
                    Some(alignment_base_group_label(position_base_key).to_owned())
                }
                AlignmentGroupMode::Insertion => Some(alignment_insertion_group_label(
                    record.start(),
                    record.cigar(),
                    contract.sort_anchor,
                )),
                _ => None,
            };
            Ok(Candidate {
                handle: reference.handle,
                source: record.source_position(),
                start: record.start(),
                end: record.end(),
                contig: record.contig(),
                flags: record.flags(),
                mapping_quality: record.mapping_quality(),
                mate_contig: record.mate_contig(),
                mate_start: record.mate_start(),
                template_length: record.template_length(),
                read_name: record.read_name(),
                cigar: record.cigar(),
                group_tag,
                sort_tag,
                link_tag,
                has_sa,
                pair: pair_evidence_view(record, interval, contract.pair_length_bounds),
                base_sort: position_base_key,
                annotation_sort,
                position_group,
            })
        })
        .collect()
}

/// Evaluates read sampling over the complete selection before any per-record layout scratch is
/// built, so a deep locus pays layout cost only for the reads that receive rows.
fn sampled_selection(
    selection: &EvidenceSelection,
    sampling: ReadSampling,
    sought_template: Option<u64>,
    keep_templates_whole: bool,
    only_reads_holding_payload: bool,
) -> Result<Option<Vec<bool>>, RowOracleError> {
    if !sampling.is_downsampled() {
        return Ok(None);
    }
    let candidates = selection
        .records()
        .iter()
        .enumerate()
        .map(|(index, reference)| {
            let record = selection
                .record_view(index)
                .ok_or(RowOracleError::InvalidEvidenceRecord)?;
            Ok(SamplingCandidate {
                handle: reference.handle,
                start: record.start(),
                priority: sampling_priority(record.read_name()),
                // A read asked for by name is drawn whatever its window holds. Where payload is
                // held for the drawn reads only, a read whose payload was let go is not drawn:
                // the loader keeps every read sampling could choose, so this declines none
                // that would have been.
                decided: if sought_template
                    .is_some_and(|sought| template_id(record.read_name()).get() == sought)
                {
                    Some(true)
                } else if only_reads_holding_payload && !selection.holds_payload(index) {
                    Some(false)
                } else {
                    None
                },
            })
        })
        .collect::<Result<Vec<_>, RowOracleError>>()?;
    Ok(Some(retained_by_sampling(
        sampling,
        &candidates,
        &HashMap::new(),
        keep_templates_whole,
    )))
}

fn validate_capabilities(
    evidence: &EvidenceRoot,
    contract: LayoutContract,
) -> Result<(), RowOracleError> {
    if (contract.sorting == AlignmentSortMode::Base
        || contract.grouping == AlignmentGroupMode::Base)
        && evidence.payload().sequence() != CapabilityRequirement::Required
    {
        return Err(RowOracleError::SequencePayloadRequired);
    }
    let mut tags = Vec::new();
    if let Some(tag) = group_read_key(contract.grouping).and_then(ReadKey::required_tag) {
        tags.push(tag);
    }
    if contract.grouping == AlignmentGroupMode::Chimeric {
        tags.push(*b"SA");
    }
    if contract.grouping == AlignmentGroupMode::MolecularAnnotation
        || contract.sorting == AlignmentSortMode::MolecularAnnotation
    {
        tags.extend(rgv_model::FIBERSEQ_TAGS);
    }
    if let rgv_core::ReadLinking::Tag(tag) = contract.linking {
        tags.push(tag);
    }
    if let Some(tag) = sort_read_key(contract.sorting).and_then(ReadKey::required_tag) {
        tags.push(tag);
    }
    tags.sort_unstable();
    tags.dedup();
    if !evidence.payload().all_auxiliary_tags() {
        for tag in tags {
            if evidence
                .payload()
                .auxiliary_tags()
                .binary_search(&tag)
                .is_err()
            {
                return Err(RowOracleError::AuxiliaryPayloadRequired(tag));
            }
        }
    }
    Ok(())
}

/// The read key a grouping mode groups by, for the modes that group by a label read off the
/// record.
const fn group_read_key(mode: AlignmentGroupMode) -> Option<ReadKey> {
    match mode {
        AlignmentGroupMode::ReadGroup => Some(ReadKey::Tag(*b"RG")),
        AlignmentGroupMode::Haplotype => Some(ReadKey::Tag(*b"HP")),
        AlignmentGroupMode::Tag(tag) => Some(ReadKey::Tag(tag)),
        AlignmentGroupMode::Sample => Some(ReadKey::Sample),
        AlignmentGroupMode::Library => Some(ReadKey::Library),
        AlignmentGroupMode::Movie => Some(ReadKey::Movie),
        AlignmentGroupMode::Zmw => Some(ReadKey::Zmw),
        AlignmentGroupMode::MappingQuality => Some(ReadKey::MappingQuality),
        AlignmentGroupMode::Duplicate => Some(ReadKey::Duplicate),
        _ => None,
    }
}

/// The read key a sort mode orders by, for the modes that order by such a label.
const fn sort_read_key(mode: AlignmentSortMode) -> Option<ReadKey> {
    match mode {
        AlignmentSortMode::ReadGroup => Some(ReadKey::Tag(*b"RG")),
        AlignmentSortMode::Haplotype => Some(ReadKey::Tag(*b"HP")),
        AlignmentSortMode::Tag(tag) => Some(ReadKey::Tag(tag)),
        AlignmentSortMode::Sample => Some(ReadKey::Sample),
        AlignmentSortMode::Library => Some(ReadKey::Library),
        AlignmentSortMode::Supplementary => Some(ReadKey::Supplementary),
        _ => None,
    }
}

/// Joins reads into row units: mates under view-as-pairs, every alignment of a read name or
/// every read with one tag value under linking. A unit's reads share a row, with a connector
/// across each gap between them.
fn build_units(
    candidates: &[Candidate<'_>],
    view_as_pairs: bool,
    linking: rgv_core::ReadLinking,
) -> Vec<RowUnit> {
    let mut units = Vec::<RowUnit>::new();
    let mut first_by_key = HashMap::<&[u8], usize>::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let eligible_pair = view_as_pairs
            && candidate.flags.is_paired()
            && !candidate.flags.is_secondary()
            && !candidate.flags.is_supplementary()
            && !candidate.read_name.is_empty();
        // What joins this read to others on its row, if anything.
        let join_key: Option<&[u8]> = match linking {
            rgv_core::ReadLinking::ReadName
                if !candidate.flags.is_secondary() && !candidate.read_name.is_empty() =>
            {
                Some(candidate.read_name)
            }
            rgv_core::ReadLinking::Tag(_) => candidate.link_tag.as_deref().map(str::as_bytes),
            _ => eligible_pair.then_some(candidate.read_name),
        };
        let unit_index = if let Some(key) = join_key {
            if let Some(unit) = first_by_key.get(key).copied() {
                unit
            } else {
                let unit = units.len();
                first_by_key.insert(key, unit);
                units.push(RowUnit {
                    representative: index,
                    members: Vec::new(),
                    start: candidate.start,
                    end: candidate.end,
                    paired: true,
                });
                unit
            }
        } else {
            let unit = units.len();
            units.push(RowUnit {
                representative: index,
                members: Vec::new(),
                start: candidate.start,
                end: candidate.end,
                paired: false,
            });
            unit
        };
        let unit = &mut units[unit_index];
        unit.members.push(index);
        unit.start = unit.start.min(candidate.start);
        unit.end = unit.end.max(candidate.end);
        if eligible_pair
            && !candidate.flags.is_mate_unmapped()
            && candidate.mate_contig == Some(candidate.contig)
            && let Some(mate_start) = candidate.mate_start
        {
            unit.start = unit.start.min(mate_start);
            unit.end = unit.end.max(mate_start.saturating_add(1));
        }
        if eligible_pair && candidate.template_length > 0 {
            unit.end = unit.end.max(
                candidate
                    .start
                    .saturating_add(candidate.template_length.unsigned_abs()),
            );
        } else if eligible_pair && candidate.template_length < 0 {
            unit.start = unit.start.min(
                candidate
                    .end
                    .saturating_sub(candidate.template_length.unsigned_abs()),
            );
        }
    }
    units
}

fn group_key(
    candidate: &Candidate<'_>,
    mode: AlignmentGroupMode,
    marked: Option<&std::collections::BTreeSet<Vec<u8>>>,
) -> OracleGroupKey {
    match mode {
        AlignmentGroupMode::None => OracleGroupKey::All,
        AlignmentGroupMode::Strand => {
            if candidate.flags.is_reverse() {
                OracleGroupKey::Reverse
            } else {
                OracleGroupKey::Forward
            }
        }
        // Decided per row unit by the caller; a read on its own is not linked.
        AlignmentGroupMode::Linked => tagged("Not linked"),
        AlignmentGroupMode::ReadGroup
        | AlignmentGroupMode::Haplotype
        | AlignmentGroupMode::Tag(_)
        | AlignmentGroupMode::Sample
        | AlignmentGroupMode::Library
        | AlignmentGroupMode::Movie
        | AlignmentGroupMode::Zmw
        | AlignmentGroupMode::MappingQuality
        | AlignmentGroupMode::Duplicate => candidate
            .group_tag
            .as_ref()
            .map_or(OracleGroupKey::Missing, |label| {
                OracleGroupKey::Tagged(label.clone())
            }),
        // IGV's rule, except that an unpaired read is not discordant merely for lacking a
        // proper-pair flag it can never have.
        AlignmentGroupMode::ReferenceConcordance => tagged(
            if candidate.flags.is_supplementary()
                || (candidate.flags.is_paired() && !candidate.flags.is_proper_pair())
                || candidate
                    .cigar
                    .iter()
                    .any(|operation| operation.kind == CigarOpKind::SoftClip)
            {
                "Discordant"
            } else {
                "Concordant"
            },
        ),
        AlignmentGroupMode::Marked => tagged(
            if marked.is_some_and(|marked| marked.contains(candidate.read_name)) {
                "Marked"
            } else {
                "Not marked"
            },
        ),
        AlignmentGroupMode::Chimeric => tagged(if candidate.has_sa {
            "Chimeric"
        } else {
            "Not chimeric"
        }),
        AlignmentGroupMode::Supplementary => tagged(if candidate.flags.is_supplementary() {
            "Supplementary"
        } else {
            "Primary/secondary"
        }),
        AlignmentGroupMode::LeftClip => tagged(if left_clip(candidate.cigar) > 0 {
            "Left clipped"
        } else {
            "Not left clipped"
        }),
        AlignmentGroupMode::RightClip => tagged(if right_clip(candidate.cigar) > 0 {
            "Right clipped"
        } else {
            "Not right clipped"
        }),
        AlignmentGroupMode::PairOrientation => {
            tagged(orientation_label(candidate.pair.orientation))
        }
        AlignmentGroupMode::UnexpectedPair => tagged(match candidate.pair.classification {
            PairClassification::Proper | PairClassification::Concordant => "Expected",
            PairClassification::Unpaired => "Unpaired",
            _ => "Unexpected",
        }),
        AlignmentGroupMode::MateContig => candidate.mate_contig.map_or_else(
            || tagged("Missing"),
            |contig| tagged(&format!("tid {}", contig.get())),
        ),
        AlignmentGroupMode::ReadOrder => tagged(read_order_label(candidate.pair.read_order)),
        AlignmentGroupMode::FirstOfPairStrand => {
            tagged(match first_of_pair_reverse(candidate.flags) {
                Some(true) => "First reverse",
                Some(false) => "First forward",
                None => "Unknown",
            })
        }
        AlignmentGroupMode::Base
        | AlignmentGroupMode::Insertion
        | AlignmentGroupMode::MolecularAnnotation => candidate
            .position_group
            .as_ref()
            .map_or(OracleGroupKey::Missing, |label| tagged(label)),
    }
}

fn tagged(label: &str) -> OracleGroupKey {
    OracleGroupKey::Tagged(label.to_owned())
}

fn compare_units(
    left: &RowUnit,
    right: &RowUnit,
    candidates: &[Candidate<'_>],
    mode: AlignmentSortMode,
) -> Ordering {
    let left_record = &candidates[left.representative];
    let right_record = &candidates[right.representative];
    let tie = || left_record.handle.cmp(&right_record.handle);
    let ordering = match mode {
        AlignmentSortMode::Start => (left.start, left.end).cmp(&(right.start, right.end)),
        AlignmentSortMode::Strand => (left_record.flags.is_reverse(), left.start)
            .cmp(&(right_record.flags.is_reverse(), right.start)),
        AlignmentSortMode::FirstOfPairStrand => (
            first_of_pair_reverse(left_record.flags).is_none(),
            first_of_pair_reverse(left_record.flags).unwrap_or_default(),
            left.start,
        )
            .cmp(&(
                first_of_pair_reverse(right_record.flags).is_none(),
                first_of_pair_reverse(right_record.flags).unwrap_or_default(),
                right.start,
            )),
        AlignmentSortMode::MappingQuality => (
            Reverse(left_record.mapping_quality.unwrap_or_default()),
            left.start,
        )
            .cmp(&(
                Reverse(right_record.mapping_quality.unwrap_or_default()),
                right.start,
            )),
        AlignmentSortMode::ReadName => left_record
            .read_name
            .cmp(right_record.read_name)
            .then_with(|| left.start.cmp(&right.start)),
        AlignmentSortMode::ReadGroup
        | AlignmentSortMode::Haplotype
        | AlignmentSortMode::Tag(_)
        | AlignmentSortMode::Sample
        | AlignmentSortMode::Library
        | AlignmentSortMode::Supplementary => (
            left_record.sort_tag.is_none(),
            left_record.sort_tag.as_deref(),
            left.start,
        )
            .cmp(&(
                right_record.sort_tag.is_none(),
                right_record.sort_tag.as_deref(),
                right.start,
            )),
        AlignmentSortMode::AlignedLength => {
            (Reverse(aligned_length(left_record.cigar)), left.start)
                .cmp(&(Reverse(aligned_length(right_record.cigar)), right.start))
        }
        AlignmentSortMode::LeftClip => (Reverse(left_clip(left_record.cigar)), left.start)
            .cmp(&(Reverse(left_clip(right_record.cigar)), right.start)),
        AlignmentSortMode::RightClip => (Reverse(right_clip(left_record.cigar)), left.start)
            .cmp(&(Reverse(right_clip(right_record.cigar)), right.start)),
        AlignmentSortMode::TemplateLength => (
            Reverse(left_record.template_length.unsigned_abs()),
            left.start,
        )
            .cmp(&(
                Reverse(right_record.template_length.unsigned_abs()),
                right.start,
            )),
        AlignmentSortMode::PairOrientation => {
            (orientation_rank(left_record.pair.orientation), left.start)
                .cmp(&(orientation_rank(right_record.pair.orientation), right.start))
        }
        AlignmentSortMode::MateContig => {
            (left_record.mate_contig, left_record.mate_start, left.start).cmp(&(
                right_record.mate_contig,
                right_record.mate_start,
                right.start,
            ))
        }
        AlignmentSortMode::PairStatus => (
            classification_rank(left_record.pair.classification),
            left.start,
        )
            .cmp(&(
                classification_rank(right_record.pair.classification),
                right.start,
            )),
        AlignmentSortMode::ReadOrder => (read_order_rank(left_record.pair.read_order), left.start)
            .cmp(&(read_order_rank(right_record.pair.read_order), right.start)),
        AlignmentSortMode::Base => {
            (left_record.base_sort, left.start).cmp(&(right_record.base_sort, right.start))
        }
        AlignmentSortMode::MolecularAnnotation => (left_record.annotation_sort, left.start)
            .cmp(&(right_record.annotation_sort, right.start)),
    };
    ordering.then_with(tie)
}

fn pack_groups(
    candidates: &[Candidate<'_>],
    units: &[RowUnit],
    groups: Vec<(OracleGroupKey, Vec<usize>)>,
    one_per_row: bool,
    igv: bool,
) -> Result<RowOracleOutput, RowOracleError> {
    let mut rows_by_unit = vec![0_u32; units.len()];
    let mut extents = Vec::<OracleRowExtent>::new();
    let mut row_packing = Vec::<u32>::new();
    let mut row_best = Vec::<AlignmentHandle>::new();
    let mut retained_groups = Vec::with_capacity(groups.len());
    for (key, priority_order) in groups {
        let row_start = u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
        if igv {
            // IGV's rows, in IGV's order: no lane is moved for a sort priority.
            // Listed as the file lists them, which decides which of two identical reads
            // IGV places first.
            let rows = igv_rows(units, &priority_order, |unit| {
                let read = units[unit].representative;
                (candidates[read].source, read)
            });
            let count = rows.iter().map(|(_, row)| row + 1).max().unwrap_or(0) as usize;
            let mut local_extents = vec![empty_extent(); count];
            let mut first = vec![None; count];
            for (unit, row) in rows {
                rows_by_unit[unit] = row_start.saturating_add(row);
                update_extent(&mut local_extents[row as usize], &units[unit])?;
                first[row as usize].get_or_insert(candidates[units[unit].representative].handle);
            }
            for (row, best) in first.into_iter().enumerate() {
                row_packing.push(u32::try_from(row).map_err(|_| RowOracleError::IndexOverflow)?);
                row_best.push(best.expect("every IGV row holds a read"));
            }
            extents.extend(local_extents);
            let row_end =
                u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
            retained_groups.push(OracleGroup {
                key,
                row_start,
                row_end,
            });
            continue;
        }
        let mut coordinate_order = priority_order.clone();
        coordinate_order.sort_unstable_by_key(|unit| {
            (
                units[*unit].start,
                units[*unit].end,
                units[*unit].representative,
            )
        });
        let mut active = BinaryHeap::<Reverse<(u64, u32)>>::new();
        let mut available = BinaryHeap::<Reverse<u32>>::new();
        let mut local_extents = Vec::<OracleRowExtent>::new();
        for unit_index in coordinate_order {
            let unit = &units[unit_index];
            while active
                .peek()
                .is_some_and(|Reverse((end, _))| row_accepts(*end, unit.start, one_per_row))
            {
                let Reverse((_, row)) = active.pop().expect("observed reusable row");
                available.push(Reverse(row));
            }
            let local_row = if let Some(Reverse(row)) = available.pop() {
                row
            } else {
                let row = u32::try_from(local_extents.len())
                    .map_err(|_| RowOracleError::IndexOverflow)?;
                local_extents.push(empty_extent());
                row
            };
            rows_by_unit[unit_index] = local_row;
            update_extent(&mut local_extents[local_row as usize], unit)?;
            active.push(Reverse((unit.end, local_row)));
        }

        // Interval colouring is performed in coordinate order for O(n log rows), then physical
        // lanes are deterministically permuted to preserve the requested sort priority.
        let mut priority_by_row = vec![usize::MAX; local_extents.len()];
        for (rank, unit) in priority_order.iter().copied().enumerate() {
            let row = rows_by_unit[unit] as usize;
            priority_by_row[row] = priority_by_row[row].min(rank);
        }
        let mut ordered_rows = (0..local_extents.len()).collect::<Vec<_>>();
        ordered_rows.sort_unstable_by_key(|row| (priority_by_row[*row], *row));
        let mut remap = vec![0_u32; local_extents.len()];
        let mut reordered_extents = Vec::with_capacity(local_extents.len());
        for (next, previous) in ordered_rows.into_iter().enumerate() {
            remap[previous] = u32::try_from(next).map_err(|_| RowOracleError::IndexOverflow)?;
            reordered_extents.push(local_extents[previous]);
            row_packing.push(u32::try_from(previous).map_err(|_| RowOracleError::IndexOverflow)?);
            row_best.push(
                candidates[units[priority_order[priority_by_row[previous]]].representative].handle,
            );
        }
        for unit in &priority_order {
            rows_by_unit[*unit] = row_start.saturating_add(remap[rows_by_unit[*unit] as usize]);
        }
        extents.extend(reordered_extents);
        let row_end = u32::try_from(extents.len()).map_err(|_| RowOracleError::IndexOverflow)?;
        retained_groups.push(OracleGroup {
            key,
            row_start,
            row_end,
        });
    }

    let mut assignments = Vec::with_capacity(candidates.len());
    for (unit_index, unit) in units.iter().enumerate() {
        for member in &unit.members {
            let record = &candidates[*member];
            assignments.push(OracleAssignment {
                handle: record.handle,
                row: rows_by_unit[unit_index],
                start: record.start,
                end: record.end,
            });
        }
    }
    assignments.sort_unstable_by_key(|record| record.handle);
    let connectors = build_connectors(candidates, units, &rows_by_unit);
    Ok(RowOracleOutput {
        assignments,
        extents,
        groups: retained_groups,
        connectors,
        eligible_records: 0,
        row_packing,
        row_best,
    })
}

/// The bases IGV leaves between two reads on a row (`AlignmentPacker.MIN_ALIGNMENT_SPACING`).
const IGV_ROW_SPACING_BASES: u64 = 2;

/// A bucket of IGV's packer: `java.util.PriorityQueue` with IGV's comparator, which puts the
/// read ending furthest right first. Reads that tie leave in the order Java's binary heap
/// gives them, so the heap is Java's, step for step.
#[derive(Default)]
struct IgvBucket {
    /// (end, unit).
    heap: Vec<(u64, usize)>,
}

impl IgvBucket {
    /// Java's `compare(a, b) < 0`: `a` leaves before `b`.
    fn before(a: (u64, usize), b: (u64, usize)) -> bool {
        a.0 > b.0
    }

    /// `PriorityQueue.offer`: sift up, stopping at a parent that does not come after.
    fn offer(&mut self, entry: (u64, usize)) {
        let mut slot = self.heap.len();
        self.heap.push(entry);
        while slot > 0 {
            let parent = (slot - 1) / 2;
            if !Self::before(entry, self.heap[parent]) {
                break;
            }
            self.heap[slot] = self.heap[parent];
            slot = parent;
        }
        self.heap[slot] = entry;
    }

    /// `PriorityQueue.poll`: the last entry is sifted down from the root.
    fn poll(&mut self) -> Option<(u64, usize)> {
        let result = *self.heap.first()?;
        let moved = self.heap.pop().expect("a non-empty heap has a last entry");
        let len = self.heap.len();
        if len > 0 {
            let mut slot = 0;
            while slot < len / 2 {
                let mut child = 2 * slot + 1;
                let right = child + 1;
                // The right child only when it comes strictly before the left.
                if right < len && Self::before(self.heap[right], self.heap[child]) {
                    child = right;
                }
                if !Self::before(self.heap[child], moved) {
                    break;
                }
                self.heap[slot] = self.heap[child];
                slot = child;
            }
            self.heap[slot] = moved;
        }
        Some(result)
    }
}

/// IGV's row packing (`AlignmentPacker.packDense`) of `group`: the row of each unit, in the
/// order rows are filled.
///
/// Reads go into buckets by start, in the order IGV lists them (the source's). Each row is
/// then filled from the left: the next non-empty bucket at or after the row's reach gives up
/// its first read, and the reach moves to that read's end plus two bases.
fn igv_rows<K: Ord>(
    units: &[RowUnit],
    group: &[usize],
    listing: impl Fn(usize) -> K,
) -> Vec<(usize, u32)> {
    let mut listed = group.to_vec();
    listed.sort_by_key(|unit| listing(*unit));
    let mut buckets = BTreeMap::<u64, IgvBucket>::new();
    for unit in &listed {
        buckets
            .entry(units[*unit].start)
            .or_default()
            .offer((units[*unit].end, *unit));
    }
    let mut rows = Vec::with_capacity(listed.len());
    let mut row = 0_u32;
    while !buckets.is_empty() {
        let mut reach = 0_u64;
        while let Some((&start, bucket)) = buckets.range_mut(reach..).next() {
            let (end, unit) = bucket.poll().expect("an empty bucket is removed");
            if bucket.heap.is_empty() {
                buckets.remove(&start);
            }
            rows.push((unit, row));
            reach = end.saturating_add(IGV_ROW_SPACING_BASES);
        }
        row += 1;
    }
    rows
}

fn build_connectors(
    candidates: &[Candidate<'_>],
    units: &[RowUnit],
    rows_by_unit: &[u32],
) -> Vec<OraclePairConnector> {
    let mut connectors = Vec::new();
    for (unit_index, unit) in units.iter().enumerate().filter(|(_, unit)| unit.paired) {
        let mut members = unit.members.clone();
        members.sort_unstable_by_key(|member| {
            let record = &candidates[*member];
            (record.start, record.end, record.handle)
        });
        if members.len() > 1 {
            for pair in members.windows(2) {
                let left = &candidates[pair[0]];
                let right = &candidates[pair[1]];
                if left.end >= right.start {
                    continue;
                }
                connectors.push(OraclePairConnector {
                    template: template_id(left.read_name).get(),
                    left: left.handle,
                    right: Some(right.handle),
                    row: rows_by_unit[unit_index],
                    start: left.end,
                    end: right.start,
                });
            }
            continue;
        }
        let Some(member) = members.first().copied() else {
            continue;
        };
        let record = &candidates[member];
        if record.flags.is_mate_unmapped() || record.mate_contig != Some(record.contig) {
            continue;
        }
        let Some(mate_start) = record.mate_start else {
            continue;
        };
        let (start, end) = if mate_start >= record.end {
            (record.end, mate_start)
        } else if mate_start.saturating_add(1) <= record.start {
            (mate_start.saturating_add(1), record.start)
        } else {
            continue;
        };
        if start < end {
            connectors.push(OraclePairConnector {
                template: template_id(record.read_name).get(),
                left: record.handle,
                right: None,
                row: rows_by_unit[unit_index],
                start,
                end,
            });
        }
    }
    connectors.sort_unstable_by_key(|connector| {
        (
            connector.row,
            connector.start,
            connector.end,
            connector.template,
            connector.left,
        )
    });
    connectors
}

const fn empty_extent() -> OracleRowExtent {
    OracleRowExtent {
        minimum_start: u64::MAX,
        maximum_end: 0,
        record_count: 0,
    }
}

fn update_extent(extent: &mut OracleRowExtent, unit: &RowUnit) -> Result<(), RowOracleError> {
    extent.minimum_start = extent.minimum_start.min(unit.start);
    extent.maximum_end = extent.maximum_end.max(unit.end);
    extent.record_count = extent
        .record_count
        .checked_add(u32::try_from(unit.members.len()).map_err(|_| RowOracleError::IndexOverflow)?)
        .ok_or(RowOracleError::IndexOverflow)?;
    Ok(())
}

fn alignment_base_sort_key(
    record_start: u64,
    record_end: u64,
    cigar: &[CigarOp],
    sequence: Option<SequenceView<'_>>,
    target: Option<u64>,
) -> (u8, u8) {
    let Some(target) = target else {
        return (7, 0);
    };
    if target < record_start || target >= record_end {
        return (7, 0);
    }
    let mut reference_position = record_start;
    let mut read_position = 0_usize;
    for operation in cigar {
        let length = operation.len as usize;
        match operation.kind {
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                let reference_end = reference_position.saturating_add(u64::from(operation.len));
                if (reference_position..reference_end).contains(&target) {
                    let offset = usize::try_from(target - reference_position).unwrap_or(usize::MAX);
                    let index = read_position.saturating_add(offset);
                    let base = match sequence {
                        Some(SequenceView::Present { bases, .. }) => bases
                            .get(index)
                            .copied()
                            .map(|base| base.to_ascii_uppercase()),
                        Some(SequenceView::Missing | SequenceView::NotLoaded) | None => None,
                    };
                    return base.map_or((6, 0), |base| match base {
                        b'A' => (0, base),
                        b'C' => (1, base),
                        b'G' => (2, base),
                        b'T' | b'U' => (3, base),
                        b'N' => (4, base),
                        other => (5, other),
                    });
                }
                read_position = read_position.saturating_add(length);
                reference_position = reference_end;
            }
            CigarOpKind::Insertion | CigarOpKind::SoftClip => {
                read_position = read_position.saturating_add(length);
            }
            CigarOpKind::Deletion => {
                let end = reference_position.saturating_add(u64::from(operation.len));
                if (reference_position..end).contains(&target) {
                    return (5, b'-');
                }
                reference_position = end;
            }
            CigarOpKind::ReferenceSkip => {
                let end = reference_position.saturating_add(u64::from(operation.len));
                if (reference_position..end).contains(&target) {
                    return (5, b'~');
                }
                reference_position = end;
            }
            CigarOpKind::HardClip | CigarOpKind::Padding => {}
        }
    }
    (7, 0)
}

const fn alignment_base_group_label(key: (u8, u8)) -> &'static str {
    match key {
        (0, _) => "A",
        (1, _) => "C",
        (2, _) => "G",
        (3, _) => "T",
        (4, _) => "N",
        (5, b'-') => "Deletion",
        (5, b'~') => "Reference skip",
        (5, _) => "Other base",
        (6, _) => "Sequence unavailable",
        _ => "Does not overlap position",
    }
}

fn alignment_insertion_group_label(
    record_start: u64,
    cigar: &[CigarOp],
    target: Option<u64>,
) -> String {
    let Some(target) = target else {
        return "No position anchor".to_owned();
    };
    let mut reference_position = record_start;
    for operation in cigar {
        match operation.kind {
            CigarOpKind::Insertion if reference_position == target => {
                return format!("Insertion {} bp", operation.len);
            }
            CigarOpKind::Match
            | CigarOpKind::SequenceMatch
            | CigarOpKind::SequenceMismatch
            | CigarOpKind::Deletion
            | CigarOpKind::ReferenceSkip => {
                reference_position = reference_position.saturating_add(u64::from(operation.len));
            }
            CigarOpKind::Insertion
            | CigarOpKind::SoftClip
            | CigarOpKind::HardClip
            | CigarOpKind::Padding => {}
        }
    }
    "No insertion".to_owned()
}

fn aligned_length(cigar: &[CigarOp]) -> u64 {
    cigar.iter().fold(0_u64, |length, operation| {
        if matches!(
            operation.kind,
            CigarOpKind::Match
                | CigarOpKind::Insertion
                | CigarOpKind::SequenceMatch
                | CigarOpKind::SequenceMismatch
        ) {
            length.saturating_add(u64::from(operation.len))
        } else {
            length
        }
    })
}

fn left_clip(cigar: &[CigarOp]) -> u32 {
    cigar
        .first()
        .filter(|operation| {
            matches!(
                operation.kind,
                CigarOpKind::SoftClip | CigarOpKind::HardClip
            )
        })
        .map_or(0, |operation| operation.len)
}

fn right_clip(cigar: &[CigarOp]) -> u32 {
    cigar
        .last()
        .filter(|operation| {
            matches!(
                operation.kind,
                CigarOpKind::SoftClip | CigarOpKind::HardClip
            )
        })
        .map_or(0, |operation| operation.len)
}

fn first_of_pair_reverse(flags: AlignmentFlags) -> Option<bool> {
    if flags.is_first_in_template() {
        Some(flags.is_reverse())
    } else if flags.is_last_in_template() {
        Some(flags.is_mate_reverse())
    } else {
        None
    }
}

const fn orientation_rank(value: PairOrientation) -> u8 {
    match value {
        PairOrientation::Inward => 0,
        PairOrientation::Outward => 1,
        PairOrientation::SameStrand => 2,
        PairOrientation::Unknown => 3,
    }
}

const fn orientation_label(value: PairOrientation) -> &'static str {
    match value {
        PairOrientation::Inward => "Inward",
        PairOrientation::Outward => "Outward",
        PairOrientation::SameStrand => "Same strand",
        PairOrientation::Unknown => "Unknown",
    }
}

const fn classification_rank(value: PairClassification) -> u8 {
    match value {
        PairClassification::Proper => 0,
        PairClassification::Concordant => 1,
        PairClassification::DiscordantTemplateLengthShort => 2,
        PairClassification::DiscordantTemplateLengthLong => 3,
        PairClassification::DiscordantOrientation => 4,
        PairClassification::InterContig => 5,
        PairClassification::MateUnmapped => 6,
        PairClassification::MateMissing => 7,
        PairClassification::ReadUnmapped => 8,
        PairClassification::Unpaired => 9,
    }
}

const fn read_order_rank(value: ReadOrder) -> u8 {
    match value {
        ReadOrder::First => 0,
        ReadOrder::Last => 1,
        ReadOrder::Unknown => 2,
        ReadOrder::Ambiguous => 3,
    }
}

const fn read_order_label(value: ReadOrder) -> &'static str {
    match value {
        ReadOrder::First => "First",
        ReadOrder::Last => "Last",
        ReadOrder::Unknown => "Unknown",
        ReadOrder::Ambiguous => "Ambiguous",
    }
}

#[derive(Debug, Error)]
pub enum RowOracleError {
    #[error(transparent)]
    Evidence(#[from] EvidenceSelectionError),
    #[error(transparent)]
    PackedRecord(#[from] rgv_model::PackedRecordError),
    #[error("row layout mode requires retained sequence payload")]
    SequencePayloadRequired,
    #[error("row layout mode requires retained auxiliary tag {0:?}")]
    AuxiliaryPayloadRequired([u8; 2]),
    #[error("row oracle encountered an invalid evidence record")]
    InvalidEvidenceRecord,
    #[error("row oracle index capacity was exceeded")]
    IndexOverflow,
}

#[cfg(test)]
mod igv_packing_tests {
    use super::{RowUnit, igv_rows};

    fn unit(order: usize, start: u64, end: u64) -> RowUnit {
        RowUnit {
            representative: order,
            members: vec![order],
            start,
            end,
            paired: false,
        }
    }

    /// The rows of `reads` (start, end; in the source's order) by IGV's packing.
    fn igv_row_of(reads: &[(u64, u64)]) -> Vec<u32> {
        let units = reads
            .iter()
            .enumerate()
            .map(|(order, (start, end))| unit(order, *start, *end))
            .collect::<Vec<_>>();
        let group = (0..units.len()).collect::<Vec<_>>();
        let mut rows = vec![u32::MAX; units.len()];
        for (unit, row) in igv_rows(&units, &group, |unit| unit) {
            rows[unit] = row;
        }
        rows
    }

    #[test]
    fn igv_packing_fills_each_row_from_the_left_longest_first_two_bases_apart() {
        // Traced by hand through AlignmentPacker.packDense.
        //   A 0-100, B 0-150, C 50-120, D 152-200, E 102-160, F 160-210
        // Row 0: of the two starting at 0, B reaches furthest; then the first start at or
        //        after 152 is D. Row 1: A, then the first at or after 102 is E; F starts at
        //        160, under E's end plus two. Row 2: C, then F.
        assert_eq!(
            igv_row_of(&[
                (0, 100),
                (0, 150),
                (50, 120),
                (152, 200),
                (102, 160),
                (160, 210)
            ]),
            [1, 0, 2, 0, 1, 2]
        );
        // A read one base short of the spacing waits for the next row; two bases on fits.
        assert_eq!(igv_row_of(&[(0, 100), (101, 150)]), [0, 1]);
        assert_eq!(igv_row_of(&[(0, 100), (102, 150)]), [0, 0]);
    }

    #[test]
    fn igv_packing_breaks_ties_as_javas_priority_queue_does() {
        // Three reads with one start and one end leave java.util.PriorityQueue first, third,
        // second: polling moves the last entry to the root, and an equal child does not
        // displace it.
        assert_eq!(igv_row_of(&[(10, 60), (10, 60), (10, 60)]), [0, 2, 1]);
        // Five: first, fifth, fourth, third, second.
        assert_eq!(
            igv_row_of(&[(10, 60), (10, 60), (10, 60), (10, 60), (10, 60)]),
            [0, 4, 3, 2, 1]
        );
    }
}
