//! Domain types shared by the RGV application, data engine, and renderer.

mod coordinates;
mod gene_lists;
mod generation;
mod genome;
mod genome_projection;
mod igv_genome;
mod landmarks;
mod locus;
mod lod;
mod navigation;
mod panel;
mod presets;
mod sample_attributes;
mod sample_metadata;
mod served;
mod session;
mod settings;
mod source;
mod track;
mod viewport;

pub use coordinates::{
    Contig, ContigAliasError, ContigAliases, ContigId, DuplicateContigError, GenomicInterval,
    IntervalError, ReferenceDictionary, resolve_contig_alias,
};
pub use gene_lists::{
    GeneList, MAXIMUM_GENE_LIST_ENTRIES, MAXIMUM_GENE_LISTS, gene_list_page, gene_list_page_count,
    merge_gene_lists, parse_gene_lists,
};
pub use generation::{GenerationClock, ViewportGeneration};
pub use genome::{
    AssemblyIdentityConfidence, Cytoband, CytobandParseError, CytobandStain,
    GENOME_CONFIGURATION_SCHEMA_VERSION, GeneticCode, GenomeAnnotation, GenomeAssembly,
    GenomeAssemblyIdentity, GenomeAssetProvenance, GenomeConfiguration, GenomeConfigurationError,
    MAXIMUM_DEFAULT_ANNOTATIONS, MAXIMUM_GENOME_ASSET_PROVENANCE, ReferenceTranslationFrame,
    parse_ucsc_cytobands, parse_ucsc_cytobands_with_aliases,
};
pub use genome_projection::{
    GenomeProjection, ProjectedContig, WHOLE_GENOME_CONTIG, WHOLE_GENOME_CONTIG_ID,
    is_whole_genome_contig, main_chromosome_rank,
};
pub use igv_genome::{
    IGV_HOSTED_GENOME_LIST_URL, IgvGenomeDescription, IgvGenomeError, IgvGenomeListEntry,
    IgvGenomeTrack, parse_igv_alias_table, parse_igv_genome_list,
};
pub use landmarks::{
    AssemblyMatchEvidence, AssemblyResolution, AssemblyResolutionInput, AssemblyResolutionStatus,
    BuiltInLandmarkContext, BuiltInTrackIdentity, GenomeLandmarkAsset, GenomeLandmarkBundle,
    GenomeLandmarkCatalogue, GenomeLandmarkCatalogueError, LANDMARK_CATALOGUE_SCHEMA_VERSION,
    LANDMARK_SEARCH_SCHEMA_VERSION, LandmarkAssemblyIdentity, LandmarkAssetFormat,
    LandmarkAssetRole, LandmarkContigFingerprint, LandmarkRootCandidate, LandmarkRootDiscovery,
    LandmarkRootSource, LandmarkSearchEntry, LandmarkSearchIndex, LandmarkSearchIndexError,
    MAXIMUM_LANDMARK_ASSETS, MAXIMUM_LANDMARK_BUNDLES, dictionary_sha256, discover_landmark_root,
    landmark_catalogue_directory, parse_landmark_aliases, parse_landmark_search_index,
};
pub use locus::{
    Locus, LocusError, LocusRange, ResolvedLocus, contig_names_match, contig_spellings,
    resolve_contig_name, split_loci,
};
pub use lod::{DetailLevel, MAXIMUM_BASE_MARK_BASES_PER_PIXEL, RenderBudget};
pub use navigation::{NamedNavigationHistory, NavigationEntry, NavigationHistory};
pub use panel::{PanelGeneration, PanelId, PanelTrackId};
pub use presets::{
    AlignmentPreset, BUILT_IN_ALIGNMENT_PRESETS, alignment_preset_from_file,
    alignment_preset_names, alignment_preset_to_file, built_in_alignment_preset,
    delete_alignment_preset, resolve_alignment_preset, save_alignment_preset,
    suggested_alignment_preset,
};
pub use sample_attributes::{MAXIMUM_SAMPLE_ATTRIBUTE_RULES, SampleAttributeColor};
pub use sample_metadata::{
    MAXIMUM_SAMPLE_KEY_BYTES, MAXIMUM_SAMPLE_METADATA_BYTES, MAXIMUM_SAMPLE_METADATA_CELLS,
    MAXIMUM_SAMPLE_METADATA_COLUMNS, MAXIMUM_SAMPLE_METADATA_FIELD_BYTES,
    MAXIMUM_SAMPLE_METADATA_ROWS, SampleMetadataError, SampleMetadataRow, SampleMetadataTable,
};
pub use served::{SERVED_SCHEME, is_served_location, served_location_for_persistence};
pub use session::is_igv_json_session;
pub use session::newer_writer_notice;
/// Validation shared with the automation protocol in `rgv-automation`. Not a supported API.
#[doc(hidden)]
pub use session::validate_alignment_predicate_expression;
pub use session::{
    AlignmentAuxComparison, AlignmentAuxFilterValue, AlignmentCigarEventPredicate,
    AlignmentColorMode, AlignmentFlagPredicate, AlignmentGroupMode, AlignmentOrderDirection,
    AlignmentPredicateExpression, AlignmentPredicateScope, AlignmentReadSampling,
    AlignmentSortMode, AlignmentViewPredicate, BaseQualityShading, BisulfiteContext,
    CoverageScaleTransform, IgvImportReport, IgvLocusResolution, IgvSessionImport,
    InspectorActivation, JunctionDisplayMode, JunctionStrandSelection, LibraryStrandedness,
    MAXIMUM_ALIGNMENT_TRACKS, MAXIMUM_CONFIGURABLE_COMPLETE_READ_LIMIT, MAXIMUM_CONTIG_ALIASES,
    MAXIMUM_REGIONS_OF_INTEREST, MAXIMUM_REVIEW_ITEMS, MAXIMUM_REVIEW_NOTE_BYTES,
    MAXIMUM_SESSION_TRACKS, MAXIMUM_VIEW_PANELS, MappingQualityDisplay, MappingQualityShading,
    ModifiedBaseColorMode, OverlappingMatePolicy, PresentationNodeId, PresentationVisibility,
    ReadBaseDisplayMode, ReadLinking, ReadStackingMode, ReadStackingTransitionReason,
    RegionOfInterest, ReviewItem, ReviewStatus, SESSION_SCHEMA_MINOR_VERSION,
    SESSION_SCHEMA_VERSION, SashimiCountMode, SashimiLabelMode, SashimiScaleMode,
    SbxDisplayOptions, SbxSimplexTailMode, SessionAlignmentTrack, SessionDocument, SessionError,
    SessionFilters, SessionLocus, SessionPaneTrackState, SessionPresentationComposite,
    SessionPresentationGroup, SessionReadPanelState, SessionTab, SessionViewPanel,
    SmrtKineticsMode, SplicingView, TrackChangeSet, TrackChannel, TrackIntent, TrackIntentError,
    UltimaDisplayOptions, UltimaQualityMode, UnresolvedSessionSource, WorkspacePresentation,
};
pub use session::{IgvExportReport, IgvSessionExport};
pub use settings::{
    AlignmentMemoryPolicy, DEFAULT_AUTOSAVE_INTERVAL_SECONDS, DEFAULT_AUTOSAVE_RETENTION,
    DEFAULT_CACHE_BUDGET_MIB, DEFAULT_INTERFACE_SCALE_PERCENT,
    DEFAULT_READ_BROWSING_BUFFER_PERCENT, DesktopSettings, InterfaceTheme,
    MAXIMUM_AUTOSAVE_INTERVAL_SECONDS, MAXIMUM_AUTOSAVE_RETENTION, MAXIMUM_CACHE_BUDGET_MIB,
    MAXIMUM_INTERFACE_SCALE_PERCENT, MAXIMUM_READ_BROWSING_BUFFER_PERCENT,
    MINIMUM_AUTOSAVE_INTERVAL_SECONDS, MINIMUM_AUTOSAVE_RETENTION, MINIMUM_CACHE_BUDGET_MIB,
    MINIMUM_INTERFACE_SCALE_PERCENT, MINIMUM_READ_BROWSING_BUFFER_PERCENT, RecentServer,
    SETTINGS_SCHEMA_VERSION, SettingsError, SettingsRecovery, TrackPipeline,
};
pub use settings::{DEFAULT_NEW_TRACK_HEIGHT, MAXIMUM_NEW_TRACK_HEIGHT, MINIMUM_NEW_TRACK_HEIGHT};
pub use settings::{DEFAULT_TOOLTIP_DELAY_MS, MAXIMUM_TOOLTIP_DELAY_MS};
pub use settings::{
    DEFAULT_TRACK_NAMES_WIDTH, MAXIMUM_TRACK_NAMES_WIDTH, MINIMUM_TRACK_NAMES_WIDTH,
};
pub use source::{
    ClassifiedGenomicSource, GenomicSourceFormat, classify_by_name, classify_genomic_source,
    default_genomic_source_label, format_hint_in_query, sniff_genomic_source_format,
};
pub use track::{
    CohortSampleSettings, CopyNumberDisplayMode, CopyNumberSortLocus, CopyNumberSortMode,
    CopyNumberTrackSettings, CopyNumberValueMode, DEFAULT_VARIANT_RARITY_STOPS, FeatureDisplayMode,
    FeatureTrackSettings, GwasColorMode, GwasTrackSettings, InteractionArcDirection,
    InteractionArcHeight, InteractionDisplayMode, InteractionEndpointFilter,
    InteractionTrackSettings, MAX_EXPANDED_GENES, MAX_MUTATION_CLASS_COLORS,
    MAX_QUANTITATIVE_GUIDE_LINES, MAX_VARIANT_FIELD_PREDICATES, MAX_VARIANT_FILTER_VALUES,
    MAX_VARIANT_RARITY_STOPS, MAX_VARIANT_SAMPLE_SUBSET, MAX_VARIANT_SETTING_STRING_BYTES,
    MAX_VARIANT_SORT_KEYS, MAXIMUM_TDF_CHANNELS, MutationColorMode, MutationTrackSettings,
    QuantitativeArithmetic, QuantitativeDisplayMode, QuantitativeMissingMode,
    QuantitativeScaleMode, QuantitativeScaleTransform, QuantitativeTrackSettings,
    QuantitativeWindowFunction, TrackCollection, TrackConfig, TrackFormat, TrackId, TrackKind,
    TrackSource, TranscriptDisplay, VariantColorMode, VariantColorRange, VariantFieldComparison,
    VariantFieldPredicate, VariantFieldScope, VariantFrequencyColorScale, VariantGenotypeColorMode,
    VariantGenotypeFilter, VariantGenotypeGrouping, VariantMissingValueRule, VariantRarityStop,
    VariantSampleAttributeFilter, VariantSampleAttributeOperator, VariantSampleSort,
    VariantSampleSortLocus, VariantSampleSortMode, VariantSortAnchorSnapshot, VariantSortDirection,
    VariantTrackSettings, VariantTypeGroup, variant_format_color_key, variant_info_color_key,
};
pub use viewport::{MIN_VISIBLE_BASES, Viewport, ViewportError, minimum_visible_span};
