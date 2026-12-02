use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rgv_core::{
    FeatureDisplayMode, SampleMetadataTable, VariantColorMode, VariantColorRange,
    VariantFrequencyColorScale, VariantGenotypeColorMode, VariantGenotypeGrouping,
    VariantRarityStop, VariantSampleAttributeFilter, VariantSampleSortLocus, VariantSampleSortMode,
    VariantSortAnchorSnapshot, VariantSortDirection, VariantTrackSettings, Viewport,
    variant_format_color_key, variant_info_color_key,
};
use rgv_model::{
    VariantField, VariantFieldSchema, VariantGenotype, VariantHeader, VariantQuery, VariantRecord,
    VariantValue, VariantValueType,
};

use crate::track_layout::{
    TrackLayoutOptions, TrackLayoutStats, add_breakend_partners, breakend_shape, clipped_geometry,
    genotype_color, variant_color,
};
use crate::{DisplayList, RectPrimitive, RectShape, Rgba};

pub const MAX_VARIANT_GENOTYPE_VISIBLE_ROWS: usize = 2_048;
/// Safety bound on genotype rectangles in one layout. The matrix is aggregated to screen
/// columns and merged down runs of equal colour first, so this is reached only by a very
/// large lane; when it is, [`VariantLayout::genotype_cells_dropped`] says how many were left out.
pub const MAX_VARIANT_GENOTYPE_CELLS_RENDERED: usize = 262_144;
pub const MAX_VARIANT_CATEGORICAL_VALUES: usize = 500;
pub const MAX_VARIANT_LEGEND_ITEMS: usize = 16;
pub const VARIANT_SITE_BAND_GAP: f32 = 2.0;
/// Narrowest genotype cell. Variants closer together than this share one aggregated column.
const VARIANT_GENOTYPE_COLUMN_WIDTH: f32 = 4.0;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum VariantGenotypeCategory {
    HomAlt,
    Het,
    /// Some alleles called and some missing, such as `./1`.
    Partial,
    HomRef,
    NoCall,
}

impl VariantGenotypeCategory {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HomAlt => "Hom Alt",
            Self::Het => "Het",
            Self::Partial => "Partial Call",
            Self::HomRef => "Hom Ref",
            Self::NoCall => "No Call",
        }
    }

    /// Stable code stored in a [`VariantSortAnchorSnapshot`].
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::HomAlt => 0,
            Self::Het => 1,
            Self::Partial => 2,
            Self::HomRef => 3,
            Self::NoCall => 4,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::HomAlt,
            1 => Self::Het,
            2 => Self::Partial,
            3 => Self::HomRef,
            _ => Self::NoCall,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariantVisibleRow {
    pub sample_index: usize,
    pub top: f32,
    pub bottom: f32,
    pub group_index: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantColorLegendItem {
    pub label: String,
    pub color: Rgba,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantSampleOrdering {
    /// Ordered `(header_sample_index, optional_group_index)` pairs.
    pub rows: Vec<(usize, Option<usize>)>,
    pub group_labels: Vec<String>,
    pub anchor_record_index: Option<usize>,
    pub missing_pedigree_order: bool,
    /// The order came from the persisted anchor snapshot rather than a loaded record.
    pub anchored_by_snapshot: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantLayout {
    pub display_list: DisplayList,
    pub stats: TrackLayoutStats,
    pub site_band_bottom: f32,
    pub rows_top: f32,
    pub effective_row_height: f32,
    pub visible_rows: Vec<VariantVisibleRow>,
    pub sample_order: Vec<usize>,
    pub group_labels: Vec<String>,
    pub site_legend: Vec<VariantColorLegendItem>,
    pub genotype_legend: Vec<VariantColorLegendItem>,
    /// Drawn cells whose genotype the reader did not load. They use their own colour, never
    /// the no-call colour.
    pub genotype_cells_not_loaded: usize,
    /// Drawn cells that summarise more than one variant.
    pub genotype_cells_aggregated: usize,
    /// Cells left out because the layout reached [`MAX_VARIANT_GENOTYPE_CELLS_RENDERED`].
    pub genotype_cells_dropped: usize,
    /// A numeric site-colour range taken from the loaded records because the field has no
    /// stored range yet: `(colour key, range)`. The host stores it so later layouts do not
    /// rescale as the view moves.
    pub auto_site_range: Option<(String, VariantColorRange)>,
    /// The same for the genotype-cell colour field.
    pub auto_genotype_range: Option<(String, VariantColorRange)>,
}

#[must_use]
pub fn effective_variant_genotype_row_height(settings: &VariantTrackSettings) -> f32 {
    match settings.display_mode {
        FeatureDisplayMode::Expanded => settings
            .genotype_row_height
            .clamp(VARIANT_MINIMUM_ROW_HEIGHT, VARIANT_MAXIMUM_ROW_HEIGHT),
        FeatureDisplayMode::Squished => (settings.genotype_row_height * 0.35).clamp(3.0, 8.0),
        FeatureDisplayMode::Collapsed => 3.0,
    }
}

/// The thinnest and tallest a genotype row is drawn.
pub const VARIANT_MINIMUM_ROW_HEIGHT: f32 = 2.0;
pub const VARIANT_MAXIMUM_ROW_HEIGHT: f32 = 40.0;

/// The row height at which `sample_count` genotype rows fill a lane of `track_height`: the
/// inverse of [`variant_track_height`], within the heights a row is drawn at. `None` when
/// there are no rows to fit.
#[must_use]
pub fn variant_row_height_for_track_height(
    sample_count: usize,
    settings: &VariantTrackSettings,
    track_height: f32,
) -> Option<f32> {
    if sample_count == 0 || !track_height.is_finite() {
        return None;
    }
    let site_band = settings.site_band_height.clamp(16.0, 160.0);
    let rows = track_height - site_band - VARIANT_SITE_BAND_GAP - 4.0;
    Some((rows / sample_count as f32).clamp(VARIANT_MINIMUM_ROW_HEIGHT, VARIANT_MAXIMUM_ROW_HEIGHT))
}

#[must_use]
pub fn variant_site_band_height(
    settings: &VariantTrackSettings,
    has_genotypes: bool,
    track_height: f32,
) -> f32 {
    if has_genotypes {
        settings
            .site_band_height
            .clamp(16.0, 160.0)
            .min(track_height.max(16.0))
    } else {
        track_height.max(16.0)
    }
}

#[must_use]
pub fn variant_track_height(sample_count: usize, settings: &VariantTrackSettings) -> f32 {
    if !settings.show_genotypes || sample_count == 0 {
        return settings.site_band_height.clamp(24.0, 160.0).max(48.0);
    }
    let site_band = settings.site_band_height.clamp(16.0, 160.0);
    let row_height = effective_variant_genotype_row_height(settings);
    site_band + VARIANT_SITE_BAND_GAP + sample_count as f32 * row_height + 4.0
}

/// Classifies a genotype the way IGV does: a haploid alternate call is hom-var, and a call with
/// some alleles missing is its own class rather than being read as het or hom.
#[must_use]
pub fn variant_genotype_category(genotype: &VariantGenotype) -> VariantGenotypeCategory {
    let mut saw_called = false;
    let mut saw_missing = false;
    let mut saw_ref = false;
    let mut first_alt = None;
    let mut several_alts = false;
    for allele in &genotype.alleles {
        let Some(index) = allele.index else {
            saw_missing = true;
            continue;
        };
        saw_called = true;
        if index == 0 {
            saw_ref = true;
        } else if first_alt.is_none() {
            first_alt = Some(index);
        } else if first_alt != Some(index) {
            several_alts = true;
        }
    }
    if !saw_called {
        VariantGenotypeCategory::NoCall
    } else if saw_missing {
        VariantGenotypeCategory::Partial
    } else if first_alt.is_none() {
        VariantGenotypeCategory::HomRef
    } else if saw_ref || several_alts {
        VariantGenotypeCategory::Het
    } else {
        VariantGenotypeCategory::HomAlt
    }
}

#[must_use]
pub fn variant_genotype_is_phased(genotype: &VariantGenotype) -> bool {
    genotype.alleles.iter().any(|allele| allele.phased)
}

#[must_use]
pub fn variant_passes_filters(record: &VariantRecord) -> bool {
    record.filters.is_empty() || record.filters.iter().all(|filter| filter == "PASS")
}

/// A gVCF "any other allele" placeholder: `<NON_REF>` or `<*>`. It stands for no sequence.
fn is_non_ref_allele(allele: &[u8]) -> bool {
    allele == b"<NON_REF>" || allele == b"<*>"
}

/// A symbolic or breakend allele: not literal sequence.
fn is_symbolic_allele(allele: &[u8]) -> bool {
    allele.first() == Some(&b'<')
        || allele.contains(&b'[')
        || allele.contains(&b']')
        || allele == b"*"
}

/// Whether the record is a gVCF reference block: every alternate allele is `<NON_REF>` or
/// `<*>`, so it asserts "no variant seen here" over its span rather than a variant.
#[must_use]
pub fn variant_is_reference_block(record: &VariantRecord) -> bool {
    !record.alternates.is_empty()
        && record
            .alternates
            .iter()
            .all(|alternate| is_non_ref_allele(alternate))
}

/// The interval a variant is drawn over, which is where it differs from the reference, as IGV
/// draws it. `record.start` stays the VCF `POS`; this only moves the picture:
///
/// - an indel is drawn after the bases its alleles share with the reference (VCF pads an
///   indel with the base before it), so a deletion `AT>A` at POS 100 is drawn at 101;
/// - a symbolic allele (`<DEL>`, `<DUP>`) is drawn from the base after `POS`, which the VCF
///   specification defines as the base preceding the event;
/// - a structural variant whose `CHR2` is another contig is drawn as a single base at its
///   breakpoint here, not as a span to an `END` that lies on that other contig.
#[must_use]
pub fn variant_display_interval(record: &VariantRecord) -> (u64, u64) {
    let sequence_alternates = record
        .alternates
        .iter()
        .filter(|alternate| !is_symbolic_allele(alternate))
        .collect::<Vec<_>>();
    // Angle-bracket alleles only. A breakend (`A[chr2:5[`) is not literal sequence either, but
    // it stays at `POS`: its marker already states on which side of that base the join lies.
    let symbolic = record
        .alternates
        .iter()
        .any(|alternate| alternate.first() == Some(&b'<') && !is_non_ref_allele(alternate));
    let is_indel = sequence_alternates
        .iter()
        .any(|alternate| alternate.len() != record.reference.len());
    let offset = if sequence_alternates.is_empty() && symbolic {
        1
    } else if is_indel {
        record
            .reference
            .iter()
            .enumerate()
            .take_while(|(index, base)| {
                sequence_alternates.iter().all(|alternate| {
                    alternate
                        .get(*index)
                        .is_some_and(|other| other.eq_ignore_ascii_case(base))
                })
            })
            .count() as u64
    } else {
        0
    };
    let start = record.start.saturating_add(offset);
    let other_contig = info_field(record, "CHR2").is_some_and(|field| match &field.value {
        VariantValue::Strings(values) => values
            .first()
            .is_some_and(|contig| !rgv_core::contig_names_match(contig, &record.contig)),
        _ => false,
    });
    let end = if other_contig {
        start.saturating_add(1)
    } else {
        record.end.max(start.saturating_add(1))
    };
    (start, end)
}

/// Screen geometry of a variant's display interval.
fn variant_geometry(record: &VariantRecord, viewport: Viewport) -> (f32, f32) {
    let (start, end) = variant_display_interval(record);
    clipped_geometry(start, end, viewport)
}

/// Where an allele frequency or fraction came from. Shown beside the value so an annotated
/// population frequency is not mistaken for one derived from the loaded cohort.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariantFrequencySource {
    InfoAf,
    InfoGmaf,
    InfoAcAn,
    LoadedGenotypes,
}

impl VariantFrequencySource {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::InfoAf => "INFO/AF",
            Self::InfoGmaf => "INFO/GMAF",
            Self::InfoAcAn => "INFO/AC ÷ AN",
            Self::LoadedGenotypes => "loaded genotypes",
        }
    }
}

/// An allele frequency or fraction in `[0.0, 1.0]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariantFrequency {
    /// Total across alternate alleles. Bars and linear scales use this.
    pub total: f32,
    /// The rarest alternate allele. The rarity scale uses this, so a multi-allelic site is
    /// coloured by its rarest allele.
    pub rarest: f32,
    pub source: VariantFrequencySource,
}

fn finite_numeric_values(value: &VariantValue) -> Vec<f64> {
    match value {
        VariantValue::Integers(values) => values
            .iter()
            .flatten()
            .map(|&value| f64::from(value))
            .collect(),
        VariantValue::Floats(values) => values
            .iter()
            .flatten()
            .copied()
            .filter(|value| value.is_finite())
            .map(f64::from)
            .collect(),
        VariantValue::Strings(values) => values
            .iter()
            .filter_map(|value| value.parse::<f64>().ok().filter(|value| value.is_finite()))
            .collect(),
        VariantValue::Flag(_) => Vec::new(),
    }
}

fn frequency_from_parts(
    parts: &[f64],
    denominator: f64,
    source: VariantFrequencySource,
) -> Option<VariantFrequency> {
    if parts.is_empty() || denominator.is_nan() || denominator <= 0.0 {
        return None;
    }
    let total = parts.iter().sum::<f64>() / denominator;
    let rarest = parts.iter().copied().fold(f64::INFINITY, f64::min) / denominator;
    Some(VariantFrequency {
        total: (total as f32).clamp(0.0, 1.0),
        rarest: (rarest as f32).clamp(0.0, 1.0),
        source,
    })
}

fn info_field<'a>(record: &'a VariantRecord, key: &str) -> Option<&'a VariantField> {
    record.info.iter().find(|field| field.key == key)
}

/// Alternate allele frequency as IGV reads it: `INFO/AF`, else `INFO/GMAF`. When the record
/// carries neither, RGV goes on to `INFO/AC` ÷ `INFO/AN` and then to allele counts in the loaded
/// genotypes; [`VariantFrequency::source`] says which was used.
#[must_use]
pub fn variant_allele_frequency_detail(record: &VariantRecord) -> Option<VariantFrequency> {
    for (key, source) in [
        ("AF", VariantFrequencySource::InfoAf),
        ("GMAF", VariantFrequencySource::InfoGmaf),
    ] {
        if let Some(field) = info_field(record, key)
            && let Some(frequency) =
                frequency_from_parts(&finite_numeric_values(&field.value), 1.0, source)
        {
            return Some(frequency);
        }
    }
    variant_allele_fraction_detail(record)
}

/// Allele fraction as IGV defines it, `sum(INFO/AC) / INFO/AN`, falling back to allele counts in
/// the loaded genotypes.
#[must_use]
pub fn variant_allele_fraction_detail(record: &VariantRecord) -> Option<VariantFrequency> {
    if let (Some(counts), Some(total)) = (info_field(record, "AC"), info_field(record, "AN"))
        && let Some(&total) = finite_numeric_values(&total.value).first()
        && let Some(frequency) = frequency_from_parts(
            &finite_numeric_values(&counts.value),
            total,
            VariantFrequencySource::InfoAcAn,
        )
    {
        return Some(frequency);
    }
    let alternate_count = record.alternates.len().max(1);
    let mut alternate_alleles = vec![0.0_f64; alternate_count];
    let mut called_alleles = 0.0_f64;
    for genotype in &record.genotypes {
        for allele in &genotype.alleles {
            let Some(index) = allele.index else {
                continue;
            };
            called_alleles += 1.0;
            if index > 0 {
                let slot = (index as usize - 1).min(alternate_count - 1);
                alternate_alleles[slot] += 1.0;
            }
        }
    }
    frequency_from_parts(
        &alternate_alleles,
        called_alleles,
        VariantFrequencySource::LoadedGenotypes,
    )
}

/// Total alternate allele frequency; see [`variant_allele_frequency_detail`].
#[must_use]
pub fn variant_allele_frequency(record: &VariantRecord) -> Option<f32> {
    variant_allele_frequency_detail(record).map(|frequency| frequency.total)
}

/// Total allele fraction (`AC / AN`); see [`variant_allele_fraction_detail`].
#[must_use]
pub fn variant_allele_fraction(record: &VariantRecord) -> Option<f32> {
    variant_allele_fraction_detail(record).map(|frequency| frequency.total)
}

/// Fraction of called samples, among the loaded genotypes, that carry at least one alternate
/// allele. `None` when no genotype is loaded or called.
#[must_use]
pub fn variant_carrier_fraction(record: &VariantRecord) -> Option<f32> {
    let mut called_samples = 0_u64;
    let mut carrier_samples = 0_u64;
    for genotype in &record.genotypes {
        let mut called = false;
        let mut carrier = false;
        for index in genotype.alleles.iter().filter_map(|allele| allele.index) {
            called = true;
            carrier |= index > 0;
        }
        called_samples += u64::from(called);
        carrier_samples += u64::from(called && carrier);
    }
    (called_samples > 0).then(|| (carrier_samples as f64 / called_samples as f64) as f32)
}

/// The per-sample values of `record` that cohort sorting and genotype grouping read, captured
/// so the order can be kept after the record leaves the loaded region. `None` when the reader
/// loaded no genotypes for the record.
#[must_use]
pub fn variant_sort_anchor_snapshot(
    header: &VariantHeader,
    record: &VariantRecord,
) -> Option<VariantSortAnchorSnapshot> {
    if record.genotypes.is_empty() {
        return None;
    }
    let mut snapshot = VariantSortAnchorSnapshot::default();
    for genotype in &record.genotypes {
        let Some(sample) = header.samples.get(genotype.sample_index) else {
            continue;
        };
        snapshot.samples.push(sample.clone());
        snapshot
            .categories
            .push(variant_genotype_category(genotype).code());
        snapshot
            .depth
            .push(genotype_numeric_field(genotype, "DP").map(|value| value as f32));
        snapshot
            .quality
            .push(genotype_numeric_field(genotype, "GQ").map(|value| value as f32));
    }
    Some(snapshot)
}

/// The loaded record exactly at a sort locus: the one starting there, else one spanning it.
/// Unlike the layout's fallback this never returns a neighbour, so it is safe to snapshot.
#[must_use]
pub fn variant_record_at_sort_locus(
    records: &[VariantRecord],
    locus: &VariantSampleSortLocus,
) -> Option<usize> {
    records
        .iter()
        .position(|record| record.contig == locus.contig && record.start == locus.position)
        .or_else(|| {
            records.iter().position(|record| {
                record.contig == locus.contig
                    && record.start <= locus.position
                    && locus.position < record.end
            })
        })
}

/// Reads the anchor values a sort or grouping needs, from the persisted snapshot when there is
/// one and otherwise from a loaded record.
struct AnchorValues<'a> {
    header: &'a VariantHeader,
    record: Option<&'a VariantRecord>,
    snapshot: Option<(&'a VariantSortAnchorSnapshot, HashMap<&'a str, usize>)>,
}

impl AnchorValues<'_> {
    fn snapshot_position(&self, sample_index: usize) -> Option<Option<usize>> {
        let (_, positions) = self.snapshot.as_ref()?;
        Some(
            self.header
                .samples
                .get(sample_index)
                .and_then(|sample| positions.get(sample.as_str()).copied()),
        )
    }

    fn category(&self, sample_index: usize) -> VariantGenotypeCategory {
        if let Some(position) = self.snapshot_position(sample_index) {
            return position
                .and_then(|position| self.snapshot.as_ref()?.0.categories.get(position).copied())
                .map_or(
                    VariantGenotypeCategory::NoCall,
                    VariantGenotypeCategory::from_code,
                );
        }
        self.record
            .and_then(|record| find_sample_genotype(record, sample_index))
            .map_or(VariantGenotypeCategory::NoCall, variant_genotype_category)
    }

    fn numeric(&self, sample_index: usize, depth: bool) -> Option<f64> {
        if let Some(position) = self.snapshot_position(sample_index) {
            let (snapshot, _) = self.snapshot.as_ref()?;
            let values = if depth {
                &snapshot.depth
            } else {
                &snapshot.quality
            };
            return position
                .and_then(|position| values.get(position).copied().flatten())
                .map(f64::from);
        }
        self.record
            .and_then(|record| find_sample_genotype(record, sample_index))
            .and_then(|genotype| genotype_numeric_field(genotype, if depth { "DP" } else { "GQ" }))
    }
}

/// Computes deterministic on-track sample ordering, filtering, and grouping for a VCF/BCF query.
///
/// A sort or genotype grouping anchored at a variant reads the persisted
/// [`VariantSortAnchorSnapshot`] when there is one, so the order is the same wherever the view
/// is. Without a snapshot it reads the anchor record if that is loaded.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn variant_sample_order(
    query: &VariantQuery,
    settings: &VariantTrackSettings,
    sample_metadata: Option<&SampleMetadataTable>,
    selected_record: Option<usize>,
    viewport_interval: Option<(u64, u64)>,
) -> VariantSampleOrdering {
    let mut active_samples = if settings.sample_subset_enabled {
        let allowed = settings
            .sample_subset
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        query
            .header
            .samples
            .iter()
            .enumerate()
            .filter_map(|(index, sample)| allowed.contains(sample.as_str()).then_some(index))
            .collect::<Vec<_>>()
    } else {
        (0..query.header.samples.len()).collect::<Vec<_>>()
    };

    let attribute = |sample_index: usize, column_index: usize| -> Option<&str> {
        let name = query.header.samples.get(sample_index)?;
        sample_metadata?
            .row(name)?
            .values
            .get(column_index)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    };

    if let Some(metadata) = sample_metadata {
        // A clause naming a column the table does not have is skipped, as it always was.
        let clauses = settings
            .sample_attribute_clauses()
            .filter_map(|clause| Some((metadata.column_index(&clause.column)?, clause)))
            .collect::<Vec<_>>();
        if !clauses.is_empty() {
            active_samples.retain(|&sample_index| {
                let passes = |(column_index, clause): &(usize, &VariantSampleAttributeFilter)| {
                    clause
                        .operator
                        .matches(attribute(sample_index, *column_index), &clause.value)
                };
                if settings.sample_attribute_filter_match_any {
                    clauses.iter().any(passes)
                } else {
                    clauses.iter().all(passes)
                }
            });
        }
    }

    let snapshot = settings
        .sample_sort
        .locus
        .as_ref()
        .and(settings.sample_sort.anchor.as_ref())
        .filter(|snapshot| snapshot.is_consistent())
        .map(|snapshot| {
            let positions = snapshot
                .samples
                .iter()
                .enumerate()
                .map(|(position, sample)| (sample.as_str(), position))
                .collect::<HashMap<_, _>>();
            (snapshot, positions)
        });
    let anchored_by_snapshot = snapshot.is_some();
    let anchor_record_index = resolve_anchor_record_index(
        &query.records,
        settings.sample_sort.locus.as_ref(),
        selected_record,
        viewport_interval,
    );
    let anchor = AnchorValues {
        header: &query.header,
        record: anchor_record_index.and_then(|index| query.records.get(index)),
        snapshot,
    };

    let descending = settings.sample_sort.direction == VariantSortDirection::Descending;
    match &settings.sample_sort.mode {
        VariantSampleSortMode::FileOrder => {
            if descending {
                active_samples.reverse();
            }
        }
        VariantSampleSortMode::SampleName => {
            active_samples.sort_by(|left, right| {
                let name = |sample_index: &usize| {
                    query
                        .header
                        .samples
                        .get(*sample_index)
                        .map_or("", String::as_str)
                        .to_ascii_lowercase()
                };
                let ord = name(left).cmp(&name(right));
                let ord = if descending { ord.reverse() } else { ord };
                ord.then_with(|| left.cmp(right))
            });
        }
        VariantSampleSortMode::GenotypeAtLocus => {
            active_samples.sort_by(|left, right| {
                let left_cat = anchor.category(*left);
                let right_cat = anchor.category(*right);
                let ord = match (
                    left_cat == VariantGenotypeCategory::NoCall,
                    right_cat == VariantGenotypeCategory::NoCall,
                ) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => {
                        let base = left_cat.cmp(&right_cat);
                        if descending { base.reverse() } else { base }
                    }
                };
                ord.then_with(|| left.cmp(right))
            });
        }
        VariantSampleSortMode::DepthAtLocus | VariantSampleSortMode::QualityAtLocus => {
            let depth = matches!(
                settings.sample_sort.mode,
                VariantSampleSortMode::DepthAtLocus
            );
            active_samples.sort_by(|left, right| {
                compare_optional_f64(
                    anchor.numeric(*left, depth),
                    anchor.numeric(*right, depth),
                    descending,
                )
                .then_with(|| left.cmp(right))
            });
        }
        VariantSampleSortMode::SampleAttribute { column, then_by } => {
            let columns = std::iter::once(column)
                .chain(then_by)
                .filter_map(|column| sample_metadata?.column_index(column))
                .collect::<Vec<_>>();
            active_samples.sort_by(|left, right| {
                columns
                    .iter()
                    .map(|&column_index| {
                        compare_optional_attribute(
                            attribute(*left, column_index),
                            attribute(*right, column_index),
                            descending,
                        )
                    })
                    .find(|ordering| ordering.is_ne())
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| left.cmp(right))
            });
        }
    }

    let mut missing_pedigree_order = false;
    let mut group_labels = Vec::new();
    let rows = match settings.genotype_grouping {
        VariantGenotypeGrouping::SampleOrder => active_samples
            .into_iter()
            .map(|sample_index| (sample_index, None))
            .collect(),
        VariantGenotypeGrouping::Genotype => {
            let categories = [
                VariantGenotypeCategory::HomAlt,
                VariantGenotypeCategory::Het,
                VariantGenotypeCategory::Partial,
                VariantGenotypeCategory::HomRef,
                VariantGenotypeCategory::NoCall,
            ];
            let mut buckets: [Vec<usize>; 5] = Default::default();
            for sample_index in active_samples {
                buckets[usize::from(anchor.category(sample_index).code())].push(sample_index);
            }
            let mut rows = Vec::new();
            for (cat, bucket) in categories.into_iter().zip(buckets) {
                if bucket.is_empty() {
                    continue;
                }
                let group_index = group_labels.len();
                group_labels.push(cat.label().to_owned());
                rows.extend(
                    bucket
                        .into_iter()
                        .map(|sample_index| (sample_index, Some(group_index))),
                );
            }
            rows
        }
        VariantGenotypeGrouping::Pedigree => {
            if let Some(order) = sample_metadata
                .and_then(|metadata| metadata.pedigree_sample_order(&query.header.samples))
            {
                let active_set = active_samples.iter().copied().collect::<HashSet<_>>();
                let family_column = sample_metadata.and_then(|table| {
                    ["family_id", "family", "pedigree"]
                        .iter()
                        .find_map(|alias| table.column_index(alias))
                });
                let mut family_indices = BTreeMap::<String, usize>::new();
                let mut rows = Vec::with_capacity(active_samples.len());
                for sample_index in order {
                    if !active_set.contains(&sample_index) {
                        continue;
                    }
                    let family = family_column
                        .and_then(|column_index| attribute(sample_index, column_index))
                        .map_or_else(|| "Unassigned".to_owned(), str::to_owned);
                    let group_index = *family_indices.entry(family.clone()).or_insert_with(|| {
                        let idx = group_labels.len();
                        group_labels.push(family);
                        idx
                    });
                    rows.push((sample_index, Some(group_index)));
                }
                rows
            } else {
                missing_pedigree_order = true;
                active_samples
                    .into_iter()
                    .map(|sample_index| (sample_index, None))
                    .collect()
            }
        }
        VariantGenotypeGrouping::SampleAttribute => {
            if let (Some(column), Some(table)) =
                (settings.sample_group_attribute.as_deref(), sample_metadata)
                && let Some(column_index) = table.column_index(column)
            {
                let mut grouped = BTreeMap::<(bool, String), Vec<usize>>::new();
                for sample_index in active_samples {
                    let key = match attribute(sample_index, column_index) {
                        Some(val) => (false, val.to_owned()),
                        None => (true, "(missing)".to_owned()),
                    };
                    grouped.entry(key).or_default().push(sample_index);
                }
                let mut rows = Vec::new();
                for ((_, label), bucket) in grouped {
                    let group_index = group_labels.len();
                    group_labels.push(label);
                    rows.extend(
                        bucket
                            .into_iter()
                            .map(|sample_index| (sample_index, Some(group_index))),
                    );
                }
                rows
            } else {
                active_samples
                    .into_iter()
                    .map(|sample_index| (sample_index, None))
                    .collect()
            }
        }
    };

    VariantSampleOrdering {
        rows,
        group_labels,
        anchor_record_index,
        missing_pedigree_order,
        anchored_by_snapshot,
    }
}

/// Lays out a VCF/BCF [`VariantQuery`] with its top variant site band and optional
/// virtualized per-sample genotype matrix below.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn layout_variant_query(
    query: &VariantQuery,
    viewport: Viewport,
    options: TrackLayoutOptions,
    settings: &VariantTrackSettings,
    sample_metadata: Option<&SampleMetadataTable>,
    selected_sample: Option<usize>,
    visible_top: f32,
    visible_bottom: f32,
) -> VariantLayout {
    layout_variant_query_in_view(
        query,
        viewport,
        options,
        settings,
        sample_metadata,
        selected_sample,
        visible_top,
        visible_bottom,
        None,
    )
}

/// [`layout_variant_query`] for a `viewport` that spans more than is on screen, as the desktop's
/// loaded-interval viewport does. `visible_interval` is the on-screen genomic range. It is the
/// range a fallback sort anchor is taken from, so the drawn order matches the hit-tested one.
/// Genotype cells are laid out for it plus one screen-width either side: enough for the lane
/// to be dragged before its next layout, without paying for the whole loaded margin.
#[must_use]
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn layout_variant_query_in_view(
    query: &VariantQuery,
    viewport: Viewport,
    options: TrackLayoutOptions,
    settings: &VariantTrackSettings,
    sample_metadata: Option<&SampleMetadataTable>,
    selected_sample: Option<usize>,
    visible_top: f32,
    visible_bottom: f32,
    visible_interval: Option<(u64, u64)>,
) -> VariantLayout {
    let interval = viewport.interval();
    let (view_start, view_end) = visible_interval.unwrap_or((interval.start(), interval.end()));
    let view_margin = if visible_interval.is_some() {
        view_end.saturating_sub(view_start)
    } else {
        0
    };
    let (cells_start, cells_end) = (
        view_start.saturating_sub(view_margin),
        view_end.saturating_add(view_margin),
    );
    let ordering = variant_sample_order(
        query,
        settings,
        sample_metadata,
        options.selected_record,
        Some((view_start, view_end)),
    );
    let draw_genotypes = settings.show_genotypes && !ordering.rows.is_empty();
    let site_band_height = variant_site_band_height(settings, draw_genotypes, options.height);
    let site_band_bottom = options.top + site_band_height;
    let rows_top = site_band_bottom + VARIANT_SITE_BAND_GAP;
    let effective_row_height = effective_variant_genotype_row_height(settings);

    let visible_variant_indices = query
        .records
        .iter()
        .enumerate()
        .filter_map(|(index, record)| {
            // `record.start` (POS) bounds the test: the display interval never starts before it.
            (record.end > interval.start() && record.start < interval.end()).then_some(index)
        })
        .collect::<Vec<_>>();

    let site_coloring = build_site_coloring(Some(&query.header), &query.records, settings);

    let mut display = DisplayList::default();
    let site_rows = pack_site_band_rows(
        &query.records,
        &visible_variant_indices,
        viewport,
        settings.display_mode,
        site_band_height,
    );
    let site_row_count = site_rows
        .iter()
        .copied()
        .max()
        .map_or(1, |max_row| max_row + 1);
    let sub_band_height = site_band_height / site_row_count as f32;

    let mut rendered = 0_usize;
    for (&record_index, &row_index) in visible_variant_indices.iter().zip(&site_rows) {
        let variant = &query.records[record_index];
        let start_visible = variant_display_interval(variant).0 >= interval.start();
        let (x, span_width) = variant_geometry(variant, viewport);
        let right = x + span_width;
        let object_id = crate::offset_object_id(options.object_id_base, record_index);
        let band_top = options.top + row_index as f32 * sub_band_height;
        let band_bottom = band_top + sub_band_height;
        let passes = variant_passes_filters(variant);
        let alpha_scale = if passes { 1.0 } else { 0.35 };

        if options.selected_record == Some(record_index) {
            display.rectangles.push(RectPrimitive {
                x: (x - 4.0).max(0.0),
                y: band_top,
                width: span_width.max(8.0) + 8.0,
                height: sub_band_height,
                color: Rgba::new(0.10, 0.28, 0.62, 0.22),
                object_id,
                shape: RectShape::Rectangle,
            });
        }

        let bar_mode = match &settings.color_mode {
            VariantColorMode::AlleleFrequency { bars: true } => {
                Some(variant_allele_frequency(variant))
            }
            VariantColorMode::AlleleFraction { bars: true } => {
                Some(variant_allele_fraction(variant))
            }
            VariantColorMode::CarrierFraction { bars: true } => {
                Some(variant_carrier_fraction(variant))
            }
            _ => None,
        };

        if let Some(af) = bar_mode {
            let bar_width = span_width.max(4.0);
            let bar_x = if span_width < 4.0 {
                x - (4.0 - span_width) * 0.5
            } else {
                x
            };
            let inset = if sub_band_height >= 8.0 { 2.0 } else { 0.5 };
            let usable_top = band_top + inset;
            let usable_height = (sub_band_height - 2.0 * inset).max(1.0);
            let ref_color = with_alpha_scale(FREQUENCY_BAR_REF_COLOR, alpha_scale);
            let alt_color = with_alpha_scale(FREQUENCY_BAR_ALT_COLOR, alpha_scale);
            let missing_color = Rgba::new(0.58, 0.60, 0.64, 0.82 * alpha_scale);
            match af {
                Some(fraction) => {
                    // The alternate share is drawn from the bottom up and is never rounded
                    // away: a rare allele keeps a sliver so it is not read as absent.
                    let fraction = fraction.clamp(0.0, 1.0);
                    let alt_height = if fraction > 0.0 {
                        (usable_height * fraction).max(1.0).min(usable_height)
                    } else {
                        0.0
                    };
                    let ref_height = (usable_height - alt_height).max(0.0);
                    if ref_height > 0.0 {
                        display.rectangles.push(RectPrimitive {
                            x: bar_x,
                            y: usable_top,
                            width: bar_width,
                            height: ref_height,
                            color: ref_color,
                            object_id,
                            shape: RectShape::Rectangle,
                        });
                    }
                    if alt_height > 0.0 {
                        display.rectangles.push(RectPrimitive {
                            x: bar_x,
                            y: usable_top + ref_height,
                            width: bar_width,
                            height: alt_height,
                            color: alt_color,
                            object_id,
                            shape: RectShape::Rectangle,
                        });
                    }
                }
                None => {
                    display.rectangles.push(RectPrimitive {
                        x: bar_x,
                        y: usable_top,
                        width: bar_width,
                        height: usable_height,
                        color: missing_color,
                        object_id,
                        shape: RectShape::Rectangle,
                    });
                }
            }
        } else {
            let mut color = site_color_for_variant(variant, settings, &site_coloring);
            color.alpha *= alpha_scale;
            if draw_genotypes || site_row_count > 1 {
                let bar_width = span_width.max(4.0);
                let bar_x = if span_width < 4.0 {
                    x - (4.0 - span_width) * 0.5
                } else {
                    x
                };
                let inset = if sub_band_height >= 8.0 { 2.0 } else { 0.5 };
                let bar_y = band_top + inset;
                let bar_h = (sub_band_height - 2.0 * inset).max(1.0);
                display.rectangles.push(RectPrimitive {
                    x: bar_x,
                    y: bar_y,
                    width: bar_width,
                    height: bar_h,
                    color,
                    object_id,
                    shape: variant
                        .breakends
                        .first()
                        .map(|partner| breakend_shape(partner.local_join_after_position))
                        .or_else(|| {
                            variant.breakpoint_orientations.first().map(|orientation| {
                                breakend_shape(orientation.local_join_after_position)
                            })
                        })
                        .unwrap_or(RectShape::Rectangle),
                });
            } else {
                let baseline = band_bottom - 4.0;
                if start_visible {
                    display.rectangles.push(RectPrimitive {
                        x: x - 1.0,
                        y: band_top + 5.0,
                        width: 2.0,
                        height: (sub_band_height - 12.0).max(2.0),
                        color: Rgba::new(color.red, color.green, color.blue, 0.72 * alpha_scale),
                        object_id,
                        shape: RectShape::Rectangle,
                    });
                    display.rectangles.push(RectPrimitive {
                        x: x - 4.0,
                        y: band_top + 1.0,
                        width: 8.0,
                        height: 8.0,
                        color,
                        object_id,
                        shape: variant
                            .breakends
                            .first()
                            .map(|partner| breakend_shape(partner.local_join_after_position))
                            .or_else(|| {
                                variant.breakpoint_orientations.first().map(|orientation| {
                                    breakend_shape(orientation.local_join_after_position)
                                })
                            })
                            .unwrap_or(RectShape::Rectangle),
                    });
                }
                if variant.breakends.is_empty() {
                    display.rectangles.push(RectPrimitive {
                        x,
                        y: baseline,
                        width: span_width.max(2.0),
                        height: 3.0,
                        color,
                        object_id,
                        shape: RectShape::Rectangle,
                    });
                    if let Some(orientation) = variant.breakpoint_orientations.first()
                        && variant.end > interval.start()
                        && variant.end <= interval.end()
                    {
                        display.rectangles.push(RectPrimitive {
                            x: right - 4.0,
                            y: baseline - 3.0,
                            width: 8.0,
                            height: 8.0,
                            color,
                            object_id,
                            shape: breakend_shape(orientation.partner_join_after_position),
                        });
                    }
                } else {
                    add_breakend_partners(
                        &mut display,
                        variant,
                        viewport,
                        x,
                        baseline,
                        color,
                        object_id,
                    );
                }
            }
        }
        rendered = rendered.saturating_add(1);
    }

    let mut visible_rows = Vec::new();
    let mut genotype_legend = Vec::new();
    let mut auto_genotype_range = None;
    let mut cells = GenotypeCellSink::default();
    if draw_genotypes {
        let viewport_width = viewport.pixel_width() as f32;
        display.rectangles.push(RectPrimitive {
            x: 0.0,
            y: site_band_bottom,
            width: viewport_width.max(1.0),
            height: 1.0,
            color: Rgba::new(0.45, 0.48, 0.54, 0.35),
            object_id: crate::NO_OBJECT_ID,
            shape: RectShape::Rectangle,
        });

        let total_rows = ordering.rows.len();
        let first_row = (((visible_top - rows_top) / effective_row_height)
            .floor()
            .max(0.0) as usize)
            .min(total_rows);
        let last_row = (((visible_bottom - rows_top) / effective_row_height)
            .ceil()
            .max(0.0) as usize)
            .min(total_rows)
            .min(first_row.saturating_add(MAX_VARIANT_GENOTYPE_VISIBLE_ROWS));

        let mut genotype_coloring =
            build_genotype_coloring(&query.header, &query.records, settings);
        genotype_legend = std::mem::take(&mut genotype_coloring.legend);
        auto_genotype_range = genotype_coloring.auto_range.take();

        let mut previous_group: Option<usize> = None;
        for row_position in first_row..last_row {
            let (sample_index, group_index) = ordering.rows[row_position];
            let row_top = rows_top + row_position as f32 * effective_row_height;
            let row_bottom = row_top + effective_row_height;
            if row_position % 2 == 1 {
                display.rectangles.push(RectPrimitive {
                    x: 0.0,
                    y: row_top,
                    width: viewport_width.max(1.0),
                    height: effective_row_height,
                    color: Rgba::new(0.50, 0.54, 0.60, 0.07),
                    object_id: crate::NO_OBJECT_ID,
                    shape: RectShape::Rectangle,
                });
            }
            if row_position > first_row && group_index != previous_group {
                display.rectangles.push(RectPrimitive {
                    x: 0.0,
                    y: row_top,
                    width: viewport_width.max(1.0),
                    height: 1.0,
                    color: Rgba::new(0.32, 0.38, 0.48, 0.35),
                    object_id: crate::NO_OBJECT_ID,
                    shape: RectShape::Rectangle,
                });
            }
            previous_group = group_index;
            visible_rows.push(VariantVisibleRow {
                sample_index,
                top: row_top,
                bottom: row_bottom,
                group_index,
            });
        }

        let cell_gap = if effective_row_height >= 8.0 {
            1.0
        } else if effective_row_height >= 5.0 {
            0.5
        } else {
            0.0
        };
        let cell_height = (effective_row_height - 2.0 * cell_gap).max(1.0);
        let draw_phase_marks = matches!(
            settings.genotype_color_mode,
            VariantGenotypeColorMode::Genotype
        ) && effective_row_height >= 6.0;

        // Only variants on or near the screen get cells, so the rest of the loaded margin
        // costs nothing here.
        let in_view = visible_variant_indices
            .iter()
            .copied()
            .filter(|&index| {
                let record = &query.records[index];
                record.end > cells_start && record.start < cells_end
            })
            .collect::<Vec<_>>();

        let mut column_start = 0;
        while column_start < in_view.len() {
            let first = &query.records[in_view[column_start]];
            let (x, span_width) = variant_geometry(first, viewport);
            let mut column_end = column_start + 1;
            let (cell_x, cell_width) = if span_width >= VARIANT_GENOTYPE_COLUMN_WIDTH {
                (x, span_width)
            } else {
                // Variants too close to draw side by side share one column, which shows the
                // most notable call among them rather than whichever happened to draw last.
                while column_end < in_view.len() {
                    let next = &query.records[in_view[column_end]];
                    let (next_x, next_span) = variant_geometry(next, viewport);
                    if next_span >= VARIANT_GENOTYPE_COLUMN_WIDTH
                        || next_x >= x + VARIANT_GENOTYPE_COLUMN_WIDTH
                    {
                        break;
                    }
                    column_end += 1;
                }
                (
                    x - (VARIANT_GENOTYPE_COLUMN_WIDTH - span_width) * 0.5,
                    VARIANT_GENOTYPE_COLUMN_WIDTH,
                )
            };
            let members = &in_view[column_start..column_end];
            column_start = column_end;
            let aggregated = members.len() > 1;
            let object_id = crate::offset_object_id(options.object_id_base, members[0]);

            for row in &visible_rows {
                let mut best: Option<(u8, Rgba, bool)> = None;
                for &record_index in members {
                    let variant = &query.records[record_index];
                    let Some(genotype) = find_sample_genotype(variant, row.sample_index) else {
                        continue;
                    };
                    let (mut color, priority) =
                        genotype_cell_color(genotype, settings, &genotype_coloring);
                    if !variant_passes_filters(variant) {
                        color.alpha *= 0.38;
                    }
                    if best.is_none_or(|(best_priority, _, _)| priority > best_priority) {
                        best = Some((priority, color, variant_genotype_is_phased(genotype)));
                    }
                }
                let (color, loaded, phased) = match best {
                    Some((_, color, phased)) => (color, true, phased),
                    None => (NOT_LOADED_COLOR, false, false),
                };
                let cell_y = row.top + cell_gap;
                cells.push(
                    &mut display,
                    RectPrimitive {
                        x: cell_x,
                        y: cell_y,
                        width: cell_width,
                        height: cell_height,
                        color,
                        object_id,
                        shape: RectShape::Rectangle,
                    },
                    cell_gap == 0.0,
                    loaded,
                    aggregated,
                );

                if draw_phase_marks && !aggregated && phased {
                    cells.push_overlay(
                        &mut display,
                        RectPrimitive {
                            x: cell_x,
                            y: cell_y,
                            width: (cell_width * 0.25).clamp(1.5, 2.5),
                            height: cell_height,
                            color: Rgba::new(0.10, 0.14, 0.22, 0.72),
                            object_id,
                            shape: RectShape::Rectangle,
                        },
                    );
                }

                if selected_sample == Some(row.sample_index)
                    && options
                        .selected_record
                        .is_some_and(|selected| members.contains(&selected))
                {
                    cells.push_overlay(
                        &mut display,
                        RectPrimitive {
                            x: cell_x - 1.5,
                            y: row.top,
                            width: cell_width + 3.0,
                            height: effective_row_height,
                            color: Rgba::new(0.08, 0.26, 0.66, 0.32),
                            object_id,
                            shape: RectShape::Rectangle,
                        },
                    );
                }
            }
            cells.finish_column(&mut display);
        }
    }

    let primitive_count = display.rectangles.len();
    VariantLayout {
        display_list: display,
        stats: TrackLayoutStats {
            input_records: query.records.len(),
            rendered_records: rendered,
            hidden_records: query.records.len().saturating_sub(rendered),
            primitive_count,
            ..TrackLayoutStats::default()
        },
        site_band_bottom,
        rows_top,
        effective_row_height,
        visible_rows,
        sample_order: ordering
            .rows
            .into_iter()
            .map(|(sample, _)| sample)
            .collect(),
        group_labels: ordering.group_labels,
        site_legend: site_coloring.legend,
        genotype_legend,
        genotype_cells_not_loaded: cells.not_loaded,
        genotype_cells_aggregated: cells.aggregated,
        genotype_cells_dropped: cells.dropped,
        auto_site_range: site_coloring.auto_range,
        auto_genotype_range,
    }
}

/// What a legend shows for one colour mode, and what in it the user can change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantColorLegend {
    pub items: Vec<VariantColorLegendItem>,
    /// Set when the items are the values of a categorical field: the key their colour
    /// overrides are stored under in [`VariantTrackSettings::category_colors`].
    pub category_key: Option<String>,
    /// Set when the field is numeric with a fixed range: the key it is stored under in
    /// [`VariantTrackSettings::field_color_ranges`], and the range in effect.
    pub range: Option<(String, VariantColorRange)>,
    /// The field is coloured by the log rarity stops rather than a range.
    pub rarity: bool,
}

impl VariantColorLegend {
    fn from_coloring(coloring: FieldColoring) -> Self {
        let range = match coloring.scale {
            FieldColorScale::Numeric { min, max }
            | FieldColorScale::CopyNumber { min, max, .. } => {
                coloring.color_key.clone().map(|key| {
                    (
                        key,
                        VariantColorRange {
                            min: min as f32,
                            max: max as f32,
                        },
                    )
                })
            }
            _ => None,
        };
        Self {
            category_key: matches!(coloring.scale, FieldColorScale::Categorical(_))
                .then(|| coloring.color_key.clone())
                .flatten(),
            rarity: matches!(coloring.scale, FieldColorScale::Rarity),
            range,
            items: coloring.legend,
        }
    }
}

/// The site-band and genotype-cell legends for `settings`, exactly as the track is drawn.
/// Categorical legends list the values among the loaded records.
#[must_use]
pub fn variant_color_legends(
    query: &VariantQuery,
    settings: &VariantTrackSettings,
) -> (VariantColorLegend, VariantColorLegend) {
    (
        VariantColorLegend::from_coloring(build_site_coloring(
            Some(&query.header),
            &query.records,
            settings,
        )),
        VariantColorLegend::from_coloring(build_genotype_coloring(
            &query.header,
            &query.records,
            settings,
        )),
    )
}

/// Numeric colour ranges the active colour modes need and `settings` does not store yet, taken
/// from the loaded records. The host stores them once so the scale stays fixed while the view
/// moves; a field whose loaded values are all equal is left until there is a real range.
#[must_use]
pub fn variant_unstored_color_ranges(
    query: &VariantQuery,
    settings: &VariantTrackSettings,
) -> Vec<(String, VariantColorRange)> {
    let site = build_site_coloring(Some(&query.header), &query.records, settings).auto_range;
    let genotype = (settings.show_genotypes && !query.header.samples.is_empty())
        .then(|| build_genotype_coloring(&query.header, &query.records, settings).auto_range)
        .flatten();
    site.into_iter()
        .chain(genotype)
        .filter(|(_, range)| range.min < range.max)
        .collect()
}

/// Emits genotype cells, joining a column's vertically adjacent cells of one colour into a
/// single rectangle when rows touch, and counting what a reader of the track needs to be told.
#[derive(Default)]
struct GenotypeCellSink {
    run: Option<RectPrimitive>,
    emitted: usize,
    not_loaded: usize,
    aggregated: usize,
    dropped: usize,
}

impl GenotypeCellSink {
    fn push(
        &mut self,
        display: &mut DisplayList,
        cell: RectPrimitive,
        rows_touch: bool,
        loaded: bool,
        aggregated: bool,
    ) {
        self.not_loaded += usize::from(!loaded);
        self.aggregated += usize::from(aggregated);
        if rows_touch
            && let Some(run) = &mut self.run
            && run.color == cell.color
            && (run.y + run.height - cell.y).abs() < 0.01
        {
            run.height = cell.y + cell.height - run.y;
            return;
        }
        self.finish_column(display);
        self.run = Some(cell);
    }

    fn push_overlay(&mut self, display: &mut DisplayList, overlay: RectPrimitive) {
        // An overlay belongs on top of its own cell, so the pending run is written first.
        self.finish_column(display);
        self.emit(display, overlay);
    }

    fn finish_column(&mut self, display: &mut DisplayList) {
        if let Some(run) = self.run.take() {
            self.emit(display, run);
        }
    }

    fn emit(&mut self, display: &mut DisplayList, rectangle: RectPrimitive) {
        if self.emitted >= MAX_VARIANT_GENOTYPE_CELLS_RENDERED {
            self.dropped += 1;
            return;
        }
        self.emitted += 1;
        display.rectangles.push(rectangle);
    }
}

/// Shared colour helper used by both `layout_variants` and `layout_variant_query`. It has no
/// header and sees one record, so numeric fields use their stored range (or `0..1`).
pub(crate) fn site_color_for_standalone_variant(
    variant: &VariantRecord,
    settings: &VariantTrackSettings,
) -> Rgba {
    let coloring = build_site_coloring(None, std::slice::from_ref(variant), settings);
    site_color_for_variant(variant, settings, &coloring)
}

const NO_VALUE_COLOR: Rgba = Rgba::new(0.56, 0.58, 0.62, 0.78);
/// A gVCF reference block (`<NON_REF>` only): present, but not a variant.
const REFERENCE_BLOCK_COLOR: Rgba = Rgba::new(0.62, 0.66, 0.72, 0.38);
const NO_CALL_COLOR: Rgba = Rgba::new(0.80, 0.82, 0.85, 0.68);
/// A genotype the reader did not load. Deliberately unlike the no-call grey: it means "unknown
/// here", not "the caller made no call".
const NOT_LOADED_COLOR: Rgba = Rgba::new(0.93, 0.78, 0.46, 0.30);
const HOM_REF_COLOR: Rgba = Rgba::new(0.75, 0.84, 0.93, 0.92);
const HET_COLOR: Rgba = Rgba::new(0.16, 0.56, 0.88, 0.96);
const HOM_ALT_COLOR: Rgba = Rgba::new(0.86, 0.24, 0.22, 0.96);
const PARTIAL_CALL_COLOR: Rgba = Rgba::new(0.62, 0.30, 0.78, 0.96);
const FLAG_TRUE_COLOR: Rgba = Rgba::new(0.12, 0.60, 0.66, 0.96);
const FREQUENCY_BAR_REF_COLOR: Rgba = Rgba::new(0.18, 0.44, 0.80, 0.94);
const FREQUENCY_BAR_ALT_COLOR: Rgba = Rgba::new(0.86, 0.22, 0.22, 0.96);

/// `INFO` fields that hold a population allele frequency. Coloured by rarity unless the user
/// has set a range for them, as IGV does.
const FREQUENCY_INFO_FIELDS: [&str; 11] = [
    "GMAF",
    "gnomAD_AF",
    "gnomADe_AF",
    "gnomADg_AF",
    "gnomAD_exomes_AF",
    "gnomAD_genomes_AF",
    "AF_joint",
    "AF_grpmax",
    "AF_popmax",
    "MAX_AF",
    "ExAC_AF",
];

fn is_frequency_info_field(key: &str) -> bool {
    FREQUENCY_INFO_FIELDS
        .iter()
        .any(|field| field.eq_ignore_ascii_case(key))
}

fn with_alpha_scale(color: Rgba, scale: f32) -> Rgba {
    Rgba::new(color.red, color.green, color.blue, color.alpha * scale)
}

fn rgba_from_bytes(color: [u8; 4]) -> Rgba {
    Rgba::new(
        f32::from(color[0]) / 255.0,
        f32::from(color[1]) / 255.0,
        f32::from(color[2]) / 255.0,
        f32::from(color[3]) / 255.0,
    )
}

/// How the several values of one field combine into the number a record is coloured by.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Aggregation {
    /// The largest value: for a score, the most severe allele.
    Max,
    /// The smallest value: for a frequency coloured by rarity, the rarest allele.
    Min,
    /// The total: what an allele frequency across alternate alleles means.
    Sum,
    First,
}

/// Colours for the values of a categorical field. A value's colour depends only on the field
/// and the value, so it is the same in every view, session and track.
struct CategoryColors {
    field_id: String,
    overrides: BTreeMap<String, Rgba>,
    wildcard: Option<Rgba>,
}

impl CategoryColors {
    fn new(field_id: &str, table: Option<&BTreeMap<String, [u8; 4]>>) -> Self {
        let mut overrides = BTreeMap::new();
        let mut wildcard = None;
        for (value, &color) in table.into_iter().flatten() {
            if value == "*" {
                wildcard = Some(rgba_from_bytes(color));
            } else {
                overrides.insert(value.clone(), rgba_from_bytes(color));
            }
        }
        Self {
            field_id: field_id.to_owned(),
            overrides,
            wildcard,
        }
    }

    fn color(&self, value: &str) -> Rgba {
        self.overrides
            .get(value)
            .copied()
            .or(self.wildcard)
            .or_else(|| builtin_category_color(&self.field_id, value))
            .unwrap_or_else(|| variant_category_color(value))
    }
}

/// The colour a categorical value gets when nothing more specific applies: a pure function of
/// the value. Exposed so legends and other tracks colour the same value the same way.
#[must_use]
pub fn variant_category_color(value: &str) -> Rgba {
    categorical_palette_color(stable_category_hash(value))
}

/// Built-in colours for well-known annotation fields, matched case-insensitively. A compound
/// value such as `Pathogenic/Likely_pathogenic` is coloured by its first part.
fn builtin_category_color(field_id: &str, value: &str) -> Option<Rgba> {
    let first = value
        .split(['/', '|', ',', '&'])
        .next()
        .unwrap_or(value)
        .trim()
        .to_ascii_lowercase();
    let rgb = |red: u8, green: u8, blue: u8| Some(rgba_from_bytes([red, green, blue, 242]));
    if field_id.eq_ignore_ascii_case("CLNSIG") {
        return match first.as_str() {
            "pathogenic" => rgb(204, 32, 38),
            "likely_pathogenic" => rgb(236, 112, 58),
            "uncertain_significance" => rgb(150, 150, 156),
            "likely_benign" => rgb(118, 186, 118),
            "benign" => rgb(40, 140, 62),
            "conflicting_interpretations_of_pathogenicity"
            | "conflicting_classifications_of_pathogenicity" => rgb(218, 178, 36),
            "drug_response" => rgb(112, 88, 190),
            "risk_factor" => rgb(226, 138, 152),
            "association" => rgb(60, 130, 196),
            "protective" => rgb(36, 152, 166),
            "affects" => rgb(140, 96, 60),
            "other" | "not_provided" => rgb(186, 188, 194),
            _ => None,
        };
    }
    if field_id.eq_ignore_ascii_case("SVTYPE") {
        return match first.as_str() {
            "del" => rgb(204, 50, 50),
            "dup" => rgb(38, 114, 204),
            "ins" => rgb(148, 76, 198),
            "inv" => rgb(36, 152, 152),
            "bnd" | "tra" => rgb(230, 136, 30),
            "cnv" => rgb(140, 96, 60),
            _ => None,
        };
    }
    if field_id.eq_ignore_ascii_case("VT") {
        return match first.as_str() {
            "snp" | "snv" => rgb(38, 114, 204),
            "indel" => rgb(148, 76, 198),
            "mnp" | "mnv" => rgb(36, 152, 152),
            "sv" => rgb(204, 50, 50),
            _ => None,
        };
    }
    None
}

enum FieldColorScale {
    None,
    Frequency {
        min: f64,
        max: f64,
    },
    /// Log-spaced rarity stops; see [`rarity_color`].
    Rarity,
    Numeric {
        min: f64,
        max: f64,
    },
    CopyNumber {
        min: f64,
        mid: f64,
        max: f64,
    },
    Flag,
    Categorical(CategoryColors),
}

/// Everything needed to colour records or genotype cells by one field.
struct FieldColoring {
    scale: FieldColorScale,
    /// The field is `Number=R`: its first value belongs to the reference allele and is skipped.
    skip_reference: bool,
    aggregation: Aggregation,
    legend: Vec<VariantColorLegendItem>,
    auto_range: Option<(String, VariantColorRange)>,
    /// The `INFO/<id>` or `FORMAT/<id>` key this field's range and colour table are stored
    /// under; `None` for the fixed modes.
    color_key: Option<String>,
    /// The track's rarity stops, for a field coloured by rarity; empty uses the defaults.
    rarity_stops: Vec<VariantRarityStop>,
}

impl FieldColoring {
    fn fixed(legend: Vec<VariantColorLegendItem>) -> Self {
        Self::scaled(FieldColorScale::None, legend)
    }

    fn scaled(scale: FieldColorScale, legend: Vec<VariantColorLegendItem>) -> Self {
        Self {
            scale,
            skip_reference: false,
            aggregation: Aggregation::First,
            legend,
            auto_range: None,
            color_key: None,
            rarity_stops: Vec::new(),
        }
    }

    fn keyed(mut self, color_key: &str) -> Self {
        self.color_key = Some(color_key.to_owned());
        self
    }

    fn numeric(&self, value: &VariantValue) -> Option<f64> {
        aggregate_numeric(value, self.skip_reference, self.aggregation)
    }

    fn categorical(&self, value: &VariantValue) -> Option<String> {
        first_categorical_value(value, self.skip_reference)
    }
}

fn legend_item(label: impl Into<String>, color: Rgba) -> VariantColorLegendItem {
    VariantColorLegendItem {
        label: label.into(),
        color,
    }
}

fn format_percent(frequency: f32) -> String {
    let percent = f64::from(frequency) * 100.0;
    let text = if percent >= 1.0 {
        format!("{percent:.1}")
    } else {
        format!("{percent:.4}")
    };
    format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
}

/// One entry per stop, most common first; the ends say that they extend beyond the stop.
fn rarity_legend(stops: &[VariantRarityStop]) -> Vec<VariantColorLegendItem> {
    let last = stops.len().saturating_sub(1);
    let mut legend = stops
        .iter()
        .enumerate()
        .map(|(index, stop)| {
            let prefix = if index == 0 {
                "≥ "
            } else if index == last {
                "≤ "
            } else {
                ""
            };
            legend_item(
                format!("{prefix}{}", format_percent(stop.frequency)),
                rarity_stop_color(stop),
            )
        })
        .collect::<Vec<_>>();
    legend.push(legend_item("No value", NO_VALUE_COLOR));
    legend
}

fn numeric_legend(min: f64, max: f64) -> Vec<VariantColorLegendItem> {
    let middle = (min + max) * 0.5;
    vec![
        legend_item(format_scale_value(min), sequential_numeric_color(0.0)),
        legend_item(format_scale_value(middle), sequential_numeric_color(0.5)),
        legend_item(format_scale_value(max), sequential_numeric_color(1.0)),
        legend_item("No value", NO_VALUE_COLOR),
    ]
}

fn format_scale_value(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude >= 100.0 || value.fract() == 0.0 {
        format!("{value:.0}")
    } else if magnitude >= 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.3}")
    }
}

/// A fixed range for a numeric field, and whether it should be stored. Order of preference: the
/// stored range for the field, then the older single min/max pair, then the loaded records.
fn numeric_field_range(
    stored: Option<VariantColorRange>,
    legacy_min: Option<f32>,
    legacy_max: Option<f32>,
    observed: impl FnOnce() -> Option<(f64, f64)>,
    fallback: (f64, f64),
) -> ((f64, f64), Option<VariantColorRange>) {
    if let Some(range) = stored {
        return ((f64::from(range.min), f64::from(range.max)), None);
    }
    let observed = observed();
    let (observed_min, observed_max) = observed.unwrap_or(fallback);
    let min = legacy_min.map_or(observed_min, f64::from);
    let max = legacy_max.map_or(observed_max, f64::from);
    // Only a range taken wholly from the data is offered for storing; a partly typed one is
    // the user's and stays in the fields they typed it into.
    let latch = (legacy_min.is_none() && legacy_max.is_none())
        .then_some(observed)
        .flatten()
        .map(|(min, max)| VariantColorRange {
            min: min as f32,
            max: max as f32,
        });
    ((min, max), latch)
}

fn observed_range(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for value in values {
        range = Some(range.map_or((value, value), |(min, max)| {
            (min.min(value), max.max(value))
        }));
    }
    range
}

/// Distinct categorical values among the loaded records, as legend entries. The listing depends
/// on what is loaded; each value's colour does not.
fn categorical_legend(
    colors: &CategoryColors,
    values: impl Iterator<Item = String>,
) -> Vec<VariantColorLegendItem> {
    let mut distinct = BTreeSet::new();
    for value in values {
        distinct.insert(value);
        if distinct.len() >= MAX_VARIANT_CATEGORICAL_VALUES {
            break;
        }
    }
    let total = distinct.len();
    let mut legend = distinct
        .into_iter()
        .take(MAX_VARIANT_LEGEND_ITEMS)
        .map(|value| {
            let color = colors.color(&value);
            legend_item(value, color)
        })
        .collect::<Vec<_>>();
    if total > MAX_VARIANT_LEGEND_ITEMS {
        legend.push(legend_item(
            format!("… {} more", total - MAX_VARIANT_LEGEND_ITEMS),
            NO_VALUE_COLOR,
        ));
    }
    legend
}

fn field_schema<'a>(
    schemas: &'a [VariantFieldSchema],
    key: &str,
) -> Option<&'a VariantFieldSchema> {
    schemas.iter().find(|schema| schema.id == key)
}

fn build_site_coloring(
    header: Option<&VariantHeader>,
    records: &[VariantRecord],
    settings: &VariantTrackSettings,
) -> FieldColoring {
    match &settings.color_mode {
        VariantColorMode::Type => FieldColoring::fixed(vec![
            legend_item("SNV", variant_color(&rgv_model::VariantType::Snv)),
            legend_item("INS", variant_color(&rgv_model::VariantType::Insertion)),
            legend_item("DEL", variant_color(&rgv_model::VariantType::Deletion)),
            legend_item(
                "SV/Other",
                variant_color(&rgv_model::VariantType::Inversion),
            ),
        ]),
        VariantColorMode::Genotype => FieldColoring::fixed(vec![
            legend_item("Hom Alt", HOM_ALT_COLOR),
            legend_item("Het", Rgba::new(0.94, 0.54, 0.12, 0.96)),
            legend_item("Hom Ref", Rgba::new(0.22, 0.48, 0.82, 0.96)),
        ]),
        VariantColorMode::AlleleFrequency { bars: true }
        | VariantColorMode::AlleleFraction { bars: true }
        | VariantColorMode::CarrierFraction { bars: true } => FieldColoring::fixed(vec![
            legend_item("ALT", FREQUENCY_BAR_ALT_COLOR),
            legend_item("REF", FREQUENCY_BAR_REF_COLOR),
            legend_item("Missing", NO_VALUE_COLOR),
        ]),
        VariantColorMode::AlleleFrequency { bars: false }
        | VariantColorMode::AlleleFraction { bars: false }
            if settings.frequency_color_scale == VariantFrequencyColorScale::Rarity =>
        {
            FieldColoring::scaled(
                FieldColorScale::Rarity,
                rarity_legend(settings.effective_rarity_stops()),
            )
        }
        VariantColorMode::AlleleFrequency { bars: false }
        | VariantColorMode::AlleleFraction { bars: false }
        | VariantColorMode::CarrierFraction { bars: false } => {
            let min = f64::from(settings.color_scale_min.unwrap_or(0.0));
            let max = f64::from(settings.color_scale_max.unwrap_or(1.0));
            let ramp =
                |value: f64| frequency_ramp_color(value as f32, Some(min as f32), Some(max as f32));
            FieldColoring::scaled(
                FieldColorScale::Frequency { min, max },
                vec![
                    legend_item(format!("{min:.2}"), ramp(min)),
                    legend_item(format!("{:.2}", (min + max) * 0.5), ramp((min + max) * 0.5)),
                    legend_item(format!("{max:.2}"), ramp(max)),
                    legend_item("Missing", NO_VALUE_COLOR),
                ],
            )
        }
        VariantColorMode::InfoField { key } => {
            let schema = header.and_then(|header| field_schema(&header.info, key));
            let value_type = schema.map(|schema| schema.value_type).or_else(|| {
                records.iter().find_map(|record| {
                    info_field(record, key).map(|field| variant_value_type(&field.value))
                })
            });
            let color_key = variant_info_color_key(key);
            let skip_reference = schema.is_some_and(|schema| schema.number == "R");
            match value_type {
                Some(VariantValueType::Flag) => FieldColoring::scaled(
                    FieldColorScale::Flag,
                    vec![
                        legend_item(format!("{key} present"), FLAG_TRUE_COLOR),
                        legend_item("Absent", NO_VALUE_COLOR),
                    ],
                )
                .keyed(&color_key),
                Some(VariantValueType::Integer | VariantValueType::Float) => {
                    let stored = settings.field_color_ranges.get(&color_key).copied();
                    if stored.is_none() && is_frequency_info_field(key) {
                        return FieldColoring {
                            scale: FieldColorScale::Rarity,
                            skip_reference,
                            aggregation: Aggregation::Min,
                            legend: rarity_legend(settings.effective_rarity_stops()),
                            auto_range: None,
                            color_key: Some(color_key),
                            rarity_stops: settings.effective_rarity_stops().to_vec(),
                        };
                    }
                    let aggregation = if key.eq_ignore_ascii_case("AF") {
                        Aggregation::Sum
                    } else {
                        Aggregation::Max
                    };
                    let ((min, max), latch) = numeric_field_range(
                        stored,
                        settings.color_scale_min,
                        settings.color_scale_max,
                        || {
                            observed_range(records.iter().filter_map(|record| {
                                aggregate_numeric(
                                    &info_field(record, key)?.value,
                                    skip_reference,
                                    aggregation,
                                )
                            }))
                        },
                        (0.0, 1.0),
                    );
                    FieldColoring {
                        scale: FieldColorScale::Numeric { min, max },
                        skip_reference,
                        aggregation,
                        legend: numeric_legend(min, max),
                        auto_range: latch.map(|range| (color_key.clone(), range)),
                        color_key: Some(color_key),
                        rarity_stops: Vec::new(),
                    }
                }
                Some(VariantValueType::String) | None => {
                    let colors = CategoryColors::new(key, settings.category_colors.get(&color_key));
                    let legend = categorical_legend(
                        &colors,
                        records.iter().filter_map(|record| {
                            first_categorical_value(&info_field(record, key)?.value, skip_reference)
                        }),
                    );
                    FieldColoring {
                        scale: FieldColorScale::Categorical(colors),
                        skip_reference,
                        aggregation: Aggregation::First,
                        legend,
                        auto_range: None,
                        color_key: Some(color_key),
                        rarity_stops: Vec::new(),
                    }
                }
            }
        }
    }
}

fn site_color_for_variant(
    variant: &VariantRecord,
    settings: &VariantTrackSettings,
    coloring: &FieldColoring,
) -> Rgba {
    let frequency_color = |frequency: Option<VariantFrequency>| {
        frequency.map_or(NO_VALUE_COLOR, |frequency| match coloring.scale {
            FieldColorScale::Rarity => rarity_color_with(
                f64::from(frequency.rarest),
                settings.effective_rarity_stops(),
            ),
            FieldColorScale::Frequency { min, max } => {
                frequency_ramp_color(frequency.total, Some(min as f32), Some(max as f32))
            }
            _ => frequency_ramp_color(
                frequency.total,
                settings.color_scale_min,
                settings.color_scale_max,
            ),
        })
    };
    match &settings.color_mode {
        // A gVCF reference block is not a variant: it is drawn muted, not in the colour of the
        // symbolic structural variants its `<NON_REF>` allele would otherwise be taken for.
        VariantColorMode::Type if variant_is_reference_block(variant) => REFERENCE_BLOCK_COLOR,
        VariantColorMode::Type => variant_color(
            variant
                .variant_types
                .first()
                .unwrap_or(&rgv_model::VariantType::Complex),
        ),
        VariantColorMode::Genotype => genotype_color(variant),
        VariantColorMode::AlleleFrequency { .. } => {
            frequency_color(variant_allele_frequency_detail(variant))
        }
        VariantColorMode::AlleleFraction { .. } => {
            frequency_color(variant_allele_fraction_detail(variant))
        }
        VariantColorMode::CarrierFraction { .. } => {
            let (min, max) = match coloring.scale {
                FieldColorScale::Frequency { min, max } => (Some(min as f32), Some(max as f32)),
                _ => (settings.color_scale_min, settings.color_scale_max),
            };
            variant_carrier_fraction(variant).map_or(NO_VALUE_COLOR, |fraction| {
                frequency_ramp_color(fraction, min, max)
            })
        }
        VariantColorMode::InfoField { key } => info_field(variant, key)
            .map_or(NO_VALUE_COLOR, |field| {
                evaluate_field_color(field, coloring, NO_VALUE_COLOR)
            }),
    }
}

fn build_genotype_coloring(
    header: &VariantHeader,
    records: &[VariantRecord],
    settings: &VariantTrackSettings,
) -> FieldColoring {
    let not_loaded = || legend_item("Not loaded", NOT_LOADED_COLOR);
    match &settings.genotype_color_mode {
        VariantGenotypeColorMode::Genotype => FieldColoring::fixed(vec![
            legend_item("Hom Ref", HOM_REF_COLOR),
            legend_item("Het", HET_COLOR),
            legend_item("Hom Alt", HOM_ALT_COLOR),
            legend_item("Partial Call", PARTIAL_CALL_COLOR),
            legend_item("No Call", NO_CALL_COLOR),
            not_loaded(),
        ]),
        VariantGenotypeColorMode::MethylationRate => FieldColoring::fixed(vec![
            legend_item("0%", methylation_rate_color(0.0)),
            legend_item("50%", methylation_rate_color(0.5)),
            legend_item("100%", methylation_rate_color(1.0)),
            legend_item(
                format!("GB<{}", settings.methylation_min_base_count),
                NO_CALL_COLOR,
            ),
            not_loaded(),
        ]),
        VariantGenotypeColorMode::FormatField { key } => {
            let color_key = variant_format_color_key(key);
            let stored = settings.field_color_ranges.get(&color_key).copied();
            let schema = field_schema(&header.formats, key);
            let skip_reference = schema.is_some_and(|schema| schema.number == "R");
            let genotype_fields = || {
                records.iter().flat_map(|record| {
                    record.genotypes.iter().filter_map(|genotype| {
                        genotype.fields.iter().find(|field| field.key == *key)
                    })
                })
            };
            if key.eq_ignore_ascii_case("CN") {
                let (min, max) = stored.map_or_else(
                    || {
                        (
                            f64::from(settings.genotype_color_scale_min.unwrap_or(0.0)),
                            f64::from(settings.genotype_color_scale_max.unwrap_or(4.0)),
                        )
                    },
                    |range| (f64::from(range.min), f64::from(range.max)),
                );
                let mid = 2.0_f64.clamp(min, max);
                return FieldColoring::scaled(
                    FieldColorScale::CopyNumber { min, mid, max },
                    vec![
                        legend_item(
                            format!("CN {min:.0}"),
                            copy_number_diverging_color(min, min, mid, max),
                        ),
                        legend_item(
                            format!("CN {mid:.0}"),
                            copy_number_diverging_color(mid, min, mid, max),
                        ),
                        legend_item(
                            format!("CN {max:.0}+"),
                            copy_number_diverging_color(max, min, mid, max),
                        ),
                        not_loaded(),
                    ],
                )
                .keyed(&color_key);
            }
            let value_type = schema.map(|schema| schema.value_type).or_else(|| {
                genotype_fields()
                    .next()
                    .map(|field| variant_value_type(&field.value))
            });
            match value_type {
                Some(VariantValueType::Integer | VariantValueType::Float) => {
                    let aggregation = Aggregation::Max;
                    let ((min, max), latch) = numeric_field_range(
                        stored,
                        settings.genotype_color_scale_min,
                        settings.genotype_color_scale_max,
                        || {
                            observed_range(genotype_fields().filter_map(|field| {
                                aggregate_numeric(&field.value, skip_reference, aggregation)
                            }))
                        },
                        (0.0, 100.0),
                    );
                    let mut legend = numeric_legend(min, max);
                    legend.push(not_loaded());
                    FieldColoring {
                        scale: FieldColorScale::Numeric { min, max },
                        skip_reference,
                        aggregation,
                        legend,
                        auto_range: latch.map(|range| (color_key.clone(), range)),
                        color_key: Some(color_key),
                        rarity_stops: Vec::new(),
                    }
                }
                Some(VariantValueType::Flag) => FieldColoring::scaled(
                    FieldColorScale::Flag,
                    vec![
                        legend_item(format!("{key} true"), FLAG_TRUE_COLOR),
                        legend_item("Absent", NO_CALL_COLOR),
                        not_loaded(),
                    ],
                )
                .keyed(&color_key),
                Some(VariantValueType::String) | None => {
                    let colors = CategoryColors::new(key, settings.category_colors.get(&color_key));
                    let mut legend = categorical_legend(
                        &colors,
                        genotype_fields().filter_map(|field| {
                            first_categorical_value(&field.value, skip_reference)
                        }),
                    );
                    legend.push(not_loaded());
                    FieldColoring {
                        scale: FieldColorScale::Categorical(colors),
                        skip_reference,
                        aggregation: Aggregation::First,
                        legend,
                        auto_range: None,
                        color_key: Some(color_key),
                        rarity_stops: Vec::new(),
                    }
                }
            }
        }
    }
}

/// The colour of one loaded genotype, and how notable it is. When several variants share a
/// screen column the most notable cell is the one shown: an alternate call is never hidden
/// behind reference calls next to it.
fn genotype_cell_color(
    genotype: &VariantGenotype,
    settings: &VariantTrackSettings,
    coloring: &FieldColoring,
) -> (Rgba, u8) {
    match &settings.genotype_color_mode {
        VariantGenotypeColorMode::Genotype => match variant_genotype_category(genotype) {
            VariantGenotypeCategory::NoCall => (NO_CALL_COLOR, 1),
            VariantGenotypeCategory::HomRef => (HOM_REF_COLOR, 2),
            VariantGenotypeCategory::Partial => (PARTIAL_CALL_COLOR, 3),
            VariantGenotypeCategory::Het => (HET_COLOR, 4),
            VariantGenotypeCategory::HomAlt => (HOM_ALT_COLOR, 5),
        },
        VariantGenotypeColorMode::MethylationRate => {
            let gb = genotype_numeric_field(genotype, "GB");
            let mr = genotype_numeric_field(genotype, "MR");
            match (gb, mr) {
                (Some(good_bases), Some(rate))
                    if good_bases >= f64::from(settings.methylation_min_base_count) =>
                {
                    (
                        methylation_rate_color((rate / 100.0).clamp(0.0, 1.0) as f32),
                        2,
                    )
                }
                _ => (NO_CALL_COLOR, 1),
            }
        }
        VariantGenotypeColorMode::FormatField { key } => genotype
            .fields
            .iter()
            .find(|field| field.key == *key)
            .map_or((NO_CALL_COLOR, 1), |field| {
                let color = evaluate_field_color(field, coloring, NO_CALL_COLOR);
                (color, if color == NO_CALL_COLOR { 1 } else { 2 })
            }),
    }
}

fn evaluate_field_color(field: &VariantField, coloring: &FieldColoring, missing: Rgba) -> Rgba {
    match &coloring.scale {
        FieldColorScale::CopyNumber { min, mid, max } => {
            coloring.numeric(&field.value).map_or(missing, |value| {
                copy_number_diverging_color(value, *min, *mid, *max)
            })
        }
        FieldColorScale::Numeric { min, max } => {
            coloring.numeric(&field.value).map_or(missing, |value| {
                sequential_numeric_color(normalize_unit(value, *min, *max))
            })
        }
        FieldColorScale::Rarity => coloring.numeric(&field.value).map_or(missing, |value| {
            rarity_color_with(value, &coloring.rarity_stops)
        }),
        FieldColorScale::Flag => match field.value {
            VariantValue::Flag(true) => FLAG_TRUE_COLOR,
            _ => missing,
        },
        FieldColorScale::Categorical(colors) => coloring
            .categorical(&field.value)
            .map_or(missing, |value| colors.color(&value)),
        FieldColorScale::Frequency { min, max } => {
            coloring.numeric(&field.value).map_or(missing, |value| {
                frequency_ramp_color(value as f32, Some(*min as f32), Some(*max as f32))
            })
        }
        FieldColorScale::None => missing,
    }
}

/// Packs overlapping site markers into rows. The row count is bounded by what the band can
/// show at a legible height; a record that fits in no row goes to the row that frees up
/// soonest, so overflow is spread instead of piling onto the first row.
fn pack_site_band_rows(
    records: &[VariantRecord],
    visible_indices: &[usize],
    viewport: Viewport,
    display_mode: FeatureDisplayMode,
    site_band_height: f32,
) -> Vec<usize> {
    if display_mode == FeatureDisplayMode::Collapsed || visible_indices.len() <= 1 {
        return vec![0; visible_indices.len()];
    }
    let minimum_row_height = if display_mode == FeatureDisplayMode::Squished {
        3.0
    } else {
        6.0
    };
    let max_rows = ((site_band_height / minimum_row_height).floor() as usize).clamp(1, 64);
    let mut row_ends: Vec<f32> = Vec::new();
    let mut row_counts: Vec<usize> = Vec::new();
    let mut assignments = Vec::with_capacity(visible_indices.len());
    for &record_index in visible_indices {
        let variant = &records[record_index];
        let (x, span_width) = variant_geometry(variant, viewport);
        let width = span_width.max(4.0);
        let right = x + width + 2.0;
        let placed_row = row_ends
            .iter()
            .position(|&end_x| end_x <= x)
            .unwrap_or_else(|| {
                if row_ends.len() < max_rows {
                    row_ends.push(right);
                    row_counts.push(0);
                    row_ends.len() - 1
                } else {
                    (0..row_ends.len())
                        .min_by(|&left, &right| {
                            row_ends[left]
                                .total_cmp(&row_ends[right])
                                .then(row_counts[left].cmp(&row_counts[right]))
                        })
                        .unwrap_or(0)
                }
            });
        row_ends[placed_row] = row_ends[placed_row].max(right);
        row_counts[placed_row] += 1;
        assignments.push(placed_row);
    }
    assignments
}

fn resolve_anchor_record_index(
    records: &[VariantRecord],
    locus: Option<&VariantSampleSortLocus>,
    selected_record: Option<usize>,
    viewport_interval: Option<(u64, u64)>,
) -> Option<usize> {
    if let Some(locus) = locus {
        let on_contig = records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.contig == locus.contig)
            .collect::<Vec<_>>();
        let candidates = if on_contig.is_empty() {
            records.iter().enumerate().collect::<Vec<_>>()
        } else {
            on_contig
        };
        if let Some((idx, _)) = candidates
            .iter()
            .find(|(_, record)| record.start == locus.position)
        {
            return Some(*idx);
        }
        if let Some((idx, _)) = candidates
            .iter()
            .find(|(_, record)| record.start <= locus.position && locus.position < record.end)
        {
            return Some(*idx);
        }
        return candidates
            .into_iter()
            .min_by_key(|(_, record)| {
                if locus.position < record.start {
                    record.start - locus.position
                } else {
                    locus.position.saturating_sub(record.end.saturating_sub(1))
                }
            })
            .map(|(idx, _)| idx);
    }
    if let Some(selected) = selected_record.filter(|&index| index < records.len()) {
        return Some(selected);
    }
    if let Some((start, end)) = viewport_interval
        && let Some(index) = records
            .iter()
            .position(|record| record.end > start && record.start < end)
    {
        return Some(index);
    }
    (!records.is_empty()).then_some(0)
}

#[must_use]
pub fn find_sample_genotype(
    record: &VariantRecord,
    sample_index: usize,
) -> Option<&VariantGenotype> {
    if let Ok(pos) = record
        .genotypes
        .binary_search_by_key(&sample_index, |gt| gt.sample_index)
    {
        return record.genotypes.get(pos);
    }
    record
        .genotypes
        .iter()
        .find(|gt| gt.sample_index == sample_index)
}

fn genotype_numeric_field(genotype: &VariantGenotype, key: &str) -> Option<f64> {
    genotype
        .fields
        .iter()
        .find(|field| field.key == key)
        .and_then(|field| first_finite_numeric_value(&field.value))
}

fn first_finite_numeric_value(value: &VariantValue) -> Option<f64> {
    match value {
        VariantValue::Integers(values) => values.iter().flatten().next().map(|&v| f64::from(v)),
        VariantValue::Floats(values) => values
            .iter()
            .flatten()
            .copied()
            .find(|v| v.is_finite())
            .map(f64::from),
        VariantValue::Strings(values) => values
            .iter()
            .find_map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite())),
        VariantValue::Flag(_) => None,
    }
}

/// The number a multi-valued field contributes to a colour scale. `skip_reference` drops the
/// leading reference-allele entry of a `Number=R` field, so the result describes the alternate
/// alleles; a record with only that entry has no value.
fn aggregate_numeric(
    value: &VariantValue,
    skip_reference: bool,
    aggregation: Aggregation,
) -> Option<f64> {
    let skip = usize::from(skip_reference);
    let values: Vec<f64> = match value {
        VariantValue::Integers(values) => values
            .iter()
            .skip(skip)
            .flatten()
            .map(|&value| f64::from(value))
            .collect(),
        VariantValue::Floats(values) => values
            .iter()
            .skip(skip)
            .flatten()
            .copied()
            .filter(|value| value.is_finite())
            .map(f64::from)
            .collect(),
        VariantValue::Strings(values) => values
            .iter()
            .skip(skip)
            .filter_map(|value| value.parse::<f64>().ok().filter(|value| value.is_finite()))
            .collect(),
        VariantValue::Flag(_) => Vec::new(),
    };
    let mut values = values.into_iter();
    let first = values.next()?;
    Some(match aggregation {
        Aggregation::First => first,
        Aggregation::Max => values.fold(first, f64::max),
        Aggregation::Min => values.fold(first, f64::min),
        Aggregation::Sum => values.fold(first, |sum, value| sum + value),
    })
}

fn first_categorical_value(value: &VariantValue, skip_reference: bool) -> Option<String> {
    let skip = usize::from(skip_reference);
    match value {
        VariantValue::Strings(values) => values
            .iter()
            .skip(skip)
            .find(|s| !s.is_empty() && *s != ".")
            .cloned(),
        VariantValue::Integers(values) => values
            .iter()
            .skip(skip)
            .flatten()
            .next()
            .map(ToString::to_string),
        VariantValue::Floats(values) => values
            .iter()
            .skip(skip)
            .flatten()
            .copied()
            .find(|v| v.is_finite())
            .map(|v| format!("{v:.3}")),
        VariantValue::Flag(flag) => Some(if *flag { "true" } else { "false" }.to_owned()),
    }
}

const fn variant_value_type(value: &VariantValue) -> VariantValueType {
    match value {
        VariantValue::Flag(_) => VariantValueType::Flag,
        VariantValue::Integers(_) => VariantValueType::Integer,
        VariantValue::Floats(_) => VariantValueType::Float,
        VariantValue::Strings(_) => VariantValueType::String,
    }
}

fn compare_optional_f64(left: Option<f64>, right: Option<f64>, descending: bool) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(l), Some(r)) => {
            let ord = l.total_cmp(&r);
            if descending { ord.reverse() } else { ord }
        }
    }
}

pub(crate) fn compare_optional_attribute(
    left: Option<&str>,
    right: Option<&str>,
    descending: bool,
) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(l), Some(r)) => {
            let ord = match (l.parse::<f64>().ok(), r.parse::<f64>().ok()) {
                (Some(lv), Some(rv)) if lv.is_finite() && rv.is_finite() => lv.total_cmp(&rv),
                _ => l.to_ascii_lowercase().cmp(&r.to_ascii_lowercase()),
            };
            if descending { ord.reverse() } else { ord }
        }
    }
}

fn normalize_unit(value: f64, min: f64, max: f64) -> f32 {
    if !value.is_finite() {
        return 0.5;
    }
    let span = max - min;
    if !span.is_finite() || span.abs() <= f64::EPSILON {
        return 0.5;
    }
    ((value - min) / span).clamp(0.0, 1.0) as f32
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba::new(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

/// Frequency/rarity ramp: cool blue (0.0) -> amber (0.5) -> crimson (1.0).
fn frequency_ramp_color(value: f32, min: Option<f32>, max: Option<f32>) -> Rgba {
    let min = min.unwrap_or(0.0);
    let max = max.unwrap_or(1.0);
    let t = normalize_unit(f64::from(value), f64::from(min), f64::from(max));
    let low = Rgba::new(0.20, 0.52, 0.86, 0.95);
    let mid = Rgba::new(0.95, 0.68, 0.16, 0.96);
    let high = Rgba::new(0.84, 0.16, 0.18, 0.98);
    if t < 0.5 {
        lerp_rgba(low, mid, t * 2.0)
    } else {
        lerp_rgba(mid, high, (t - 0.5) * 2.0)
    }
}

fn rarity_stop_color(stop: &VariantRarityStop) -> Rgba {
    rgba_from_bytes([stop.color[0], stop.color[1], stop.color[2], 245])
}

/// The rarity colour of `frequency` under `stops` (most common first; empty uses the
/// defaults). Colours are blended between neighbouring stops on a log scale, since frequencies
/// span orders of magnitude; beyond either end the end stop's colour is used.
fn rarity_color_with(frequency: f64, stops: &[VariantRarityStop]) -> Rgba {
    let stops = if stops.is_empty() {
        &rgv_core::DEFAULT_VARIANT_RARITY_STOPS[..]
    } else {
        stops
    };
    let (first, last) = (&stops[0], &stops[stops.len() - 1]);
    if frequency.is_nan() || frequency <= f64::from(last.frequency) {
        return rarity_stop_color(last);
    }
    if frequency >= f64::from(first.frequency) {
        return rarity_stop_color(first);
    }
    for pair in stops.windows(2) {
        let (upper, lower) = (&pair[0], &pair[1]);
        let (upper_frequency, lower_frequency) =
            (f64::from(upper.frequency), f64::from(lower.frequency));
        if frequency >= lower_frequency {
            let span = upper_frequency.ln() - lower_frequency.ln();
            let t = ((frequency.ln() - lower_frequency.ln()) / span) as f32;
            return lerp_rgba(rarity_stop_color(lower), rarity_stop_color(upper), t);
        }
    }
    rarity_stop_color(last)
}

/// The rarity colour of `frequency` under the default stops.
#[cfg(test)]
fn rarity_color(frequency: f64) -> Rgba {
    rarity_color_with(frequency, &[])
}

/// Sequential numeric ramp (pale ice -> teal -> deep indigo).
fn sequential_numeric_color(t: f32) -> Rgba {
    let low = Rgba::new(0.84, 0.92, 0.96, 0.94);
    let mid = Rgba::new(0.18, 0.62, 0.72, 0.96);
    let high = Rgba::new(0.14, 0.22, 0.58, 0.98);
    if t < 0.5 {
        lerp_rgba(low, mid, t * 2.0)
    } else {
        lerp_rgba(mid, high, (t - 0.5) * 2.0)
    }
}

/// Diverging blue -> white -> red copy-number scale neutral at `mid` (default 2.0).
fn copy_number_diverging_color(value: f64, min: f64, mid: f64, max: f64) -> Rgba {
    let loss = Rgba::new(0.14, 0.34, 0.84, 0.96);
    let neutral = Rgba::new(0.94, 0.94, 0.95, 0.94);
    let gain = Rgba::new(0.86, 0.18, 0.18, 0.96);
    if value <= mid {
        let t = normalize_unit(value, min, mid);
        lerp_rgba(loss, neutral, t)
    } else {
        let t = normalize_unit(value, mid, max);
        lerp_rgba(neutral, gain, t)
    }
}

/// 0% unmethylated (blue) -> 50% intermediate (magenta/purple) -> 100% methylated (red).
fn methylation_rate_color(rate: f32) -> Rgba {
    let unmethylated = Rgba::new(0.16, 0.44, 0.90, 0.96);
    let mid = Rgba::new(0.68, 0.28, 0.76, 0.96);
    let methylated = Rgba::new(0.88, 0.16, 0.18, 0.98);
    let t = rate.clamp(0.0, 1.0);
    if t < 0.5 {
        lerp_rgba(unmethylated, mid, t * 2.0)
    } else {
        lerp_rgba(mid, methylated, (t - 0.5) * 2.0)
    }
}

const CATEGORICAL_PALETTE: [Rgba; 12] = [
    Rgba::new(0.12, 0.47, 0.71, 0.95),
    Rgba::new(0.90, 0.48, 0.12, 0.95),
    Rgba::new(0.17, 0.63, 0.17, 0.95),
    Rgba::new(0.84, 0.15, 0.16, 0.95),
    Rgba::new(0.58, 0.40, 0.74, 0.95),
    Rgba::new(0.55, 0.34, 0.29, 0.95),
    Rgba::new(0.89, 0.47, 0.76, 0.95),
    Rgba::new(0.09, 0.75, 0.81, 0.95),
    Rgba::new(0.74, 0.74, 0.13, 0.95),
    Rgba::new(0.24, 0.36, 0.68, 0.95),
    Rgba::new(0.78, 0.32, 0.46, 0.95),
    Rgba::new(0.22, 0.58, 0.50, 0.95),
];

fn categorical_palette_color(index: usize) -> Rgba {
    if let Some(&color) = CATEGORICAL_PALETTE.get(index) {
        return color;
    }
    let hue = ((index as f32) * 0.618_034) % 1.0;
    hsl_to_rgba(hue, 0.62, 0.48, 0.95)
}

fn stable_category_hash(value: &str) -> usize {
    let mut hash: u64 = 14_695_981_039_346_656_037;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash as usize) % MAX_VARIANT_CATEGORICAL_VALUES
}

fn hsl_to_rgba(h: f32, s: f32, l: f32, alpha: f32) -> Rgba {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match (h * 6.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgba::new(r + m, g + m, b + m, alpha)
}
#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::{ContigId, GenomicInterval, VariantSampleAttributeOperator, VariantSampleSort};
    use rgv_model::{
        VariantFieldSchema, VariantGenotypeAllele, VariantQueryProvenance, VariantType,
    };

    fn test_viewport() -> Viewport {
        let interval = GenomicInterval::new(ContigId::new(0), 100, 200).unwrap();
        Viewport::new(interval, 1_000.0).unwrap()
    }

    fn gt(
        sample_index: usize,
        alleles: &[(Option<u32>, bool)],
        fields: Vec<VariantField>,
    ) -> VariantGenotype {
        VariantGenotype {
            sample_index,
            alleles: alleles
                .iter()
                .map(|&(index, phased)| VariantGenotypeAllele { index, phased })
                .collect(),
            fields,
        }
    }

    fn sample_query() -> VariantQuery {
        VariantQuery {
            header: VariantHeader {
                samples: vec!["S1".to_owned(), "S2".to_owned(), "S3".to_owned()],
                filters: Vec::new(),
                info: vec![
                    VariantFieldSchema {
                        id: "AF".to_owned(),
                        number: "A".to_owned(),
                        value_type: VariantValueType::Float,
                        description: "Allele frequency".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "SCORE".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Float,
                        description: "Numeric score".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "IMPACT".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::String,
                        description: "Impact".to_owned(),
                    },
                ],
                formats: vec![
                    VariantFieldSchema {
                        id: "DP".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Integer,
                        description: "Depth".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "GQ".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Integer,
                        description: "Quality".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "CN".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Float,
                        description: "Copy number".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "MR".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Float,
                        description: "Methylation rate".to_owned(),
                    },
                    VariantFieldSchema {
                        id: "GB".to_owned(),
                        number: "1".to_owned(),
                        value_type: VariantValueType::Integer,
                        description: "Good base count".to_owned(),
                    },
                ],
            },
            records: vec![
                VariantRecord {
                    contig: "chr1".to_owned(),
                    start: 120,
                    end: 121,
                    id: Some("rs1".to_owned()),
                    reference: b"A".to_vec(),
                    alternates: vec![b"G".to_vec()],
                    quality: Some(90.0),
                    filters: Vec::new(),
                    info: vec![
                        VariantField {
                            key: "AF".to_owned(),
                            value: VariantValue::Floats(vec![Some(0.25)]),
                            truncated: false,
                        },
                        VariantField {
                            key: "SCORE".to_owned(),
                            value: VariantValue::Floats(vec![Some(10.0)]),
                            truncated: false,
                        },
                        VariantField {
                            key: "IMPACT".to_owned(),
                            value: VariantValue::Strings(vec!["HIGH".to_owned()]),
                            truncated: false,
                        },
                    ],
                    genotypes: vec![
                        gt(
                            0,
                            &[(Some(0), false), (Some(0), false)],
                            vec![
                                VariantField {
                                    key: "DP".to_owned(),
                                    value: VariantValue::Integers(vec![Some(10)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GQ".to_owned(),
                                    value: VariantValue::Integers(vec![Some(30)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "CN".to_owned(),
                                    value: VariantValue::Floats(vec![Some(0.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "MR".to_owned(),
                                    value: VariantValue::Floats(vec![Some(10.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GB".to_owned(),
                                    value: VariantValue::Integers(vec![Some(20)]),
                                    truncated: false,
                                },
                            ],
                        ),
                        gt(
                            1,
                            &[(Some(0), false), (Some(1), true)],
                            vec![
                                VariantField {
                                    key: "DP".to_owned(),
                                    value: VariantValue::Integers(vec![Some(45)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GQ".to_owned(),
                                    value: VariantValue::Integers(vec![Some(99)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "CN".to_owned(),
                                    value: VariantValue::Floats(vec![Some(2.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "MR".to_owned(),
                                    value: VariantValue::Floats(vec![Some(90.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GB".to_owned(),
                                    value: VariantValue::Integers(vec![Some(12)]),
                                    truncated: false,
                                },
                            ],
                        ),
                        gt(
                            2,
                            &[(Some(1), false), (Some(1), false)],
                            vec![
                                VariantField {
                                    key: "DP".to_owned(),
                                    value: VariantValue::Integers(vec![Some(25)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GQ".to_owned(),
                                    value: VariantValue::Integers(vec![Some(60)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "CN".to_owned(),
                                    value: VariantValue::Floats(vec![Some(4.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "MR".to_owned(),
                                    value: VariantValue::Floats(vec![Some(95.0)]),
                                    truncated: false,
                                },
                                VariantField {
                                    key: "GB".to_owned(),
                                    value: VariantValue::Integers(vec![Some(2)]),
                                    truncated: false,
                                },
                            ],
                        ),
                    ],
                    variant_types: vec![VariantType::Snv],
                    breakends: Vec::new(),
                    breakpoint_orientations: Vec::new(),
                },
                VariantRecord {
                    contig: "chr1".to_owned(),
                    start: 160,
                    end: 161,
                    id: Some("rs2".to_owned()),
                    reference: b"C".to_vec(),
                    alternates: vec![b"T".to_vec()],
                    quality: Some(80.0),
                    filters: Vec::new(),
                    info: vec![
                        VariantField {
                            key: "AF".to_owned(),
                            value: VariantValue::Floats(vec![Some(0.75)]),
                            truncated: false,
                        },
                        VariantField {
                            key: "SCORE".to_owned(),
                            value: VariantValue::Floats(vec![Some(90.0)]),
                            truncated: false,
                        },
                        VariantField {
                            key: "IMPACT".to_owned(),
                            value: VariantValue::Strings(vec!["LOW".to_owned()]),
                            truncated: false,
                        },
                    ],
                    genotypes: Vec::new(),
                    variant_types: vec![VariantType::Snv],
                    breakends: Vec::new(),
                    breakpoint_orientations: Vec::new(),
                },
            ],
            provenance: VariantQueryProvenance::default(),
        }
    }

    fn layout_for(query: &VariantQuery, settings: &VariantTrackSettings) -> VariantLayout {
        layout_variant_query(
            query,
            test_viewport(),
            TrackLayoutOptions {
                top: 0.0,
                height: variant_track_height(query.header.samples.len(), settings),
                ..TrackLayoutOptions::default()
            },
            settings,
            None,
            None,
            0.0,
            500.0,
        )
    }

    fn variant_object_id_for_test(record_index: usize) -> u32 {
        crate::offset_object_id(TrackLayoutOptions::default().object_id_base, record_index)
    }

    /// Rectangles of one record inside the site band.
    fn site_rectangles(layout: &VariantLayout, record_index: usize) -> Vec<RectPrimitive> {
        layout
            .display_list
            .rectangles
            .iter()
            .copied()
            .filter(|rectangle| {
                rectangle.object_id == variant_object_id_for_test(record_index)
                    && rectangle.y < layout.site_band_bottom
            })
            .collect()
    }

    /// Rectangles of one record inside the genotype matrix.
    fn cell_rectangles(layout: &VariantLayout, record_index: usize) -> Vec<RectPrimitive> {
        layout
            .display_list
            .rectangles
            .iter()
            .copied()
            .filter(|rectangle| {
                rectangle.object_id == variant_object_id_for_test(record_index)
                    && rectangle.y >= layout.rows_top
            })
            .collect()
    }

    fn info(key: &str, value: VariantValue) -> VariantField {
        VariantField {
            key: key.to_owned(),
            value,
            truncated: false,
        }
    }

    fn bare_record(start: u64, info: Vec<VariantField>) -> VariantRecord {
        VariantRecord {
            contig: "chr1".to_owned(),
            start,
            end: start + 1,
            id: None,
            reference: b"A".to_vec(),
            alternates: vec![b"G".to_vec()],
            quality: None,
            filters: Vec::new(),
            info,
            genotypes: Vec::new(),
            variant_types: vec![VariantType::Snv],
            breakends: Vec::new(),
            breakpoint_orientations: Vec::new(),
        }
    }

    #[test]
    fn genotype_matrix_emits_rows_in_collapsed_squished_and_expanded_modes() {
        let query = sample_query();
        for (mode, expected_row_h) in [
            (FeatureDisplayMode::Collapsed, 3.0),
            (FeatureDisplayMode::Squished, 5.25),
            (FeatureDisplayMode::Expanded, 15.0),
        ] {
            let settings = VariantTrackSettings {
                show_genotypes: true,
                display_mode: mode,
                ..VariantTrackSettings::default()
            };
            let layout = layout_for(&query, &settings);
            assert_eq!(layout.visible_rows.len(), 3);
            assert!((layout.effective_row_height - expected_row_h).abs() < 1e-3);
            assert_eq!(layout.sample_order, vec![0, 1, 2]);
            assert!(!cell_rectangles(&layout, 0).is_empty());
        }
    }

    #[test]
    fn allele_frequency_follows_igv_field_order_and_reports_its_source() {
        // Multi-allelic AF: bars use the total, the rarity scale the rarest allele.
        let multi = bare_record(
            10,
            vec![info(
                "AF",
                VariantValue::Floats(vec![Some(0.10), Some(0.02)]),
            )],
        );
        let frequency = variant_allele_frequency_detail(&multi).unwrap();
        assert!((frequency.total - 0.12).abs() < 1e-6);
        assert!((frequency.rarest - 0.02).abs() < 1e-6);
        assert_eq!(frequency.source, VariantFrequencySource::InfoAf);

        // GMAF is read when AF is absent, before any count-derived value.
        let gmaf = bare_record(
            10,
            vec![
                info("GMAF", VariantValue::Floats(vec![Some(0.3)])),
                info("AC", VariantValue::Integers(vec![Some(1)])),
                info("AN", VariantValue::Integers(vec![Some(100)])),
            ],
        );
        let frequency = variant_allele_frequency_detail(&gmaf).unwrap();
        assert!((frequency.total - 0.3).abs() < 1e-6);
        assert_eq!(frequency.source, VariantFrequencySource::InfoGmaf);

        // With neither, AC / AN.
        let counts = bare_record(
            10,
            vec![
                info("AC", VariantValue::Integers(vec![Some(3), Some(1)])),
                info("AN", VariantValue::Integers(vec![Some(10)])),
            ],
        );
        let frequency = variant_allele_frequency_detail(&counts).unwrap();
        assert!((frequency.total - 0.4).abs() < 1e-6);
        assert!((frequency.rarest - 0.1).abs() < 1e-6);
        assert_eq!(frequency.source, VariantFrequencySource::InfoAcAn);

        assert_eq!(
            variant_allele_frequency_detail(&bare_record(10, Vec::new())),
            None
        );
    }

    #[test]
    fn allele_fraction_is_ac_over_an_not_the_share_of_carrier_samples() {
        // IGV's allele fraction ignores AF and reads AC / AN.
        let annotated = bare_record(
            10,
            vec![
                info("AF", VariantValue::Floats(vec![Some(0.9)])),
                info("AC", VariantValue::Integers(vec![Some(2)])),
                info("AN", VariantValue::Integers(vec![Some(8)])),
            ],
        );
        assert_eq!(variant_allele_fraction(&annotated), Some(0.25));

        // One het sample and nothing else: half the called alleles are alternate, while every
        // called sample is a carrier. The two quantities must not be confused.
        let mut one_het = bare_record(10, Vec::new());
        one_het.genotypes = vec![gt(0, &[(Some(0), false), (Some(1), false)], Vec::new())];
        let fraction = variant_allele_fraction_detail(&one_het).unwrap();
        assert_eq!(fraction.total, 0.5);
        assert_eq!(fraction.source, VariantFrequencySource::LoadedGenotypes);
        assert_eq!(variant_carrier_fraction(&one_het), Some(1.0));

        // A no-call sample is not counted in either denominator.
        one_het
            .genotypes
            .push(gt(1, &[(None, false), (None, false)], Vec::new()));
        assert_eq!(variant_allele_fraction(&one_het), Some(0.5));
        assert_eq!(variant_carrier_fraction(&one_het), Some(1.0));
        assert_eq!(variant_carrier_fraction(&bare_record(10, Vec::new())), None);
    }

    #[test]
    fn frequency_bars_split_each_site_in_proportion_to_the_alternate_share() {
        let query = sample_query();
        for (mode, expected) in [
            (
                VariantColorMode::AlleleFrequency { bars: true },
                [0.25, 0.75],
            ),
            // rs1: one het and one hom-alt among three called samples is 3 of 6 alleles and
            // 2 of 3 carriers. rs2 has no AC/AN and no loaded genotypes.
            (
                VariantColorMode::AlleleFraction { bars: true },
                [0.5, f32::NAN],
            ),
            (
                VariantColorMode::CarrierFraction { bars: true },
                [2.0 / 3.0, f32::NAN],
            ),
        ] {
            let settings = VariantTrackSettings {
                color_mode: mode.clone(),
                show_genotypes: false,
                ..VariantTrackSettings::default()
            };
            let layout = layout_for(&query, &settings);
            for (record_index, expected) in expected.into_iter().enumerate() {
                let bars = site_rectangles(&layout, record_index);
                if expected.is_nan() {
                    assert_eq!(bars.len(), 1, "{mode:?} draws one missing-value bar");
                    continue;
                }
                assert_eq!(bars.len(), 2, "{mode:?} record {record_index}");
                let (reference, alternate) = (bars[0], bars[1]);
                assert_eq!(reference.color, FREQUENCY_BAR_REF_COLOR);
                assert_eq!(alternate.color, FREQUENCY_BAR_ALT_COLOR);
                let share = alternate.height / (reference.height + alternate.height);
                assert!(
                    (share - expected).abs() < 0.02,
                    "{mode:?}: {share} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn rarity_scale_follows_the_log_stops_and_colours_the_rarest_allele() {
        // Everything at or above 5% is the same neutral colour; the stops are exact.
        let close = |left: Rgba, right: Rgba| {
            (left.red - right.red).abs() < 1e-3
                && (left.green - right.green).abs() < 1e-3
                && (left.blue - right.blue).abs() < 1e-3
        };
        assert_eq!(rarity_color(0.5), rarity_color(0.05));
        assert!(close(
            rarity_color(0.001),
            rgba_from_bytes([245, 130, 30, 245])
        ));
        assert!(close(
            rarity_color(0.000_1),
            rgba_from_bytes([220, 30, 30, 245])
        ));
        assert!(close(rarity_color(0.0), rarity_color(0.000_001)));
        // Between stops the blend is on a log scale: 0.3% is nearer the 0.1% stop than a
        // linear blend between 0.1% and 1% would put it.
        let between = rarity_color(0.003);
        assert!(between.green > 130.0 / 255.0 && between.green < 200.0 / 255.0);

        let settings = VariantTrackSettings {
            color_mode: VariantColorMode::AlleleFrequency { bars: false },
            ..VariantTrackSettings::default()
        };
        assert_eq!(
            settings.frequency_color_scale,
            VariantFrequencyColorScale::Rarity
        );
        let multi = bare_record(
            10,
            vec![info(
                "AF",
                VariantValue::Floats(vec![Some(0.30), Some(0.001)]),
            )],
        );
        assert_eq!(
            site_color_for_standalone_variant(&multi, &settings),
            rarity_color(0.001)
        );

        // A track's own stops replace the defaults, in the colours, the legend and validation.
        let mut custom = settings.clone();
        custom.rarity_stops = vec![
            VariantRarityStop {
                frequency: 0.1,
                color: [0, 0, 255],
            },
            VariantRarityStop {
                frequency: 0.001,
                color: [255, 0, 0],
            },
        ];
        assert!(custom.is_valid());
        let common = bare_record(10, vec![info("AF", VariantValue::Floats(vec![Some(0.4)]))]);
        assert!(close(
            site_color_for_standalone_variant(&common, &custom),
            rgba_from_bytes([0, 0, 255, 245])
        ));
        assert!(close(
            site_color_for_standalone_variant(&multi, &custom),
            rgba_from_bytes([255, 0, 0, 245])
        ));
        // 1% is the log midpoint of 10% and 0.1%.
        let middle = site_color_for_standalone_variant(
            &bare_record(10, vec![info("AF", VariantValue::Floats(vec![Some(0.01)]))]),
            &custom,
        );
        assert!((middle.red - 0.5).abs() < 0.01 && (middle.blue - 0.5).abs() < 0.01);
        let legend = build_site_coloring(None, &[], &custom).legend;
        assert_eq!(
            legend
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["≥ 10%", "≤ 0.1%", "No value"]
        );
        // Stops must run from common to rare, and one stop alone is not a scale.
        custom.rarity_stops.reverse();
        assert!(!custom.is_valid());
        custom.rarity_stops.truncate(1);
        assert!(!custom.is_valid());

        // A session saved before the rarity scale keeps its linear ramp.
        let legacy = VariantTrackSettings::legacy();
        assert_eq!(
            legacy.frequency_color_scale,
            VariantFrequencyColorScale::Linear
        );
        assert!(!legacy.auto_configure_pending);
    }

    #[test]
    fn info_field_colours_do_not_depend_on_which_records_are_loaded() {
        let both = sample_query();
        let mut first_only = sample_query();
        first_only.records.truncate(1);

        // Categorical: a value's colour is a function of the value alone.
        let categorical = VariantTrackSettings {
            color_mode: VariantColorMode::InfoField {
                key: "IMPACT".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let wide = layout_for(&both, &categorical);
        let narrow = layout_for(&first_only, &categorical);
        assert_eq!(
            site_rectangles(&wide, 0)[0].color,
            site_rectangles(&narrow, 0)[0].color
        );
        assert_eq!(
            site_rectangles(&wide, 0)[0].color,
            variant_category_color("HIGH")
        );
        assert_ne!(
            site_rectangles(&wide, 0)[0].color,
            site_rectangles(&wide, 1)[0].color
        );
        assert_eq!(
            wide.site_legend
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["HIGH", "LOW"]
        );

        // Numeric with no stored range: ranged from what is loaded, and the range is offered
        // for storing. Once stored, loading fewer records changes nothing.
        let mut numeric = VariantTrackSettings {
            color_mode: VariantColorMode::InfoField {
                key: "SCORE".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let wide = layout_for(&both, &numeric);
        let (key, range) = wide.auto_site_range.clone().unwrap();
        assert_eq!(key, "INFO/SCORE");
        assert_eq!((range.min, range.max), (10.0, 90.0));
        assert_ne!(
            site_rectangles(&wide, 0)[0].color,
            site_rectangles(&wide, 1)[0].color
        );
        numeric.field_color_ranges.insert(key, range);
        let stored_wide = layout_for(&both, &numeric);
        let stored_narrow = layout_for(&first_only, &numeric);
        assert_eq!(stored_wide.auto_site_range, None);
        assert_eq!(
            site_rectangles(&stored_wide, 0)[0].color,
            site_rectangles(&stored_narrow, 0)[0].color
        );
        assert_eq!(
            site_rectangles(&stored_wide, 0)[0].color,
            site_rectangles(&wide, 0)[0].color
        );
    }

    #[test]
    fn category_colours_use_overrides_then_wildcard_then_builtin_schemes() {
        let mut table = BTreeMap::new();
        table.insert("HIGH".to_owned(), [1, 2, 3, 255]);
        let colors = CategoryColors::new("IMPACT", Some(&table));
        assert_eq!(colors.color("HIGH"), rgba_from_bytes([1, 2, 3, 255]));
        assert_eq!(colors.color("LOW"), variant_category_color("LOW"));

        table.insert("*".to_owned(), [9, 9, 9, 255]);
        let colors = CategoryColors::new("IMPACT", Some(&table));
        assert_eq!(colors.color("LOW"), rgba_from_bytes([9, 9, 9, 255]));

        // ClinVar significance has fixed colours; a compound value takes its first part's.
        let clinvar = CategoryColors::new("CLNSIG", None);
        assert_eq!(
            clinvar.color("Pathogenic/Likely_pathogenic"),
            clinvar.color("pathogenic")
        );
        assert_ne!(clinvar.color("Pathogenic"), clinvar.color("Benign"));
        assert_ne!(
            clinvar.color("Pathogenic"),
            variant_category_color("Pathogenic")
        );
    }

    #[test]
    fn multi_valued_fields_skip_the_reference_entry_and_aggregate() {
        let per_allele = VariantValue::Integers(vec![Some(40), Some(7), Some(12)]);
        // Number=R: the first value is the reference allele's.
        assert_eq!(
            aggregate_numeric(&per_allele, true, Aggregation::Max),
            Some(12.0)
        );
        assert_eq!(
            aggregate_numeric(&per_allele, true, Aggregation::Min),
            Some(7.0)
        );
        assert_eq!(
            aggregate_numeric(&per_allele, false, Aggregation::Sum),
            Some(59.0)
        );
        assert_eq!(
            aggregate_numeric(&per_allele, false, Aggregation::First),
            Some(40.0)
        );
        // Only a reference value: nothing to colour by.
        assert_eq!(
            aggregate_numeric(
                &VariantValue::Integers(vec![Some(40)]),
                true,
                Aggregation::Max
            ),
            None
        );
        assert_eq!(
            first_categorical_value(
                &VariantValue::Strings(vec!["ref".to_owned(), "alt".to_owned()]),
                true
            ),
            Some("alt".to_owned())
        );

        // A gnomAD frequency field is coloured by rarity until the user sets a range for it.
        let mut settings = VariantTrackSettings {
            color_mode: VariantColorMode::InfoField {
                key: "gnomAD_AF".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let record = bare_record(
            10,
            vec![info(
                "gnomAD_AF",
                VariantValue::Floats(vec![Some(0.2), Some(0.000_1)]),
            )],
        );
        // The rarest allele decides: 0.01% is the red stop (compared loosely, the value is f32).
        let rare = site_color_for_standalone_variant(&record, &settings);
        let red_stop = rarity_color(0.000_1);
        assert!((rare.red - red_stop.red).abs() < 1e-3 && (rare.blue - red_stop.blue).abs() < 1e-3);
        assert_ne!(rare, rarity_color(0.2));
        settings.field_color_ranges.insert(
            "INFO/gnomAD_AF".to_owned(),
            VariantColorRange { min: 0.0, max: 1.0 },
        );
        assert_eq!(
            site_color_for_standalone_variant(&record, &settings),
            sequential_numeric_color(0.2)
        );
    }

    #[test]
    fn variants_are_drawn_where_they_differ_from_the_reference() {
        let record = |start: u64, reference: &str, alternates: &[&str], end: Option<u64>| {
            let mut record = bare_record(start, Vec::new());
            record.reference = reference.as_bytes().to_vec();
            record.alternates = alternates
                .iter()
                .map(|allele| allele.as_bytes().to_vec())
                .collect();
            record.end = end.unwrap_or(start + reference.len() as u64);
            record
        };
        // A SNV and an MNV are drawn at POS.
        assert_eq!(
            variant_display_interval(&record(100, "A", &["G"], None)),
            (100, 101)
        );
        assert_eq!(
            variant_display_interval(&record(100, "AC", &["GT"], None)),
            (100, 102)
        );
        // A deletion AT>A is drawn over the deleted T, after the padding base.
        assert_eq!(
            variant_display_interval(&record(100, "AT", &["A"], None)),
            (101, 102)
        );
        // An insertion A>ATG has no reference width of its own: one base after the padding.
        assert_eq!(
            variant_display_interval(&record(100, "A", &["ATG"], None)),
            (101, 102)
        );
        // Several alternates: only the prefix every one of them shares is trimmed.
        assert_eq!(
            variant_display_interval(&record(100, "ATG", &["A", "ATGC"], None)),
            (101, 103)
        );
        assert_eq!(
            variant_display_interval(&record(100, "AT", &["A", "GT"], None)),
            (100, 102)
        );
        // A gVCF deletion with <NON_REF> is still an indel; the placeholder shares no prefix.
        assert_eq!(
            variant_display_interval(&record(100, "AT", &["A", "<NON_REF>"], None)),
            (101, 102)
        );
        // A symbolic allele starts at the base after POS and runs to END.
        assert_eq!(
            variant_display_interval(&record(100, "A", &["<DEL>"], Some(600))),
            (101, 600)
        );
        // A breakend stays at POS; its marker carries the join side.
        assert_eq!(
            variant_display_interval(&record(100, "A", &["A[chr2:500["], None)),
            (100, 101)
        );
        // A gVCF reference block is not symbolic in that sense: it covers its bases from POS.
        let block = record(100, "A", &["<NON_REF>"], Some(250));
        assert_eq!(variant_display_interval(&block), (100, 250));
        assert!(variant_is_reference_block(&block));
        assert!(!variant_is_reference_block(&record(
            100,
            "A",
            &["G", "<NON_REF>"],
            None
        )));
        assert!(!variant_is_reference_block(&record(100, "A", &[], None)));

        // CHR2 on another contig: one base at the breakpoint here, not a span to a foreign END.
        let mut translocation = record(100, "A", &["<TRA>"], Some(9_000_000));
        translocation.info = vec![info("CHR2", VariantValue::Strings(vec!["chr5".to_owned()]))];
        assert_eq!(variant_display_interval(&translocation), (101, 102));
        // CHR2 naming this contig, under either spelling, keeps the span.
        translocation.info = vec![info("CHR2", VariantValue::Strings(vec!["1".to_owned()]))];
        assert_eq!(variant_display_interval(&translocation), (101, 9_000_000));
    }

    #[test]
    fn a_gvcf_reference_block_is_drawn_muted_and_a_deletion_after_its_padding_base() {
        let mut query = sample_query();
        // rs1 becomes a reference block spanning 120..160; rs2 a deletion CT>C at 160.
        query.records[0].alternates = vec![b"<NON_REF>".to_vec()];
        query.records[0].end = 160;
        query.records[1].reference = b"CT".to_vec();
        query.records[1].alternates = vec![b"C".to_vec()];
        query.records[1].end = 162;
        let settings = VariantTrackSettings {
            show_genotypes: false,
            ..VariantTrackSettings::default()
        };
        let layout = layout_for(&query, &settings);
        let block = site_rectangles(&layout, 0);
        // In the muted reference-block colour, and never in the colour of the symbolic
        // structural variant its `<NON_REF>` allele would otherwise be classified as.
        let symbolic = variant_color(&rgv_model::VariantType::Symbolic(String::new()));
        assert!(
            block
                .iter()
                .any(|rectangle| rectangle.color == REFERENCE_BLOCK_COLOR)
        );
        assert!(block.iter().all(|rectangle| {
            (rectangle.color.red - symbolic.red).abs() > 0.01
                || (rectangle.color.blue - symbolic.blue).abs() > 0.01
        }));
        // 10 px per base from 100: the deletion's marker sits at base 161, not 160.
        let deletion = site_rectangles(&layout, 1);
        let left = deletion
            .iter()
            .map(|rectangle| rectangle.x + rectangle.width * 0.5)
            .fold(f32::INFINITY, f32::min);
        assert!(left >= 610.0 - 4.5, "deletion drawn at x {left}");
    }

    #[test]
    fn genotype_classes_match_igv_for_haploid_and_partial_calls() {
        let category = |alleles: &[(Option<u32>, bool)]| {
            variant_genotype_category(&gt(0, alleles, Vec::new()))
        };
        assert_eq!(
            category(&[(Some(1), false)]),
            VariantGenotypeCategory::HomAlt
        );
        assert_eq!(
            category(&[(Some(0), false)]),
            VariantGenotypeCategory::HomRef
        );
        assert_eq!(
            category(&[(None, false), (Some(1), false)]),
            VariantGenotypeCategory::Partial
        );
        assert_eq!(
            category(&[(Some(0), false), (None, false)]),
            VariantGenotypeCategory::Partial
        );
        assert_eq!(
            category(&[(None, false), (None, false)]),
            VariantGenotypeCategory::NoCall
        );
        assert_eq!(
            category(&[(Some(1), false), (Some(2), false)]),
            VariantGenotypeCategory::Het
        );
        assert_eq!(
            category(&[(Some(2), false), (Some(2), false)]),
            VariantGenotypeCategory::HomAlt
        );
        for category in [
            VariantGenotypeCategory::HomAlt,
            VariantGenotypeCategory::Het,
            VariantGenotypeCategory::Partial,
            VariantGenotypeCategory::HomRef,
            VariantGenotypeCategory::NoCall,
        ] {
            assert_eq!(
                VariantGenotypeCategory::from_code(category.code()),
                category
            );
        }
    }

    #[test]
    fn genotypes_the_reader_did_not_load_are_never_drawn_as_no_calls() {
        // rs2 in the sample query has no loaded genotypes; S2 at rs1 is an explicit no-call.
        let mut query = sample_query();
        query.records[0].genotypes[1].alleles = vec![
            VariantGenotypeAllele {
                index: None,
                phased: false,
            };
            2
        ];
        let settings = VariantTrackSettings {
            show_genotypes: true,
            ..VariantTrackSettings::default()
        };
        let layout = layout_for(&query, &settings);
        assert_eq!(layout.genotype_cells_not_loaded, 3);
        let not_loaded = cell_rectangles(&layout, 1);
        assert_eq!(not_loaded.len(), 3);
        assert!(not_loaded.iter().all(|cell| cell.color == NOT_LOADED_COLOR));
        assert_ne!(NOT_LOADED_COLOR, NO_CALL_COLOR);
        let loaded = cell_rectangles(&layout, 0);
        assert_eq!(
            loaded.iter().map(|cell| cell.color).collect::<Vec<_>>(),
            [HOM_REF_COLOR, NO_CALL_COLOR, HOM_ALT_COLOR]
        );
        assert!(
            layout
                .genotype_legend
                .iter()
                .any(|item| item.label == "Not loaded")
        );
    }

    /// Three samples, variants one base apart, in a viewport where they are 0.01 px apart.
    fn dense_query(genotypes_per_record: &[[(Option<u32>, Option<u32>); 3]]) -> VariantQuery {
        let mut query = sample_query();
        query.records = genotypes_per_record
            .iter()
            .enumerate()
            .map(|(offset, calls)| {
                let mut record = bare_record(50_000 + offset as u64, Vec::new());
                record.genotypes = calls
                    .iter()
                    .enumerate()
                    .map(|(sample, &(first, second))| {
                        gt(sample, &[(first, false), (second, false)], Vec::new())
                    })
                    .collect();
                record
            })
            .collect();
        query
    }

    fn dense_layout(query: &VariantQuery, settings: &VariantTrackSettings) -> VariantLayout {
        let interval = GenomicInterval::new(ContigId::new(0), 0, 100_000).unwrap();
        layout_variant_query(
            query,
            Viewport::new(interval, 1_000.0).unwrap(),
            TrackLayoutOptions {
                top: 0.0,
                height: variant_track_height(3, settings),
                ..TrackLayoutOptions::default()
            },
            settings,
            None,
            None,
            0.0,
            500.0,
        )
    }

    #[test]
    fn variants_sharing_a_screen_column_show_the_most_notable_call() {
        let hom_ref = (Some(0), Some(0));
        let het = (Some(0), Some(1));
        let hom_alt = (Some(1), Some(1));
        // S1 is reference everywhere, S2 is het once, S3 hom-alt once. Whatever order the
        // records come in, the single shared column must show het and hom-alt, not the
        // reference calls beside them.
        for records in [
            vec![
                [hom_ref, het, hom_ref],
                [hom_ref, hom_ref, hom_alt],
                [hom_ref; 3],
            ],
            vec![
                [hom_ref; 3],
                [hom_ref, hom_ref, hom_alt],
                [hom_ref, het, hom_ref],
            ],
        ] {
            let query = dense_query(&records);
            let settings = VariantTrackSettings {
                show_genotypes: true,
                ..VariantTrackSettings::default()
            };
            let layout = dense_layout(&query, &settings);
            let cells = cell_rectangles(&layout, 0);
            assert_eq!(
                cells.iter().map(|cell| cell.color).collect::<Vec<_>>(),
                [HOM_REF_COLOR, HET_COLOR, HOM_ALT_COLOR]
            );
            assert_eq!(layout.genotype_cells_aggregated, 3);
            assert_eq!(layout.genotype_cells_dropped, 0);
            // The other records contribute no rectangles of their own.
            assert!(cell_rectangles(&layout, 1).is_empty());
            assert!(cell_rectangles(&layout, 2).is_empty());
        }
    }

    #[test]
    fn touching_rows_of_one_colour_merge_into_a_single_rectangle() {
        let hom_ref = (Some(0), Some(0));
        let query = dense_query(&[[hom_ref; 3]]);
        // Collapsed rows are 3 px with no gap, so three equal cells are one rectangle.
        let collapsed = VariantTrackSettings {
            show_genotypes: true,
            display_mode: FeatureDisplayMode::Collapsed,
            ..VariantTrackSettings::default()
        };
        let layout = dense_layout(&query, &collapsed);
        let cells = cell_rectangles(&layout, 0);
        assert_eq!(cells.len(), 1);
        assert!((cells[0].height - 9.0).abs() < 1e-3);
        // Expanded rows have a gap between them and stay separate.
        let expanded = VariantTrackSettings {
            show_genotypes: true,
            ..VariantTrackSettings::default()
        };
        assert_eq!(
            cell_rectangles(&dense_layout(&query, &expanded), 0).len(),
            3
        );
    }

    #[test]
    fn genotype_cells_are_laid_out_only_for_the_visible_interval() {
        let query = sample_query();
        let settings = VariantTrackSettings {
            show_genotypes: true,
            ..VariantTrackSettings::default()
        };
        // The loaded viewport spans both records; only rs1 at 120 is on screen or within one
        // screen-width of it (the cell range is 75..150, and rs2 is at 160).
        let layout = layout_variant_query_in_view(
            &query,
            test_viewport(),
            TrackLayoutOptions {
                top: 0.0,
                height: variant_track_height(3, &settings),
                ..TrackLayoutOptions::default()
            },
            &settings,
            None,
            None,
            0.0,
            500.0,
            Some((100, 125)),
        );
        // Three cells, plus the phase mark on S2's phased call.
        assert_eq!(cell_rectangles(&layout, 0).len(), 4);
        assert!(cell_rectangles(&layout, 1).is_empty());
        assert_eq!(layout.genotype_cells_not_loaded, 0);
        // The site band still draws both, so panning reveals markers immediately.
        assert!(!site_rectangles(&layout, 1).is_empty());
    }

    #[test]
    fn genotype_colouring_handles_cn_diverging_and_methylation_gb_gate() {
        let query = sample_query();
        let cn_settings = VariantTrackSettings {
            show_genotypes: true,
            genotype_color_mode: VariantGenotypeColorMode::FormatField {
                key: "CN".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let cn = build_genotype_coloring(&query.header, &query.records, &cn_settings);
        let cell = |sample: usize, settings: &VariantTrackSettings, coloring: &FieldColoring| {
            genotype_cell_color(&query.records[0].genotypes[sample], settings, coloring).0
        };
        let (c0, c2, c4) = (
            cell(0, &cn_settings, &cn),
            cell(1, &cn_settings, &cn),
            cell(2, &cn_settings, &cn),
        );
        assert!(c0.blue > c0.red);
        assert!((c2.red - c2.blue).abs() < 0.05);
        assert!(c4.red > c4.blue);

        // Methylation rate: S1 (GB=20, MR=10%) blue, S2 (GB=12, MR=90%) red. S3 has GB=2,
        // below IGV's default threshold of 10, so it is not coloured.
        let mr_settings = VariantTrackSettings {
            show_genotypes: true,
            genotype_color_mode: VariantGenotypeColorMode::MethylationRate,
            ..VariantTrackSettings::default()
        };
        assert_eq!(mr_settings.methylation_min_base_count, 10);
        let mr = build_genotype_coloring(&query.header, &query.records, &mr_settings);
        let (m0, m1, m2) = (
            cell(0, &mr_settings, &mr),
            cell(1, &mr_settings, &mr),
            cell(2, &mr_settings, &mr),
        );
        assert!(m0.blue > m0.red);
        assert!(m1.red > m1.blue);
        assert_eq!(m2, NO_CALL_COLOR);
    }

    #[test]
    fn numeric_format_fields_get_a_fixed_range_per_field() {
        let query = sample_query();
        for (key, expected) in [("DP", (10.0, 45.0)), ("GQ", (30.0, 99.0))] {
            let mut settings = VariantTrackSettings {
                show_genotypes: true,
                genotype_color_mode: VariantGenotypeColorMode::FormatField {
                    key: key.to_owned(),
                },
                ..VariantTrackSettings::default()
            };
            let layout = layout_for(&query, &settings);
            let (color_key, range) = layout.auto_genotype_range.clone().unwrap();
            assert_eq!(color_key, format!("FORMAT/{key}"));
            assert_eq!((range.min, range.max), expected);
            let cells = cell_rectangles(&layout, 0);
            // Lowest value is the pale end of the ramp, highest the dark end.
            assert_eq!(cells[0].color, sequential_numeric_color(0.0));
            assert_eq!(cells[1].color, sequential_numeric_color(1.0));

            // A stored range is used as is, and each field keeps its own.
            settings.field_color_ranges.insert(
                color_key,
                VariantColorRange {
                    min: 0.0,
                    max: 200.0,
                },
            );
            let stored = layout_for(&query, &settings);
            assert_eq!(stored.auto_genotype_range, None);
            assert_ne!(cell_rectangles(&stored, 0)[1].color, cells[1].color);
        }
    }

    fn order_of(ordering: &VariantSampleOrdering) -> Vec<usize> {
        ordering.rows.iter().map(|(sample, _)| *sample).collect()
    }

    fn sort_at_rs1(
        mode: VariantSampleSortMode,
        direction: VariantSortDirection,
    ) -> VariantTrackSettings {
        VariantTrackSettings {
            sample_sort: VariantSampleSort {
                mode,
                direction,
                locus: Some(VariantSampleSortLocus {
                    contig: "chr1".to_owned(),
                    position: 120,
                }),
                anchor: None,
            },
            ..VariantTrackSettings::default()
        }
    }

    #[test]
    fn sample_sorting_grouping_and_attribute_filtering_are_deterministic() {
        let query = sample_query();
        let metadata = SampleMetadataTable::from_tsv(
            "sample\tcohort\tage\nS1\tctrl\t40\nS2\tcase\t20\nS3\tcase\t60\n",
        )
        .unwrap();

        // Sort by DP descending at chr1:120 -> S2 (45), S3 (25), S1 (10).
        let dp_sort = sort_at_rs1(
            VariantSampleSortMode::DepthAtLocus,
            VariantSortDirection::Descending,
        );
        let ordered = variant_sample_order(&query, &dp_sort, Some(&metadata), None, None);
        assert_eq!(order_of(&ordered), vec![1, 2, 0]);

        // Sort by GQ ascending -> S1 (30), S3 (60), S2 (99).
        let gq_sort = sort_at_rs1(
            VariantSampleSortMode::QualityAtLocus,
            VariantSortDirection::Ascending,
        );
        let ordered = variant_sample_order(&query, &gq_sort, Some(&metadata), None, None);
        assert_eq!(order_of(&ordered), vec![0, 2, 1]);

        // Sort by genotype ascending at chr1:120 -> HomAlt (S3=2), Het (S2=1), HomRef (S1=0).
        let gt_sort = sort_at_rs1(
            VariantSampleSortMode::GenotypeAtLocus,
            VariantSortDirection::Ascending,
        );
        let ordered = variant_sample_order(&query, &gt_sort, Some(&metadata), None, None);
        assert_eq!(order_of(&ordered), vec![2, 1, 0]);

        // Sort by name descending.
        let name_sort = VariantTrackSettings {
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::SampleName,
                direction: VariantSortDirection::Descending,
                ..VariantSampleSort::default()
            },
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &name_sort, None, None, None);
        assert_eq!(order_of(&ordered), vec![2, 1, 0]);

        // Group by attribute "cohort" and sort numerically by "age" ascending.
        let grouped = VariantTrackSettings {
            genotype_grouping: VariantGenotypeGrouping::SampleAttribute,
            sample_group_attribute: Some("cohort".to_owned()),
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::SampleAttribute {
                    column: "age".to_owned(),
                    then_by: Vec::new(),
                },
                ..VariantSampleSort::default()
            },
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &grouped, Some(&metadata), None, None);
        assert_eq!(ordered.group_labels, vec!["case", "ctrl"]);
        assert_eq!(order_of(&ordered), vec![1, 2, 0]);

        // Filter by attribute cohort=case -> only S2 (1) and S3 (2).
        let filtered = VariantTrackSettings {
            sample_attribute_filter: Some(VariantSampleAttributeFilter {
                column: "cohort".to_owned(),
                value: "case".to_owned(),
                operator: VariantSampleAttributeOperator::Equals,
            }),
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &filtered, Some(&metadata), None, None);
        assert_eq!(order_of(&ordered), vec![1, 2]);
    }

    #[test]
    fn attribute_sort_breaks_ties_with_further_columns() {
        let query = sample_query();
        let metadata = SampleMetadataTable::from_tsv(
            "sample\tcohort\tage\nS1\tcase\t40\nS2\tctrl\t20\nS3\tcase\t10\n",
        )
        .unwrap();
        let settings = |then_by: Vec<String>| VariantTrackSettings {
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::SampleAttribute {
                    column: "cohort".to_owned(),
                    then_by,
                },
                ..VariantSampleSort::default()
            },
            ..VariantTrackSettings::default()
        };
        // One key: the two "case" samples keep file order.
        let ordered =
            variant_sample_order(&query, &settings(Vec::new()), Some(&metadata), None, None);
        assert_eq!(order_of(&ordered), vec![0, 2, 1]);
        // A second key orders them by age.
        let ordered = variant_sample_order(
            &query,
            &settings(vec!["age".to_owned()]),
            Some(&metadata),
            None,
            None,
        );
        assert_eq!(order_of(&ordered), vec![2, 0, 1]);
    }

    #[test]
    fn attribute_filter_clauses_combine_by_all_or_any_with_operators() {
        let query = sample_query();
        let metadata = SampleMetadataTable::from_tsv(
            "sample\tcohort\tage\nS1\tctrl\t40\nS2\tcase\t20\nS3\tcase\t\n",
        )
        .unwrap();
        let clause = |column: &str, operator, value: &str| VariantSampleAttributeFilter {
            column: column.to_owned(),
            value: value.to_owned(),
            operator,
        };
        let order = |clauses: Vec<VariantSampleAttributeFilter>, match_any: bool| {
            let settings = VariantTrackSettings {
                sample_attribute_filters: clauses,
                sample_attribute_filter_match_any: match_any,
                ..VariantTrackSettings::default()
            };
            order_of(&variant_sample_order(
                &query,
                &settings,
                Some(&metadata),
                None,
                None,
            ))
        };
        use VariantSampleAttributeOperator as Op;
        assert_eq!(
            order(vec![clause("age", Op::GreaterOrEqual, "30")], false),
            [0]
        );
        assert_eq!(order(vec![clause("age", Op::LessThan, "30")], false), [1]);
        // A sample with no value fails a numeric comparison and passes "is missing".
        assert_eq!(order(vec![clause("age", Op::IsMissing, "")], false), [2]);
        assert_eq!(order(vec![clause("age", Op::IsSet, "")], false), [0, 1]);
        assert_eq!(
            order(vec![clause("cohort", Op::NotEquals, "case")], false),
            [0]
        );
        assert_eq!(
            order(vec![clause("cohort", Op::Contains, "AS")], false),
            [1, 2]
        );
        let both = vec![
            clause("cohort", Op::Equals, "case"),
            clause("age", Op::IsSet, ""),
        ];
        assert_eq!(order(both.clone(), false), [1]);
        assert_eq!(order(both, true), [0, 1, 2]);
        // A clause on a column the table lacks is skipped rather than hiding every sample.
        assert_eq!(
            order(vec![clause("absent", Op::Equals, "x")], false),
            [0, 1, 2]
        );
    }

    #[test]
    fn an_anchored_sort_keeps_its_order_when_the_anchor_is_not_loaded() {
        let query = sample_query();
        let mut settings = sort_at_rs1(
            VariantSampleSortMode::DepthAtLocus,
            VariantSortDirection::Descending,
        );
        let locus = settings.sample_sort.locus.clone().unwrap();
        let anchor_index = variant_record_at_sort_locus(&query.records, &locus).unwrap();
        assert_eq!(anchor_index, 0);
        settings.sample_sort.anchor =
            variant_sort_anchor_snapshot(&query.header, &query.records[anchor_index]);
        assert!(settings.is_valid());
        let at_anchor = variant_sample_order(&query, &settings, None, None, None);
        assert_eq!(order_of(&at_anchor), vec![1, 2, 0]);
        assert!(at_anchor.anchored_by_snapshot);

        // Pan away: the anchor record is no longer in the query, and the nearest loaded
        // record has no genotypes at all. The order must not change.
        let mut panned = sample_query();
        panned.records.remove(0);
        let away = variant_sample_order(&panned, &settings, None, None, Some((150, 200)));
        assert_eq!(order_of(&away), vec![1, 2, 0]);

        // Genotype grouping reads the same snapshot.
        settings.genotype_grouping = VariantGenotypeGrouping::Genotype;
        let grouped = variant_sample_order(&panned, &settings, None, None, None);
        assert_eq!(grouped.group_labels, ["Hom Alt", "Het", "Hom Ref"]);

        // Without a snapshot the same view falls back to the nearest record and loses the order,
        // which is what the snapshot exists to prevent.
        settings.sample_sort.anchor = None;
        settings.genotype_grouping = VariantGenotypeGrouping::SampleOrder;
        let unanchored = variant_sample_order(&panned, &settings, None, None, None);
        assert_eq!(order_of(&unanchored), vec![0, 1, 2]);
        assert!(!unanchored.anchored_by_snapshot);

        // A neighbouring record is never snapshotted in place of the anchor, and a record
        // whose genotypes were not loaded yields no snapshot.
        assert_eq!(variant_record_at_sort_locus(&panned.records, &locus), None);
        assert_eq!(
            variant_sort_anchor_snapshot(&panned.header, &panned.records[0]),
            None
        );
    }

    #[test]
    fn site_band_rows_spread_overflow_instead_of_stacking_it_on_the_first_row() {
        // Twelve variants at one position in a 28 px expanded band: four 6 px rows fit.
        let records = (0..12)
            .map(|_| bare_record(50_000, Vec::new()))
            .collect::<Vec<_>>();
        let indices = (0..12).collect::<Vec<_>>();
        let interval = GenomicInterval::new(ContigId::new(0), 0, 100_000).unwrap();
        let viewport = Viewport::new(interval, 1_000.0).unwrap();
        let rows = pack_site_band_rows(
            &records,
            &indices,
            viewport,
            FeatureDisplayMode::Expanded,
            28.0,
        );
        assert_eq!(rows.iter().copied().max(), Some(3));
        for row in 0..4 {
            assert_eq!(rows.iter().filter(|&&assigned| assigned == row).count(), 3);
        }
        // A taller band packs every record on its own row.
        let rows = pack_site_band_rows(
            &records,
            &indices,
            viewport,
            FeatureDisplayMode::Expanded,
            80.0,
        );
        assert_eq!(rows.iter().copied().collect::<BTreeSet<_>>().len(), 12);
    }

    #[test]
    fn a_dragged_lane_height_is_the_row_height_that_fills_it() {
        let settings = VariantTrackSettings::default();
        // The height the lane takes for a row height gives that row height back.
        for row_height in [2.0_f32, 7.5, 18.0, 40.0] {
            let mut sized = settings.clone();
            sized.display_mode = FeatureDisplayMode::Expanded;
            sized.genotype_row_height = row_height;
            let height = variant_track_height(8, &sized);
            let fitted = variant_row_height_for_track_height(8, &settings, height).unwrap();
            assert!(
                (fitted - row_height).abs() < 1e-3,
                "{row_height} gave {fitted}"
            );
        }
        // Rows are never thinner or taller than they can be drawn.
        assert_eq!(
            variant_row_height_for_track_height(8, &settings, 10.0),
            Some(VARIANT_MINIMUM_ROW_HEIGHT)
        );
        assert_eq!(
            variant_row_height_for_track_height(2, &settings, 5_000.0),
            Some(VARIANT_MAXIMUM_ROW_HEIGHT)
        );
        assert_eq!(
            variant_row_height_for_track_height(0, &settings, 200.0),
            None
        );
    }
}
