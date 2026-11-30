//! Postcard round trips of the types `rgv-serve` sends over the wire (ADR 0010), taken from a
//! real local BAM so every value is one a backend actually produces.

use std::{fmt::Debug, num::NonZeroUsize, path::Path};

use rgv_core::{ContigId, GenomicInterval};
use rust_htslib::bam;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    AlignmentBackendPreference, AlignmentOpenOptions, AlignmentSource as _, CoverageEligibility,
    CoveragePyramidParameters, CoverageTileOutcome, CoverageTileRequest, LocalAlignmentSource,
    PositionedAlignmentStreamCheckpoint, QueryDetail, QueryOptions, RemoteIoStats,
    RemoteTransferBudget, SequenceData,
};

const CONTIG_LENGTH: u64 = 100_000;

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) -> T {
    let bytes = postcard::to_stdvec(value).expect("encodes");
    let decoded: T = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(&decoded, value);
    decoded
}

/// Paired 150 bp reads, every fifth one spliced, each carrying three auxiliary fields.
fn write_fixture(path: &Path) {
    use rust_htslib::bam::{
        Format, Header, Record, Writer,
        header::HeaderRecord,
        record::{Aux, Cigar, CigarString},
    };

    let mut header = Header::new();
    header.push_record(
        HeaderRecord::new(b"HD")
            .push_tag(b"VN", "1.6")
            .push_tag(b"SO", "coordinate"),
    );
    header.push_record(
        HeaderRecord::new(b"SQ")
            .push_tag(b"SN", "chr1")
            .push_tag(b"LN", CONTIG_LENGTH),
    );
    let mut writer = Writer::from_path(path, &header, Format::Bam).unwrap();
    let bases = b"ACGT".repeat(38)[..150].to_vec();
    let qualities = (0..150)
        .map(|index| 20 + (index % 20) as u8)
        .collect::<Vec<_>>();
    for index in 0..600_i64 {
        let cigar = if index % 5 == 0 {
            vec![Cigar::Match(75), Cigar::RefSkip(500), Cigar::Match(75)]
        } else {
            vec![Cigar::Match(150)]
        };
        let mut record = Record::new();
        record.set(
            format!("read-{index:05}").as_bytes(),
            Some(&CigarString(cigar)),
            &bases,
            &qualities,
        );
        record.set_tid(0);
        record.set_pos(index * 37);
        record.set_mapq(60);
        record.set_mtid(0);
        record.set_mpos(index * 37 + 250);
        record.set_insert_size(400);
        record.set_flags(0x1 | 0x2 | 0x20 | 0x40);
        record.push_aux(b"NM", Aux::I32(2)).unwrap();
        record.push_aux(b"XS", Aux::Char(b'+')).unwrap();
        record.push_aux(b"de", Aux::Float(0.01)).unwrap();
        writer.write(&record).unwrap();
    }
    drop(writer);
    let index = std::path::PathBuf::from(format!("{}.bai", path.display()));
    bam::index::build(path, Some(&index), bam::index::Type::Bai, 1).unwrap();
}

fn open_fixture(directory: &Path) -> LocalAlignmentSource {
    let path = directory.join("wire.bam");
    write_fixture(&path);
    LocalAlignmentSource::open(&path, &AlignmentOpenOptions::default()).unwrap()
}

#[test]
fn query_results_round_trip() {
    let directory = tempfile::tempdir().unwrap();
    let mut source = open_fixture(directory.path());
    let options = QueryOptions {
        detail: QueryDetail::Full,
        collect_alleles: true,
        ..QueryOptions::default()
    };
    let interval = GenomicInterval::new(ContigId::new(0), 0, 10_000).unwrap();
    let query = source.query(interval, options.clone(), &|| true).unwrap();
    assert!(query.pileup.bins.iter().any(|bin| bin.alleles.a > 0));
    assert!(!query.junctions.junctions.is_empty());
    round_trip(&options);
    round_trip(&query.pileup);
    round_trip(&query.junctions);
    round_trip(&query.pairs);
    round_trip(&query.stats);
    round_trip(&*query.header);
    round_trip(&query.batch.materialize_record(0).unwrap());
}

#[test]
fn positioned_stream_checkpoints_round_trip() {
    let directory = tempfile::tempdir().unwrap();
    let mut source = open_fixture(directory.path());
    let interval = GenomicInterval::new(ContigId::new(0), 0, CONTIG_LENGTH).unwrap();
    let options = QueryOptions {
        detail: QueryDetail::Full,
        max_records: NonZeroUsize::new(10_000).unwrap(),
        ..QueryOptions::default()
    };
    source.begin_positioned_stream(interval, options).unwrap();
    let mut blocks = 0;
    loop {
        let checkpoint = source.next_positioned_stream_checkpoint(&|| true).unwrap();
        round_trip(&checkpoint);
        match checkpoint {
            PositionedAlignmentStreamCheckpoint::Block(block) => {
                let record = &block.records[0].record;
                assert!(matches!(
                    &record.sequence,
                    SequenceData::Present { bases, qualities: Some(_) } if bases.len() == 150
                ));
                assert_eq!(record.auxiliary_fields.len(), 3);
                round_trip(&block);
                blocks += 1;
            }
            PositionedAlignmentStreamCheckpoint::Complete(completion) => {
                assert_eq!(completion.stats.records_emitted, 600);
                round_trip(&completion);
                break;
            }
            PositionedAlignmentStreamCheckpoint::Cancelled(_) => {
                panic!("an uncancelled positioned stream was cancelled")
            }
        }
    }
    assert!(blocks > 1, "the fixture spans several BGZF blocks");
}

#[test]
fn coverage_requests_and_outcomes_round_trip() {
    let directory = tempfile::tempdir().unwrap();
    let mut source = open_fixture(directory.path());
    let parameters = CoveragePyramidParameters::DEFAULT;
    let request = CoverageTileRequest {
        parameters,
        contig: ContigId::new(0),
        level: 1,
        tiles: parameters.tile_range(1, 0, CONTIG_LENGTH, CONTIG_LENGTH),
        eligibility: CoverageEligibility::default(),
    };
    round_trip(&request);
    let outcome = source.coverage_tiles(&request, &|| true).unwrap();
    let CoverageTileOutcome::Complete(production) = &outcome else {
        panic!("an uncancelled coverage request was cancelled")
    };
    assert!(!production.tiles.is_empty());
    assert!(
        production
            .tiles
            .iter()
            .any(|tile| tile.bins().iter().any(|bin| bin.depth_sum > 0))
    );
    round_trip(&outcome);
    round_trip(&CoverageTileOutcome::Cancelled);
}

#[test]
fn index_overview_and_small_values_round_trip() {
    let directory = tempfile::tempdir().unwrap();
    let source = open_fixture(directory.path());
    let overview = source.index_overview().expect("the fixture has a BAI");
    assert!(
        overview
            .contig_bins(ContigId::new(0))
            .is_some_and(|bins| bins.iter().any(|density| *density > 0))
    );
    round_trip(overview);
    round_trip(&AlignmentBackendPreference::Noodles);
    round_trip(&RemoteIoStats {
        requests: 12,
        response_bytes: 1 << 33,
        cache_hits: 4,
        cache_misses: 8,
        evictions: 1,
        retries: 2,
        cancellations: 1,
    });
    round_trip(&RemoteTransferBudget {
        maximum_requests: 64,
        maximum_response_bytes: 256 << 20,
    });
}
