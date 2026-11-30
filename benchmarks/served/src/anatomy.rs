//! Where the bytes of served reads go (FEATURE_PLAN 4.4): reads of one locus are fetched from a
//! real server, then re-encoded here as the protocol encodes them (postcard, then zstd at the
//! link's level, as one stream) with one part removed or replaced at a time. The difference to
//! the full encoding is that part's share of the compressed wire.

use std::{num::NonZeroUsize, path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result};
use rgv_core::GenomicInterval;
use rgv_hts::{
    AlignmentOpenOptions, AlignmentRecord, AlignmentSource as _, CigarOpKind, FastaReference,
    ProductionAlignmentSource, QueryDetail, QueryOptions, SequenceData,
};
use rgv_remote_client::{Client, ServedAlignmentSource, ServedLocation};

const LINK_LEVEL: i32 = 3;

fn compressed(records: &[AlignmentRecord]) -> Result<usize> {
    let mut payload = Vec::new();
    for record in records {
        payload.extend(postcard::to_stdvec(record)?);
    }
    Ok(zstd::bulk::compress(&payload, LINK_LEVEL)?.len())
}

/// Bases equal to the reference at their aligned position become `=`, as CRAM stores them.
fn against_reference(record: &mut AlignmentRecord, reference: &[u8], offset: u64) {
    let SequenceData::Present { bases, .. } = &mut record.sequence else {
        return;
    };
    let (mut read, mut position) = (0_usize, record.start);
    for op in &record.cigar {
        let length = op.len as usize;
        match op.kind {
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                for step in 0..length {
                    let at = (position + step as u64).checked_sub(offset);
                    if let (Some(at), Some(base)) = (at, bases.get_mut(read + step))
                        && reference
                            .get(at as usize)
                            .is_some_and(|expected| expected.eq_ignore_ascii_case(base))
                    {
                        *base = b'=';
                    }
                }
                read += length;
                position += length as u64;
            }
            CigarOpKind::Insertion | CigarOpKind::SoftClip => read += length,
            CigarOpKind::Deletion | CigarOpKind::ReferenceSkip => position += length as u64,
            _ => {}
        }
    }
}

/// Illumina's eight-level quality binning (lossy), for comparison only.
fn binned(quality: u8) -> u8 {
    match quality {
        0..=1 => quality,
        2..=9 => 6,
        10..=19 => 15,
        20..=24 => 22,
        25..=29 => 27,
        30..=34 => 33,
        35..=39 => 37,
        _ => 40,
    }
}

pub fn run(
    client: &Arc<Client>,
    location: &str,
    reference: &str,
    contig: &str,
    start: u64,
    end: u64,
) -> Result<()> {
    // The served reference is opened through the registered openers.
    rgv_remote_client::install(client);
    let options = AlignmentOpenOptions {
        reference_path: Some(PathBuf::from(reference)),
        ..AlignmentOpenOptions::default()
    };
    let mut source = ProductionAlignmentSource::Served(Box::new(ServedAlignmentSource::open(
        Arc::clone(client),
        &ServedLocation::parse(location)?,
        &options,
    )?));
    let contig_id = source
        .reference_dictionary()
        .id_by_name(contig)
        .with_context(|| format!("no contig {contig}"))?;
    let interval = GenomicInterval::new(contig_id, start, end)?;
    let query = source.query(
        interval,
        QueryOptions {
            detail: QueryDetail::Full,
            max_records: NonZeroUsize::new(1_000_000).expect("non-zero"),
            ..QueryOptions::default()
        },
        &|| true,
    )?;
    let records = (0..query.batch.len())
        .map(|index| query.batch.materialize_record(index))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let fasta = FastaReference::open(reference)?;
    let lowest = records
        .iter()
        .map(|record| record.start)
        .min()
        .unwrap_or(start);
    let highest = records.iter().map(|record| record.end).max().unwrap_or(end);
    let slice = fasta
        .fetch_slice_by_name(
            contig,
            GenomicInterval::new(contig_id, lowest, highest.max(lowest + 1))?,
        )?
        .context("the reference has no such contig")?;
    let count = records.len().max(1);
    let full = compressed(&records)?;
    let per_read = |bytes: usize| bytes as f64 / count as f64;
    println!("{} reads of {contig}:{}-{end}", records.len(), start + 1);
    println!("{:<44}{:>12}{:>14}", "encoding", "bytes/read", "saving");
    let report = |label: &str, bytes: usize| {
        println!(
            "{label:<44}{:>12.1}{:>13.0}%",
            per_read(bytes),
            100.0 * (1.0 - bytes as f64 / full as f64)
        );
    };
    report("as sent (lean reads)", full);
    let variant = |change: &dyn Fn(&mut AlignmentRecord)| -> Result<usize> {
        let mut changed = records.clone();
        for record in &mut changed {
            change(record);
        }
        compressed(&changed)
    };
    report(
        "without bases",
        variant(&|record| {
            if let SequenceData::Present { bases, .. } = &mut record.sequence {
                bases.clear();
            }
        })?,
    );
    report(
        "without qualities",
        variant(&|record| {
            if let SequenceData::Present { qualities, .. } = &mut record.sequence {
                *qualities = None;
            }
        })?,
    );
    report(
        "without names",
        variant(&|record| record.read_name.clear())?,
    );
    report(
        "without tags",
        variant(&|record| record.auxiliary_fields.clear())?,
    );
    report(
        "bases as differences from the reference",
        variant(&|record| against_reference(record, &slice.bases, slice.interval.start()))?,
    );
    report(
        "  ... and qualities binned to 8 levels (lossy)",
        variant(&|record| {
            against_reference(record, &slice.bases, slice.interval.start());
            if let SequenceData::Present {
                qualities: Some(qualities),
                ..
            } = &mut record.sequence
            {
                for quality in qualities {
                    *quality = binned(*quality);
                }
            }
        })?,
    );
    Ok(())
}

/// Times exact coverage of a whole contig as the coverage engine asks for it: one 4 Mb tile
/// (pyramid level 4) per request, in order.
pub fn coverage(
    client: &Arc<Client>,
    location: &str,
    reference: Option<&str>,
    contig: &str,
) -> Result<()> {
    use rgv_hts::{
        CoverageEligibility, CoveragePyramidParameters, CoverageTileOutcome, CoverageTileRequest,
    };
    let options = AlignmentOpenOptions {
        reference_path: reference.map(PathBuf::from),
        ..AlignmentOpenOptions::default()
    };
    let source = ServedAlignmentSource::open(
        Arc::clone(client),
        &ServedLocation::parse(location)?,
        &options,
    )?;
    let mut source = ProductionAlignmentSource::Served(Box::new(source));
    let contig_id = source
        .reference_dictionary()
        .id_by_name(contig)
        .with_context(|| format!("no contig {contig}"))?;
    let length = source
        .reference_dictionary()
        .get(contig_id)
        .map(|entry| entry.length())
        .context("no contig length")?;
    let parameters = CoveragePyramidParameters::DEFAULT;
    let level = 4;
    let tiles = parameters.tile_range(level, 0, length, length);
    let never: rgv_hts::RemoteCancellation = Arc::new(|| true);
    let started = std::time::Instant::now();
    let mut records = 0;
    for index in tiles.clone() {
        let request = CoverageTileRequest {
            parameters,
            contig: contig_id,
            level,
            tiles: index..index + 1,
            eligibility: CoverageEligibility::default(),
        };
        if let CoverageTileOutcome::Complete(production) =
            source.coverage_tiles(&request, None, &never)?
        {
            records += production.records_eligible;
        }
    }
    println!(
        "{contig} ({} Mb, {} tiles of 4 Mb): exact coverage in {:.1} s, {records} reads counted",
        length / 1_000_000,
        tiles.end - tiles.start,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
