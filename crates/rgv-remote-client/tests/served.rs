//! Served sources must answer exactly as the same file opened locally (ADR 0010, "Testing").
//!
//! A real `rgv-remote-server` runs in this process behind OS pipes, so everything between the
//! engine-facing source and the server's own local source is exercised: framing, compression,
//! postcard, multiplexing, stream credit, receipts and cancellation.

use std::{
    io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

use rgv_core::{ContigId, GenomicInterval};
use rgv_hts::{
    AlignmentError, AlignmentOpenOptions, AlignmentSource as _, CoverageEligibility,
    CoveragePyramidParameters, CoverageTileRequest, FastaReference,
    PositionedAlignmentStreamCheckpoint, ProductionAlignmentSource, QueryDetail, QueryOptions,
    RemoteError,
};
use rgv_remote_client::{Client, ConnectError, Connection, Connector, Link, Target, install};
use rgv_remote_server::{ServerConfig, serve};

const CONTIG_LENGTH: u64 = 100_000;
const VERSION: &str = "test-version";

/// Runs a server on a thread, connected by two pipes.
struct InProcess;

impl Connector for InProcess {
    fn connect(&self, _target: &Target) -> io::Result<Link> {
        let (client_reader, server_writer) = io::pipe()?;
        let (server_reader, client_writer) = io::pipe()?;
        thread::spawn(move || {
            let _ = serve(
                server_reader,
                server_writer,
                ServerConfig {
                    rgv_version: VERSION.to_owned(),
                    build: "test".to_owned(),
                    threads: 2,
                },
            );
        });
        Ok(Link {
            reader: Box::new(client_reader),
            writer: Box::new(client_writer),
            child: None,
            diagnostics: Arc::default(),
        })
    }
}

/// The fixture directory and the client, set up once for every test in this binary.
fn fixture() -> &'static Path {
    static FIXTURE: OnceLock<PathBuf> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        install(&Client::new(Arc::new(InProcess), VERSION));
        let directory = std::env::temp_dir().join(format!("rgv-served-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        write_bam(&directory.join("reads.bam"));
        write_fasta(&directory.join("reference.fa"));
        directory
    })
}

fn served(path: &Path) -> String {
    format!("rgv+ssh://test-host{}", path.display())
}

/// Paired 150 bp reads, every fifth one spliced, each with three auxiliary fields.
fn write_bam(path: &Path) {
    use rust_htslib::bam::{
        self, Format, Header, Record, Writer,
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
    header.push_record(HeaderRecord::new(b"RG").push_tag(b"ID", "sample-a"));
    let mut writer = Writer::from_path(path, &header, Format::Bam).unwrap();
    let bases = b"ACGTTGCA".repeat(19)[..150].to_vec();
    let qualities = (0..150_u8).map(|index| 20 + index % 20).collect::<Vec<_>>();
    for index in 0..2_000_i64 {
        let cigar = if index % 5 == 0 {
            vec![Cigar::Match(75), Cigar::RefSkip(500), Cigar::Match(75)]
        } else {
            vec![
                Cigar::SoftClip(5),
                Cigar::Match(140),
                Cigar::Del(2),
                Cigar::Match(5),
            ]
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
        record.set_mapq(u8::try_from(index % 61).unwrap());
        record.set_mtid(0);
        record.set_mpos(index * 37 + 250);
        record.set_insert_size(400);
        let mut flags = 0x1 | 0x2 | 0x20 | 0x40;
        if index % 7 == 0 {
            flags |= 0x400;
        }
        record.set_flags(flags);
        record.push_aux(b"NM", Aux::I32(2)).unwrap();
        record.push_aux(b"RG", Aux::String("sample-a")).unwrap();
        record.push_aux(b"de", Aux::Float(0.01)).unwrap();
        writer.write(&record).unwrap();
    }
    drop(writer);
    let index = PathBuf::from(format!("{}.bai", path.display()));
    bam::index::build(path, Some(&index), bam::index::Type::Bai, 1).unwrap();
}

fn write_fasta(path: &Path) {
    let sequence = (0..CONTIG_LENGTH)
        .map(|index| b"ACGTNacgt"[usize::try_from(index * 7 % 9).unwrap()])
        .collect::<Vec<_>>();
    let mut text = b">chr1 test\n".to_vec();
    for line in sequence.chunks(60) {
        text.extend_from_slice(line);
        text.push(b'\n');
    }
    std::fs::write(path, text).unwrap();
    std::fs::write(
        format!("{}.fai", path.display()),
        format!("chr1\t{CONTIG_LENGTH}\t11\t60\t61\n"),
    )
    .unwrap();
}

fn open_pair() -> (ProductionAlignmentSource, ProductionAlignmentSource) {
    let path = fixture().join("reads.bam");
    let options = AlignmentOpenOptions::default();
    let local = ProductionAlignmentSource::open(&path, &options).unwrap();
    let served = ProductionAlignmentSource::open(served(&path), &options).unwrap();
    assert!(served.is_remote());
    (local, served)
}

fn interval(start: u64, end: u64) -> GenomicInterval {
    GenomicInterval::new(ContigId::new(0), start, end).unwrap()
}

#[test]
fn opening_reports_the_same_file() {
    let (local, served) = open_pair();
    assert_eq!(served.header_metadata(), local.header_metadata());
    assert_eq!(served.reference_dictionary(), local.reference_dictionary());
    assert_eq!(served.index_overview(), local.index_overview());
    assert_eq!(
        served.normalization_mapped_records(),
        local.normalization_mapped_records()
    );
    assert_eq!(served.is_cram(), local.is_cram());
    // The same path on a server is a different source from the local file.
    assert!(served.source_stamp().is_some());
    assert_ne!(served.source_stamp(), local.source_stamp());
}

#[test]
fn queries_match_the_local_source() {
    let (mut local, mut served) = open_pair();
    let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    for (options, start, end) in [
        (QueryOptions::default(), 0, 5_000),
        (
            QueryOptions {
                detail: QueryDetail::Full,
                collect_alleles: true,
                ..QueryOptions::default()
            },
            20_000,
            31_000,
        ),
        (
            QueryOptions {
                detail: QueryDetail::Sequence,
                max_records: NonZeroUsize::new(50).unwrap(),
                ..QueryOptions::default()
            },
            0,
            CONTIG_LENGTH,
        ),
    ] {
        let expected = local
            .query_with_cancellation(interval(start, end), options.clone(), &never)
            .unwrap();
        let actual = served
            .query_with_cancellation(interval(start, end), options, &never)
            .unwrap();
        assert_eq!(actual, expected);
        for index in 0..expected.batch.len() {
            assert_eq!(
                actual.batch.source_position(index),
                expected.batch.source_position(index)
            );
        }
    }
    assert!(served.remote_io_stats().unwrap().requests >= 3);
}

#[test]
fn coverage_tiles_match_the_local_source() {
    let (mut local, mut served) = open_pair();
    let parameters = CoveragePyramidParameters::DEFAULT;
    let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    for level in [0, 1, 2] {
        let request = CoverageTileRequest {
            parameters,
            contig: ContigId::new(0),
            level,
            tiles: parameters.tile_range(level, 0, CONTIG_LENGTH, CONTIG_LENGTH),
            eligibility: CoverageEligibility::default(),
        };
        let expected = local.coverage_tiles(&request, None, &never).unwrap();
        let actual = served.coverage_tiles(&request, None, &never).unwrap();
        assert_eq!(actual, expected, "level {level}");
    }
}

fn stream_all(
    source: &mut ProductionAlignmentSource,
    target: GenomicInterval,
    options: &QueryOptions,
    skip: Vec<rgv_hts::PositionedChunkReceipt>,
) -> (
    usize,
    Vec<PositionedAlignmentStreamCheckpoint>,
    Vec<rgv_hts::PositionedChunkReceipt>,
) {
    let skipped = source
        .begin_positioned_stream_resuming(target, target, options.clone(), skip)
        .unwrap();
    let mut checkpoints = Vec::new();
    let mut receipts = Vec::new();
    loop {
        let checkpoint = source.next_positioned_stream_checkpoint(&|| true).unwrap();
        let done = !matches!(checkpoint, PositionedAlignmentStreamCheckpoint::Block(_));
        if !done && let Some(receipt) = source.take_positioned_chunk_receipt() {
            receipts.push(receipt);
        }
        checkpoints.push(checkpoint);
        if done {
            return (skipped, checkpoints, receipts);
        }
    }
}

#[test]
fn positioned_streams_and_resumes_match_the_local_source() {
    let (mut local, mut served) = open_pair();
    let options = QueryOptions {
        detail: QueryDetail::Full,
        max_records: NonZeroUsize::new(100_000).unwrap(),
        ..QueryOptions::default()
    };
    let first = interval(10_000, 40_000);
    let (_, expected, local_receipts) = stream_all(&mut local, first, &options, Vec::new());
    let (_, actual, served_receipts) = stream_all(&mut served, first, &options, Vec::new());
    assert!(expected.len() > 3, "the fixture spans several blocks");
    assert_eq!(actual, expected);
    assert_eq!(served_receipts.len(), local_receipts.len());
    for (served, local) in served_receipts.iter().zip(&local_receipts) {
        assert_eq!(served.compressed_offset(), local.compressed_offset());
        assert!(served.served_token().is_some());
        for target in [interval(12_000, 30_000), interval(0, 50_000)] {
            assert_eq!(
                served.can_resume(target, &options),
                local.can_resume(target, &options)
            );
        }
    }

    // Resuming over an overlapping target skips the same chunks and yields the same rest.
    let second = interval(20_000, 60_000);
    let (local_skipped, expected, _) = stream_all(&mut local, second, &options, local_receipts);
    let (served_skipped, actual, _) = stream_all(&mut served, second, &options, served_receipts);
    assert!(local_skipped > 0);
    assert_eq!(served_skipped, local_skipped);
    assert_eq!(actual, expected);
}

#[test]
fn a_cancelled_query_returns_promptly() {
    let (_, mut served) = open_pair();
    let started = Instant::now();
    let cancelled: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    let result = served.query_with_cancellation(
        interval(0, CONTIG_LENGTH),
        QueryOptions {
            detail: QueryDetail::Full,
            ..QueryOptions::default()
        },
        &cancelled,
    );
    // Either the answer won the race or the cancellation did; never a hang.
    if let Err(error) = result {
        assert!(matches!(
            error,
            AlignmentError::Remote(RemoteError::Cancelled)
        ));
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    // The source still works afterwards.
    let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    served
        .query_with_cancellation(interval(0, 1_000), QueryOptions::default(), &never)
        .unwrap();
}

#[test]
fn references_match_the_local_file() {
    let path = fixture().join("reference.fa");
    let local = FastaReference::open(&path).unwrap();
    let served = FastaReference::open(served(&path)).unwrap();
    assert_eq!(served.reference_dictionary(), local.reference_dictionary());
    for (start, end) in [(0, 10), (59, 61), (12_345, 23_456), (99_990, 100_000)] {
        assert_eq!(
            served.fetch(interval(start, end)).unwrap(),
            local.fetch(interval(start, end)).unwrap()
        );
    }
    assert_eq!(
        served.fetch_slice_by_name("chr1", interval(5, 9)).unwrap(),
        local.fetch_slice_by_name("chr1", interval(5, 9)).unwrap()
    );
    assert!(served.remote_io_stats().unwrap().requests > 0);
}

#[test]
fn missing_files_and_wrong_versions_are_reported() {
    let missing = fixture().join("missing.bam");
    let error = ProductionAlignmentSource::open(served(&missing), &AlignmentOpenOptions::default())
        .err()
        .expect("a missing file cannot be opened");
    assert!(
        matches!(&error, AlignmentError::Io(io) if io.kind() == io::ErrorKind::NotFound),
        "{error}"
    );

    let target = Target {
        user: None,
        host: "test-host".to_owned(),
        port: None,
    };
    let refused = Connection::open(&target, &InProcess, "some-other-version")
        .err()
        .expect("a different version is refused");
    assert!(matches!(refused, ConnectError::Refused(_)));
    assert!(refused.to_string().contains(VERSION), "{refused}");
}
