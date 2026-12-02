//! A track's data for the whole-genome view.
//!
//! The genome axis lays the main chromosomes end to end. A source knows nothing of it: it is
//! asked for each chromosome in turn, exactly as a view of that chromosome asks, and what it
//! returns is moved onto the axis by adding the chromosome's offset. Since every query is
//! already bounded, nothing is read that a view of one chromosome would not read.
//!
//! What comes back for a whole genome can still be far more than a screen can show, so each
//! kind of data is then brought within a budget in the way that loses least at this scale:
//! signal is averaged into windows, the longest copy-number segments and features and the
//! strongest associations are kept. The result says when it was cut.

use std::sync::Arc;

use rgv_core::ProjectedContig;
use rgv_model::{
    CopyNumberQuery, GwasQuery, MutationQuery, QuantitativeQuery, QuantitativeRecord, VariantQuery,
};

use crate::TrackSnapshotData;

/// Windows a genome's signal is averaged into when a source returns more than that.
pub const GENOME_QUANTITATIVE_WINDOWS: usize = 16_384;
/// Most copy-number segments, associations, mutations, features and variants a genome-wide
/// result holds.
pub const GENOME_COPY_NUMBER_SEGMENTS: usize = 250_000;
pub const GENOME_GWAS_RECORDS: usize = 250_000;
pub const GENOME_MUTATION_RECORDS: usize = 100_000;
pub const GENOME_FEATURE_RECORDS: usize = 50_000;
/// Most features of one chromosome held, slimmed, before the genome's are sampled together.
pub const GENOME_FEATURE_PART_RECORDS: usize = 100_000;
pub const GENOME_VARIANT_RECORDS: usize = 50_000;

/// Moves one chromosome's result onto the genome axis: every coordinate gains the
/// chromosome's offset, and nothing reaches past the chromosome's end.
fn shifted(data: TrackSnapshotData, contig: &ProjectedContig) -> TrackSnapshotData {
    let place = |position: u64| contig.offset + position.min(contig.length);
    match data {
        TrackSnapshotData::Features(mut records) => {
            for record in &mut records {
                record.start = place(record.start);
                record.end = place(record.end);
                for block in &mut record.blocks {
                    *block = (place(block.0), place(block.1));
                }
                record.coding_interval = record
                    .coding_interval
                    .map(|(start, end)| (place(start), place(end)));
            }
            TrackSnapshotData::Features(records)
        }
        TrackSnapshotData::Variants(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            for record in &mut query.records {
                record.start = place(record.start);
                record.end = place(record.end);
            }
            TrackSnapshotData::Variants(Arc::new(query))
        }
        TrackSnapshotData::Quantitative(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            for record in &mut query.records {
                record.start = place(record.start);
                record.end = place(record.end);
            }
            TrackSnapshotData::Quantitative(Arc::new(query))
        }
        TrackSnapshotData::CopyNumber(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            for segment in &mut query.segments {
                segment.start = place(segment.start);
                segment.end = place(segment.end);
            }
            TrackSnapshotData::CopyNumber(Arc::new(query))
        }
        TrackSnapshotData::Mutations(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            for record in &mut query.records {
                record.start = place(record.start);
                record.end = place(record.end);
            }
            TrackSnapshotData::Mutations(Arc::new(query))
        }
        TrackSnapshotData::Gwas(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            for record in &mut query.records {
                record.position = place(record.position);
            }
            TrackSnapshotData::Gwas(Arc::new(query))
        }
        // An interaction joins two places that may be on different chromosomes; the genome
        // axis does not draw them yet.
        TrackSnapshotData::Interactions(query) => {
            let mut query = Arc::unwrap_or_clone(query);
            query.records.clear();
            TrackSnapshotData::Interactions(Arc::new(query))
        }
    }
}

/// Thins one chromosome's result to its share of the genome-wide budget as soon as it is
/// read, so that a whole genome's records are never all held at once. `share` is the part of
/// the asked-for axis this chromosome covers. Kinds that are reduced by averaging or merging
/// across the whole view are left for [`genome_snapshot`].
#[must_use]
pub fn thinned_part(data: TrackSnapshotData, share: f64) -> TrackSnapshotData {
    // Twice its share: a chromosome dense in strong signal keeps more than an even split.
    let budget = |total: usize| ((total as f64 * share.clamp(0.0, 1.0) * 2.0) as usize).max(1_024);
    match data {
        TrackSnapshotData::Gwas(query) => {
            let limit = budget(GENOME_GWAS_RECORDS);
            if query.records.len() <= limit {
                return TrackSnapshotData::Gwas(query);
            }
            let mut query: GwasQuery = Arc::unwrap_or_clone(query);
            query
                .records
                .sort_by(|left, right| right.minus_log10_p.total_cmp(&left.minus_log10_p));
            query.records.truncate(limit);
            TrackSnapshotData::Gwas(Arc::new(query))
        }
        TrackSnapshotData::Features(records) => {
            // Features are drawn on the axis as where they are dense, which an even sample
            // of the whole genome keeps and a sample to a share of each chromosome would
            // flatten. So a chromosome's features are not cut to its share here: they are
            // slimmed to their extent and strand, which is all a density needs, and the
            // genome's are sampled together once they are joined.
            let mut records = evenly_sampled(records, GENOME_FEATURE_PART_RECORDS);
            for record in &mut records {
                record.name = None;
                record.blocks = Vec::new();
                record.coding_interval = None;
                record.peak = None;
                record.attributes = Vec::new();
            }
            TrackSnapshotData::Features(records)
        }
        TrackSnapshotData::Variants(query) => {
            let limit = budget(GENOME_VARIANT_RECORDS);
            if query.records.len() <= limit {
                return TrackSnapshotData::Variants(query);
            }
            let mut query: VariantQuery = Arc::unwrap_or_clone(query);
            let step = query.records.len().div_ceil(limit);
            let mut index = 0;
            query.records.retain(|_| {
                index += 1;
                (index - 1) % step == 0
            });
            TrackSnapshotData::Variants(Arc::new(query))
        }
        TrackSnapshotData::Mutations(query) => {
            let limit = budget(GENOME_MUTATION_RECORDS);
            if query.records.len() <= limit {
                return TrackSnapshotData::Mutations(query);
            }
            let mut query: MutationQuery = Arc::unwrap_or_clone(query);
            query.records.truncate(limit);
            TrackSnapshotData::Mutations(Arc::new(query))
        }
        other => other,
    }
}

/// Every n-th of `records`, in their order, so that no more than `limit` remain: an even
/// sample keeps where records are dense and where they are sparse, which is what a genome's
/// worth of features is drawn as.
fn evenly_sampled<T>(records: Vec<T>, limit: usize) -> Vec<T> {
    if records.len() <= limit.max(1) {
        return records;
    }
    let step = records.len().div_ceil(limit.max(1));
    records.into_iter().step_by(step).collect()
}

/// The sample of `samples` named `name`, added when it is not there yet.
fn sample_index(samples: &mut Vec<String>, name: &str) -> usize {
    samples
        .iter()
        .position(|sample| sample == name)
        .unwrap_or_else(|| {
            samples.push(name.to_owned());
            samples.len() - 1
        })
}

/// Averages `records` into [`GENOME_QUANTITATIVE_WINDOWS`] equal windows of `total` bases,
/// each value weighted by the bases it covers in the window. Windows nothing covers are left
/// out.
fn windowed(records: &[QuantitativeRecord], total: u64) -> Vec<QuantitativeRecord> {
    let windows = GENOME_QUANTITATIVE_WINDOWS as u64;
    let width = total.div_ceil(windows).max(1);
    let mut sums = vec![(0.0_f64, 0_u64); GENOME_QUANTITATIVE_WINDOWS];
    for record in records.iter().filter(|record| record.value.is_finite()) {
        let last = record.end.saturating_sub(1).max(record.start);
        for window in record.start / width..=(last / width).min(windows - 1) {
            let (low, high) = (window * width, (window + 1) * width);
            let covered = record
                .end
                .min(high)
                .saturating_sub(record.start.max(low))
                .max(1);
            let slot = &mut sums[window as usize];
            slot.0 += f64::from(record.value) * covered as f64;
            slot.1 += covered;
        }
    }
    sums.into_iter()
        .enumerate()
        .filter(|(_, (_, covered))| *covered > 0)
        .map(|(window, (sum, covered))| QuantitativeRecord {
            start: window as u64 * width,
            end: ((window as u64 + 1) * width).min(total),
            value: (sum / covered as f64) as f32,
        })
        .collect()
}

/// Merges each sample's segments that are narrower than a window of the view into one
/// segment to a window, valued at their length-weighted mean, so that a cohort of many
/// samples over a whole genome stays within `budget` segments without losing its right-hand
/// side. Segments at least a window wide are kept as they are.
fn coalesced_segments(
    segments: Vec<rgv_model::CopyNumberSegment>,
    samples: usize,
    span: u64,
    budget: usize,
) -> Vec<rgv_model::CopyNumberSegment> {
    // A sample may keep one long segment and one merged one to a window.
    let windows = (budget / (samples.max(1) * 2)).clamp(32, 4_096) as u64;
    let width = span.div_ceil(windows).max(1);
    let mut by_sample = segments;
    by_sample.sort_by_key(|segment| (segment.sample_index, segment.start));
    let mut merged: Vec<rgv_model::CopyNumberSegment> = Vec::with_capacity(by_sample.len());
    // The narrow segments of one sample and one window being gathered: weighted sum, bases.
    let mut pending: Option<(rgv_model::CopyNumberSegment, f64, u64)> = None;
    let close = |pending: &mut Option<(rgv_model::CopyNumberSegment, f64, u64)>,
                 merged: &mut Vec<rgv_model::CopyNumberSegment>| {
        if let Some((mut segment, sum, bases)) = pending.take() {
            segment.value = (sum / bases.max(1) as f64) as f32;
            merged.push(segment);
        }
    };
    for segment in by_sample {
        let length = segment.end.saturating_sub(segment.start);
        if length >= width || !segment.value.is_finite() {
            close(&mut pending, &mut merged);
            merged.push(segment);
            continue;
        }
        match &mut pending {
            Some((gathered, sum, bases))
                if gathered.sample_index == segment.sample_index
                    && gathered.start / width == segment.start / width =>
            {
                gathered.end = gathered.end.max(segment.end);
                gathered.marker_count = match (gathered.marker_count, segment.marker_count) {
                    (Some(left), Some(right)) => Some(left + right),
                    (count, None) | (None, count) => count,
                };
                *sum += f64::from(segment.value) * length.max(1) as f64;
                *bases += length.max(1);
            }
            _ => {
                close(&mut pending, &mut merged);
                pending = Some((
                    segment,
                    f64::from(segment.value) * length.max(1) as f64,
                    length.max(1),
                ));
            }
        }
    }
    close(&mut pending, &mut merged);
    merged
}

/// Joins the results of one track for each chromosome of the genome axis into one result on
/// the axis, within the budget of its kind. `span` is how much of the axis was asked for:
/// what is averaged or merged is so by windows of it, so a closer view keeps more detail.
/// `None` when there were no results at all.
#[must_use]
pub fn genome_snapshot(
    parts: Vec<(ProjectedContig, TrackSnapshotData)>,
    total_length: u64,
    span: u64,
) -> Option<TrackSnapshotData> {
    let mut parts = parts
        .into_iter()
        .map(|(contig, data)| shifted(data, &contig));
    let mut merged = parts.next()?;
    for part in parts {
        match (&mut merged, part) {
            (TrackSnapshotData::Features(records), TrackSnapshotData::Features(more)) => {
                records.extend(more);
            }
            (TrackSnapshotData::Variants(query), TrackSnapshotData::Variants(more)) => {
                Arc::make_mut(query)
                    .records
                    .extend(Arc::unwrap_or_clone(more).records);
            }
            (TrackSnapshotData::Quantitative(query), TrackSnapshotData::Quantitative(more)) => {
                let more = Arc::unwrap_or_clone(more);
                let query = Arc::make_mut(query);
                query.records.extend(more.records);
                query.provenance.records_examined += more.provenance.records_examined;
                query.provenance.non_finite_records += more.provenance.non_finite_records;
                query.provenance.records_truncated |= more.provenance.records_truncated;
                query.provenance.summary_reduction_bases = query
                    .provenance
                    .summary_reduction_bases
                    .max(more.provenance.summary_reduction_bases);
            }
            (TrackSnapshotData::CopyNumber(query), TrackSnapshotData::CopyNumber(more)) => {
                let more = Arc::unwrap_or_clone(more);
                let query = Arc::make_mut(query);
                // Each chromosome numbers the samples it holds; they are one list here.
                let indices = more
                    .samples
                    .iter()
                    .map(|sample| sample_index(&mut query.samples, sample))
                    .collect::<Vec<_>>();
                query.sample_sort_values.resize(query.samples.len(), None);
                for (index, value) in more.sample_sort_values.iter().enumerate() {
                    if let Some(&target) = indices.get(index)
                        && query.sample_sort_values[target].is_none()
                    {
                        query.sample_sort_values[target] = *value;
                    }
                }
                query
                    .segments
                    .extend(more.segments.into_iter().filter_map(|mut segment| {
                        segment.sample_index = *indices.get(segment.sample_index)?;
                        Some(segment)
                    }));
                query.provenance.records_examined += more.provenance.records_examined;
                query.provenance.records_truncated |= more.provenance.records_truncated;
            }
            (TrackSnapshotData::Mutations(query), TrackSnapshotData::Mutations(more)) => {
                let more = Arc::unwrap_or_clone(more);
                let query = Arc::make_mut(query);
                let indices = more
                    .samples
                    .iter()
                    .map(|sample| sample_index(&mut query.samples, sample))
                    .collect::<Vec<_>>();
                query
                    .records
                    .extend(more.records.into_iter().filter_map(|mut record| {
                        record.sample_index = *indices.get(record.sample_index)?;
                        Some(record)
                    }));
            }
            (TrackSnapshotData::Gwas(query), TrackSnapshotData::Gwas(more)) => {
                Arc::make_mut(query)
                    .records
                    .extend(Arc::unwrap_or_clone(more).records);
            }
            // Interactions are emptied when shifted; a kind that differs from the first
            // chromosome's cannot come from one source.
            _ => {}
        }
    }
    Some(bounded(
        merged,
        total_length,
        span.clamp(1, total_length.max(1)),
    ))
}

/// Brings a genome-wide result within the budget of its kind.
fn bounded(data: TrackSnapshotData, total_length: u64, span: u64) -> TrackSnapshotData {
    match data {
        TrackSnapshotData::Features(mut records) => {
            records.sort_by_key(|record| (record.start, record.end));
            TrackSnapshotData::Features(evenly_sampled(records, GENOME_FEATURE_RECORDS))
        }
        TrackSnapshotData::Variants(query) => {
            let mut query: VariantQuery = Arc::unwrap_or_clone(query);
            if query.records.len() > GENOME_VARIANT_RECORDS {
                // Evenly along the genome, so its density keeps its shape.
                let step = query.records.len().div_ceil(GENOME_VARIANT_RECORDS);
                let mut index = 0;
                query.records.retain(|_| {
                    index += 1;
                    (index - 1) % step == 0
                });
            }
            TrackSnapshotData::Variants(Arc::new(query))
        }
        TrackSnapshotData::Quantitative(query) => {
            let mut query: QuantitativeQuery = Arc::unwrap_or_clone(query);
            if query.records.len() > GENOME_QUANTITATIVE_WINDOWS * 2 {
                query.records = windowed(&query.records, total_length);
            }
            query.provenance.records_retained = query.records.len();
            TrackSnapshotData::Quantitative(Arc::new(query))
        }
        TrackSnapshotData::CopyNumber(query) => {
            let mut query: CopyNumberQuery = Arc::unwrap_or_clone(query);
            if query.segments.len() > GENOME_COPY_NUMBER_SEGMENTS / 8 {
                query.segments = coalesced_segments(
                    std::mem::take(&mut query.segments),
                    query.samples.len(),
                    span,
                    GENOME_COPY_NUMBER_SEGMENTS,
                );
            }
            if query.segments.len() > GENOME_COPY_NUMBER_SEGMENTS {
                query
                    .segments
                    .sort_by_key(|segment| std::cmp::Reverse(segment.end - segment.start));
                query.segments.truncate(GENOME_COPY_NUMBER_SEGMENTS);
                query.provenance.records_truncated = true;
            }
            query
                .segments
                .sort_by_key(|segment| (segment.start, segment.sample_index));
            query.provenance.records_retained = query.segments.len();
            TrackSnapshotData::CopyNumber(Arc::new(query))
        }
        TrackSnapshotData::Mutations(query) => {
            let mut query: MutationQuery = Arc::unwrap_or_clone(query);
            query.records.truncate(GENOME_MUTATION_RECORDS);
            TrackSnapshotData::Mutations(Arc::new(query))
        }
        TrackSnapshotData::Gwas(query) => {
            let mut query: GwasQuery = Arc::unwrap_or_clone(query);
            if query.records.len() > GENOME_GWAS_RECORDS {
                query
                    .records
                    .sort_by(|left, right| right.minus_log10_p.total_cmp(&left.minus_log10_p));
                query.records.truncate(GENOME_GWAS_RECORDS);
            }
            query.records.sort_by_key(|record| record.position);
            TrackSnapshotData::Gwas(Arc::new(query))
        }
        interactions @ TrackSnapshotData::Interactions(_) => interactions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_model::{CopyNumberSegment, CopyNumberValueSemantics};

    fn contig(name: &str, length: u64, offset: u64) -> ProjectedContig {
        ProjectedContig {
            name: name.to_owned(),
            length,
            offset,
        }
    }

    fn signal(records: &[(u64, u64, f32)]) -> TrackSnapshotData {
        TrackSnapshotData::Quantitative(Arc::new(QuantitativeQuery {
            records: records
                .iter()
                .map(|&(start, end, value)| QuantitativeRecord { start, end, value })
                .collect(),
            ..QuantitativeQuery::default()
        }))
    }

    #[test]
    fn each_chromosomes_signal_is_moved_to_its_place_on_the_axis() {
        let merged = genome_snapshot(
            vec![
                (
                    contig("chr1", 300, 0),
                    signal(&[(0, 100, 1.0), (250, 400, 2.0)]),
                ),
                (contig("chr2", 200, 300), signal(&[(10, 20, 3.0)])),
            ],
            500,
            500,
        )
        .unwrap();
        let TrackSnapshotData::Quantitative(query) = merged else {
            panic!("signal stays signal");
        };
        let places = query
            .records
            .iter()
            .map(|record| (record.start, record.end, record.value))
            .collect::<Vec<_>>();
        // A record that runs past its chromosome's end stops at it.
        assert_eq!(places, [(0, 100, 1.0), (250, 300, 2.0), (310, 320, 3.0)]);
        assert_eq!(query.provenance.records_retained, 3);
    }

    #[test]
    fn dense_signal_is_averaged_into_windows() {
        // 100,000 one-base records of value 4 and then 100,000 of value 8.
        let records = (0..200_000_u64)
            .map(|base| (base, base + 1, if base < 100_000 { 4.0 } else { 8.0 }))
            .collect::<Vec<_>>();
        let merged = genome_snapshot(
            vec![(contig("chr1", 200_000, 0), signal(&records))],
            200_000,
            200_000,
        );
        let Some(TrackSnapshotData::Quantitative(query)) = merged else {
            panic!("signal stays signal");
        };
        assert!(query.records.len() <= GENOME_QUANTITATIVE_WINDOWS);
        assert!((query.records[0].value - 4.0).abs() < 1e-4);
        assert!((query.records.last().unwrap().value - 8.0).abs() < 1e-4);
        assert_eq!(query.records.last().unwrap().end, 200_000);
    }

    #[test]
    fn samples_of_every_chromosome_become_one_list() {
        let cohort = |samples: &[&str], segments: &[(usize, u64, u64, f32)]| {
            TrackSnapshotData::CopyNumber(Arc::new(CopyNumberQuery {
                samples: samples.iter().map(|sample| (*sample).to_owned()).collect(),
                segments: segments
                    .iter()
                    .map(|&(sample_index, start, end, value)| CopyNumberSegment {
                        sample_index,
                        start,
                        end,
                        marker_count: None,
                        value,
                    })
                    .collect(),
                sample_sort_values: vec![None; samples.len()],
                inferred_value_semantics: CopyNumberValueSemantics::LogRatio,
                provenance: rgv_model::CopyNumberQueryProvenance::default(),
            }))
        };
        // chr2 lists its samples in another order and has one chr1 does not.
        let merged = genome_snapshot(
            vec![
                (
                    contig("chr1", 100, 0),
                    cohort(&["A", "B"], &[(0, 0, 50, 1.0), (1, 0, 100, -1.0)]),
                ),
                (
                    contig("chr2", 100, 100),
                    cohort(&["B", "C"], &[(0, 0, 40, 0.5), (1, 10, 20, 2.0)]),
                ),
            ],
            200,
            200,
        );
        let Some(TrackSnapshotData::CopyNumber(query)) = merged else {
            panic!("copy number stays copy number");
        };
        assert_eq!(query.samples, ["A", "B", "C"]);
        let placed = query
            .segments
            .iter()
            .map(|segment| {
                (
                    query.samples[segment.sample_index].as_str(),
                    segment.start,
                    segment.end,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            placed,
            [
                ("A", 0, 50),
                ("B", 0, 100),
                ("B", 100, 140),
                ("C", 110, 120)
            ]
        );
        assert_eq!(query.sample_sort_values.len(), 3);
    }

    #[test]
    fn narrow_segments_of_a_sample_merge_within_a_window_and_wide_ones_stay() {
        let segment = |sample_index, start, end, value| CopyNumberSegment {
            sample_index,
            start,
            end,
            marker_count: Some(1),
            value,
        };
        // A span of 3,200 in 32 windows of 100: sample 0 has four 10-base segments in the
        // first window, one wide segment, and a narrow one far along; sample 1 has one.
        let merged = coalesced_segments(
            vec![
                segment(0, 0, 10, 1.0),
                segment(0, 10, 20, 1.0),
                segment(0, 20, 30, 3.0),
                segment(0, 30, 40, 3.0),
                segment(0, 100, 900, -1.0),
                segment(0, 2_000, 2_010, 5.0),
                segment(1, 5, 15, 7.0),
            ],
            2,
            3_200,
            128,
        );
        let seen = merged
            .iter()
            .map(|s| (s.sample_index, s.start, s.end, s.value, s.marker_count))
            .collect::<Vec<_>>();
        assert_eq!(
            seen,
            [
                (0, 0, 40, 2.0, Some(4)),
                (0, 100, 900, -1.0, Some(1)),
                (0, 2_000, 2_010, 5.0, Some(1)),
                (1, 5, 15, 7.0, Some(1)),
            ]
        );
    }

    #[test]
    fn a_chromosomes_associations_are_thinned_to_the_strongest_of_its_share() {
        let records = (0..5_000_u64)
            .map(|index| rgv_model::GwasRecord {
                contig: "1".to_owned(),
                position: index,
                identifier: format!("rs{index}"),
                p_value: 1.0,
                minus_log10_p: index as f32,
                fields: Vec::new(),
            })
            .collect::<Vec<_>>();
        let query = TrackSnapshotData::Gwas(Arc::new(GwasQuery {
            records,
            provenance: rgv_model::GwasQueryProvenance::default(),
        }));
        // A tiny share still keeps the floor of 1,024, and they are the strongest.
        let TrackSnapshotData::Gwas(thinned) = thinned_part(query.clone(), 0.000_1) else {
            panic!("associations stay associations");
        };
        assert_eq!(thinned.records.len(), 1_024);
        assert!(
            thinned
                .records
                .iter()
                .all(|record| record.minus_log10_p >= 3_976.0)
        );
        // A share with room for them all changes nothing.
        let TrackSnapshotData::Gwas(kept) = thinned_part(query, 0.5) else {
            panic!("associations stay associations");
        };
        assert_eq!(kept.records.len(), 5_000);
    }

    #[test]
    fn an_even_sample_keeps_the_shape_of_what_it_samples() {
        // Dense in the first tenth, sparse after: 900 records then 100.
        let records = (0..900_u64)
            .chain((0..100).map(|index| 900 + index * 81))
            .collect::<Vec<_>>();
        let sampled = evenly_sampled(records, 100);
        assert_eq!(sampled.len(), 100);
        let dense = sampled.iter().filter(|position| **position < 900).count();
        assert_eq!(dense, 90);
        assert_eq!(evenly_sampled(vec![1, 2, 3], 10), [1, 2, 3]);
    }

    #[test]
    fn nothing_queried_is_no_result() {
        assert!(genome_snapshot(Vec::new(), 100, 100).is_none());
    }
}
