use std::{collections::BTreeSet, num::NonZeroUsize, sync::Arc};

use rgv_core::{
    AlignmentColorMode, AlignmentGroupMode, AlignmentOrderDirection, AlignmentSortMode,
    BisulfiteContext, ModifiedBaseColorMode, OverlappingMatePolicy, ReadBaseDisplayMode,
    ReadStackingMode, SbxSimplexTailMode, SmrtKineticsMode, UltimaQualityMode,
};
use rgv_model::{ModificationCode, TemplateLengthBounds};

use crate::fingerprint::StableHasher;
use crate::{AnnotationRevision, ContractFingerprint, ReferenceRevision, RevisionFingerprint};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum CapabilityRequirement {
    #[default]
    NotRequired,
    Required,
}

impl CapabilityRequirement {
    #[must_use]
    pub const fn is_satisfied_by(self, available: Self) -> bool {
        matches!(self, Self::NotRequired) || matches!(available, Self::Required)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordContract {
    filter: ContractFingerprint,
    include_secondary: bool,
    include_supplementary: bool,
}

impl RecordContract {
    #[must_use]
    pub const fn new(
        filter: ContractFingerprint,
        include_secondary: bool,
        include_supplementary: bool,
    ) -> Self {
        Self {
            filter,
            include_secondary,
            include_supplementary,
        }
    }

    #[must_use]
    pub const fn filter(self) -> ContractFingerprint {
        self.filter
    }

    #[must_use]
    pub fn fingerprint(&self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(&self.filter.get().to_le_bytes());
        hash.write(&[
            u8::from(self.include_secondary),
            u8::from(self.include_supplementary),
        ]);
        hash.finish()
    }
}

/// Which reads a payload contract speaks for.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum PayloadScope {
    /// Every read of the block holds what the contract names.
    #[default]
    EveryRead,
    /// Only the reads that may be drawn hold it; the rest hold their placement and a few
    /// light tags. A block that holds it for every read serves this too.
    DrawnReads(Arc<DrawnReadsRule>),
}

/// Which reads keep their payload under [`PayloadScope::DrawnReads`]: those that sampling by
/// this window and limit could draw, a read sought by name, and any read carrying
/// base-modification tags (so that modification counts never meet a read let go).
///
/// Sampling chooses among the reads that pass the view's filter, so the loader must rank the
/// same reads: the rule carries that filter, which is judged from placement alone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DrawnReadsRule {
    pub window_bases: std::num::NonZeroU32,
    pub maximum_reads: std::num::NonZeroU32,
    pub sought_template: Option<u64>,
    pub view_filter: crate::AlignmentViewFilterContract,
    /// Per-base counts the load takes from every read before letting its bases go, so that
    /// the counts need no read held afterwards.
    pub allele_tally: Option<AlleleTallySpec>,
    /// Sampling keeps templates whole (reads are drawn as pairs, or linked): a read follows
    /// the decision made for its template where that was first met. The loader follows the
    /// same rule, so a drawn pair holds the payload of both mates.
    pub keep_templates_whole: bool,
    /// Tags every read keeps, drawn or not, beyond the loader's own few: those the view's
    /// filters read, so that a filter can still be judged over every read. Sorted, no repeats.
    pub kept_tags: Arc<[[u8; 2]]>,
}

impl DrawnReadsRule {
    /// Whether a load under this rule must read its whole stretch in one pass, skipping no
    /// block already held: it counts or decides across reads, which pieces cannot make up.
    #[must_use]
    pub const fn needs_one_pass(&self) -> bool {
        self.allele_tally.is_some() || self.keep_templates_whole
    }
}

/// The per-base counts a load takes as its reads go by: for which tiles, and by which rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlleleTallySpec {
    /// Width of the summary tiles the counts are filed by.
    pub tile_bases: std::num::NonZeroU64,
    pub contig_length: u64,
    pub contract: AlleleSummaryContract,
    /// What the summary cache files a tile under for the view's filter: the fingerprint an
    /// evidence root derived by that filter reports, zero for a view without one.
    pub view_filter: ContractFingerprint,
}

impl PayloadScope {
    #[must_use]
    pub const fn is_drawn_reads(&self) -> bool {
        matches!(self, Self::DrawnReads(_))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayloadContract {
    sequence: CapabilityRequirement,
    qualities: CapabilityRequirement,
    all_auxiliary_tags: bool,
    auxiliary_tags: Arc<[[u8; 2]]>,
    decode_reference: Option<ReferenceRevision>,
    scope: PayloadScope,
}

impl PayloadContract {
    #[must_use]
    pub fn new(
        sequence: CapabilityRequirement,
        qualities: CapabilityRequirement,
        auxiliary_tags: impl IntoIterator<Item = [u8; 2]>,
        decode_reference: Option<ReferenceRevision>,
    ) -> Self {
        let tags = auxiliary_tags.into_iter().collect::<BTreeSet<_>>();
        Self {
            sequence,
            qualities,
            all_auxiliary_tags: false,
            auxiliary_tags: tags.into_iter().collect::<Vec<_>>().into(),
            decode_reference,
            scope: PayloadScope::EveryRead,
        }
    }

    /// Requests lossless retention of every auxiliary field rather than a finite tag subset.
    /// This is required by full-record export and cannot be silently satisfied by a tag-filtered
    /// sidecar.
    #[must_use]
    pub fn new_all_auxiliary(
        sequence: CapabilityRequirement,
        qualities: CapabilityRequirement,
        decode_reference: Option<ReferenceRevision>,
    ) -> Self {
        Self {
            sequence,
            qualities,
            all_auxiliary_tags: true,
            auxiliary_tags: Arc::from([]),
            decode_reference,
            scope: PayloadScope::EveryRead,
        }
    }

    /// The same contract speaking for `scope`.
    #[must_use]
    pub fn with_scope(mut self, scope: PayloadScope) -> Self {
        self.scope = scope;
        self
    }

    #[must_use]
    pub const fn scope(&self) -> &PayloadScope {
        &self.scope
    }

    #[must_use]
    pub fn satisfies(&self, required: &Self) -> bool {
        required.sequence.is_satisfied_by(self.sequence)
            && required.qualities.is_satisfied_by(self.qualities)
            && (!required.all_auxiliary_tags || self.all_auxiliary_tags)
            && (self.all_auxiliary_tags
                || required
                    .auxiliary_tags
                    .iter()
                    .all(|tag| self.auxiliary_tags.binary_search(tag).is_ok()))
            && (required.decode_reference.is_none()
                || required.decode_reference == self.decode_reference)
            // What is held for every read serves a need for the drawn ones, never the reverse.
            && match (&self.scope, &required.scope) {
                (PayloadScope::EveryRead, _) => true,
                (PayloadScope::DrawnReads(_), PayloadScope::EveryRead) => false,
                // A load that also took per-base counts serves a need for none.
                (PayloadScope::DrawnReads(held), PayloadScope::DrawnReads(required)) => {
                    held == required
                        || (required.allele_tally.is_none()
                            && DrawnReadsRule {
                                allele_tally: None,
                                ..(**held).clone()
                            } == **required)
                }
            }
    }

    /// Whether a load under this contract must read its whole stretch in one pass.
    #[must_use]
    pub fn needs_one_pass(&self) -> bool {
        match &self.scope {
            PayloadScope::DrawnReads(rule) => rule.needs_one_pass(),
            PayloadScope::EveryRead => false,
        }
    }

    /// The per-base counts a load under this contract takes as its reads go by, if any.
    #[must_use]
    pub fn allele_tally(&self) -> Option<AlleleTallySpec> {
        match &self.scope {
            PayloadScope::DrawnReads(rule) => rule.allele_tally,
            PayloadScope::EveryRead => None,
        }
    }

    #[must_use]
    pub fn auxiliary_tags(&self) -> &[[u8; 2]] {
        &self.auxiliary_tags
    }

    #[must_use]
    pub const fn all_auxiliary_tags(&self) -> bool {
        self.all_auxiliary_tags
    }

    #[must_use]
    pub const fn sequence(&self) -> CapabilityRequirement {
        self.sequence
    }

    #[must_use]
    pub const fn qualities(&self) -> CapabilityRequirement {
        self.qualities
    }

    #[must_use]
    pub const fn decode_reference(&self) -> Option<ReferenceRevision> {
        self.decode_reference
    }

    #[must_use]
    pub fn fingerprint(&self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(&[
            self.sequence as u8,
            self.qualities as u8,
            u8::from(self.all_auxiliary_tags),
        ]);
        for tag in self.auxiliary_tags.iter() {
            hash.write(tag);
        }
        hash.write(&[0xff]);
        if let Some(reference) = self.decode_reference {
            hash.write(&reference.fingerprint().high().to_le_bytes());
            hash.write(&reference.fingerprint().low().to_le_bytes());
        }
        // Written only for the narrower scope, so every existing fingerprint is unchanged.
        if let PayloadScope::DrawnReads(rule) = &self.scope {
            hash.write(&[0xfe]);
            hash.write(&rule.window_bases.get().to_le_bytes());
            hash.write(&rule.maximum_reads.get().to_le_bytes());
            hash.write(&rule.sought_template.unwrap_or(u64::MAX).to_le_bytes());
            hash.write(&rule.view_filter.fingerprint().get().to_le_bytes());
            if rule.keep_templates_whole {
                hash.write(&[0xfc]);
            }
            if !rule.kept_tags.is_empty() {
                hash.write(&[0xfb]);
                for tag in rule.kept_tags.iter() {
                    hash.write(tag);
                }
            }
            if let Some(tally) = rule.allele_tally {
                hash.write(&[0xfd]);
                hash.write(&tally.tile_bases.get().to_le_bytes());
                hash.write(&tally.contig_length.to_le_bytes());
                hash.write(&tally.contract.fingerprint().get().to_le_bytes());
                hash.write(&tally.view_filter.get().to_le_bytes());
            }
        }
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum AlleleSummaryDetail {
    #[default]
    None,
    Counts,
    QualityWeighted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SummaryContract {
    pub overlapping_mate_policy: OverlappingMatePolicy,
    pub minimum_base_quality: u8,
    pub minimum_junction_flank: u32,
    pub allele_detail: AlleleSummaryDetail,
    pub collect_modifications: bool,
}

impl SummaryContract {
    #[must_use]
    pub const fn depth(self) -> DepthSummaryContract {
        DepthSummaryContract {
            overlapping_mate_policy: self.overlapping_mate_policy,
        }
    }

    #[must_use]
    pub const fn alleles(self) -> AlleleSummaryContract {
        AlleleSummaryContract {
            overlapping_mate_policy: self.overlapping_mate_policy,
            minimum_base_quality: self.minimum_base_quality,
            detail: self.allele_detail,
        }
    }

    #[must_use]
    pub const fn junctions(self) -> JunctionSummaryContract {
        JunctionSummaryContract {
            minimum_flank: self.minimum_junction_flank,
        }
    }

    #[must_use]
    pub const fn pairs(self) -> PairSummaryContract {
        PairSummaryContract
    }

    #[must_use]
    pub const fn filters(self) -> FilterSummaryContract {
        FilterSummaryContract
    }

    #[must_use]
    pub const fn modifications(self) -> Option<ModificationSummaryContract> {
        if self.collect_modifications {
            Some(ModificationSummaryContract)
        } else {
            None
        }
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(&[
            match self.overlapping_mate_policy {
                OverlappingMatePolicy::CountOnce => 0,
                OverlappingMatePolicy::CountBoth => 1,
            },
            self.minimum_base_quality,
            self.allele_detail as u8,
            u8::from(self.collect_modifications),
        ]);
        hash.write(&self.minimum_junction_flank.to_le_bytes());
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlleleSummaryContract {
    overlapping_mate_policy: OverlappingMatePolicy,
    minimum_base_quality: u8,
    detail: AlleleSummaryDetail,
}

impl AlleleSummaryContract {
    #[must_use]
    pub const fn new(
        overlapping_mate_policy: OverlappingMatePolicy,
        minimum_base_quality: u8,
        detail: AlleleSummaryDetail,
    ) -> Self {
        Self {
            overlapping_mate_policy,
            minimum_base_quality,
            detail,
        }
    }

    #[must_use]
    pub const fn overlapping_mate_policy(self) -> OverlappingMatePolicy {
        self.overlapping_mate_policy
    }

    #[must_use]
    pub const fn minimum_base_quality(self) -> u8 {
        self.minimum_base_quality
    }

    #[must_use]
    pub const fn detail(self) -> AlleleSummaryDetail {
        self.detail
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-allele-summary\0");
        hash.write(&[
            match self.overlapping_mate_policy {
                OverlappingMatePolicy::CountOnce => 0,
                OverlappingMatePolicy::CountBoth => 1,
            },
            self.minimum_base_quality,
            self.detail as u8,
        ]);
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct JunctionSummaryContract {
    minimum_flank: u32,
}

impl JunctionSummaryContract {
    #[must_use]
    pub const fn new(minimum_flank: u32) -> Self {
        Self { minimum_flank }
    }

    #[must_use]
    pub const fn minimum_flank(self) -> u32 {
        self.minimum_flank
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-junction-summary\0");
        hash.write(&self.minimum_flank.to_le_bytes());
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct PairSummaryContract;

impl PairSummaryContract {
    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-pair-summary\0");
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct FilterSummaryContract;

impl FilterSummaryContract {
    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-filter-summary\0");
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct ModificationSummaryContract;

impl ModificationSummaryContract {
    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-modification-summary\0");
        hash.finish()
    }
}

/// Contract for exact aligned-base depth, independently invalidated from alleles, junctions, and
/// modifications.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DepthSummaryContract {
    overlapping_mate_policy: OverlappingMatePolicy,
}

impl DepthSummaryContract {
    #[must_use]
    pub const fn new(overlapping_mate_policy: OverlappingMatePolicy) -> Self {
        Self {
            overlapping_mate_policy,
        }
    }

    #[must_use]
    pub const fn overlapping_mate_policy(self) -> OverlappingMatePolicy {
        self.overlapping_mate_policy
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"exact-depth-summary\0");
        hash.write(&[match self.overlapping_mate_policy {
            OverlappingMatePolicy::CountOnce => 0,
            OverlappingMatePolicy::CountBoth => 1,
        }]);
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayoutContract {
    pub stacking: ReadStackingMode,
    /// Under [`ReadStackingMode::Igv`], the stretch (0-based, half-open) IGV would have
    /// loaded: only reads overlapping it are packed, as only they are in IGV's list. `None`
    /// packs every read of the interval.
    pub igv_interval: Option<(u64, u64)>,
    /// Give every read (or pair, when viewed as pairs) a row of its own instead of packing
    /// reads end to end.
    pub one_per_row: bool,
    /// Which reads are joined on one row.
    pub linking: rgv_core::ReadLinking,
    pub grouping: AlignmentGroupMode,
    pub group_order: AlignmentOrderDirection,
    pub sorting: AlignmentSortMode,
    pub sort_order: AlignmentOrderDirection,
    pub sort_anchor: Option<u64>,
    pub view_as_pairs: bool,
    pub pair_length_bounds: TemplateLengthBounds,
    /// Stable template hash explicitly promoted to the top of its group. Promotion is a layout
    /// decision; hover and ordinary selection remain camera overlays and never rekey rows.
    pub promoted_template: Option<u64>,
    /// Stable template hash of a read the user asked for by name (a mate gone to, a read found,
    /// a piece of a split read). Sampling always gives it a row: a read asked for is drawn,
    /// however deep the place it lies in.
    pub sought_template: Option<u64>,
    /// Which eligible reads receive rows; never affects evidence or exact summaries.
    pub sampling: crate::ReadSampling,
    /// The set of marked read names a grouping by marked reads uses, by the fingerprint
    /// [`crate::intern_name_set`] gave it; `None` under any other grouping.
    pub marked_names: Option<ContractFingerprint>,
}

impl LayoutContract {
    /// Whether rows are packed in units of several reads (mates, or linked reads) instead of
    /// read by read. Such layouts are rebuilt whole when the evidence grows.
    #[must_use]
    pub const fn joins_reads(self) -> bool {
        self.view_as_pairs || !matches!(self.linking, rgv_core::ReadLinking::None)
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(&[match self.stacking {
            ReadStackingMode::Stable => 0,
            ReadStackingMode::Compact => 1,
            ReadStackingMode::Igv => 2,
        }]);
        if let Some((start, end)) = self.igv_interval {
            hash.write(&[1]);
            hash.write(&start.to_le_bytes());
            hash.write(&end.to_le_bytes());
        } else {
            hash.write(&[0]);
        }
        write_group_mode(&mut hash, self.grouping);
        hash.write(
            &self
                .marked_names
                .map_or(0, ContractFingerprint::get)
                .to_le_bytes(),
        );
        hash.write(&[match self.group_order {
            AlignmentOrderDirection::Natural => 0,
            AlignmentOrderDirection::Reverse => 1,
        }]);
        write_sort_mode(&mut hash, self.sorting);
        hash.write(&[match self.sort_order {
            AlignmentOrderDirection::Natural => 0,
            AlignmentOrderDirection::Reverse => 1,
        }]);
        hash.write(&self.sort_anchor.unwrap_or(u64::MAX).to_le_bytes());
        hash.write(&[u8::from(self.view_as_pairs)]);
        hash.write(
            &self
                .pair_length_bounds
                .minimum
                .unwrap_or(u64::MAX)
                .to_le_bytes(),
        );
        hash.write(
            &self
                .pair_length_bounds
                .maximum
                .unwrap_or(u64::MAX)
                .to_le_bytes(),
        );
        hash.write(&self.promoted_template.unwrap_or(u64::MAX).to_le_bytes());
        // Written only when set, so every layout without a sought read keeps its fingerprint.
        if let Some(sought) = self.sought_template {
            hash.write(&[0xfd]);
            hash.write(&sought.to_le_bytes());
        }
        // No linking adds nothing, preserving every fingerprint issued before the option.
        match self.linking {
            rgv_core::ReadLinking::None => {}
            rgv_core::ReadLinking::ReadName => hash.write(b"link-read-name"),
            rgv_core::ReadLinking::Tag(tag) => {
                hash.write(b"link-tag");
                hash.write(&tag);
            }
        }
        // Packed rows add nothing, preserving every fingerprint issued before the option.
        if self.one_per_row {
            hash.write(b"one-per-row");
        }
        // Complete sampling adds nothing, preserving every fingerprint issued before sampling.
        if self.sampling.is_downsampled() {
            self.sampling.write_fingerprint(&mut hash);
        }
        hash.finish()
    }
}

fn write_group_mode(hash: &mut StableHasher, mode: AlignmentGroupMode) {
    let (kind, tag) = match mode {
        AlignmentGroupMode::None => (0, None),
        AlignmentGroupMode::Strand => (1, None),
        AlignmentGroupMode::ReadGroup => (2, None),
        AlignmentGroupMode::Haplotype => (3, None),
        AlignmentGroupMode::Chimeric => (4, None),
        AlignmentGroupMode::Supplementary => (5, None),
        AlignmentGroupMode::LeftClip => (6, None),
        AlignmentGroupMode::RightClip => (7, None),
        AlignmentGroupMode::PairOrientation => (8, None),
        AlignmentGroupMode::UnexpectedPair => (9, None),
        AlignmentGroupMode::MateContig => (10, None),
        AlignmentGroupMode::ReadOrder => (11, None),
        AlignmentGroupMode::FirstOfPairStrand => (12, None),
        AlignmentGroupMode::Base => (13, None),
        AlignmentGroupMode::Insertion => (14, None),
        AlignmentGroupMode::Tag(tag) => (15, Some(tag)),
        AlignmentGroupMode::Sample => (16, None),
        AlignmentGroupMode::Library => (17, None),
        AlignmentGroupMode::Movie => (18, None),
        AlignmentGroupMode::Zmw => (19, None),
        AlignmentGroupMode::MappingQuality => (20, None),
        AlignmentGroupMode::Duplicate => (21, None),
        AlignmentGroupMode::Linked => (22, None),
        AlignmentGroupMode::MolecularAnnotation => (23, None),
        AlignmentGroupMode::ReferenceConcordance => (24, None),
        AlignmentGroupMode::Marked => (25, None),
    };
    hash.write(&[kind]);
    if let Some(tag) = tag {
        hash.write(&tag);
    }
}

fn write_sort_mode(hash: &mut StableHasher, mode: AlignmentSortMode) {
    let (kind, tag) = match mode {
        AlignmentSortMode::Start => (0, None),
        AlignmentSortMode::Strand => (1, None),
        AlignmentSortMode::FirstOfPairStrand => (2, None),
        AlignmentSortMode::MappingQuality => (3, None),
        AlignmentSortMode::ReadName => (4, None),
        AlignmentSortMode::ReadGroup => (5, None),
        AlignmentSortMode::Haplotype => (6, None),
        AlignmentSortMode::AlignedLength => (7, None),
        AlignmentSortMode::LeftClip => (8, None),
        AlignmentSortMode::RightClip => (9, None),
        AlignmentSortMode::TemplateLength => (10, None),
        AlignmentSortMode::PairOrientation => (11, None),
        AlignmentSortMode::MateContig => (12, None),
        AlignmentSortMode::PairStatus => (13, None),
        AlignmentSortMode::ReadOrder => (14, None),
        AlignmentSortMode::Base => (15, None),
        AlignmentSortMode::Tag(tag) => (16, Some(tag)),
        AlignmentSortMode::Sample => (17, None),
        AlignmentSortMode::Library => (18, None),
        AlignmentSortMode::Supplementary => (19, None),
        AlignmentSortMode::MolecularAnnotation => (20, None),
    };
    hash.write(&[kind]);
    if let Some(tag) = tag {
        hash.write(&tag);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum GeometryLod {
    Overview = 0,
    /// A pixel covers [`REGION_BASES_PER_PIXEL`] bases or more. Reads keep their extent, their
    /// clips and every insertion, deletion and skip wide enough to see, and nothing narrower:
    /// an indel under that many bases is less than a pixel at every zoom this level serves.
    /// Coverage is drawn in bins narrower than a pixel. Its number follows the others so that
    /// their page identities are unchanged; the derived ordering follows the numbers and means
    /// nothing, and nothing compares levels by it.
    Region = 4,
    Span = 1,
    #[default]
    Read = 2,
    Base = 3,
}

/// From this many bases per pixel, reads are drawn at [`GeometryLod::Region`].
pub const REGION_BASES_PER_PIXEL: u32 = 100;

/// The width of one coverage bin at [`GeometryLod::Region`]: narrower than a pixel there.
pub const REGION_DEPTH_BIN_BASES: u32 = 64;
const _: () = assert!(REGION_DEPTH_BIN_BASES < REGION_BASES_PER_PIXEL);

impl GeometryLod {
    /// The smallest insertion or deletion this level draws, given the user's own setting.
    #[must_use]
    pub const fn minimum_indel_size(self, configured: u32) -> u32 {
        match self {
            Self::Region if configured < REGION_BASES_PER_PIXEL => REGION_BASES_PER_PIXEL,
            _ => configured,
        }
    }

    /// Whether reads at this level carry a mark for each base that differs from the reference,
    /// beyond base detail, which draws its bases one by one. Every level which draws a read's
    /// own shape does; the overview draws a bar per read and nothing on it.
    #[must_use]
    pub const fn draws_mismatch_marks(self) -> bool {
        matches!(self, Self::Region | Self::Span | Self::Read)
    }

    /// Whether read geometry at this level is built from the reference sequence.
    #[must_use]
    pub const fn reads_reference(self) -> bool {
        matches!(self, Self::Base) || self.draws_mismatch_marks()
    }

    /// The width of the bins coverage is drawn in: one base, except at [`Self::Region`].
    #[must_use]
    pub const fn depth_bin_bases(self) -> u32 {
        match self {
            Self::Region => REGION_DEPTH_BIN_BASES,
            _ => 1,
        }
    }
}

/// Independently cached read-page families. Interaction overlays are live handle state and are
/// therefore deliberately absent from immutable page identities.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum AlignmentPageFamily {
    ReadGeometry,
    SpecialistOverlay,
    Labels,
}

pub const MAXIMUM_HIDDEN_MODIFICATION_CODES: usize = 8;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AlignmentReadLabelMode {
    #[default]
    Hidden,
    ReadName,
    Tag([u8; 2]),
}

/// Complete semantic styling contract for read pages. It deliberately excludes camera state,
/// hover, selection, and selected-chain overlays so interaction cannot invalidate immutable base
/// geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlignmentStyleContract {
    pub color_mode: AlignmentColorMode,
    pub base_display: ReadBaseDisplayMode,
    pub shade_bases_by_quality: bool,
    /// The base-quality range the shading runs over.
    pub base_quality_shading: rgv_core::BaseQualityShading,
    /// How mapping quality fades a read's body, whatever colours it.
    pub mapping_quality_display: rgv_core::MappingQualityDisplay,
    /// Outline reads whose mate is unmapped.
    pub flag_unmapped_mate: bool,
    pub minimum_indel_size: u32,
    /// Clips shorter than this are not marked: no cut edge, soft-clipped bases or length label.
    pub minimum_clip_size: u32,
    /// Draw soft-clipped bases beyond the cut edge at base-level detail.
    pub show_soft_clip_bases: bool,
    /// Quick consensus: draw a mismatch only where its position's alternate alleles reach the
    /// coverage lane's threshold. `None` draws every mismatch.
    pub quick_consensus: Option<crate::QuickConsensus>,
    pub minimum_event_label_size: u32,
    pub read_labels: AlignmentReadLabelMode,
    pub show_direction_terminals: bool,
    pub show_modified_bases: bool,
    pub minimum_modification_probability: u8,
    /// With colour by tag: the values a read is classed by, as the fingerprint
    /// [`crate::intern_name_set`] gave the list; `None` colours by the whole value.
    pub tag_value_list: Option<ContractFingerprint>,
    /// Draw cytosine modification calls only in a `CG` of the sequenced molecule.
    pub modification_cpg_only: bool,
    /// Draw modification calls in the half of the base their reference strand has.
    pub modification_strands: bool,
    pub modified_base_color_mode: ModifiedBaseColorMode,
    /// Draw bases whose likelier state is unmodified (blue). Off draws modified calls only.
    pub show_unmodified_calls: bool,
    pub hidden_modification_codes: [Option<ModificationCode>; MAXIMUM_HIDDEN_MODIFICATION_CODES],
}

impl Default for AlignmentStyleContract {
    fn default() -> Self {
        Self {
            color_mode: AlignmentColorMode::Strand,
            base_display: ReadBaseDisplayMode::Mismatches,
            shade_bases_by_quality: true,
            base_quality_shading: rgv_core::BaseQualityShading {
                minimum: 5,
                maximum: 20,
            },
            mapping_quality_display: rgv_core::MappingQualityDisplay::legacy(),
            flag_unmapped_mate: false,
            minimum_indel_size: 1,
            minimum_clip_size: 1,
            show_soft_clip_bases: true,
            quick_consensus: None,
            minimum_event_label_size: 1,
            read_labels: AlignmentReadLabelMode::Hidden,
            show_direction_terminals: true,
            show_modified_bases: true,
            minimum_modification_probability: 0,
            tag_value_list: None,
            modification_cpg_only: false,
            modification_strands: false,
            modified_base_color_mode: ModifiedBaseColorMode::ByType,
            show_unmodified_calls: false,
            hidden_modification_codes: [None; MAXIMUM_HIDDEN_MODIFICATION_CODES],
        }
    }
}

impl AlignmentStyleContract {
    /// The quick-consensus rule a page of this family and detail applies, if any: read geometry
    /// at base detail showing mismatches only. (Drawing every base shows mismatches as it shows
    /// matches, and there is nothing to filter.)
    #[must_use]
    pub fn quick_consensus_for(
        self,
        family: AlignmentPageFamily,
        lod: GeometryLod,
    ) -> Option<crate::QuickConsensus> {
        self.quick_consensus.filter(|_| {
            family == AlignmentPageFamily::ReadGeometry
                && lod == GeometryLod::Base
                && self.base_display == ReadBaseDisplayMode::Mismatches
        })
    }

    /// Whether a read with these flags and this mapping quality is drawn with an outline: its
    /// mate is unmapped and that is flagged, or its body is faint (see
    /// [`rgv_core::MappingQualityDisplay::outlines`]).
    #[must_use]
    pub const fn outlines(
        self,
        flags: rgv_model::AlignmentFlags,
        mapping_quality: Option<u8>,
    ) -> bool {
        self.flags_unmapped_mate_of(flags) || self.mapping_quality_display.outlines(mapping_quality)
    }

    /// Whether a read with these flags is outlined for its unmapped mate.
    #[must_use]
    pub const fn flags_unmapped_mate_of(self, flags: rgv_model::AlignmentFlags) -> bool {
        self.flag_unmapped_mate && flags.is_paired() && flags.is_mate_unmapped()
    }

    /// Whether the read stack draws unmodified calls: the 2-colour display, or the legacy
    /// modified-versus-unmodified colouring, which always drew them.
    #[must_use]
    pub fn draws_unmodified_calls(self) -> bool {
        self.show_unmodified_calls
            || self.modified_base_color_mode == ModifiedBaseColorMode::ModifiedVsUnmodified
    }

    /// Whether a specialist-overlay page at `lod` reads the reference for its modification
    /// cells: at base detail, with bases shown, a modification cell gives way to the mismatch
    /// cell the read geometry draws on the same base.
    #[must_use]
    pub fn modification_overlay_reads_reference(self, lod: GeometryLod) -> bool {
        lod == GeometryLod::Base
            && self.show_modified_bases
            && self.base_display != ReadBaseDisplayMode::Hidden
    }

    /// Whether a specialist-overlay page at `lod` reads the reference slice at all.
    /// Whether a specialist overlay page is drawn at `lod`. The per-base modes need read
    /// detail; Fiber-seq annotations span hundreds of bases, so they are also drawn one level
    /// further out, where reads are plain spans.
    #[must_use]
    pub fn specialist_overlay_at(self, lod: GeometryLod) -> bool {
        match lod {
            GeometryLod::Read | GeometryLod::Base => {
                self.show_modified_bases
                    || matches!(
                        self.color_mode,
                        AlignmentColorMode::Bisulfite(_)
                            | AlignmentColorMode::SmrtKinetics(_)
                            | AlignmentColorMode::Ultima(_)
                            | AlignmentColorMode::Sbx(_)
                            | AlignmentColorMode::MolecularAnnotations
                    )
            }
            GeometryLod::Span | GeometryLod::Region => {
                self.color_mode == AlignmentColorMode::MolecularAnnotations
            }
            GeometryLod::Overview => false,
        }
    }

    #[must_use]
    pub fn specialist_overlay_reads_reference(self, lod: GeometryLod) -> bool {
        (matches!(lod, GeometryLod::Read | GeometryLod::Base)
            && matches!(
                self.color_mode,
                AlignmentColorMode::Bisulfite(_) | AlignmentColorMode::Ultima(_)
            ))
            || self.modification_overlay_reads_reference(lod)
    }

    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"alignment-style-v1\0");
        write_color_mode(&mut hash, self.color_mode);
        hash.write(
            &self
                .tag_value_list
                .map_or(0, ContractFingerprint::get)
                .to_le_bytes(),
        );
        hash.write(&[
            match self.base_display {
                ReadBaseDisplayMode::Mismatches => 0,
                ReadBaseDisplayMode::All => 1,
                ReadBaseDisplayMode::Hidden => 2,
            },
            u8::from(self.shade_bases_by_quality),
            u8::from(self.show_direction_terminals),
            u8::from(self.show_modified_bases),
            u8::from(self.modification_cpg_only),
            u8::from(self.modification_strands),
            self.minimum_modification_probability,
            match self.modified_base_color_mode {
                ModifiedBaseColorMode::ByType => 0,
                ModifiedBaseColorMode::Mono => 1,
                ModifiedBaseColorMode::ModifiedVsUnmodified => 2,
            },
            u8::from(self.draws_unmodified_calls()),
        ]);
        hash.write(&self.minimum_indel_size.to_le_bytes());
        hash.write(&self.minimum_event_label_size.to_le_bytes());
        hash.write(&self.minimum_clip_size.to_le_bytes());
        hash.write(&[u8::from(self.show_soft_clip_bases)]);
        if let Some(rule) = self.quick_consensus {
            rule.write_fingerprint(&mut hash);
        }
        hash.write(&[
            u8::from(self.mapping_quality_display.flag_zero),
            match self.mapping_quality_display.shading {
                rgv_core::MappingQualityShading::None => 0,
                rgv_core::MappingQualityShading::High => 1,
                rgv_core::MappingQualityShading::Low => 2,
            },
            self.mapping_quality_display.low,
            self.mapping_quality_display.high,
            u8::from(self.flag_unmapped_mate),
            self.base_quality_shading.minimum,
            self.base_quality_shading.maximum,
        ]);
        match self.read_labels {
            AlignmentReadLabelMode::Hidden => hash.write(&[0]),
            AlignmentReadLabelMode::ReadName => hash.write(&[1]),
            AlignmentReadLabelMode::Tag(tag) => {
                hash.write(&[2]);
                hash.write(&tag);
            }
        }
        for code in self.hidden_modification_codes {
            match code {
                None => hash.write(&[0]),
                Some(ModificationCode::Letter(letter)) => hash.write(&[1, letter]),
                Some(ModificationCode::Chebi(identifier)) => {
                    hash.write(&[2]);
                    hash.write(&identifier.to_le_bytes());
                }
            }
        }
        hash.finish()
    }
}

fn write_color_mode(hash: &mut StableHasher, mode: AlignmentColorMode) {
    match mode {
        AlignmentColorMode::None => hash.write(&[0]),
        AlignmentColorMode::Strand => hash.write(&[1]),
        AlignmentColorMode::MappingQuality => hash.write(&[2]),
        AlignmentColorMode::ReadGroup => hash.write(&[3]),
        AlignmentColorMode::Haplotype => hash.write(&[4]),
        AlignmentColorMode::TemplateLength => hash.write(&[5]),
        AlignmentColorMode::PairOrientation => hash.write(&[6]),
        AlignmentColorMode::UnexpectedPair => hash.write(&[7]),
        AlignmentColorMode::MateContig => hash.write(&[8]),
        AlignmentColorMode::FirstOfPairStrand => hash.write(&[9]),
        AlignmentColorMode::Bisulfite(context) => {
            hash.write(&[10, bisulfite_context_code(context)]);
        }
        AlignmentColorMode::SmrtKinetics(mode) => {
            hash.write(&[11, smrt_mode_code(mode)]);
        }
        AlignmentColorMode::Ultima(options) => {
            hash.write(&[
                12,
                match options.quality_mode {
                    UltimaQualityMode::Directional => 0,
                    UltimaQualityMode::Minimum => 1,
                },
            ]);
            hash.write(
                &options
                    .maximum_homopolymer_length_override
                    .unwrap_or(u16::MAX)
                    .to_le_bytes(),
            );
        }
        AlignmentColorMode::Sbx(options) => hash.write(&[
            13,
            match options.simplex_tail_mode {
                SbxSimplexTailMode::Off => 0,
                SbxSimplexTailMode::Highlight => 1,
                SbxSimplexTailMode::Hide => 2,
            },
            options.discordant_quality_maximum,
            options.simplex_tail_quality_maximum,
            u8::from(options.grey_discordant_insertions),
        ]),
        AlignmentColorMode::Tag(tag) => {
            hash.write(&[14]);
            hash.write(&tag);
        }
        AlignmentColorMode::Sample => hash.write(&[15]),
        AlignmentColorMode::Library => hash.write(&[16]),
        AlignmentColorMode::ReadOrder => hash.write(&[17]),
        AlignmentColorMode::ReadName => hash.write(&[18]),
        AlignmentColorMode::Movie => hash.write(&[19]),
        AlignmentColorMode::Zmw => hash.write(&[20]),
        AlignmentColorMode::Split => hash.write(&[21]),
        AlignmentColorMode::RgbTag => hash.write(&[22]),
        AlignmentColorMode::MolecularAnnotations => hash.write(&[23]),
    }
}

const fn bisulfite_context_code(context: BisulfiteContext) -> u8 {
    match context {
        BisulfiteContext::Cg => 0,
        BisulfiteContext::Chg => 1,
        BisulfiteContext::Chh => 2,
        BisulfiteContext::Hcg => 3,
        BisulfiteContext::Gch => 4,
        BisulfiteContext::Wcg => 5,
        BisulfiteContext::NomeSeq => 6,
    }
}

const fn smrt_mode_code(mode: SmrtKineticsMode) -> u8 {
    match mode {
        SmrtKineticsMode::SubreadIpd => 0,
        SmrtKineticsMode::SubreadPulseWidth => 1,
        SmrtKineticsMode::CcsForwardIpd => 2,
        SmrtKineticsMode::CcsForwardPulseWidth => 3,
        SmrtKineticsMode::CcsReverseIpd => 4,
        SmrtKineticsMode::CcsReversePulseWidth => 5,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PresentationContract {
    pub geometry_lod: GeometryLod,
    pub style: AlignmentStyleContract,
    pub reference: Option<ReferenceRevision>,
    pub annotation: Option<AnnotationRevision>,
}

impl PresentationContract {
    #[must_use]
    pub fn fingerprint(self) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(&[self.geometry_lod as u8]);
        hash.write(&self.style.fingerprint().get().to_le_bytes());
        for revision in [
            self.reference.map(ReferenceRevision::fingerprint),
            self.annotation.map(AnnotationRevision::fingerprint),
        ] {
            if let Some(revision) = revision {
                hash.write(&[1]);
                hash.write(&revision.high().to_le_bytes());
                hash.write(&revision.low().to_le_bytes());
            } else {
                hash.write(&[0]);
            }
        }
        hash.finish()
    }

    /// Content fingerprint for one independently invalidated semantic page family.
    #[must_use]
    pub fn page_fingerprint(self, family: AlignmentPageFamily) -> ContractFingerprint {
        let mut hash = StableHasher::default();
        hash.write(b"alignment-page-contract-v1\0");
        hash.write(&[family as u8, self.geometry_lod as u8]);
        match family {
            AlignmentPageFamily::ReadGeometry => {
                write_color_mode(&mut hash, self.style.color_mode);
                hash.write(
                    &self
                        .style
                        .tag_value_list
                        .map_or(0, ContractFingerprint::get)
                        .to_le_bytes(),
                );
                hash.write(&[
                    match self.style.base_display {
                        ReadBaseDisplayMode::Mismatches => 0,
                        ReadBaseDisplayMode::All => 1,
                        ReadBaseDisplayMode::Hidden => 2,
                    },
                    u8::from(self.style.shade_bases_by_quality),
                    u8::from(self.style.show_direction_terminals),
                ]);
                hash.write(&self.style.minimum_indel_size.to_le_bytes());
                // Everything else read geometry is built from. A setting left out of this list
                // changes nothing on screen until the page is rebuilt for another reason.
                hash.write(&[
                    self.style.base_quality_shading.minimum,
                    self.style.base_quality_shading.maximum,
                    u8::from(self.style.mapping_quality_display.flag_zero),
                    match self.style.mapping_quality_display.shading {
                        rgv_core::MappingQualityShading::None => 0,
                        rgv_core::MappingQualityShading::High => 1,
                        rgv_core::MappingQualityShading::Low => 2,
                    },
                    self.style.mapping_quality_display.low,
                    self.style.mapping_quality_display.high,
                    u8::from(self.style.flag_unmapped_mate),
                    u8::from(self.style.show_soft_clip_bases),
                ]);
                hash.write(&self.style.minimum_clip_size.to_le_bytes());
                // Only base-level pages draw the mismatches quick consensus filters.
                if self.geometry_lod == GeometryLod::Base
                    && let Some(rule) = self.style.quick_consensus
                {
                    rule.write_fingerprint(&mut hash);
                }
                if self.geometry_lod.reads_reference() {
                    write_optional_revision(
                        &mut hash,
                        self.reference.map(ReferenceRevision::fingerprint),
                    );
                }
            }
            AlignmentPageFamily::SpecialistOverlay => {
                write_specialist_color_mode(&mut hash, self.style.color_mode);
                if self.style.color_mode == AlignmentColorMode::MolecularAnnotations {
                    // An annotation is cut where the read draws a deletion.
                    hash.write(&self.style.minimum_indel_size.to_le_bytes());
                }
                hash.write(&[
                    u8::from(self.style.show_modified_bases),
                    u8::from(self.style.modification_cpg_only),
                    u8::from(self.style.modification_strands),
                    self.style.minimum_modification_probability,
                    match self.style.modified_base_color_mode {
                        ModifiedBaseColorMode::ByType => 0,
                        ModifiedBaseColorMode::Mono => 1,
                        ModifiedBaseColorMode::ModifiedVsUnmodified => 2,
                    },
                    u8::from(self.style.draws_unmodified_calls()),
                ]);
                write_hidden_modification_codes(&mut hash, self.style.hidden_modification_codes);
                if self
                    .style
                    .modification_overlay_reads_reference(self.geometry_lod)
                {
                    // Modification cells give way to mismatch cells, which depend on whether
                    // bases are drawn and on the reference.
                    hash.write(b"modification-mismatch-priority");
                }
                if self
                    .style
                    .specialist_overlay_reads_reference(self.geometry_lod)
                {
                    write_optional_revision(
                        &mut hash,
                        self.reference.map(ReferenceRevision::fingerprint),
                    );
                }
            }
            AlignmentPageFamily::Labels => {
                hash.write(&self.style.minimum_event_label_size.to_le_bytes());
                // An insertion hidden by the minimum indel size carries no label either.
                hash.write(&self.style.minimum_indel_size.to_le_bytes());
                // Nor does a clip below the clip size, and a clip's length label is placed
                // beyond its soft-clipped bases when those are drawn.
                hash.write(&self.style.minimum_clip_size.to_le_bytes());
                hash.write(&[
                    u8::from(self.style.show_soft_clip_bases),
                    match self.style.base_display {
                        ReadBaseDisplayMode::Mismatches => 0,
                        ReadBaseDisplayMode::All => 1,
                        ReadBaseDisplayMode::Hidden => 2,
                    },
                ]);
                match self.style.read_labels {
                    AlignmentReadLabelMode::Hidden => hash.write(&[0]),
                    AlignmentReadLabelMode::ReadName => hash.write(&[1]),
                    AlignmentReadLabelMode::Tag(tag) => {
                        hash.write(&[2]);
                        hash.write(&tag);
                    }
                }
            }
        }
        hash.finish()
    }

    #[must_use]
    pub fn required_page_families(self) -> Vec<AlignmentPageFamily> {
        let mut families = vec![AlignmentPageFamily::ReadGeometry];
        if self.style.specialist_overlay_at(self.geometry_lod) {
            families.push(AlignmentPageFamily::SpecialistOverlay);
        }
        if matches!(self.geometry_lod, GeometryLod::Read | GeometryLod::Base) {
            families.push(AlignmentPageFamily::Labels);
        }
        families
    }
}

fn write_specialist_color_mode(hash: &mut StableHasher, mode: AlignmentColorMode) {
    match mode {
        AlignmentColorMode::Bisulfite(_)
        | AlignmentColorMode::SmrtKinetics(_)
        | AlignmentColorMode::Ultima(_)
        | AlignmentColorMode::Sbx(_)
        | AlignmentColorMode::MolecularAnnotations => write_color_mode(hash, mode),
        _ => hash.write(&[u8::MAX]),
    }
}

fn write_hidden_modification_codes(
    hash: &mut StableHasher,
    codes: [Option<ModificationCode>; MAXIMUM_HIDDEN_MODIFICATION_CODES],
) {
    for code in codes {
        match code {
            None => hash.write(&[0]),
            Some(ModificationCode::Letter(letter)) => hash.write(&[1, letter]),
            Some(ModificationCode::Chebi(identifier)) => {
                hash.write(&[2]);
                hash.write(&identifier.to_le_bytes());
            }
        }
    }
}

fn write_optional_revision(hash: &mut StableHasher, revision: Option<RevisionFingerprint>) {
    if let Some(revision) = revision {
        hash.write(&[1]);
        hash.write(&revision.high().to_le_bytes());
        hash.write(&revision.low().to_le_bytes());
    } else {
        hash.write(&[0]);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmissionPolicy {
    complete_read_limit: NonZeroUsize,
    total_cache_budget: NonZeroUsize,
    desired_buffer_percent: u16,
}

impl AdmissionPolicy {
    #[must_use]
    pub const fn new(
        complete_read_limit: NonZeroUsize,
        total_cache_budget: NonZeroUsize,
        desired_buffer_percent: u16,
    ) -> Self {
        Self {
            complete_read_limit,
            total_cache_budget,
            desired_buffer_percent,
        }
    }

    #[must_use]
    pub const fn complete_read_limit(self) -> NonZeroUsize {
        self.complete_read_limit
    }

    #[must_use]
    pub const fn total_cache_budget(self) -> NonZeroUsize {
        self.total_cache_budget
    }

    #[must_use]
    pub const fn desired_buffer_percent(self) -> u16 {
        self.desired_buffer_percent
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_region_level_hides_what_is_narrower_than_a_pixel_and_no_other_level_does() {
        use super::{GeometryLod, REGION_BASES_PER_PIXEL, REGION_DEPTH_BIN_BASES};
        // An indel under a hundred bases is under a pixel wherever this level is used; the
        // user's own larger setting still stands.
        assert_eq!(
            GeometryLod::Region.minimum_indel_size(1),
            REGION_BASES_PER_PIXEL
        );
        assert_eq!(GeometryLod::Region.minimum_indel_size(500), 500);
        assert_eq!(
            GeometryLod::Region.depth_bin_bases(),
            REGION_DEPTH_BIN_BASES
        );
        for lod in [
            GeometryLod::Overview,
            GeometryLod::Span,
            GeometryLod::Read,
            GeometryLod::Base,
        ] {
            assert_eq!(lod.minimum_indel_size(1), 1, "{lod:?}");
            assert_eq!(lod.depth_bin_bases(), 1, "{lod:?}");
        }
        // The level took a new number, so the identities of pages at the other levels are
        // what they were. Nothing orders the levels by it.
        assert_eq!(
            [
                GeometryLod::Overview as u8,
                GeometryLod::Span as u8,
                GeometryLod::Read as u8,
                GeometryLod::Base as u8,
            ],
            [0, 1, 2, 3]
        );
    }

    use super::*;

    #[test]
    fn payload_capability_is_ordered_and_tags_are_canonical() {
        let rich = PayloadContract::new(
            CapabilityRequirement::Required,
            CapabilityRequirement::Required,
            [*b"HP", *b"RG", *b"HP"],
            None,
        );
        let layout = PayloadContract::new(
            CapabilityRequirement::NotRequired,
            CapabilityRequirement::NotRequired,
            [*b"RG"],
            None,
        );
        let sequence = PayloadContract::new(
            CapabilityRequirement::Required,
            CapabilityRequirement::NotRequired,
            [*b"MM"],
            None,
        );

        assert_eq!(rich.auxiliary_tags(), &[*b"HP", *b"RG"]);
        assert!(rich.satisfies(&layout));
        assert!(!layout.satisfies(&rich));

        let all = PayloadContract::new_all_auxiliary(
            CapabilityRequirement::Required,
            CapabilityRequirement::Required,
            None,
        );
        assert!(all.all_auxiliary_tags());
        assert!(all.satisfies(&rich));
        assert!(!rich.satisfies(&all));
        assert_ne!(all.fingerprint(), rich.fingerprint());
        assert!(!rich.satisfies(&sequence));
    }

    #[test]
    fn admission_policy_is_not_part_of_record_contract() {
        let record = RecordContract::new(ContractFingerprint::new(7), false, true);
        let before = record.fingerprint();
        let _policy = AdmissionPolicy::new(
            NonZeroUsize::new(100).unwrap(),
            NonZeroUsize::new(1024).unwrap(),
            400,
        );
        assert_eq!(record.fingerprint(), before);
    }

    #[test]
    fn page_family_contracts_invalidate_only_the_semantics_they_own() {
        let base = PresentationContract {
            geometry_lod: GeometryLod::Read,
            style: AlignmentStyleContract::default(),
            reference: None,
            annotation: None,
        };
        let labels = PresentationContract {
            style: AlignmentStyleContract {
                read_labels: AlignmentReadLabelMode::ReadName,
                ..base.style
            },
            ..base
        };
        assert_eq!(
            base.page_fingerprint(AlignmentPageFamily::ReadGeometry),
            labels.page_fingerprint(AlignmentPageFamily::ReadGeometry)
        );
        assert_ne!(
            base.page_fingerprint(AlignmentPageFamily::Labels),
            labels.page_fingerprint(AlignmentPageFamily::Labels)
        );
        // Insertion labels follow their I-beams, which the minimum indel size can hide.
        let indels = PresentationContract {
            style: AlignmentStyleContract {
                minimum_indel_size: 5,
                ..base.style
            },
            ..base
        };
        assert_ne!(
            base.page_fingerprint(AlignmentPageFamily::Labels),
            indels.page_fingerprint(AlignmentPageFamily::Labels)
        );

        let modifications = PresentationContract {
            style: AlignmentStyleContract {
                minimum_modification_probability: 200,
                ..base.style
            },
            ..base
        };
        assert_eq!(
            base.page_fingerprint(AlignmentPageFamily::ReadGeometry),
            modifications.page_fingerprint(AlignmentPageFamily::ReadGeometry)
        );
        assert_ne!(
            base.page_fingerprint(AlignmentPageFamily::SpecialistOverlay),
            modifications.page_fingerprint(AlignmentPageFamily::SpecialistOverlay)
        );
    }

    /// Every style setting must be part of the identity of at least one page family: a setting
    /// that changes the style but no page is a control that does nothing until something else
    /// rebuilds the page.
    #[test]
    fn every_style_setting_rebuilds_a_page() {
        let base = PresentationContract {
            geometry_lod: GeometryLod::Base,
            style: AlignmentStyleContract::default(),
            reference: None,
            annotation: None,
        };
        let families = [
            AlignmentPageFamily::ReadGeometry,
            AlignmentPageFamily::SpecialistOverlay,
            AlignmentPageFamily::Labels,
        ];
        let changed: Vec<(&str, AlignmentStyleContract)> = vec![
            (
                "colour mode",
                AlignmentStyleContract {
                    color_mode: AlignmentColorMode::MappingQuality,
                    ..base.style
                },
            ),
            (
                "base display",
                AlignmentStyleContract {
                    base_display: ReadBaseDisplayMode::All,
                    ..base.style
                },
            ),
            (
                "base-quality shading",
                AlignmentStyleContract {
                    shade_bases_by_quality: false,
                    ..base.style
                },
            ),
            (
                "base-quality thresholds",
                AlignmentStyleContract {
                    base_quality_shading: rgv_core::BaseQualityShading {
                        minimum: 10,
                        maximum: 30,
                    },
                    ..base.style
                },
            ),
            (
                "mapping-quality flag",
                AlignmentStyleContract {
                    mapping_quality_display: rgv_core::MappingQualityDisplay::default(),
                    ..base.style
                },
            ),
            (
                "mapping-quality shading",
                AlignmentStyleContract {
                    mapping_quality_display: rgv_core::MappingQualityDisplay {
                        shading: rgv_core::MappingQualityShading::High,
                        ..rgv_core::MappingQualityDisplay::legacy()
                    },
                    ..base.style
                },
            ),
            (
                "mapping-quality thresholds",
                AlignmentStyleContract {
                    mapping_quality_display: rgv_core::MappingQualityDisplay {
                        low: 5,
                        high: 30,
                        ..rgv_core::MappingQualityDisplay::legacy()
                    },
                    ..base.style
                },
            ),
            (
                "unmapped-mate flag",
                AlignmentStyleContract {
                    flag_unmapped_mate: true,
                    ..base.style
                },
            ),
            (
                "indel size",
                AlignmentStyleContract {
                    minimum_indel_size: 5,
                    ..base.style
                },
            ),
            (
                "clip size",
                AlignmentStyleContract {
                    minimum_clip_size: 5,
                    ..base.style
                },
            ),
            (
                "soft-clipped bases",
                AlignmentStyleContract {
                    show_soft_clip_bases: false,
                    ..base.style
                },
            ),
            (
                "quick consensus",
                AlignmentStyleContract {
                    quick_consensus: Some(crate::QuickConsensus::new(
                        AlleleSummaryContract::new(
                            OverlappingMatePolicy::CountOnce,
                            0,
                            AlleleSummaryDetail::Counts,
                        ),
                        0.2,
                    )),
                    ..base.style
                },
            ),
            (
                "quick consensus threshold",
                AlignmentStyleContract {
                    quick_consensus: Some(crate::QuickConsensus::new(
                        AlleleSummaryContract::new(
                            OverlappingMatePolicy::CountOnce,
                            0,
                            AlleleSummaryDetail::Counts,
                        ),
                        0.4,
                    )),
                    ..base.style
                },
            ),
            (
                "event label size",
                AlignmentStyleContract {
                    minimum_event_label_size: 5,
                    ..base.style
                },
            ),
            (
                "read labels",
                AlignmentStyleContract {
                    read_labels: AlignmentReadLabelMode::ReadName,
                    ..base.style
                },
            ),
            (
                "direction terminals",
                AlignmentStyleContract {
                    show_direction_terminals: false,
                    ..base.style
                },
            ),
            (
                "modified bases",
                AlignmentStyleContract {
                    show_modified_bases: !base.style.show_modified_bases,
                    ..base.style
                },
            ),
        ];
        for (name, style) in changed {
            assert_ne!(style.fingerprint(), base.style.fingerprint(), "{name}");
            let other = PresentationContract { style, ..base };
            assert!(
                families
                    .iter()
                    .any(|family| other.page_fingerprint(*family) != base.page_fingerprint(*family)),
                "changing the {name} rebuilds no page"
            );
        }
        // The settings read geometry is drawn from must rebuild read geometry itself.
        for (name, style) in [
            (
                "soft-clipped bases",
                AlignmentStyleContract {
                    show_soft_clip_bases: false,
                    ..base.style
                },
            ),
            (
                "clip size",
                AlignmentStyleContract {
                    minimum_clip_size: 5,
                    ..base.style
                },
            ),
            (
                "unmapped-mate flag",
                AlignmentStyleContract {
                    flag_unmapped_mate: true,
                    ..base.style
                },
            ),
            (
                "mapping-quality flag",
                AlignmentStyleContract {
                    mapping_quality_display: rgv_core::MappingQualityDisplay::default(),
                    ..base.style
                },
            ),
            (
                "base-quality thresholds",
                AlignmentStyleContract {
                    base_quality_shading: rgv_core::BaseQualityShading {
                        minimum: 10,
                        maximum: 30,
                    },
                    ..base.style
                },
            ),
        ] {
            let other = PresentationContract { style, ..base };
            assert_ne!(
                other.page_fingerprint(AlignmentPageFamily::ReadGeometry),
                base.page_fingerprint(AlignmentPageFamily::ReadGeometry),
                "{name}"
            );
        }
    }
}
