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

/// Joins the results of one track for each chromosome of the genome axis into one result on
/// the axis, within the budget of its kind. `None` when there were no results at all.
#[must_use]
pub fn genome_snapshot(
    parts: Vec<(ProjectedContig, TrackSnapshotData)>,
    total_length: u64,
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
    Some(bounded(merged, total_length))
}

/// Brings a genome-wide result within the budget of its kind.
fn bounded(data: TrackSnapshotData, total_length: u64) -> TrackSnapshotData {
    match data {
        TrackSnapshotData::Features(mut records) => {
            if records.len() > GENOME_FEATURE_RECORDS {
                // The longest are what can be seen at this scale.
                records.sort_by_key(|record| std::cmp::Reverse(record.end - record.start));
                records.truncate(GENOME_FEATURE_RECORDS);
            }
            records.sort_by_key(|record| (record.start, record.end));
            TrackSnapshotData::Features(records)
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
    fn nothing_queried_is_no_result() {
        assert!(genome_snapshot(Vec::new(), 100).is_none());
    }
}
