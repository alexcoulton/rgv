use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use rgv_core::{
    FeatureDisplayMode, SampleMetadataTable, VariantColorMode, VariantGenotypeColorMode,
    VariantGenotypeGrouping, VariantSampleSortMode, VariantSortDirection, VariantTrackSettings,
    Viewport,
};
use rgv_model::{
    VariantField, VariantGenotype, VariantHeader, VariantQuery, VariantRecord, VariantValue,
    VariantValueType,
};

use crate::track_layout::{
    TrackLayoutOptions, TrackLayoutStats, add_breakend_partners, breakend_shape, clipped_geometry,
    genotype_color, variant_color,
};
use crate::{DisplayList, RectPrimitive, RectShape, Rgba};

pub const MAX_VARIANT_GENOTYPE_VISIBLE_ROWS: usize = 2_048;
pub const MAX_VARIANT_GENOTYPE_CELLS_RENDERED: usize = 65_536;
pub const MAX_VARIANT_CATEGORICAL_VALUES: usize = 500;
pub const VARIANT_SITE_BAND_GAP: f32 = 2.0;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum VariantGenotypeCategory {
    HomAlt,
    Het,
    OtherAlt,
    HomRef,
    NoCall,
}

impl VariantGenotypeCategory {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HomAlt => "Hom Alt",
            Self::Het => "Het",
            Self::OtherAlt => "Other Alt",
            Self::HomRef => "Hom Ref",
            Self::NoCall => "No Call",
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
}

#[must_use]
pub fn effective_variant_genotype_row_height(settings: &VariantTrackSettings) -> f32 {
    match settings.display_mode {
        FeatureDisplayMode::Expanded => settings.genotype_row_height.clamp(4.0, 40.0),
        FeatureDisplayMode::Squished => (settings.genotype_row_height * 0.35).clamp(3.0, 8.0),
        FeatureDisplayMode::Collapsed => 3.0,
    }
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

#[must_use]
pub fn variant_genotype_category(genotype: &VariantGenotype) -> VariantGenotypeCategory {
    let mut saw_called = false;
    let mut saw_ref = false;
    let mut saw_alt = false;
    let mut distinct_alts = 0_usize;
    let mut first_alt = None;
    for allele in &genotype.alleles {
        let Some(index) = allele.index else {
            continue;
        };
        saw_called = true;
        if index == 0 {
            saw_ref = true;
        } else {
            saw_alt = true;
            if first_alt.is_none() {
                first_alt = Some(index);
                distinct_alts = 1;
            } else if first_alt != Some(index) {
                distinct_alts = distinct_alts.saturating_add(1);
            }
        }
    }
    if !saw_called {
        VariantGenotypeCategory::NoCall
    } else if !saw_alt {
        VariantGenotypeCategory::HomRef
    } else if saw_ref || distinct_alts > 1 {
        VariantGenotypeCategory::Het
    } else if genotype.alleles.len() == 1 {
        VariantGenotypeCategory::OtherAlt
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

/// Alternate allele frequency in `[0.0, 1.0]`: `INFO/AF`, then `INFO/AC` / `INFO/AN`,
/// then cohort genotype allele frequency.
#[must_use]
pub fn variant_allele_frequency(record: &VariantRecord) -> Option<f32> {
    if let Some(af_field) = record.info.iter().find(|field| field.key == "AF")
        && let Some(value) = max_finite_numeric_value(&af_field.value)
    {
        return Some((value as f32).clamp(0.0, 1.0));
    }
    if let (Some(ac_field), Some(an_field)) = (
        record.info.iter().find(|field| field.key == "AC"),
        record.info.iter().find(|field| field.key == "AN"),
    ) && let Some(an) = first_finite_numeric_value(&an_field.value)
        && an > 0.0
        && let Some(ac_sum) = sum_finite_numeric_values(&ac_field.value)
    {
        return Some(((ac_sum / an) as f32).clamp(0.0, 1.0));
    }
    let mut total_called = 0_u64;
    let mut alt_called = 0_u64;
    for genotype in &record.genotypes {
        for allele in &genotype.alleles {
            if let Some(index) = allele.index {
                total_called = total_called.saturating_add(1);
                if index > 0 {
                    alt_called = alt_called.saturating_add(1);
                }
            }
        }
    }
    (total_called > 0).then(|| (alt_called as f64 / total_called as f64) as f32)
}

/// Fraction of called cohort samples carrying at least one alternate allele,
/// falling back to `INFO/AF` when no cohort genotypes are loaded.
#[must_use]
pub fn variant_allele_fraction(record: &VariantRecord) -> Option<f32> {
    let mut called_samples = 0_u64;
    let mut alt_samples = 0_u64;
    for genotype in &record.genotypes {
        let mut sample_called = false;
        let mut sample_has_alt = false;
        for allele in &genotype.alleles {
            if let Some(index) = allele.index {
                sample_called = true;
                if index > 0 {
                    sample_has_alt = true;
                }
            }
        }
        if sample_called {
            called_samples = called_samples.saturating_add(1);
            if sample_has_alt {
                alt_samples = alt_samples.saturating_add(1);
            }
        }
    }
    if called_samples > 0 {
        return Some((alt_samples as f64 / called_samples as f64) as f32);
    }
    variant_allele_frequency(record)
}

/// Computes deterministic on-track sample ordering, filtering, and grouping for a VCF/BCF query.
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

    if let (Some(filter), Some(metadata)) = (&settings.sample_attribute_filter, sample_metadata)
        && let Some(column_index) = metadata.column_index(&filter.column)
    {
        let matching = metadata.sample_keys_matching(column_index, &filter.value);
        active_samples.retain(|sample_index| {
            query
                .header
                .samples
                .get(*sample_index)
                .is_some_and(|name| matching.contains(name.as_str()))
        });
    }

    let anchor_record_index = resolve_anchor_record_index(
        &query.records,
        settings.sample_sort.locus.as_ref(),
        selected_record,
        viewport_interval,
    );
    let anchor_record = anchor_record_index.and_then(|index| query.records.get(index));

    let descending = settings.sample_sort.direction == VariantSortDirection::Descending;
    match &settings.sample_sort.mode {
        VariantSampleSortMode::FileOrder => {
            if descending {
                active_samples.reverse();
            }
        }
        VariantSampleSortMode::SampleName => {
            active_samples.sort_by(|left, right| {
                let left_name = query
                    .header
                    .samples
                    .get(*left)
                    .map_or("", String::as_str)
                    .to_ascii_lowercase();
                let right_name = query
                    .header
                    .samples
                    .get(*right)
                    .map_or("", String::as_str)
                    .to_ascii_lowercase();
                let ord = left_name.cmp(&right_name);
                let ord = if descending { ord.reverse() } else { ord };
                ord.then_with(|| left.cmp(right))
            });
        }
        VariantSampleSortMode::GenotypeAtLocus => {
            active_samples.sort_by(|left, right| {
                let rank = |sample_index: usize| {
                    anchor_record
                        .and_then(|record| find_sample_genotype(record, sample_index))
                        .map_or(VariantGenotypeCategory::NoCall, variant_genotype_category)
                };
                let left_cat = rank(*left);
                let right_cat = rank(*right);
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
            let field_key = if matches!(
                settings.sample_sort.mode,
                VariantSampleSortMode::DepthAtLocus
            ) {
                "DP"
            } else {
                "GQ"
            };
            active_samples.sort_by(|left, right| {
                let val = |sample_index: usize| {
                    anchor_record
                        .and_then(|record| find_sample_genotype(record, sample_index))
                        .and_then(|gt| genotype_numeric_field(gt, field_key))
                };
                compare_optional_f64(val(*left), val(*right), descending)
                    .then_with(|| left.cmp(right))
            });
        }
        VariantSampleSortMode::SampleAttribute { column } => {
            let column_index = sample_metadata.and_then(|table| table.column_index(column));
            active_samples.sort_by(|left, right| {
                let lookup = |sample_index: usize| {
                    let table = sample_metadata?;
                    let col = column_index?;
                    let name = query.header.samples.get(sample_index)?;
                    let row = table.row(name)?;
                    row.values
                        .get(col)
                        .map(String::as_str)
                        .filter(|v| !v.is_empty())
                };
                compare_optional_attribute(lookup(*left), lookup(*right), descending)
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
                VariantGenotypeCategory::OtherAlt,
                VariantGenotypeCategory::HomRef,
                VariantGenotypeCategory::NoCall,
            ];
            let mut buckets: [Vec<usize>; 5] = Default::default();
            for sample_index in active_samples {
                let cat = anchor_record
                    .and_then(|record| find_sample_genotype(record, sample_index))
                    .map_or(VariantGenotypeCategory::NoCall, variant_genotype_category);
                let bucket_idx = match cat {
                    VariantGenotypeCategory::HomAlt => 0,
                    VariantGenotypeCategory::Het => 1,
                    VariantGenotypeCategory::OtherAlt => 2,
                    VariantGenotypeCategory::HomRef => 3,
                    VariantGenotypeCategory::NoCall => 4,
                };
                buckets[bucket_idx].push(sample_index);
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
                    let family = sample_metadata
                        .zip(family_column)
                        .and_then(|(table, col)| {
                            let sample = query.header.samples.get(sample_index)?;
                            table
                                .row(sample)?
                                .values
                                .get(col)
                                .filter(|value| !value.is_empty())
                                .cloned()
                        })
                        .unwrap_or_else(|| "Unassigned".to_owned());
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
                    let value = query
                        .header
                        .samples
                        .get(sample_index)
                        .and_then(|name| table.row(name))
                        .and_then(|row| row.values.get(column_index))
                        .map(String::as_str)
                        .filter(|value| !value.is_empty());
                    let key = match value {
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
    }
}

/// Lays out a VCF/BCF [`VariantQuery`] with its top variant site band and optional
/// virtualized per-sample genotype matrix below.
#[must_use]
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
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
    let interval = viewport.interval();
    let ordering = variant_sample_order(
        query,
        settings,
        sample_metadata,
        options.selected_record,
        Some((interval.start(), interval.end())),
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
            (record.end > interval.start() && record.start < interval.end()).then_some(index)
        })
        .collect::<Vec<_>>();

    let (site_scale, site_legend) = build_site_color_scale(
        &query.header,
        &query.records,
        &visible_variant_indices,
        settings,
    );

    let mut display = DisplayList::default();
    let site_rows = pack_site_band_rows(
        &query.records,
        &visible_variant_indices,
        viewport,
        settings.display_mode,
        draw_genotypes,
    );
    let site_row_count = site_rows
        .iter()
        .copied()
        .max()
        .map_or(1, |max_row| max_row + 1);
    let sub_band_height = (site_band_height / site_row_count as f32).max(4.0);

    let mut rendered = 0_usize;
    for (&record_index, &row_index) in visible_variant_indices.iter().zip(&site_rows) {
        let variant = &query.records[record_index];
        let start_visible = variant.start >= interval.start();
        let (x, span_width) = clipped_geometry(variant.start, variant.end, viewport);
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
            _ => None,
        };

        if let Some(af) = bar_mode {
            let bar_width = span_width.max(4.0);
            let bar_x = if span_width < 4.0 {
                x - (4.0 - span_width) * 0.5
            } else {
                x
            };
            let usable_top = band_top + 2.0;
            let usable_height = (sub_band_height - 4.0).max(2.0);
            let ref_color = Rgba::new(0.18, 0.44, 0.80, 0.94 * alpha_scale);
            let alt_color = Rgba::new(0.86, 0.22, 0.22, 0.96 * alpha_scale);
            let missing_color = Rgba::new(0.58, 0.60, 0.64, 0.82 * alpha_scale);
            match af {
                Some(fraction) => {
                    let alt_height = (usable_height * fraction.clamp(0.0, 1.0)).round();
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
            let mut color = site_color_for_variant(variant, settings, &site_scale);
            color.alpha *= alpha_scale;
            if draw_genotypes || site_row_count > 1 {
                let bar_width = span_width.max(4.0);
                let bar_x = if span_width < 4.0 {
                    x - (4.0 - span_width) * 0.5
                } else {
                    x
                };
                let bar_y = band_top + 2.0;
                let bar_h = (sub_band_height - 4.0).max(2.0);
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

        let (gt_scale, gt_legend) = build_genotype_color_scale(
            &query.header,
            &query.records,
            &visible_variant_indices,
            settings,
        );
        genotype_legend = gt_legend;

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
        let mut rendered_cells = 0_usize;

        'variants: for &record_index in &visible_variant_indices {
            let variant = &query.records[record_index];
            let (x, span_width) = clipped_geometry(variant.start, variant.end, viewport);
            let cell_width = span_width.max(4.0);
            let cell_x = if span_width < 4.0 {
                x - (4.0 - span_width) * 0.5
            } else {
                x
            };
            let object_id = crate::offset_object_id(options.object_id_base, record_index);
            let passes = variant_passes_filters(variant);
            let alpha_scale = if passes { 1.0 } else { 0.38 };

            for row in &visible_rows {
                if rendered_cells >= MAX_VARIANT_GENOTYPE_CELLS_RENDERED {
                    break 'variants;
                }
                let genotype = find_sample_genotype(variant, row.sample_index);
                let mut color = genotype_cell_color(genotype, settings, &gt_scale);
                color.alpha *= alpha_scale;
                let cell_y = row.top + cell_gap;
                display.rectangles.push(RectPrimitive {
                    x: cell_x,
                    y: cell_y,
                    width: cell_width,
                    height: cell_height,
                    color,
                    object_id,
                    shape: RectShape::Rectangle,
                });

                if matches!(
                    settings.genotype_color_mode,
                    VariantGenotypeColorMode::Genotype
                ) && effective_row_height >= 6.0
                    && genotype.is_some_and(variant_genotype_is_phased)
                {
                    display.rectangles.push(RectPrimitive {
                        x: cell_x,
                        y: cell_y,
                        width: (cell_width * 0.25).clamp(1.5, 2.5),
                        height: cell_height,
                        color: Rgba::new(0.10, 0.14, 0.22, 0.72 * alpha_scale),
                        object_id,
                        shape: RectShape::Rectangle,
                    });
                }

                if options.selected_record == Some(record_index)
                    && selected_sample == Some(row.sample_index)
                {
                    display.rectangles.push(RectPrimitive {
                        x: cell_x - 1.5,
                        y: row.top,
                        width: cell_width + 3.0,
                        height: effective_row_height,
                        color: Rgba::new(0.08, 0.26, 0.66, 0.32),
                        object_id,
                        shape: RectShape::Rectangle,
                    });
                }

                rendered_cells = rendered_cells.saturating_add(1);
            }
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
        site_legend,
        genotype_legend,
    }
}

/// Shared colour helper used by both `layout_variants` and `layout_variant_query`.
pub(crate) fn site_color_for_standalone_variant(
    variant: &VariantRecord,
    settings: &VariantTrackSettings,
) -> Rgba {
    match &settings.color_mode {
        VariantColorMode::Type => variant_color(
            variant
                .variant_types
                .first()
                .unwrap_or(&rgv_model::VariantType::Complex),
        ),
        VariantColorMode::Genotype => genotype_color(variant),
        VariantColorMode::AlleleFrequency { .. } => variant_allele_frequency(variant)
            .map_or(NO_VALUE_COLOR, |af| {
                frequency_ramp_color(af, settings.color_scale_min, settings.color_scale_max)
            }),
        VariantColorMode::AlleleFraction { .. } => variant_allele_fraction(variant)
            .map_or(NO_VALUE_COLOR, |af| {
                frequency_ramp_color(af, settings.color_scale_min, settings.color_scale_max)
            }),
        VariantColorMode::InfoField { key } => variant
            .info
            .iter()
            .find(|field| field.key == *key)
            .map_or(NO_VALUE_COLOR, |field| match &field.value {
                VariantValue::Flag(true) => FLAG_TRUE_COLOR,
                VariantValue::Flag(false) => NO_VALUE_COLOR,
                VariantValue::Integers(_) | VariantValue::Floats(_) => {
                    first_finite_numeric_value(&field.value).map_or(NO_VALUE_COLOR, |value| {
                        let min = f64::from(settings.color_scale_min.unwrap_or(0.0));
                        let max = f64::from(settings.color_scale_max.unwrap_or(1.0));
                        sequential_numeric_color(normalize_unit(value, min, max))
                    })
                }
                VariantValue::Strings(values) => values
                    .first()
                    .filter(|value| !value.is_empty() && *value != ".")
                    .map_or(NO_VALUE_COLOR, |value| {
                        categorical_palette_color(stable_category_hash(value))
                    }),
            }),
    }
}

const NO_VALUE_COLOR: Rgba = Rgba::new(0.56, 0.58, 0.62, 0.78);
const NO_CALL_COLOR: Rgba = Rgba::new(0.80, 0.82, 0.85, 0.68);
const HOM_REF_COLOR: Rgba = Rgba::new(0.75, 0.84, 0.93, 0.92);
const HET_COLOR: Rgba = Rgba::new(0.16, 0.56, 0.88, 0.96);
const HOM_ALT_COLOR: Rgba = Rgba::new(0.86, 0.24, 0.22, 0.96);
const OTHER_ALT_COLOR: Rgba = Rgba::new(0.62, 0.30, 0.78, 0.96);
const FLAG_TRUE_COLOR: Rgba = Rgba::new(0.12, 0.60, 0.66, 0.96);

enum FieldColorScale {
    None,
    Frequency { min: f64, max: f64 },
    Numeric { min: f64, max: f64 },
    CopyNumber { min: f64, mid: f64, max: f64 },
    Flag,
    Categorical(BTreeMap<String, Rgba>),
}

fn build_site_color_scale(
    header: &VariantHeader,
    records: &[VariantRecord],
    visible_indices: &[usize],
    settings: &VariantTrackSettings,
) -> (FieldColorScale, Vec<VariantColorLegendItem>) {
    match &settings.color_mode {
        VariantColorMode::Type => (
            FieldColorScale::None,
            vec![
                VariantColorLegendItem {
                    label: "SNV".to_owned(),
                    color: variant_color(&rgv_model::VariantType::Snv),
                },
                VariantColorLegendItem {
                    label: "INS".to_owned(),
                    color: variant_color(&rgv_model::VariantType::Insertion),
                },
                VariantColorLegendItem {
                    label: "DEL".to_owned(),
                    color: variant_color(&rgv_model::VariantType::Deletion),
                },
                VariantColorLegendItem {
                    label: "SV/Other".to_owned(),
                    color: variant_color(&rgv_model::VariantType::Inversion),
                },
            ],
        ),
        VariantColorMode::Genotype => (
            FieldColorScale::None,
            vec![
                VariantColorLegendItem {
                    label: "Hom Alt".to_owned(),
                    color: HOM_ALT_COLOR,
                },
                VariantColorLegendItem {
                    label: "Het".to_owned(),
                    color: Rgba::new(0.94, 0.54, 0.12, 0.96),
                },
                VariantColorLegendItem {
                    label: "Hom Ref".to_owned(),
                    color: Rgba::new(0.22, 0.48, 0.82, 0.96),
                },
            ],
        ),
        VariantColorMode::AlleleFrequency { bars: true }
        | VariantColorMode::AlleleFraction { bars: true } => (
            FieldColorScale::None,
            vec![
                VariantColorLegendItem {
                    label: "ALT".to_owned(),
                    color: Rgba::new(0.86, 0.22, 0.22, 0.96),
                },
                VariantColorLegendItem {
                    label: "REF".to_owned(),
                    color: Rgba::new(0.18, 0.44, 0.80, 0.94),
                },
                VariantColorLegendItem {
                    label: "Missing".to_owned(),
                    color: NO_VALUE_COLOR,
                },
            ],
        ),
        VariantColorMode::AlleleFrequency { bars: false }
        | VariantColorMode::AlleleFraction { bars: false } => {
            let min = f64::from(settings.color_scale_min.unwrap_or(0.0));
            let max = f64::from(settings.color_scale_max.unwrap_or(1.0));
            (
                FieldColorScale::Frequency { min, max },
                vec![
                    VariantColorLegendItem {
                        label: format!("{min:.2}"),
                        color: frequency_ramp_color(min as f32, Some(min as f32), Some(max as f32)),
                    },
                    VariantColorLegendItem {
                        label: format!("{:.2}", (min + max) * 0.5),
                        color: frequency_ramp_color(
                            ((min + max) * 0.5) as f32,
                            Some(min as f32),
                            Some(max as f32),
                        ),
                    },
                    VariantColorLegendItem {
                        label: format!("{max:.2}"),
                        color: frequency_ramp_color(max as f32, Some(min as f32), Some(max as f32)),
                    },
                ],
            )
        }
        VariantColorMode::InfoField { key } => {
            let schema_type = header
                .info
                .iter()
                .find(|schema| schema.id == *key)
                .map(|schema| schema.value_type);
            let inferred_type = schema_type.or_else(|| {
                visible_indices
                    .iter()
                    .find_map(|&index| {
                        records[index]
                            .info
                            .iter()
                            .find(|field| field.key == *key)
                            .map(|field| variant_value_type(&field.value))
                    })
                    .or_else(|| {
                        records.iter().find_map(|record| {
                            record
                                .info
                                .iter()
                                .find(|field| field.key == *key)
                                .map(|field| variant_value_type(&field.value))
                        })
                    })
            });
            match inferred_type {
                Some(VariantValueType::Flag) => (
                    FieldColorScale::Flag,
                    vec![
                        VariantColorLegendItem {
                            label: format!("{key} present"),
                            color: FLAG_TRUE_COLOR,
                        },
                        VariantColorLegendItem {
                            label: "Absent".to_owned(),
                            color: NO_VALUE_COLOR,
                        },
                    ],
                ),
                Some(VariantValueType::Integer | VariantValueType::Float) => {
                    let mut observed_min = f64::INFINITY;
                    let mut observed_max = f64::NEG_INFINITY;
                    for &index in visible_indices {
                        if let Some(field) = records[index].info.iter().find(|f| f.key == *key)
                            && let Some(value) = first_finite_numeric_value(&field.value)
                        {
                            observed_min = observed_min.min(value);
                            observed_max = observed_max.max(value);
                        }
                    }
                    let min = settings.color_scale_min.map(f64::from).unwrap_or_else(|| {
                        if observed_min.is_finite() {
                            observed_min
                        } else {
                            0.0
                        }
                    });
                    let max = settings.color_scale_max.map(f64::from).unwrap_or_else(|| {
                        if observed_max.is_finite() {
                            observed_max
                        } else {
                            1.0
                        }
                    });
                    (
                        FieldColorScale::Numeric { min, max },
                        vec![
                            VariantColorLegendItem {
                                label: format!("{min:.2}"),
                                color: sequential_numeric_color(0.0),
                            },
                            VariantColorLegendItem {
                                label: format!("{:.2}", (min + max) * 0.5),
                                color: sequential_numeric_color(0.5),
                            },
                            VariantColorLegendItem {
                                label: format!("{max:.2}"),
                                color: sequential_numeric_color(1.0),
                            },
                        ],
                    )
                }
                Some(VariantValueType::String) | None => {
                    let mut distinct = BTreeSet::new();
                    for &index in visible_indices {
                        if let Some(field) = records[index].info.iter().find(|f| f.key == *key)
                            && let Some(label) = first_categorical_value(&field.value)
                        {
                            distinct.insert(label);
                            if distinct.len() >= MAX_VARIANT_CATEGORICAL_VALUES {
                                break;
                            }
                        }
                    }
                    let mut palette = BTreeMap::new();
                    let mut legend = Vec::new();
                    for (idx, value) in distinct.into_iter().enumerate() {
                        let color = categorical_palette_color(idx);
                        if legend.len() < 8 {
                            legend.push(VariantColorLegendItem {
                                label: value.clone(),
                                color,
                            });
                        }
                        palette.insert(value, color);
                    }
                    (FieldColorScale::Categorical(palette), legend)
                }
            }
        }
    }
}

fn site_color_for_variant(
    variant: &VariantRecord,
    settings: &VariantTrackSettings,
    scale: &FieldColorScale,
) -> Rgba {
    match &settings.color_mode {
        VariantColorMode::Type => variant_color(
            variant
                .variant_types
                .first()
                .unwrap_or(&rgv_model::VariantType::Complex),
        ),
        VariantColorMode::Genotype => genotype_color(variant),
        VariantColorMode::AlleleFrequency { .. } => {
            let (min, max) = match *scale {
                FieldColorScale::Frequency { min, max } => (Some(min as f32), Some(max as f32)),
                _ => (settings.color_scale_min, settings.color_scale_max),
            };
            variant_allele_frequency(variant)
                .map_or(NO_VALUE_COLOR, |af| frequency_ramp_color(af, min, max))
        }
        VariantColorMode::AlleleFraction { .. } => {
            let (min, max) = match *scale {
                FieldColorScale::Frequency { min, max } => (Some(min as f32), Some(max as f32)),
                _ => (settings.color_scale_min, settings.color_scale_max),
            };
            variant_allele_fraction(variant)
                .map_or(NO_VALUE_COLOR, |af| frequency_ramp_color(af, min, max))
        }
        VariantColorMode::InfoField { key } => variant
            .info
            .iter()
            .find(|field| field.key == *key)
            .map_or(NO_VALUE_COLOR, |field| evaluate_field_color(field, scale)),
    }
}

fn build_genotype_color_scale(
    header: &VariantHeader,
    records: &[VariantRecord],
    visible_indices: &[usize],
    settings: &VariantTrackSettings,
) -> (FieldColorScale, Vec<VariantColorLegendItem>) {
    match &settings.genotype_color_mode {
        VariantGenotypeColorMode::Genotype => (
            FieldColorScale::None,
            vec![
                VariantColorLegendItem {
                    label: "Hom Ref".to_owned(),
                    color: HOM_REF_COLOR,
                },
                VariantColorLegendItem {
                    label: "Het".to_owned(),
                    color: HET_COLOR,
                },
                VariantColorLegendItem {
                    label: "Hom Alt".to_owned(),
                    color: HOM_ALT_COLOR,
                },
                VariantColorLegendItem {
                    label: "No Call".to_owned(),
                    color: NO_CALL_COLOR,
                },
            ],
        ),
        VariantGenotypeColorMode::MethylationRate => (
            FieldColorScale::None,
            vec![
                VariantColorLegendItem {
                    label: "0%".to_owned(),
                    color: methylation_rate_color(0.0),
                },
                VariantColorLegendItem {
                    label: "50%".to_owned(),
                    color: methylation_rate_color(0.5),
                },
                VariantColorLegendItem {
                    label: "100%".to_owned(),
                    color: methylation_rate_color(1.0),
                },
                VariantColorLegendItem {
                    label: format!("GB<{}", settings.methylation_min_base_count),
                    color: NO_CALL_COLOR,
                },
            ],
        ),
        VariantGenotypeColorMode::FormatField { key } => {
            if key.eq_ignore_ascii_case("CN") {
                let min = f64::from(settings.genotype_color_scale_min.unwrap_or(0.0));
                let max = f64::from(settings.genotype_color_scale_max.unwrap_or(4.0));
                let mid = 2.0_f64.clamp(min, max);
                return (
                    FieldColorScale::CopyNumber { min, mid, max },
                    vec![
                        VariantColorLegendItem {
                            label: format!("CN {min:.0}"),
                            color: copy_number_diverging_color(min, min, mid, max),
                        },
                        VariantColorLegendItem {
                            label: format!("CN {mid:.0}"),
                            color: copy_number_diverging_color(mid, min, mid, max),
                        },
                        VariantColorLegendItem {
                            label: format!("CN {max:.0}+"),
                            color: copy_number_diverging_color(max, min, mid, max),
                        },
                    ],
                );
            }
            let schema_type = header
                .formats
                .iter()
                .find(|schema| schema.id == *key)
                .map(|schema| schema.value_type);
            let inferred_type = schema_type.or_else(|| {
                visible_indices.iter().find_map(|&index| {
                    records[index].genotypes.iter().find_map(|gt| {
                        gt.fields
                            .iter()
                            .find(|field| field.key == *key)
                            .map(|field| variant_value_type(&field.value))
                    })
                })
            });
            match inferred_type {
                Some(VariantValueType::Integer | VariantValueType::Float) => {
                    let mut observed_min = f64::INFINITY;
                    let mut observed_max = f64::NEG_INFINITY;
                    for &index in visible_indices {
                        for gt in &records[index].genotypes {
                            if let Some(value) = genotype_numeric_field(gt, key) {
                                observed_min = observed_min.min(value);
                                observed_max = observed_max.max(value);
                            }
                        }
                    }
                    let min = settings
                        .genotype_color_scale_min
                        .map(f64::from)
                        .unwrap_or_else(|| {
                            if observed_min.is_finite() {
                                observed_min
                            } else {
                                0.0
                            }
                        });
                    let max = settings
                        .genotype_color_scale_max
                        .map(f64::from)
                        .unwrap_or_else(|| {
                            if observed_max.is_finite() {
                                observed_max
                            } else {
                                100.0
                            }
                        });
                    (
                        FieldColorScale::Numeric { min, max },
                        vec![
                            VariantColorLegendItem {
                                label: format!("{min:.1}"),
                                color: sequential_numeric_color(0.0),
                            },
                            VariantColorLegendItem {
                                label: format!("{:.1}", (min + max) * 0.5),
                                color: sequential_numeric_color(0.5),
                            },
                            VariantColorLegendItem {
                                label: format!("{max:.1}"),
                                color: sequential_numeric_color(1.0),
                            },
                        ],
                    )
                }
                Some(VariantValueType::Flag) => (
                    FieldColorScale::Flag,
                    vec![
                        VariantColorLegendItem {
                            label: format!("{key} true"),
                            color: FLAG_TRUE_COLOR,
                        },
                        VariantColorLegendItem {
                            label: "Absent".to_owned(),
                            color: NO_CALL_COLOR,
                        },
                    ],
                ),
                Some(VariantValueType::String) | None => {
                    let mut distinct = BTreeSet::new();
                    'collect: for &index in visible_indices {
                        for gt in &records[index].genotypes {
                            if let Some(field) = gt.fields.iter().find(|f| f.key == *key)
                                && let Some(label) = first_categorical_value(&field.value)
                            {
                                distinct.insert(label);
                                if distinct.len() >= MAX_VARIANT_CATEGORICAL_VALUES {
                                    break 'collect;
                                }
                            }
                        }
                    }
                    let mut palette = BTreeMap::new();
                    let mut legend = Vec::new();
                    for (idx, value) in distinct.into_iter().enumerate() {
                        let color = categorical_palette_color(idx);
                        if legend.len() < 8 {
                            legend.push(VariantColorLegendItem {
                                label: value.clone(),
                                color,
                            });
                        }
                        palette.insert(value, color);
                    }
                    (FieldColorScale::Categorical(palette), legend)
                }
            }
        }
    }
}

fn genotype_cell_color(
    genotype: Option<&VariantGenotype>,
    settings: &VariantTrackSettings,
    scale: &FieldColorScale,
) -> Rgba {
    let Some(genotype) = genotype else {
        return NO_CALL_COLOR;
    };
    match &settings.genotype_color_mode {
        VariantGenotypeColorMode::Genotype => match variant_genotype_category(genotype) {
            VariantGenotypeCategory::NoCall => NO_CALL_COLOR,
            VariantGenotypeCategory::HomRef => HOM_REF_COLOR,
            VariantGenotypeCategory::Het => HET_COLOR,
            VariantGenotypeCategory::HomAlt => HOM_ALT_COLOR,
            VariantGenotypeCategory::OtherAlt => OTHER_ALT_COLOR,
        },
        VariantGenotypeColorMode::MethylationRate => {
            let gb = genotype_numeric_field(genotype, "GB");
            let mr = genotype_numeric_field(genotype, "MR");
            match (gb, mr) {
                (Some(good_bases), Some(rate))
                    if good_bases >= f64::from(settings.methylation_min_base_count) =>
                {
                    methylation_rate_color((rate / 100.0).clamp(0.0, 1.0) as f32)
                }
                _ => NO_CALL_COLOR,
            }
        }
        VariantGenotypeColorMode::FormatField { key } => genotype
            .fields
            .iter()
            .find(|field| field.key == *key)
            .map_or(NO_CALL_COLOR, |field| evaluate_field_color(field, scale)),
    }
}

fn evaluate_field_color(field: &VariantField, scale: &FieldColorScale) -> Rgba {
    match scale {
        FieldColorScale::CopyNumber { min, mid, max } => first_finite_numeric_value(&field.value)
            .map_or(NO_CALL_COLOR, |value| {
                copy_number_diverging_color(value, *min, *mid, *max)
            }),
        FieldColorScale::Numeric { min, max } => first_finite_numeric_value(&field.value)
            .map_or(NO_VALUE_COLOR, |value| {
                sequential_numeric_color(normalize_unit(value, *min, *max))
            }),
        FieldColorScale::Flag => match field.value {
            VariantValue::Flag(true) => FLAG_TRUE_COLOR,
            _ => NO_VALUE_COLOR,
        },
        FieldColorScale::Categorical(palette) => first_categorical_value(&field.value)
            .and_then(|label| palette.get(&label).copied())
            .unwrap_or(NO_VALUE_COLOR),
        FieldColorScale::Frequency { min, max } => first_finite_numeric_value(&field.value)
            .map_or(NO_VALUE_COLOR, |value| {
                frequency_ramp_color(value as f32, Some(*min as f32), Some(*max as f32))
            }),
        FieldColorScale::None => NO_VALUE_COLOR,
    }
}

fn pack_site_band_rows(
    records: &[VariantRecord],
    visible_indices: &[usize],
    viewport: Viewport,
    display_mode: FeatureDisplayMode,
    draw_genotypes: bool,
) -> Vec<usize> {
    if display_mode == FeatureDisplayMode::Collapsed || visible_indices.len() <= 1 {
        return vec![0; visible_indices.len()];
    }
    let max_rows = if draw_genotypes {
        match display_mode {
            FeatureDisplayMode::Collapsed => 1,
            FeatureDisplayMode::Squished => 4,
            FeatureDisplayMode::Expanded => 3,
        }
    } else {
        match display_mode {
            FeatureDisplayMode::Collapsed => 1,
            FeatureDisplayMode::Squished => 8,
            FeatureDisplayMode::Expanded => 4,
        }
    };
    let mut row_ends: Vec<f32> = Vec::new();
    let mut assignments = Vec::with_capacity(visible_indices.len());
    for &record_index in visible_indices {
        let variant = &records[record_index];
        let (x, span_width) = clipped_geometry(variant.start, variant.end, viewport);
        let width = span_width.max(4.0);
        let right = x + width + 2.0;
        let placed_row = row_ends
            .iter()
            .position(|&end_x| end_x <= x)
            .unwrap_or_else(|| {
                if row_ends.len() < max_rows {
                    row_ends.push(right);
                    row_ends.len() - 1
                } else {
                    0
                }
            });
        row_ends[placed_row] = row_ends[placed_row].max(right);
        assignments.push(placed_row);
    }
    assignments
}

fn resolve_anchor_record_index(
    records: &[VariantRecord],
    locus: Option<&rgv_core::VariantSampleSortLocus>,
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

fn max_finite_numeric_value(value: &VariantValue) -> Option<f64> {
    match value {
        VariantValue::Integers(values) => values
            .iter()
            .flatten()
            .map(|&v| f64::from(v))
            .reduce(f64::max),
        VariantValue::Floats(values) => values
            .iter()
            .flatten()
            .copied()
            .filter(|v| v.is_finite())
            .map(f64::from)
            .reduce(f64::max),
        VariantValue::Strings(values) => values
            .iter()
            .filter_map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
            .reduce(f64::max),
        VariantValue::Flag(_) => None,
    }
}

fn sum_finite_numeric_values(value: &VariantValue) -> Option<f64> {
    let mut sum = 0.0_f64;
    let mut saw = false;
    match value {
        VariantValue::Integers(values) => {
            for &v in values.iter().flatten() {
                sum += f64::from(v);
                saw = true;
            }
        }
        VariantValue::Floats(values) => {
            for &v in values.iter().flatten() {
                if v.is_finite() {
                    sum += f64::from(v);
                    saw = true;
                }
            }
        }
        VariantValue::Strings(_) | VariantValue::Flag(_) => {}
    }
    saw.then_some(sum)
}

fn first_categorical_value(value: &VariantValue) -> Option<String> {
    match value {
        VariantValue::Strings(values) => {
            values.iter().find(|s| !s.is_empty() && *s != ".").cloned()
        }
        VariantValue::Integers(values) => values.iter().flatten().next().map(ToString::to_string),
        VariantValue::Floats(values) => values
            .iter()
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

fn compare_optional_attribute(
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
    use rgv_core::{
        ContigId, GenomicInterval, VariantSampleAttributeFilter, VariantSampleSort,
        VariantSampleSortLocus,
    };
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
            let layout = layout_variant_query(
                &query,
                test_viewport(),
                TrackLayoutOptions {
                    top: 0.0,
                    height: variant_track_height(3, &settings),
                    ..TrackLayoutOptions::default()
                },
                &settings,
                None,
                Some(1),
                0.0,
                500.0,
            );
            assert_eq!(layout.visible_rows.len(), 3);
            assert!((layout.effective_row_height - expected_row_h).abs() < 1e-3);
            assert_eq!(layout.sample_order, vec![0, 1, 2]);
            assert!(!layout.display_list.rectangles.is_empty());
        }
    }

    #[test]
    fn site_colouring_supports_af_bars_allele_fraction_and_info_fields() {
        let query = sample_query();
        // AF bars split each variant into REF and ALT stacked segments.
        let af_bars = VariantTrackSettings {
            color_mode: VariantColorMode::AlleleFrequency { bars: true },
            ..VariantTrackSettings::default()
        };
        let layout = layout_variant_query(
            &query,
            test_viewport(),
            TrackLayoutOptions::default(),
            &af_bars,
            None,
            None,
            0.0,
            500.0,
        );
        assert_eq!(layout.stats.rendered_records, 2);
        assert!(layout.display_list.rectangles.len() >= 4);

        // Numeric INFO gives distinct colours for 10.0 vs 90.0.
        let info_num = VariantTrackSettings {
            color_mode: VariantColorMode::InfoField {
                key: "SCORE".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let layout_num = layout_variant_query(
            &query,
            test_viewport(),
            TrackLayoutOptions {
                top: 0.0,
                height: 60.0,
                ..TrackLayoutOptions::default()
            },
            &info_num,
            None,
            None,
            0.0,
            500.0,
        );
        let rs1_color = layout_num.display_list.rectangles[1].color;
        let rs2_color = layout_num
            .display_list
            .rectangles
            .iter()
            .find(|r| r.object_id == layout_num.display_list.rectangles[1].object_id + 1)
            .unwrap()
            .color;
        assert_ne!(rs1_color, rs2_color);

        // Categorical INFO assigns distinct palette entries for HIGH vs LOW.
        let info_cat = VariantTrackSettings {
            color_mode: VariantColorMode::InfoField {
                key: "IMPACT".to_owned(),
            },
            ..VariantTrackSettings::default()
        };
        let layout_cat = layout_variant_query(
            &query,
            test_viewport(),
            TrackLayoutOptions::default(),
            &info_cat,
            None,
            None,
            0.0,
            500.0,
        );
        assert_eq!(layout_cat.site_legend.len(), 2);
        assert_ne!(
            layout_cat.site_legend[0].color,
            layout_cat.site_legend[1].color
        );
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
        let (cn_scale, cn_legend) =
            build_genotype_color_scale(&query.header, &query.records, &[0], &cn_settings);
        assert_eq!(cn_legend.len(), 3);
        let c0 = genotype_cell_color(
            Some(&query.records[0].genotypes[0]),
            &cn_settings,
            &cn_scale,
        );
        let c2 = genotype_cell_color(
            Some(&query.records[0].genotypes[1]),
            &cn_settings,
            &cn_scale,
        );
        let c4 = genotype_cell_color(
            Some(&query.records[0].genotypes[2]),
            &cn_settings,
            &cn_scale,
        );
        assert!(c0.blue > c0.red);
        assert!((c2.red - c2.blue).abs() < 0.05);
        assert!(c4.red > c4.blue);

        // Methylation rate: S1 (GB=20, MR=10%) blue, S2 (GB=12, MR=90%) red, S3 (GB=2 < 5) no-call.
        let mr_settings = VariantTrackSettings {
            show_genotypes: true,
            genotype_color_mode: VariantGenotypeColorMode::MethylationRate,
            methylation_min_base_count: 5,
            ..VariantTrackSettings::default()
        };
        let m0 = genotype_cell_color(
            Some(&query.records[0].genotypes[0]),
            &mr_settings,
            &FieldColorScale::None,
        );
        let m1 = genotype_cell_color(
            Some(&query.records[0].genotypes[1]),
            &mr_settings,
            &FieldColorScale::None,
        );
        let m2 = genotype_cell_color(
            Some(&query.records[0].genotypes[2]),
            &mr_settings,
            &FieldColorScale::None,
        );
        assert!(m0.blue > m0.red);
        assert!(m1.red > m1.blue);
        assert_eq!(m2, NO_CALL_COLOR);
    }

    #[test]
    fn sample_sorting_grouping_and_attribute_filtering_are_deterministic() {
        let query = sample_query();
        let metadata = SampleMetadataTable::from_tsv(
            "sample\tcohort\tage\nS1\tctrl\t40\nS2\tcase\t20\nS3\tcase\t60\n",
        )
        .unwrap();

        // Sort by DP descending at chr1:120 -> S2 (45), S3 (25), S1 (10).
        let dp_sort = VariantTrackSettings {
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::DepthAtLocus,
                direction: VariantSortDirection::Descending,
                locus: Some(VariantSampleSortLocus {
                    contig: "chr1".to_owned(),
                    position: 120,
                }),
            },
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &dp_sort, Some(&metadata), None, None);
        assert_eq!(
            ordered.rows.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            vec![1, 2, 0]
        );

        // Sort by genotype ascending at chr1:120 -> HomAlt (S3=2), Het (S2=1), HomRef (S1=0).
        let gt_sort = VariantTrackSettings {
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::GenotypeAtLocus,
                direction: VariantSortDirection::Ascending,
                locus: Some(VariantSampleSortLocus {
                    contig: "chr1".to_owned(),
                    position: 120,
                }),
            },
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &gt_sort, Some(&metadata), None, None);
        assert_eq!(
            ordered.rows.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            vec![2, 1, 0]
        );

        // Group by attribute "cohort" and sort numerically by "age" ascending.
        let grouped = VariantTrackSettings {
            genotype_grouping: VariantGenotypeGrouping::SampleAttribute,
            sample_group_attribute: Some("cohort".to_owned()),
            sample_sort: VariantSampleSort {
                mode: VariantSampleSortMode::SampleAttribute {
                    column: "age".to_owned(),
                },
                direction: VariantSortDirection::Ascending,
                locus: None,
            },
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &grouped, Some(&metadata), None, None);
        assert_eq!(ordered.group_labels, vec!["case", "ctrl"]);
        assert_eq!(
            ordered.rows.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            vec![1, 2, 0]
        );

        // Filter by attribute cohort=case -> only S2 (1) and S3 (2).
        let filtered = VariantTrackSettings {
            sample_attribute_filter: Some(VariantSampleAttributeFilter {
                column: "cohort".to_owned(),
                value: "case".to_owned(),
            }),
            ..VariantTrackSettings::default()
        };
        let ordered = variant_sample_order(&query, &filtered, Some(&metadata), None, None);
        assert_eq!(
            ordered.rows.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }
}
