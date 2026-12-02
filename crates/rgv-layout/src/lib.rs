//! CPU-side layout and immutable display-list primitives.

mod alignment_style;
mod coding_layout;
mod cohort;
mod display;
mod feature_parts;
mod feature_presentation;
mod genome_context;
mod mutation_locus;
mod object_id;
mod reference_layout;
mod sashimi_layout;
mod track_layout;
mod track_world_layout;
mod variant_layout;

pub use alignment_style::{
    MAX_HIDDEN_MODIFICATION_CODES, alignment_read_name_hash, ultima_quality_color,
};
pub use coding_layout::{
    CodingSequenceContext, CodonPiece, FeatureSequencePart, coding_segments, exon_at, exon_number,
    feature_codon_pieces, feature_part_segments, feature_sequence, features_bed,
};
pub use cohort::{CohortGroup, CohortRows, cohort_sample_rows};
pub use display::{
    Direction, DisplayList, JunctionArcGeometrySample, RectPrimitive, RectShape, Rgba,
    TextPrimitive, breakend_bracket_dimensions, junction_arc_distance_to_point,
    junction_arc_geometry_at_point, junction_arc_stroke_width, read_arrow_head_width,
};
pub use feature_parts::{
    ExonRegion, FeaturePart, MINIMUM_FEATURE_PART_PIXELS, codon_at, codon_segments, exon_regions,
    feature_blocks, feature_part_at,
};
pub use feature_presentation::{
    FeaturePresentation, MAX_FEATURE_LABEL_CHARACTERS, feature_url, label_field_value,
    representative_label,
};
pub use genome_context::{
    ContigAxis, CoordinateRulerLayout, CoordinateRulerOptions, IdeogramCentromere, IdeogramLayout,
    IdeogramSegment, RulerTick, format_genomic_position, layout_coordinate_ruler, layout_ideogram,
};
pub use mutation_locus::{
    MutationPlace, MutationQuery, coding_length, mutation_interval, mutation_reference_found,
    parse_mutation_query,
};
pub use object_id::{NO_OBJECT_ID, ObjectIdAllocator, ObjectIdRange, offset_object_id};
pub use reference_layout::{
    MINIMUM_BASE_GLYPH_PIXEL_WIDTH, layout_reference_slice, layout_reference_slice_oriented,
    layout_reference_slice_with_options, layout_reference_translation,
    layout_reference_translation_in_contig,
};
pub use rgv_core::{
    AlignmentColorMode, AlignmentGroupMode, AlignmentOrderDirection, AlignmentSortMode,
    BisulfiteContext, SbxDisplayOptions, SbxSimplexTailMode, SmrtKineticsMode,
    UltimaDisplayOptions, UltimaQualityMode,
};
pub use sashimi_layout::{
    JunctionAnnotationLookup, JunctionAnnotationStatus, JunctionArcComponent,
    MAX_ANNOTATED_JUNCTIONS, MAX_RENDERED_JUNCTION_LABELS, MAX_RENDERED_JUNCTIONS, SashimiLayout,
    SashimiLayoutOptions, SashimiLayoutStats, junction_count_value, layout_sashimi,
    layout_sashimi_with_presentation,
};
pub use track_layout::{
    COPY_NUMBER_FREQUENCY_BAND_HEIGHT, COPY_NUMBER_HEADER_HEIGHT, CopyNumberLayout,
    CopyNumberLayoutContext, CopyNumberVisibleRow, FeatureLabelBox, MAX_COPY_NUMBER_VALUE_LABELS,
    MAX_FEATURE_LABELS, MAX_INTERACTION_LABELS, MAX_MUTATION_LABELS, MAX_QUANTITATIVE_WINDOWS,
    MAX_RAW_QUANTITATIVE_RECORDS, MAX_RENDERED_COPY_NUMBER_SEGMENTS, MAX_RENDERED_GWAS_POINTS,
    MAX_RENDERED_INTERACTIONS, MAX_RENDERED_MUTATIONS, MINIMUM_AMINO_ACID_PIXELS_PER_BASE,
    MUTATION_HEADER_HEIGHT, MutationLayout, MutationVisibleRow, QuantitativeComposition,
    QuantitativeCompositionProvenance, QuantitativeLayoutContext, QuantitativeRange,
    TrackLayoutOptions, TrackLayoutStats, compose_quantitative_records, copy_number_rows,
    copy_number_rows_offset, copy_number_sample_order, copy_number_track_height,
    gwas_display_maximum, gwas_point_color, gwas_point_size, gwas_point_y, layout_copy_number,
    layout_copy_number_with_context, layout_feature_lane, layout_features,
    layout_features_with_label_widths, layout_gwas, layout_interactions, layout_mutations,
    layout_mutations_with_samples, layout_presented_features,
    layout_presented_features_with_coding, layout_quantitative, layout_quantitative_with_context,
    layout_variants, mutation_color, mutation_rows, mutation_track_height, quantitative_data_range,
};
pub use track_layout::{
    FITTED_LANE_BOTTOM_PADDING, cohort_row_height, copy_number_baseline, copy_number_frequency_at,
    fitted_row_height, quantitative_window_at,
};
pub use track_world_layout::{
    MAXIMUM_WORLD_LABEL_CHARACTERS, PlacedTrackLabel, TrackLabelView, TrackSceneHit,
    TrackScenePoint, TrackSceneProbe, TrackSceneRowPosition, WORLD_FEATURE_ROW_PADDING_POINTS,
    WorldRowItem, cluster_closure_extent, hit_test_track_scene, hit_test_track_scene_at,
    lay_out_bin_tile, lay_out_feature_tile, lay_out_interaction_tile, lay_out_variant_tile,
    pack_seam_stable_rows, place_track_labels, world_feature_row_padding,
};
pub use variant_layout::{
    MAX_VARIANT_CATEGORICAL_VALUES, MAX_VARIANT_GENOTYPE_CELLS_RENDERED,
    MAX_VARIANT_GENOTYPE_VISIBLE_ROWS, MAX_VARIANT_LEGEND_ITEMS, VARIANT_SITE_BAND_GAP,
    VariantColorLegend, VariantColorLegendItem, VariantFrequency, VariantFrequencySource,
    VariantGenotypeCategory, VariantLayout, VariantSampleOrdering, VariantVisibleRow,
    effective_variant_genotype_row_height, find_sample_genotype, layout_variant_query,
    layout_variant_query_in_view, variant_allele_fraction, variant_allele_fraction_detail,
    variant_allele_frequency, variant_allele_frequency_detail, variant_carrier_fraction,
    variant_category_color, variant_color_legends, variant_display_interval,
    variant_genotype_category, variant_genotype_is_phased, variant_is_reference_block,
    variant_passes_filters, variant_record_at_sort_locus, variant_row_height_for_track_height,
    variant_sample_order, variant_site_band_height, variant_sort_anchor_snapshot,
    variant_track_height, variant_unstored_color_ranges,
};
