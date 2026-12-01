use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const MAXIMUM_TDF_CHANNELS: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TrackId(
    /// Positive stable track ID, as reported in the workspace snapshot (`tracks[].id`). It is
    /// an identity, not a display index.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    u64,
);

impl TrackId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum TrackKind {
    /// Aligned reads (BAM or CRAM).
    Alignment,
    /// A reference sequence (FASTA).
    Reference,
    /// Interval features such as BED records.
    Feature,
    /// Gene and transcript models.
    GeneModel,
    /// Variant calls (VCF or BCF).
    Variant,
    /// Mutation records (MAF).
    Mutation,
    /// Genome-wide association results.
    Gwas,
    /// A numeric signal along the genome (bigWig, TDF, bedGraph, or WIG).
    Quantitative,
    /// Copy-number segments (SEG).
    CopyNumber,
    /// Paired-interval interactions (BEDPE or interact).
    Interaction,
}

/// An exact source schema when the broad track kind and file extension are
/// insufficient to reconstruct the decoder (notably custom `BigBed` schemas).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackFormat {
    BigGenePred,
    BigNarrowPeak,
    TdfChannel {
        index: usize,
    },
    /// The format of a file whose name does not say what it is, as recognised from its
    /// content when it was opened.
    Source {
        format: crate::GenomicSourceFormat,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FeatureDisplayMode {
    Collapsed,
    Squished,
    #[default]
    Expanded,
}

/// Which transcripts of a gene a gene-model track draws.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum TranscriptDisplay {
    /// One representative transcript per gene (MANE Select, canonical, APPRIS principal, …),
    /// labelled with the number of other transcripts.
    #[default]
    OnePerGene,
    /// Every transcript in a row of its own.
    All,
}

/// Most genes one track keeps expanded to every transcript while it shows one per gene.
pub const MAX_EXPANDED_GENES: usize = 4_096;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct FeatureTrackSettings {
    #[serde(default)]
    pub display_mode: FeatureDisplayMode,
    /// Gene-model tracks only: one transcript per gene or all of them. Not applied to the
    /// collapsed display mode, which overlays every transcript in one row.
    #[serde(default)]
    pub transcripts: TranscriptDisplay,
    /// Gene-model tracks only: draw protein-coding genes only. Search still finds the others.
    #[serde(default)]
    pub protein_coding_only: bool,
    /// Gene-model tracks only: genes (by transcript-choice gene key) drawn with every transcript
    /// while `transcripts` is one per gene.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub expanded_genes: std::collections::BTreeSet<String>,
    /// Track colour as red, green, blue. `None` colours features by strand. A feature that
    /// carries its own colour (BED `itemRgb`, GFF `color`) keeps it either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// Colour of reverse-strand features when a track colour is set (UCSC `altColor`). `None`
    /// uses the track colour for both strands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative_strand_color: Option<[u8; 3]>,
    /// Do not draw feature names. A selected feature is still named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_names: bool,
    /// What a feature is labelled with: `name` for the record's own name, or the key of an
    /// attribute (a GFF or GTF attribute, a bigBed extra field). `None` uses RGV's usual
    /// label; a feature without the field also falls back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_field: Option<String>,
    /// Pack forward-strand (and unstranded) features in the upper rows and reverse-strand
    /// features in the lower rows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group_by_strand: bool,
    /// Draw every second exon of a feature a little darker, so neighbouring exons can be told
    /// apart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alternate_exon_colors: bool,
    /// Size of feature names, in points (6 to 18). `None` is the standard 9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u8>,
    /// Shade features by score (0 to 1000, as UCSC `useScore`): a low score is paler. Peaks
    /// are always shaded by score.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shade_by_score: bool,
    /// Do not draw amino acids in coding exons at base resolution.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_amino_acids: bool,
    /// The widest view, in bases, in which single features are drawn. A wider view draws how
    /// many features lie where instead. `None` always draws the features.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_window: Option<u64>,
    /// A web address for each feature, with `$$` standing for the feature's name
    /// (`https://example.org/gene/$$`). A feature with a `url` attribute of its own uses that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_template: Option<String>,
}

impl FeatureTrackSettings {
    /// Smallest and largest feature name size, and the standard one.
    pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<u8> = 6..=18;
    pub const DEFAULT_FONT_SIZE: u8 = 9;

    /// Whether a view of `visible_bases` bases is wider than the visibility window, and so
    /// draws the density of features in place of the features.
    #[must_use]
    pub fn draws_density(&self, visible_bases: u64) -> bool {
        self.visibility_window
            .is_some_and(|window| visible_bases > window)
    }

    /// The size feature names are drawn at.
    #[must_use]
    pub fn effective_font_size(&self) -> f32 {
        f32::from(
            self.font_size
                .unwrap_or(Self::DEFAULT_FONT_SIZE)
                .clamp(*Self::FONT_SIZE_RANGE.start(), *Self::FONT_SIZE_RANGE.end()),
        )
    }

    /// Whether one gene, by its transcript-choice gene key, is drawn with every transcript.
    #[must_use]
    pub fn shows_all_transcripts_of(&self, gene_key: &str) -> bool {
        self.transcripts == TranscriptDisplay::All || self.expanded_genes.contains(gene_key)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GwasColorMode {
    /// A stable palette keyed by chromosome name.
    #[default]
    Chromosome,
    /// Alternate two user-selected colours between chromosomes.
    Alternating,
    /// Use one user-selected colour for every point.
    Uniform,
}

/// Persisted presentation state for a GWAS Manhattan track. Source p-values
/// remain exact and are transformed only for vertical placement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GwasTrackSettings {
    #[serde(default)]
    pub color_mode: GwasColorMode,
    #[serde(default = "default_gwas_point_size")]
    pub point_size: f32,
    #[serde(default = "default_gwas_maximum_score")]
    pub maximum_score: f32,
    #[serde(default = "default_gwas_uniform_color")]
    pub uniform_color: [u8; 4],
    #[serde(default = "default_gwas_alternating_color_one")]
    pub alternating_color_one: [u8; 4],
    #[serde(default = "default_gwas_alternating_color_two")]
    pub alternating_color_two: [u8; 4],
    /// Take the top of the scale from the loaded associations (the largest -log10 p, rounded
    /// up) and ignore `maximum_score`. New tracks do; a track saved before this existed keeps
    /// its fixed maximum.
    #[serde(default)]
    pub automatic_maximum: bool,
    /// Draw a more significant association as a larger point, from `point_size` at the
    /// bottom of the scale to `maximum_point_size` at its top.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scale_points_by_value: bool,
    #[serde(default = "default_gwas_maximum_point_size")]
    pub maximum_point_size: f32,
    /// Draw the axis line and its two scale labels.
    #[serde(default = "default_true")]
    pub show_axis: bool,
}

const fn default_gwas_maximum_point_size() -> f32 {
    10.0
}

impl Default for GwasTrackSettings {
    fn default() -> Self {
        Self {
            automatic_maximum: true,
            scale_points_by_value: false,
            maximum_point_size: default_gwas_maximum_point_size(),
            show_axis: true,
            color_mode: GwasColorMode::Chromosome,
            point_size: default_gwas_point_size(),
            maximum_score: default_gwas_maximum_score(),
            uniform_color: default_gwas_uniform_color(),
            alternating_color_one: default_gwas_alternating_color_one(),
            alternating_color_two: default_gwas_alternating_color_two(),
        }
    }
}

impl GwasTrackSettings {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.point_size.is_finite()
            && (1.0..=16.0).contains(&self.point_size)
            && self.maximum_score.is_finite()
            && (1.0..=1_000.0).contains(&self.maximum_score)
            && self.maximum_point_size.is_finite()
            && (1.0..=24.0).contains(&self.maximum_point_size)
    }
}

const fn default_gwas_point_size() -> f32 {
    3.0
}

const fn default_gwas_maximum_score() -> f32 {
    25.0
}

const fn default_gwas_uniform_color() -> [u8; 4] {
    [45, 92, 175, 230]
}

const fn default_gwas_alternating_color_one() -> [u8; 4] {
    [45, 92, 175, 230]
}

const fn default_gwas_alternating_color_two() -> [u8; 4] {
    [124, 156, 204, 230]
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationColorMode {
    #[default]
    Classification,
    VariantType,
    Uniform,
}

/// Which samples a cohort track (copy number, mutations) draws and in what order, by the
/// attributes of the sample table. Applied after the track's own sample order, which breaks
/// ties.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CohortSampleSettings {
    /// Sample-table columns to sort by; later columns break ties. Values that are all numbers
    /// compare as numbers; samples without a value come last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort_columns: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sort_descending: bool,
    /// A column whose values group the rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_column: Option<String>,
    /// Conditions a sample must meet to be drawn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<VariantSampleAttributeFilter>,
    /// A sample passes on any condition, not all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filter_match_any: bool,
}

impl CohortSampleSettings {
    /// Whether the settings leave the track's own samples and order as they are.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Most classification colours one mutation track holds.
pub const MAX_MUTATION_CLASS_COLORS: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MutationTrackSettings {
    #[serde(default)]
    pub color_mode: MutationColorMode,
    #[serde(default = "default_mutation_row_height")]
    pub row_height: f32,
    #[serde(default = "default_true")]
    pub show_sample_names: bool,
    #[serde(default = "default_true")]
    pub show_gene_labels: bool,
    #[serde(default, skip_serializing_if = "CohortSampleSettings::is_default")]
    pub cohort: CohortSampleSettings,
    /// Colours of mutation classes by name (`Missense_Mutation`), compared without regard to
    /// case, replacing the built-in colour of that class when colouring by classification.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub class_colors: BTreeMap<String, [u8; 3]>,
}

impl Default for MutationTrackSettings {
    fn default() -> Self {
        Self {
            color_mode: MutationColorMode::Classification,
            row_height: default_mutation_row_height(),
            show_sample_names: true,
            show_gene_labels: true,
            cohort: CohortSampleSettings::default(),
            class_colors: BTreeMap::new(),
        }
    }
}

impl MutationTrackSettings {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.row_height.is_finite()
            && (8.0..=40.0).contains(&self.row_height)
            && self.class_colors.len() <= MAX_MUTATION_CLASS_COLORS
    }

    /// The colour set for mutation class `classification`, if one is.
    #[must_use]
    pub fn class_color(&self, classification: &str) -> Option<[u8; 3]> {
        self.class_colors
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(classification))
            .map(|(_, color)| *color)
    }
}

const fn default_mutation_row_height() -> f32 {
    16.0
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyNumberValueMode {
    #[default]
    Automatic,
    LogRatio,
    Absolute,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyNumberSortMode {
    #[default]
    FileOrder,
    Amplification,
    Deletion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CopyNumberSortLocus {
    pub contig: String,
    pub start: u64,
    pub end: u64,
}

impl CopyNumberSortLocus {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.contig.trim().is_empty() && self.start < self.end
    }
}

/// How a copy-number track draws each sample's segments.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyNumberDisplayMode {
    /// A cell per segment, coloured by its value.
    #[default]
    Heatmap,
    /// A bar per segment from the neutral value, within the sample's row.
    Bar,
    /// A point at the middle of each segment, at its value within the row.
    Points,
    /// A line across each segment at its value, joined to the next.
    Line,
}

impl CopyNumberDisplayMode {
    pub const ALL: [Self; 4] = [Self::Heatmap, Self::Bar, Self::Points, Self::Line];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Heatmap => "Heatmap",
            Self::Bar => "Bars",
            Self::Points => "Points",
            Self::Line => "Line",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopyNumberTrackSettings {
    #[serde(default)]
    pub value_mode: CopyNumberValueMode,
    #[serde(default)]
    pub sort_mode: CopyNumberSortMode,
    #[serde(default)]
    pub sort_locus: Option<CopyNumberSortLocus>,
    #[serde(default = "default_copy_number_row_height")]
    pub row_height: f32,
    #[serde(default = "default_true")]
    pub show_sample_names: bool,
    #[serde(default = "default_true")]
    pub show_values: bool,
    #[serde(default, skip_serializing_if = "CohortSampleSettings::is_default")]
    pub cohort: CohortSampleSettings,
    #[serde(default)]
    pub display_mode: CopyNumberDisplayMode,
    /// Draw, above the sample rows, the share of the drawn samples amplified (upwards) and
    /// deleted (downwards) at each position.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frequency_summary: bool,
    /// How far above the neutral value a segment counts as amplified.
    #[serde(default = "default_copy_number_threshold")]
    pub amplification_threshold: f32,
    /// How far below the neutral value a segment counts as deleted.
    #[serde(default = "default_copy_number_threshold")]
    pub deletion_threshold: f32,
    /// A mutation track whose mutations are marked on the rows of the samples they share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_mutation_track: Option<TrackId>,
}

const fn default_copy_number_threshold() -> f32 {
    0.1
}

impl Default for CopyNumberTrackSettings {
    fn default() -> Self {
        Self {
            value_mode: CopyNumberValueMode::Automatic,
            sort_mode: CopyNumberSortMode::FileOrder,
            sort_locus: None,
            row_height: default_copy_number_row_height(),
            show_sample_names: true,
            show_values: true,
            cohort: CohortSampleSettings::default(),
            display_mode: CopyNumberDisplayMode::Heatmap,
            frequency_summary: false,
            amplification_threshold: default_copy_number_threshold(),
            deletion_threshold: default_copy_number_threshold(),
            overlay_mutation_track: None,
        }
    }
}

impl CopyNumberTrackSettings {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.row_height.is_finite()
            && (6.0..=40.0).contains(&self.row_height)
            && self
                .sort_locus
                .as_ref()
                .is_none_or(CopyNumberSortLocus::is_valid)
            && (self.sort_mode == CopyNumberSortMode::FileOrder || self.sort_locus.is_some())
            && self.amplification_threshold.is_finite()
            && self.amplification_threshold >= 0.0
            && self.deletion_threshold.is_finite()
            && self.deletion_threshold >= 0.0
    }
}

const fn default_copy_number_row_height() -> f32 {
    14.0
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionDisplayMode {
    #[default]
    Arcs,
    Blocks,
}

/// What sets the height of an interaction arc.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionArcHeight {
    /// By score: a stronger interaction is a taller arc.
    #[default]
    Proportional,
    /// By span: a longer interaction is a taller arc, so short ones nest inside long ones.
    Nested,
}

/// Which interactions of those reaching the view are drawn, by where their ends lie.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionEndpointFilter {
    /// Every interaction that reaches the view, including one passing over it.
    #[default]
    All,
    /// Those with at least one end in view.
    OneEndInView,
    /// Those with both ends in view.
    BothEndsInView,
}

/// Whether interaction arcs rise from the bottom of the lane or hang from its top.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionArcDirection {
    #[default]
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractionTrackSettings {
    #[serde(default)]
    pub display_mode: InteractionDisplayMode,
    #[serde(default)]
    pub minimum_score: Option<f32>,
    #[serde(default)]
    pub fixed_maximum_score: Option<f32>,
    #[serde(default = "default_true")]
    pub show_labels: bool,
    #[serde(default)]
    pub arc_height: InteractionArcHeight,
    #[serde(default)]
    pub endpoint_filter: InteractionEndpointFilter,
    #[serde(default)]
    pub arc_direction: InteractionArcDirection,
    /// Draw the endpoint blocks under the arcs. The blocks layout always draws them.
    #[serde(default = "default_true")]
    pub show_blocks: bool,
    /// Arc line thickness, 1 (the standard line) to 5.
    #[serde(default = "default_interaction_line_thickness")]
    pub line_thickness: u8,
    /// The colour of interactions the file gives no colour of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// How opaque interactions are drawn, 0.05 to 1.
    #[serde(default = "default_interaction_opacity")]
    pub opacity: f32,
}

const fn default_interaction_line_thickness() -> u8 {
    1
}

const fn default_interaction_opacity() -> f32 {
    1.0
}

impl Default for InteractionTrackSettings {
    fn default() -> Self {
        Self {
            display_mode: InteractionDisplayMode::Arcs,
            minimum_score: None,
            fixed_maximum_score: None,
            show_labels: true,
            arc_height: InteractionArcHeight::Proportional,
            endpoint_filter: InteractionEndpointFilter::All,
            arc_direction: InteractionArcDirection::Up,
            show_blocks: true,
            line_thickness: 1,
            color: None,
            opacity: 1.0,
        }
    }
}

impl InteractionTrackSettings {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.minimum_score
            .is_none_or(|value| value.is_finite() && value >= 0.0)
            && self
                .fixed_maximum_score
                .is_none_or(|value| value.is_finite() && value > 0.0)
            && (1..=Self::MAX_LINE_THICKNESS).contains(&self.line_thickness)
            && self.opacity.is_finite()
            && (0.05..=1.0).contains(&self.opacity)
    }

    /// Thickest arc line.
    pub const MAX_LINE_THICKNESS: u8 = 5;
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum TrackSource {
    /// A file on the viewer's machine, written `{"Local": {"path": "..."}}`.
    Local {
        /// Local file path (non-empty, at most 16384 bytes in an automation command). In an
        /// automation batch a relative path is resolved against the batch file's directory or,
        /// through the control service, against the control root; a path outside the control
        /// root is rejected.
        path: String,
    },
    /// A remote file, written `{"Remote": {"url": "..."}}`.
    Remote {
        /// URL of the remote file (non-empty, at most 16384 bytes in an automation command).
        /// Through the control service it must be `http` or `https` and may not target
        /// localhost or a loopback, link-local, or private-network address literal.
        url: String,
    },
}

pub const MAX_VARIANT_SAMPLE_SUBSET: usize = 10_000;
pub const MAX_VARIANT_FIELD_PREDICATES: usize = 32;
pub const MAX_VARIANT_FILTER_VALUES: usize = 256;
pub const MAX_VARIANT_SETTING_STRING_BYTES: usize = 256;
pub const MAX_VARIANT_SORT_KEYS: usize = 8;
pub const MAX_VARIANT_ANCHOR_SAMPLES: usize = 100_000;
pub const MAX_VARIANT_COLOR_TABLES: usize = 64;
pub const MAX_VARIANT_COLOR_TABLE_VALUES: usize = 500;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeScaleMode {
    #[default]
    Automatic,
    Fixed,
    Shared,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeScaleTransform {
    #[default]
    Linear,
    SignedLog10,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeDisplayMode {
    #[default]
    Bar,
    Line,
    Point,
    Heatmap,
    /// Bars coloured by the reference base under them and lettered with it at base
    /// resolution (UCSC and IGV "dynseq"); plain bars when zoomed out.
    DynSeq,
}

impl QuantitativeDisplayMode {
    pub const ALL: [Self; 5] = [
        Self::Bar,
        Self::Line,
        Self::Point,
        Self::Heatmap,
        Self::DynSeq,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bar => "Bars",
            Self::Line => "Line",
            Self::Point => "Points",
            Self::Heatmap => "Heatmap",
            Self::DynSeq => "Bars coloured by base (DynSeq)",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeWindowFunction {
    Raw,
    Minimum,
    #[default]
    Mean,
    Maximum,
    /// The base-weighted median of the values under each screen window.
    Median,
    #[serde(rename = "percentile_2")]
    Percentile2,
    #[serde(rename = "percentile_10")]
    Percentile10,
    #[serde(rename = "percentile_90")]
    Percentile90,
    #[serde(rename = "percentile_98")]
    Percentile98,
    /// The value furthest from zero, with its sign.
    AbsoluteMaximum,
    /// How many data points lie under each screen window.
    Count,
}

impl QuantitativeWindowFunction {
    pub const ALL: [Self; 11] = [
        Self::Raw,
        Self::Mean,
        Self::Median,
        Self::Minimum,
        Self::Maximum,
        Self::AbsoluteMaximum,
        Self::Percentile2,
        Self::Percentile10,
        Self::Percentile90,
        Self::Percentile98,
        Self::Count,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw intervals",
            Self::Minimum => "Minimum",
            Self::Mean => "Mean",
            Self::Maximum => "Maximum",
            Self::Median => "Median",
            Self::Percentile2 => "2nd percentile",
            Self::Percentile10 => "10th percentile",
            Self::Percentile90 => "90th percentile",
            Self::Percentile98 => "98th percentile",
            Self::AbsoluteMaximum => "Absolute maximum",
            Self::Count => "Count",
        }
    }

    /// What the function plots, as a phrase.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Raw => "raw / no windowing",
            Self::Minimum => "minimum per screen window",
            Self::Mean => "base-weighted mean per screen window",
            Self::Maximum => "maximum per screen window",
            Self::Median => "base-weighted median per screen window",
            Self::Percentile2 => "base-weighted 2nd percentile per screen window",
            Self::Percentile10 => "base-weighted 10th percentile per screen window",
            Self::Percentile90 => "base-weighted 90th percentile per screen window",
            Self::Percentile98 => "base-weighted 98th percentile per screen window",
            Self::AbsoluteMaximum => "value furthest from zero per screen window",
            Self::Count => "data points per screen window",
        }
    }

    /// The percentile (0 to 100) an order-statistic function takes; `None` for the others.
    #[must_use]
    pub const fn percentile(self) -> Option<u8> {
        match self {
            Self::Median => Some(50),
            Self::Percentile2 => Some(2),
            Self::Percentile10 => Some(10),
            Self::Percentile90 => Some(90),
            Self::Percentile98 => Some(98),
            Self::Raw
            | Self::Minimum
            | Self::Mean
            | Self::Maximum
            | Self::AbsoluteMaximum
            | Self::Count => None,
        }
    }

    /// Whether the plotted value is exact only on the source's own values: computed on
    /// precomputed zoom summaries (each a mean over many bases) it is an approximation.
    #[must_use]
    pub const fn needs_base_level_values(self) -> bool {
        self.percentile().is_some() || matches!(self, Self::Count)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeMissingMode {
    #[default]
    Gap,
    Baseline,
    Marker,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantitativeArithmetic {
    #[default]
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
}

/// Persisted presentation state shared by `BigWig`, `bedGraph`, `WIG`, copy-number,
/// and derived quantitative tracks. Source values remain untouched.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuantitativeTrackSettings {
    #[serde(default)]
    pub scale_mode: QuantitativeScaleMode,
    #[serde(default = "default_quantitative_minimum")]
    pub fixed_minimum: f32,
    #[serde(default = "default_quantitative_maximum")]
    pub fixed_maximum: f32,
    #[serde(default)]
    pub baseline: f32,
    #[serde(default)]
    pub scale_transform: QuantitativeScaleTransform,
    #[serde(default)]
    pub display_mode: QuantitativeDisplayMode,
    #[serde(default)]
    pub window_function: QuantitativeWindowFunction,
    #[serde(default)]
    pub missing_mode: QuantitativeMissingMode,
    #[serde(default = "default_positive_quantitative_color")]
    pub positive_color: [u8; 4],
    #[serde(default = "default_negative_quantitative_color")]
    pub negative_color: [u8; 4],
    #[serde(default = "default_quantitative_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub arithmetic: QuantitativeArithmetic,
    #[serde(default)]
    pub operand_track: Option<TrackId>,
    #[serde(default = "default_true")]
    pub show_range_labels: bool,
    /// Tracks with the same non-zero group share one visual frame. `None` keeps the track separate.
    #[serde(default)]
    pub overlay_group: Option<u32>,
    /// Restricts shared autoscaling to the same non-zero group. `None` shares with all compatible
    /// visible tracks that also have no group.
    #[serde(default)]
    pub scale_group: Option<u32>,
    /// The heatmap's middle colour, at the baseline value. With it the heatmap runs from the
    /// negative colour at the scale minimum through this to the positive colour at the
    /// maximum; without it each colour fades towards the baseline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heatmap_mid_color: Option<[u8; 4]>,
    /// Draw the value axis upside down: larger values lower.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip_y: bool,
    /// Values at which a horizontal guide line is drawn, at most
    /// [`MAX_QUANTITATIVE_GUIDE_LINES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guide_lines: Vec<f32>,
    /// Scale a TDF coverage track to counts per million (by the file's total count), so
    /// tracks of different depth compare. Other sources are drawn as they are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub normalize_coverage: bool,
}

/// Most horizontal guide lines of one quantitative track.
pub const MAX_QUANTITATIVE_GUIDE_LINES: usize = 8;

impl Default for QuantitativeTrackSettings {
    fn default() -> Self {
        Self {
            scale_mode: QuantitativeScaleMode::Automatic,
            fixed_minimum: default_quantitative_minimum(),
            fixed_maximum: default_quantitative_maximum(),
            baseline: 0.0,
            scale_transform: QuantitativeScaleTransform::Linear,
            display_mode: QuantitativeDisplayMode::Bar,
            window_function: QuantitativeWindowFunction::Mean,
            missing_mode: QuantitativeMissingMode::Gap,
            positive_color: default_positive_quantitative_color(),
            negative_color: default_negative_quantitative_color(),
            opacity: default_quantitative_opacity(),
            arithmetic: QuantitativeArithmetic::None,
            operand_track: None,
            show_range_labels: true,
            overlay_group: None,
            scale_group: None,
            heatmap_mid_color: None,
            flip_y: false,
            guide_lines: Vec::new(),
            normalize_coverage: false,
        }
    }
}

impl QuantitativeTrackSettings {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.fixed_minimum.is_finite()
            && self.fixed_maximum.is_finite()
            && self.fixed_minimum < self.fixed_maximum
            && self.baseline.is_finite()
            && self.opacity.is_finite()
            && (0.0..=1.0).contains(&self.opacity)
            && ((self.arithmetic == QuantitativeArithmetic::None && self.operand_track.is_none())
                || (self.arithmetic != QuantitativeArithmetic::None
                    && self.operand_track.is_some()))
            && self.overlay_group.is_none_or(|group| group > 0)
            && self.scale_group.is_none_or(|group| group > 0)
    }
}

const fn default_quantitative_minimum() -> f32 {
    -1.0
}

const fn default_quantitative_maximum() -> f32 {
    1.0
}

const fn default_positive_quantitative_color() -> [u8; 4] {
    [37, 156, 197, 230]
}

const fn default_negative_quantitative_color() -> [u8; 4] {
    [218, 75, 99, 230]
}

const fn default_quantitative_opacity() -> f32 {
    1.0
}

const fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantTypeGroup {
    Snv,
    Mnv,
    Insertion,
    Deletion,
    Complex,
    StructuralDeletion,
    StructuralInsertion,
    Inversion,
    Duplication,
    CopyNumber,
    Breakend,
    SpanningDeletion,
    OtherSymbolic,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantGenotypeFilter {
    #[default]
    Any,
    Called,
    Missing,
    HomReference,
    Heterozygous,
    HomAlternate,
    NonReference,
    Phased,
    Unphased,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantMissingValueRule {
    Include,
    #[default]
    Exclude,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantFieldScope {
    Info,
    Format,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantFieldComparison {
    Exists,
    Equals(String),
    NotEquals(String),
    Contains(String),
    GreaterThan(f64),
    GreaterOrEqual(f64),
    LessThan(f64),
    LessOrEqual(f64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VariantFieldPredicate {
    pub scope: VariantFieldScope,
    pub key: String,
    pub comparison: VariantFieldComparison,
    #[serde(default)]
    pub missing: VariantMissingValueRule,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantGenotypeGrouping {
    #[default]
    SampleOrder,
    Genotype,
    Pedigree,
    SampleAttribute,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantColorMode {
    #[default]
    Type,
    Genotype,
    /// Colour variant sites by annotated alternate allele frequency: `INFO/AF`, then
    /// `INFO/GMAF`, then `AC`/`AN`, then loaded cohort calls. Bars show the total across
    /// alternate alleles; the colour scale uses the rarest alternate allele, as IGV does.
    AlleleFrequency {
        /// True draws stacked REF/ALT bars; false colours the site on a scale.
        #[serde(default = "default_true")]
        bars: bool,
    },
    /// Colour variant sites by allele fraction, `sum(INFO/AC) / INFO/AN`, falling back to
    /// allele counts in the loaded genotypes. This is IGV's "Allele Fraction".
    AlleleFraction {
        /// True draws stacked REF/ALT bars; false colours the site on a scale.
        #[serde(default = "default_true")]
        bars: bool,
    },
    /// Colour variant sites by the fraction of called samples carrying at least one alternate
    /// allele. An RGV quantity with no IGV equivalent.
    CarrierFraction {
        /// True draws stacked REF/ALT bars; false colours the site on a scale.
        #[serde(default = "default_true")]
        bars: bool,
    },
    /// Colour variant sites by an arbitrary VCF `INFO` field (continuous for numeric, categorical for string/flag).
    InfoField {
        /// The INFO field ID, as declared in the VCF header.
        key: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantGenotypeColorMode {
    #[default]
    Genotype,
    /// Colour sample cells by VCF `MR` (0–100% methylation rate) gated by `GB` (good base count).
    MethylationRate,
    /// Colour sample cells by an arbitrary VCF `FORMAT` field (dedicated diverging copy-number scale for `CN`).
    FormatField {
        /// The FORMAT field ID, as declared in the VCF header.
        key: String,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantSortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantSampleSortMode {
    #[default]
    FileOrder,
    SampleName,
    GenotypeAtLocus,
    DepthAtLocus,
    QualityAtLocus,
    /// Order by a column of the sample metadata table.
    SampleAttribute {
        /// Sample-metadata column to sort by; values that are all numbers compare as numbers.
        column: String,
        /// Further columns that break ties, in order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        then_by: Vec<String>,
    },
}

/// How allele-frequency colour scales map a frequency to a colour.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantFrequencyColorScale {
    /// Log-spaced rarity stops (5%, 1%, 0.1%, 0.01%, 0.0001%) so rare variants stand out.
    #[default]
    Rarity,
    /// Linear ramp between `color_scale_min` and `color_scale_max`.
    Linear,
}

/// One stop of the rarity colour scale: the colour drawn at `frequency`. Colours between two
/// stops are blended on a log scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VariantRarityStop {
    /// Allele frequency of the stop, above 0 and at most 1.
    pub frequency: f32,
    /// Colour at the stop as red, green, blue.
    pub color: [u8; 3],
}

/// The default rarity stops, following gnomAD usage and matching IGV: 5% and above is a
/// neutral blue-grey, then yellow at 1%, orange at 0.1%, red at 0.01% and magenta at 0.0001%.
pub const DEFAULT_VARIANT_RARITY_STOPS: [VariantRarityStop; 5] = [
    VariantRarityStop {
        frequency: 0.05,
        color: [130, 145, 175],
    },
    VariantRarityStop {
        frequency: 0.01,
        color: [240, 200, 40],
    },
    VariantRarityStop {
        frequency: 0.001,
        color: [245, 130, 30],
    },
    VariantRarityStop {
        frequency: 0.000_1,
        color: [220, 30, 30],
    },
    VariantRarityStop {
        frequency: 0.000_001,
        color: [200, 0, 200],
    },
];

pub const MAX_VARIANT_RARITY_STOPS: usize = 12;

const fn legacy_variant_frequency_color_scale() -> VariantFrequencyColorScale {
    VariantFrequencyColorScale::Linear
}

/// A fixed numeric colour range for one INFO or FORMAT field.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VariantColorRange {
    /// Value drawn at the low end of the scale.
    pub min: f32,
    /// Value drawn at the high end of the scale; not below `min`.
    pub max: f32,
}

/// The per-sample values of the variant a cohort sort or genotype grouping was anchored at,
/// captured when the anchor was chosen. Sample order is computed from this snapshot, so it does
/// not change when the anchor variant leaves the loaded region.
///
/// The four vectors are parallel. `categories` holds genotype-class codes assigned by the
/// layout crate; `depth` and `quality` are `FORMAT/DP` and `FORMAT/GQ`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VariantSortAnchorSnapshot {
    pub samples: Vec<String>,
    pub categories: Vec<u8>,
    pub depth: Vec<Option<f32>>,
    pub quality: Vec<Option<f32>>,
}

impl VariantSortAnchorSnapshot {
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let count = self.samples.len();
        self.categories.len() == count && self.depth.len() == count && self.quality.len() == count
    }
}

/// Comparison applied by one sample-attribute filter clause.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VariantSampleAttributeOperator {
    #[default]
    Equals,
    NotEquals,
    Contains,
    NotContains,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    /// The sample has a non-empty value in the column; `value` is ignored.
    IsSet,
    /// The sample has no value in the column; `value` is ignored.
    IsMissing,
}

impl VariantSampleAttributeOperator {
    pub const ALL: [Self; 10] = [
        Self::Equals,
        Self::NotEquals,
        Self::Contains,
        Self::NotContains,
        Self::GreaterThan,
        Self::GreaterOrEqual,
        Self::LessThan,
        Self::LessOrEqual,
        Self::IsSet,
        Self::IsMissing,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Equals => "is",
            Self::NotEquals => "is not",
            Self::Contains => "contains",
            Self::NotContains => "does not contain",
            Self::GreaterThan => ">",
            Self::GreaterOrEqual => "≥",
            Self::LessThan => "<",
            Self::LessOrEqual => "≤",
            Self::IsSet => "is set",
            Self::IsMissing => "is missing",
        }
    }

    #[must_use]
    pub const fn takes_value(self) -> bool {
        !matches!(self, Self::IsSet | Self::IsMissing)
    }

    /// Whether a sample whose column holds `candidate` (`None` or empty when it has no value)
    /// passes this clause. Numeric operators compare as numbers and fail when either side is
    /// not a finite number.
    #[must_use]
    pub fn matches(self, candidate: Option<&str>, value: &str) -> bool {
        let candidate = candidate.filter(|candidate| !candidate.is_empty());
        let numeric = |compare: fn(f64, f64) -> bool| {
            candidate
                .and_then(|candidate| candidate.trim().parse::<f64>().ok())
                .zip(value.trim().parse::<f64>().ok())
                .is_some_and(|(left, right)| {
                    left.is_finite() && right.is_finite() && compare(left, right)
                })
        };
        match self {
            Self::Equals => candidate.is_some_and(|candidate| candidate == value),
            Self::NotEquals => candidate.is_none_or(|candidate| candidate != value),
            Self::Contains => candidate.is_some_and(|candidate| {
                candidate
                    .to_ascii_lowercase()
                    .contains(&value.to_ascii_lowercase())
            }),
            Self::NotContains => candidate.is_none_or(|candidate| {
                !candidate
                    .to_ascii_lowercase()
                    .contains(&value.to_ascii_lowercase())
            }),
            Self::GreaterThan => numeric(|left, right| left > right),
            Self::GreaterOrEqual => numeric(|left, right| left >= right),
            Self::LessThan => numeric(|left, right| left < right),
            Self::LessOrEqual => numeric(|left, right| left <= right),
            Self::IsSet => candidate.is_some(),
            Self::IsMissing => candidate.is_none(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VariantSampleSortLocus {
    /// Contig of the anchor variant, as named in the VCF.
    pub contig: String,
    /// Zero-based start of the anchor variant.
    pub position: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VariantSampleSort {
    #[serde(default)]
    pub mode: VariantSampleSortMode,
    #[serde(default)]
    pub direction: VariantSortDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locus: Option<VariantSampleSortLocus>,
    /// Values at `locus`, captured once so the order survives navigation. Absent in sessions
    /// written before it existed; the desktop captures it the first time the anchor is loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<VariantSortAnchorSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VariantSampleAttributeFilter {
    /// Sample-metadata column the condition tests.
    pub column: String,
    /// Value compared against; ignored by `is_set` and `is_missing`.
    pub value: String,
    /// The comparison; `equals` when omitted.
    #[serde(default)]
    pub operator: VariantSampleAttributeOperator,
}

const fn default_variant_genotype_row_height() -> f32 {
    15.0
}

const fn default_variant_site_band_height() -> f32 {
    28.0
}

const fn default_variant_methylation_min_bases() -> u32 {
    10
}

/// Persisted, per-track cohort and filtering state. Empty collections mean
/// "all" so older sessions retain their previous behavior.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VariantTrackSettings {
    #[serde(default)]
    pub minimum_quality: Option<f32>,
    #[serde(default)]
    pub quality_missing: VariantMissingValueRule,
    #[serde(default)]
    pub pass_only: bool,
    #[serde(default)]
    pub allowed_filters: Vec<String>,
    #[serde(default)]
    pub variant_types: Vec<VariantTypeGroup>,
    #[serde(default)]
    pub minimum_allele_frequency: Option<f32>,
    #[serde(default)]
    pub maximum_allele_frequency: Option<f32>,
    #[serde(default)]
    pub allele_frequency_missing: VariantMissingValueRule,
    #[serde(default)]
    pub genotype: VariantGenotypeFilter,
    #[serde(default)]
    pub field_predicates: Vec<VariantFieldPredicate>,
    #[serde(default)]
    pub sample_subset_enabled: bool,
    #[serde(default)]
    pub sample_subset: Vec<String>,
    #[serde(default)]
    pub genotype_grouping: VariantGenotypeGrouping,
    #[serde(default)]
    pub color_mode: VariantColorMode,
    #[serde(default)]
    pub display_mode: FeatureDisplayMode,
    #[serde(default)]
    pub show_genotypes: bool,
    #[serde(default = "default_variant_genotype_row_height")]
    pub genotype_row_height: f32,
    #[serde(default = "default_variant_site_band_height")]
    pub site_band_height: f32,
    #[serde(default = "default_true")]
    pub show_sample_names: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_scale_min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_scale_max: Option<f32>,
    #[serde(default)]
    pub genotype_color_mode: VariantGenotypeColorMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genotype_color_scale_min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genotype_color_scale_max: Option<f32>,
    #[serde(default = "default_variant_methylation_min_bases")]
    pub methylation_min_base_count: u32,
    #[serde(default)]
    pub sample_sort: VariantSampleSort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_group_attribute: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_attribute_filter: Option<VariantSampleAttributeFilter>,
    /// Further attribute clauses, combined with `sample_attribute_filter` by all-of or any-of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample_attribute_filters: Vec<VariantSampleAttributeFilter>,
    #[serde(default)]
    pub sample_attribute_filter_match_any: bool,
    /// Colour scale for the allele-frequency and allele-fraction modes. Sessions written before
    /// this field keep the linear ramp they were saved with.
    #[serde(default = "legacy_variant_frequency_color_scale")]
    pub frequency_color_scale: VariantFrequencyColorScale,
    /// The rarity scale's stops, most common first. Empty uses
    /// [`DEFAULT_VARIANT_RARITY_STOPS`]. Frequencies above the first stop take its colour and
    /// those below the last take the last's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rarity_stops: Vec<VariantRarityStop>,
    /// Fixed numeric colour ranges keyed `INFO/<id>` or `FORMAT/<id>`. A field with no entry is
    /// ranged from the first loaded view and then kept, so colours do not shift while panning.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub field_color_ranges: BTreeMap<String, VariantColorRange>,
    /// Per-value colour overrides keyed `INFO/<id>` or `FORMAT/<id>`, then by value. The value
    /// `*` colours every value without its own entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_colors: BTreeMap<String, BTreeMap<String, [u8; 4]>>,
    /// Set on a new track until its header has been seen once, when header-dependent defaults
    /// (methylation colouring for `MR`+`GB` files) are applied. Always false in saved sessions
    /// that predate it, so their choices are never overridden.
    #[serde(default)]
    pub auto_configure_pending: bool,
}

/// Key of a per-field colour range or colour table for an `INFO` field.
#[must_use]
pub fn variant_info_color_key(id: &str) -> String {
    format!("INFO/{id}")
}

/// Key of a per-field colour range or colour table for a `FORMAT` field.
#[must_use]
pub fn variant_format_color_key(id: &str) -> String {
    format!("FORMAT/{id}")
}

impl Default for VariantTrackSettings {
    fn default() -> Self {
        Self {
            minimum_quality: None,
            quality_missing: VariantMissingValueRule::Exclude,
            pass_only: false,
            allowed_filters: Vec::new(),
            variant_types: Vec::new(),
            minimum_allele_frequency: None,
            maximum_allele_frequency: None,
            allele_frequency_missing: VariantMissingValueRule::Exclude,
            genotype: VariantGenotypeFilter::Any,
            field_predicates: Vec::new(),
            sample_subset_enabled: false,
            sample_subset: Vec::new(),
            genotype_grouping: VariantGenotypeGrouping::SampleOrder,
            color_mode: VariantColorMode::Type,
            display_mode: FeatureDisplayMode::Expanded,
            show_genotypes: true,
            genotype_row_height: default_variant_genotype_row_height(),
            site_band_height: default_variant_site_band_height(),
            show_sample_names: true,
            color_scale_min: None,
            color_scale_max: None,
            genotype_color_mode: VariantGenotypeColorMode::Genotype,
            genotype_color_scale_min: None,
            genotype_color_scale_max: None,
            methylation_min_base_count: default_variant_methylation_min_bases(),
            sample_sort: VariantSampleSort::default(),
            sample_group_attribute: None,
            sample_attribute_filter: None,
            sample_attribute_filters: Vec::new(),
            sample_attribute_filter_match_any: false,
            frequency_color_scale: VariantFrequencyColorScale::Rarity,
            rarity_stops: Vec::new(),
            field_color_ranges: BTreeMap::new(),
            category_colors: BTreeMap::new(),
            auto_configure_pending: true,
        }
    }
}

impl VariantTrackSettings {
    /// Settings for a track read from a session that stored none. These keep what such a
    /// session showed when it was saved; the defaults for a newly added track are
    /// [`Self::default`].
    #[must_use]
    pub fn legacy() -> Self {
        Self {
            show_genotypes: false,
            frequency_color_scale: VariantFrequencyColorScale::Linear,
            auto_configure_pending: false,
            ..Self::default()
        }
    }

    /// The rarity stops in effect: the track's own, or the defaults.
    #[must_use]
    pub fn effective_rarity_stops(&self) -> &[VariantRarityStop] {
        if self.rarity_stops.is_empty() {
            &DEFAULT_VARIANT_RARITY_STOPS
        } else {
            &self.rarity_stops
        }
    }

    /// Custom stops must be few, within `(0, 1]`, and strictly from common to rare, so every
    /// frequency falls between exactly two of them.
    fn rarity_stops_valid(&self) -> bool {
        self.rarity_stops.len() <= MAX_VARIANT_RARITY_STOPS
            && self.rarity_stops.iter().all(|stop| {
                stop.frequency.is_finite() && stop.frequency > 0.0 && stop.frequency <= 1.0
            })
            && self
                .rarity_stops
                .windows(2)
                .all(|pair| pair[0].frequency > pair[1].frequency)
            && self.rarity_stops.len() != 1
    }

    /// Every sample-attribute filter clause, the original single clause first.
    pub fn sample_attribute_clauses(&self) -> impl Iterator<Item = &VariantSampleAttributeFilter> {
        self.sample_attribute_filter
            .iter()
            .chain(&self.sample_attribute_filters)
    }

    /// Whether the query-affecting filter/subset fields match `other`.
    /// Pure presentation edits (display mode, genotype visibility, colour modes,
    /// sample sorting/grouping) can relayout without re-querying the VCF/BCF source.
    #[must_use]
    pub fn query_settings_equal(&self, other: &Self) -> bool {
        self.minimum_quality == other.minimum_quality
            && self.quality_missing == other.quality_missing
            && self.pass_only == other.pass_only
            && self.allowed_filters == other.allowed_filters
            && self.variant_types == other.variant_types
            && self.minimum_allele_frequency == other.minimum_allele_frequency
            && self.maximum_allele_frequency == other.maximum_allele_frequency
            && self.allele_frequency_missing == other.allele_frequency_missing
            && self.genotype == other.genotype
            && self.field_predicates == other.field_predicates
            && self.sample_subset_enabled == other.sample_subset_enabled
            && self.sample_subset == other.sample_subset
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        let finite_frequency = |value: Option<f32>| {
            value.is_none_or(|value| value.is_finite() && (0.0..=1.0).contains(&value))
        };
        let valid_scale = |min: Option<f32>, max: Option<f32>| {
            min.is_none_or(f32::is_finite)
                && max.is_none_or(f32::is_finite)
                && !min.zip(max).is_some_and(|(min, max)| min > max)
        };
        let color_mode_valid = match &self.color_mode {
            VariantColorMode::Type
            | VariantColorMode::Genotype
            | VariantColorMode::AlleleFrequency { .. }
            | VariantColorMode::AlleleFraction { .. }
            | VariantColorMode::CarrierFraction { .. } => true,
            VariantColorMode::InfoField { key } => valid_variant_setting_string(key),
        };
        let genotype_color_mode_valid = match &self.genotype_color_mode {
            VariantGenotypeColorMode::Genotype | VariantGenotypeColorMode::MethylationRate => true,
            VariantGenotypeColorMode::FormatField { key } => valid_variant_setting_string(key),
        };
        let sample_sort_valid = match &self.sample_sort.mode {
            VariantSampleSortMode::FileOrder
            | VariantSampleSortMode::SampleName
            | VariantSampleSortMode::GenotypeAtLocus
            | VariantSampleSortMode::DepthAtLocus
            | VariantSampleSortMode::QualityAtLocus => true,
            VariantSampleSortMode::SampleAttribute { column, then_by } => {
                valid_variant_setting_string(column)
                    && then_by.len() <= MAX_VARIANT_SORT_KEYS
                    && then_by
                        .iter()
                        .all(|column| valid_variant_setting_string(column))
            }
        } && self
            .sample_sort
            .locus
            .as_ref()
            .is_none_or(|locus| valid_variant_setting_string(&locus.contig));
        let group_attr_valid = self
            .sample_group_attribute
            .as_ref()
            .is_none_or(|column| valid_variant_setting_string(column));
        let filter_attr_valid = self.sample_attribute_filters.len() <= MAX_VARIANT_FIELD_PREDICATES
            && self
                .sample_attribute_filter
                .iter()
                .chain(&self.sample_attribute_filters)
                .all(|filter| {
                    valid_variant_setting_string(&filter.column)
                        && filter.value.len() <= MAX_VARIANT_SETTING_STRING_BYTES
                });
        let anchor_valid = self.sample_sort.anchor.as_ref().is_none_or(|anchor| {
            anchor.is_consistent()
                && anchor.samples.len() <= MAX_VARIANT_ANCHOR_SAMPLES
                && anchor
                    .samples
                    .iter()
                    .all(|sample| valid_variant_setting_string(sample))
                && anchor
                    .depth
                    .iter()
                    .chain(&anchor.quality)
                    .all(|value| value.is_none_or(f32::is_finite))
        });
        let color_tables_valid = self.field_color_ranges.len() <= MAX_VARIANT_COLOR_TABLES
            && self.field_color_ranges.iter().all(|(key, range)| {
                valid_variant_setting_string(key)
                    && range.min.is_finite()
                    && range.max.is_finite()
                    && range.min <= range.max
            })
            && self.category_colors.len() <= MAX_VARIANT_COLOR_TABLES
            && self.category_colors.iter().all(|(key, table)| {
                valid_variant_setting_string(key)
                    && table.len() <= MAX_VARIANT_COLOR_TABLE_VALUES
                    && table
                        .keys()
                        .all(|value| valid_variant_setting_string(value))
            });
        self.minimum_quality
            .is_none_or(|value| value.is_finite() && value >= 0.0)
            && finite_frequency(self.minimum_allele_frequency)
            && finite_frequency(self.maximum_allele_frequency)
            && !self
                .minimum_allele_frequency
                .zip(self.maximum_allele_frequency)
                .is_some_and(|(minimum, maximum)| minimum > maximum)
            && self.genotype_row_height.is_finite()
            && (3.0..=40.0).contains(&self.genotype_row_height)
            && self.site_band_height.is_finite()
            && (16.0..=160.0).contains(&self.site_band_height)
            && valid_scale(self.color_scale_min, self.color_scale_max)
            && valid_scale(self.genotype_color_scale_min, self.genotype_color_scale_max)
            && color_mode_valid
            && genotype_color_mode_valid
            && sample_sort_valid
            && group_attr_valid
            && filter_attr_valid
            && anchor_valid
            && color_tables_valid
            && self.rarity_stops_valid()
            && self.allowed_filters.len() <= MAX_VARIANT_FILTER_VALUES
            && self.variant_types.len() <= MAX_VARIANT_FILTER_VALUES
            && self.field_predicates.len() <= MAX_VARIANT_FIELD_PREDICATES
            && self.sample_subset.len() <= MAX_VARIANT_SAMPLE_SUBSET
            && self
                .allowed_filters
                .iter()
                .chain(self.sample_subset.iter())
                .all(|value| valid_variant_setting_string(value))
            && self.field_predicates.iter().all(|predicate| {
                valid_variant_setting_string(&predicate.key)
                    && match &predicate.comparison {
                        VariantFieldComparison::Exists => true,
                        VariantFieldComparison::Equals(value)
                        | VariantFieldComparison::NotEquals(value)
                        | VariantFieldComparison::Contains(value) => {
                            valid_variant_setting_string(value)
                        }
                        VariantFieldComparison::GreaterThan(value)
                        | VariantFieldComparison::GreaterOrEqual(value)
                        | VariantFieldComparison::LessThan(value)
                        | VariantFieldComparison::LessOrEqual(value) => value.is_finite(),
                    }
            })
    }
}

fn valid_variant_setting_string(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_VARIANT_SETTING_STRING_BYTES
}

impl TrackSource {
    pub fn redacted_label(&self) -> String {
        match self {
            Self::Local { path } => path.clone(),
            Self::Remote { url } => redact_url_credentials(url),
        }
    }

    /// Returns a source safe to place in logs, diagnostics, and session files.
    ///
    /// Embedded URL credentials and signed query parameters are intentionally
    /// not recoverable. Callers that need authentication must provide it again
    /// through the runtime authentication abstraction.
    #[must_use]
    pub fn redacted_for_persistence(&self) -> Self {
        match self {
            Self::Local { path } => Self::Local { path: path.clone() },
            Self::Remote { url } => Self::Remote {
                url: redact_url_credentials(url),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackConfig {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub source: TrackSource,
    /// Explicit index URL for a remote indexed track (VCF/BCF, or a tabix-indexed text file)
    /// whose index is not beside the data or is signed separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_index_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<TrackFormat>,
    /// Stable application-resource identity. Sessions re-resolve this through
    /// the installed landmark catalogue instead of trusting `source.path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in: Option<crate::BuiltInTrackIdentity>,
    #[serde(default)]
    pub sample_key: Option<String>,
    /// Legacy annotation visibility, consumed into `WorkspacePresentation`
    /// while loading pre-schema-four sessions.
    #[serde(default = "default_true", skip_serializing)]
    pub visible: bool,
    /// Legacy annotation collapse state, consumed during migration.
    #[serde(default, skip_serializing)]
    pub collapsed: bool,
    /// Legacy annotation height, consumed during migration.
    #[serde(default = "default_track_height", skip_serializing)]
    pub height: f32,
    #[serde(default = "VariantTrackSettings::legacy")]
    pub variant: VariantTrackSettings,
    #[serde(default)]
    pub mutation: MutationTrackSettings,
    #[serde(default)]
    pub gwas: GwasTrackSettings,
    #[serde(default)]
    pub quantitative: QuantitativeTrackSettings,
    #[serde(default)]
    pub copy_number: CopyNumberTrackSettings,
    #[serde(default)]
    pub interaction: InteractionTrackSettings,
    #[serde(default)]
    pub feature: FeatureTrackSettings,
}

const fn default_track_height() -> f32 {
    120.0
}

impl TrackConfig {
    pub fn new(id: TrackId, name: String, kind: TrackKind, source: TrackSource) -> Self {
        let mut quantitative = QuantitativeTrackSettings::default();
        if kind == TrackKind::CopyNumber {
            quantitative.display_mode = QuantitativeDisplayMode::Heatmap;
            quantitative.positive_color = [220, 50, 47, 230];
            quantitative.negative_color = [38, 100, 210, 230];
            quantitative.fixed_minimum = -1.5;
            quantitative.fixed_maximum = 1.5;
        }
        Self {
            id,
            name,
            kind,
            source,
            remote_index_url: None,
            format: None,
            built_in: None,
            sample_key: None,
            visible: true,
            collapsed: false,
            height: match kind {
                TrackKind::Gwas => 200.0,
                // Gene models are compact context lanes. A tall generic feature
                // default wastes most of the viewport for sparse MANE tracks.
                TrackKind::GeneModel => 48.0,
                _ => 120.0,
            },
            variant: VariantTrackSettings::default(),
            mutation: MutationTrackSettings::default(),
            gwas: GwasTrackSettings::default(),
            quantitative,
            copy_number: CopyNumberTrackSettings::default(),
            interaction: InteractionTrackSettings::default(),
            feature: FeatureTrackSettings::default(),
        }
    }

    #[must_use]
    pub fn with_format(mut self, format: TrackFormat) -> Self {
        self.format = Some(format);
        self
    }

    #[must_use]
    pub fn with_built_in(mut self, identity: crate::BuiltInTrackIdentity) -> Self {
        self.built_in = Some(identity);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackCollection {
    tracks: Vec<TrackConfig>,
}

impl TrackCollection {
    pub fn tracks(&self) -> &[TrackConfig] {
        &self.tracks
    }

    pub fn tracks_mut(&mut self) -> &mut [TrackConfig] {
        &mut self.tracks
    }

    pub fn push(&mut self, track: TrackConfig) {
        self.tracks.push(track);
    }

    pub fn insert_after(&mut self, id: TrackId, tracks: impl IntoIterator<Item = TrackConfig>) {
        let index = self
            .tracks
            .iter()
            .position(|track| track.id == id)
            .map_or(self.tracks.len(), |index| index + 1);
        self.tracks.splice(index..index, tracks);
    }

    pub fn remove(&mut self, id: TrackId) -> Option<TrackConfig> {
        let index = self.tracks.iter().position(|track| track.id == id)?;
        Some(self.tracks.remove(index))
    }

    pub fn move_track(&mut self, id: TrackId, new_index: usize) -> bool {
        let Some(old_index) = self.tracks.iter().position(|track| track.id == id) else {
            return false;
        };
        let track = self.tracks.remove(old_index);
        self.tracks.insert(new_index.min(self.tracks.len()), track);
        true
    }
}

fn redact_url_credentials(url: &str) -> String {
    if crate::is_served_location(url) {
        return crate::served_location_for_persistence(url);
    }
    let Ok(mut parsed) = url::Url::parse(url) else {
        return "[redacted remote URL]".to_owned();
    };
    if !parsed.username().is_empty() {
        let _ = parsed.set_username("");
    }
    if parsed.password().is_some() {
        let _ = parsed.set_password(None);
    }
    // Only credential-bearing parameters are removed: stripping the whole
    // query would also discard parameters the server needs to identify the
    // resource (`?format=bam&id=7`), leaving a persisted URL that cannot be
    // reopened even after the user authenticates again.
    if parsed.query().is_some() {
        let retained = parsed
            .query_pairs()
            .filter(|(key, value)| {
                !is_credential_parameter(key) && !looks_like_embedded_credential(value)
            })
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<Vec<_>>();
        if retained.is_empty() {
            parsed.set_query(None);
        } else {
            parsed.query_pairs_mut().clear().extend_pairs(retained);
        }
    }
    if parsed
        .fragment()
        .is_some_and(|fragment| fragment.contains('=') || is_credential_parameter(fragment))
    {
        // OAuth-style `#access_token=...` fragments; a plain anchor is kept.
        parsed.set_fragment(None);
    }
    parsed.into()
}

/// Query-parameter names that carry a secret in presigned-URL and bearer
/// schemes (AWS SigV2/SigV4, Google signed URLs, Azure SAS, `CloudFront`,
/// OAuth, and generic API keys). Matching is by substring so vendor prefixes
/// such as `X-Amz-` and `X-Goog-` need no enumeration; a false positive only
/// drops a parameter from the persisted copy.
fn is_credential_parameter(name: &str) -> bool {
    const MARKERS: [&str; 14] = [
        "sig",
        "token",
        "secret",
        "password",
        "passwd",
        "pwd",
        "credential",
        "auth",
        "key",
        "policy",
        "jwt",
        "session",
        "bearer",
        "cookie",
    ];
    let name = name.to_ascii_lowercase();
    MARKERS.iter().any(|marker| name.contains(marker))
}

/// A value that is itself `user:password@host` or a nested URL with a query.
fn looks_like_embedded_credential(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|nested| {
        !nested.username().is_empty() || nested.password().is_some() || nested.query().is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64) -> TrackConfig {
        TrackConfig::new(
            TrackId::new(id),
            format!("track-{id}"),
            TrackKind::Feature,
            TrackSource::Local {
                path: format!("track-{id}.bed"),
            },
        )
    }

    #[test]
    fn collection_reorders_and_removes_by_stable_id() {
        let mut collection = TrackCollection::default();
        collection.push(track(1));
        collection.push(track(2));
        collection.push(track(3));
        assert!(collection.move_track(TrackId::new(3), 0));
        assert_eq!(collection.tracks()[0].id, TrackId::new(3));
        assert_eq!(
            collection.remove(TrackId::new(2)).unwrap().id,
            TrackId::new(2)
        );
        collection.insert_after(TrackId::new(3), [track(4), track(5)]);
        assert_eq!(
            collection
                .tracks()
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            [
                TrackId::new(3),
                TrackId::new(4),
                TrackId::new(5),
                TrackId::new(1)
            ]
        );
    }

    #[test]
    fn gene_models_use_a_compact_default_height() {
        let track = TrackConfig::new(
            TrackId::new(1),
            "MANE Select".to_owned(),
            TrackKind::GeneModel,
            TrackSource::Local {
                path: "mane.bb".to_owned(),
            },
        );
        assert_eq!(track.height, 48.0);
    }

    #[test]
    fn legacy_track_configuration_defaults_to_expanded() {
        let json = r#"{
            "id": 7,
            "name": "variants",
            "kind": "Variant",
            "source": {"Local": {"path": "calls.vcf.gz"}},
            "visible": true,
            "height": 120.0
        }"#;
        let track: TrackConfig = serde_json::from_str(json).unwrap();
        assert!(!track.collapsed);
        // A track from a session that stored no variant settings keeps what it showed then.
        assert_eq!(track.variant, VariantTrackSettings::legacy());
    }

    #[test]
    fn gene_model_transcript_settings_round_trip_and_default_to_one_per_gene() {
        let mut track = TrackConfig::new(
            TrackId::new(4),
            "GENCODE".to_owned(),
            TrackKind::GeneModel,
            TrackSource::Local {
                path: "gencode.gtf.gz".to_owned(),
            },
        );
        assert_eq!(track.feature.transcripts, TranscriptDisplay::OnePerGene);
        assert!(!track.feature.protein_coding_only);
        track.feature.transcripts = TranscriptDisplay::All;
        track.feature.protein_coding_only = true;
        track
            .feature
            .expanded_genes
            .insert("ENSG00000168615".to_owned());
        let json = serde_json::to_value(&track).unwrap();
        assert_eq!(json["feature"]["transcripts"], "all");
        assert_eq!(json["feature"]["protein_coding_only"], true);
        assert_eq!(
            json["feature"]["expanded_genes"],
            serde_json::json!(["ENSG00000168615"])
        );
        // Legacy presentation fields (height) are not written; the feature settings are.
        assert_eq!(
            serde_json::from_value::<TrackConfig>(json).unwrap().feature,
            track.feature
        );
        assert!(track.feature.shows_all_transcripts_of("anything"));

        // Sessions written before the setting existed show one transcript per gene.
        let legacy: TrackConfig = serde_json::from_str(
            r#"{
                "id": 4,
                "name": "GENCODE",
                "kind": "GeneModel",
                "source": {"Local": {"path": "gencode.gtf.gz"}},
                "feature": {"display_mode": "expanded"}
            }"#,
        )
        .unwrap();
        assert_eq!(legacy.feature, FeatureTrackSettings::default());
        assert!(!legacy.feature.shows_all_transcripts_of("ENSG1"));
        // An empty expansion set is not written.
        let written = serde_json::to_value(&legacy).unwrap();
        assert!(written["feature"].get("expanded_genes").is_none());
    }

    #[test]
    fn variant_settings_reject_unbounded_or_non_finite_state() {
        let mut settings = VariantTrackSettings {
            minimum_quality: Some(12.5),
            minimum_allele_frequency: Some(0.1),
            maximum_allele_frequency: Some(0.9),
            sample_subset_enabled: true,
            sample_subset: vec!["tumour".to_owned()],
            field_predicates: vec![VariantFieldPredicate {
                scope: VariantFieldScope::Info,
                key: "AF".to_owned(),
                comparison: VariantFieldComparison::GreaterOrEqual(0.2),
                missing: VariantMissingValueRule::Exclude,
            }],
            ..VariantTrackSettings::default()
        };
        assert!(settings.is_valid());
        settings.minimum_quality = Some(f32::NAN);
        assert!(!settings.is_valid());
        settings.minimum_quality = None;
        settings.sample_subset = vec!["x".repeat(MAX_VARIANT_SETTING_STRING_BYTES + 1)];
        assert!(!settings.is_valid());
    }

    #[test]
    fn gwas_settings_are_bounded_and_legacy_tracks_receive_exact_defaults() {
        let mut settings = GwasTrackSettings::default();
        assert!(settings.is_valid());
        assert_eq!(settings.color_mode, GwasColorMode::Chromosome);
        assert!((settings.point_size - 3.0).abs() < f32::EPSILON);
        assert!((settings.maximum_score - 25.0).abs() < f32::EPSILON);
        settings.point_size = 17.0;
        assert!(!settings.is_valid());
        settings.point_size = 3.0;
        settings.maximum_score = f32::NAN;
        assert!(!settings.is_valid());

        let json = r#"{
            "id": 8,
            "name": "associations",
            "kind": "Gwas",
            "source": {"Local": {"path": "study.gwas"}},
            "visible": true,
            "height": 200.0
        }"#;
        let track: TrackConfig = serde_json::from_str(json).unwrap();
        assert_eq!(track.gwas, GwasTrackSettings::default());
    }

    #[test]
    fn remote_labels_do_not_expose_credentials() {
        let source = TrackSource::Remote {
            url: "https://token:secret@example.org/data.bam?signature=visible".to_owned(),
        };
        let label = source.redacted_label();
        assert!(!label.contains("token"));
        assert!(!label.contains("secret"));
        assert!(!label.contains("signature"));
        assert_eq!(label, "https://example.org/data.bam");
    }

    #[test]
    fn redaction_keeps_non_secret_query_parameters() {
        let redact = |url: &str| match (TrackSource::Remote {
            url: url.to_owned(),
        })
        .redacted_for_persistence()
        {
            TrackSource::Remote { url } => url,
            TrackSource::Local { .. } => unreachable!(),
        };
        assert_eq!(
            redact("https://example.org/api/reads?format=bam&id=7&referenceName=chr1"),
            "https://example.org/api/reads?format=bam&id=7&referenceName=chr1"
        );
        assert_eq!(
            redact(
                "https://bucket.s3.amazonaws.com/a.bam?versionId=3&X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIA%2Fscope&X-Amz-Date=20260101T000000Z&X-Amz-Expires=600&X-Amz-SignedHeaders=host&X-Amz-Security-Token=tok&X-Amz-Signature=abcdef"
            ),
            "https://bucket.s3.amazonaws.com/a.bam?versionId=3&X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Date=20260101T000000Z&X-Amz-Expires=600"
        );
        assert_eq!(
            redact("https://acct.blob.core.windows.net/c/a.cram?sv=2022&sr=b&sp=r&sig=SECRET"),
            "https://acct.blob.core.windows.net/c/a.cram?sv=2022&sr=b&sp=r"
        );
        for secret in [
            "access_token=abc",
            "api_key=abc",
            "apikey=abc",
            "AWSAccessKeyId=abc",
            "Signature=abc",
            "Key-Pair-Id=abc",
            "Policy=abc",
            "password=abc",
            "next=https%3A%2F%2Fu%3Ap%40example.org%2F",
        ] {
            assert_eq!(
                redact(&format!("https://example.org/a.bam?track=1&{secret}")),
                "https://example.org/a.bam?track=1",
                "{secret}"
            );
        }
        assert_eq!(
            redact("https://example.org/a.bam?token=abc"),
            "https://example.org/a.bam"
        );
        assert_eq!(
            redact("https://example.org/a.html?x=1#section-2"),
            "https://example.org/a.html?x=1#section-2"
        );
        assert_eq!(
            redact("https://example.org/a.bam#access_token=abc"),
            "https://example.org/a.bam"
        );
    }

    #[test]
    fn malformed_remote_labels_are_not_echoed() {
        let source = TrackSource::Remote {
            url: "not a URL containing secret=abc".to_owned(),
        };
        assert_eq!(source.redacted_label(), "[redacted remote URL]");
    }
}
