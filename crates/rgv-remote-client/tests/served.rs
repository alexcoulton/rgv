//! Served sources must answer exactly as the same file opened locally (ADR 0010, "Testing").
//!
//! A real `rgv-remote-server` runs in this process behind OS pipes, so everything between the
//! engine-facing source and the server's own local source is exercised: framing, compression,
//! postcard, multiplexing, stream credit, receipts and cancellation.
//!
//! Unix only: a served location names an absolute POSIX path on the server (`rgv-serve` runs on
//! Linux), and the in-process server here serves this machine's temporary files by their paths.
#![cfg(unix)]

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
        // Served reads are lean: full detail arrives as sequence detail with the tags RGV
        // draws from, the rest fetched per read on demand.
        let expected = local
            .query_with_cancellation(
                interval(start, end),
                rgv_remote_client::lean_query_options(options.clone()),
                &never,
            )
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
    let lean = rgv_remote_client::lean_query_options(options.clone());
    let (_, expected, local_receipts) = stream_all(&mut local, first, &lean, Vec::new());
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
    let (local_skipped, expected, _) = stream_all(&mut local, second, &lean, local_receipts);
    let (served_skipped, actual, _) = stream_all(&mut served, second, &options, served_receipts);
    assert!(local_skipped > 0);
    assert_eq!(served_skipped, local_skipped);
    assert_eq!(actual, expected);
}

#[test]
fn lean_reads_drop_other_tags_and_details_bring_them_back() {
    let path = fixture().join("reads.bam");
    let options = rgv_hts::AlignmentOpenOptions::default();
    let mut local = ProductionAlignmentSource::open(&path, &options).unwrap();
    let client = Client::new(Arc::new(InProcess), VERSION);
    let location = rgv_remote_client::ServedLocation::parse(&served(&path)).unwrap();
    let mut served =
        rgv_remote_client::ServedAlignmentSource::open(client, &location, &options).unwrap();
    let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    let full = QueryOptions {
        detail: QueryDetail::Full,
        ..QueryOptions::default()
    };
    let window = interval(30_000, 31_000);
    let complete = local
        .query_with_cancellation(window, full.clone(), &never)
        .unwrap();
    let lean = rgv_hts::ServedAlignmentBackend::query(&mut served, window, full, &|| true).unwrap();
    assert_eq!(lean.batch.len(), complete.batch.len());
    for index in 0..complete.batch.len() {
        let complete_record = complete.batch.materialize_record(index).unwrap();
        let lean_record = lean.batch.materialize_record(index).unwrap();
        let tags = |record: &rgv_hts::AlignmentRecord| {
            record
                .auxiliary_fields
                .iter()
                .map(|field| field.tag)
                .collect::<Vec<_>>()
        };
        // NM and RG are kept for drawing; the float tag `de` stays on the server.
        assert_eq!(tags(&complete_record), [*b"NM", *b"RG", *b"de"]);
        assert_eq!(tags(&lean_record), [*b"NM", *b"RG"]);
        assert_eq!(lean_record.sequence, complete_record.sequence);
        // Asking for the read's details returns the complete record, found by its position.
        let details = served
            .record_details(
                interval(lean_record.start, lean_record.start + 1),
                lean.batch.source_position(index),
                &lean_record,
            )
            .unwrap()
            .expect("the read is found");
        assert_eq!(details, complete_record);
    }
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

/// A little-endian version-0 2bit file of `sequences`: lower-case bases become soft-mask runs
/// and `N`s unknown-base runs, as UCSC's `faToTwoBit` writes them.
fn encode_two_bit(sequences: &[(&str, &str)]) -> Vec<u8> {
    let word = |value: usize| (value as u32).to_le_bytes();
    let runs = |sequence: &[u8], member: fn(&u8) -> bool| {
        let mut runs = Vec::<(usize, usize)>::new();
        for (index, base) in sequence.iter().enumerate() {
            if member(base) {
                match runs.last_mut() {
                    Some((start, size)) if *start + *size == index => *size += 1,
                    _ => runs.push((index, 1)),
                }
            }
        }
        runs
    };
    let records = sequences
        .iter()
        .map(|(_, sequence)| {
            let bytes = sequence.as_bytes();
            let mut record = word(bytes.len()).to_vec();
            for table in [
                runs(bytes, |base| base.eq_ignore_ascii_case(&b'N')),
                runs(bytes, u8::is_ascii_lowercase),
            ] {
                record.extend(word(table.len()));
                record.extend(table.iter().flat_map(|(start, _)| word(*start)));
                record.extend(table.iter().flat_map(|(_, size)| word(*size)));
            }
            record.extend(word(0));
            for chunk in bytes.chunks(4) {
                let mut packed = 0_u8;
                for (slot, base) in chunk.iter().enumerate() {
                    let code = match base.to_ascii_uppercase() {
                        b'C' => 1,
                        b'A' => 2,
                        b'G' => 3,
                        _ => 0,
                    };
                    packed |= code << (6 - 2 * slot);
                }
                record.push(packed);
            }
            record
        })
        .collect::<Vec<_>>();
    let mut file = Vec::new();
    file.extend(0x1A41_2743_u32.to_le_bytes());
    file.extend(word(0));
    file.extend(word(sequences.len()));
    file.extend(word(0));
    let mut offset = 16
        + sequences
            .iter()
            .map(|(name, _)| 1 + name.len() + 4)
            .sum::<usize>();
    for ((name, _), record) in sequences.iter().zip(&records) {
        file.push(name.len() as u8);
        file.extend(name.as_bytes());
        file.extend(word(offset));
        offset += record.len();
    }
    file.extend(records.into_iter().flatten());
    file
}

#[test]
fn a_served_two_bit_reports_its_soft_masking() {
    // The viewer's soft-masking toggle only chooses whether masked bases are drawn; for a
    // served 2bit the bases must therefore arrive with their case, with no client option.
    const SEQUENCE: &str = "ACGTacgtNNacGTTTGACCAgattacaGATTACA";
    let path = fixture().join("masked.2bit");
    std::fs::write(
        &path,
        encode_two_bit(&[("chr1", SEQUENCE), ("chr2", "ggCC")]),
    )
    .unwrap();
    let whole = |reference: &FastaReference| {
        reference
            .fetch_slice_by_name("chr1", interval(0, SEQUENCE.len() as u64))
            .unwrap()
            .unwrap()
            .bases
    };

    let served = FastaReference::open(served(&path)).unwrap();
    assert_eq!(whole(&served), SEQUENCE.as_bytes());

    // It matches a local open that asks for masking, and differs from the local default,
    // which reads no mask tables and returns upper case throughout.
    let masked = FastaReference::open_with_options(
        &path,
        &rgv_hts::FastaOpenOptions {
            two_bit_soft_masking: true,
            ..rgv_hts::FastaOpenOptions::default()
        },
    )
    .unwrap();
    assert_eq!(whole(&served), whole(&masked));
    assert_eq!(served.reference_dictionary(), masked.reference_dictionary());
    let unmasked = FastaReference::open(&path).unwrap();
    assert_eq!(whole(&unmasked), SEQUENCE.to_ascii_uppercase().as_bytes());

    // A slice inside a masked run keeps its case too.
    assert_eq!(
        served
            .fetch_slice_by_name("chr1", interval(4, 8))
            .unwrap()
            .unwrap()
            .bases,
        b"acgt"
    );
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

mod tracks {
    //! Served annotation tracks answer exactly as the same file opened locally (phase 3).

    use super::*;
    use rgv_core::TrackId;
    use rgv_engine::{
        TrackOpenCache, TrackQueryOptions, TrackReader, TrackSearchQuery, TrackSpec, TrackSpecKind,
        open_local_track_reader,
    };
    use rgv_remote_client::ServedTrack;

    fn write(name: &str, text: &str) -> PathBuf {
        let path = fixture().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn pair(path: &Path, kind: TrackSpecKind) -> (Box<dyn TrackReader>, ServedTrack) {
        let local = TrackSpec {
            id: TrackId::new(1),
            name: "local".to_owned(),
            path: path.to_path_buf(),
            kind,
            index_url: None,
        };
        let remote = TrackSpec {
            path: PathBuf::from(served(path)),
            ..local.clone()
        };
        let client = Client::new(Arc::new(InProcess), VERSION);
        (
            open_local_track_reader(&local, &mut TrackOpenCache::default()).unwrap(),
            ServedTrack::open(client, &remote).unwrap(),
        )
    }

    fn assert_same_queries(
        local: &mut dyn TrackReader,
        served: &mut dyn TrackReader,
        windows: &[(u64, u64)],
    ) {
        let options = TrackQueryOptions::default();
        for &(start, end) in windows {
            assert_eq!(
                served.query("chr1", start, end, &options),
                local.query("chr1", start, end, &options),
                "chr1:{start}-{end}"
            );
        }
        assert_eq!(served.diagnostics(), local.diagnostics());
        assert_eq!(served.channels(), local.channels());
    }

    #[test]
    fn feature_tracks_match_the_local_file() {
        let bed = write(
            "genes.bed",
            "chr1\t100\t500\tGENEA\t0\t+\nchr1\t2000\t2600\tGENEB\t5\t-\nnot a line\nchr1\t9000\t9100\tGENEC\t0\t+\n",
        );
        let (mut local, mut served) = pair(&bed, TrackSpecKind::Bed);
        assert_same_queries(
            local.as_mut(),
            &mut served,
            &[(0, 1_000), (0, 10_000), (5_000, 6_000)],
        );
        let search = TrackSearchQuery {
            query: "GENEB".to_owned(),
            normalized: "geneb".to_owned(),
            limit: 10,
            include_variant_ids: false,
        };
        assert_eq!(served.search(&search), local.search(&search));
        assert!(served.search(&search).unwrap().is_some());
        for (position, forward) in [(600, true), (2_700, false), (9_500, true)] {
            assert_eq!(
                served.adjacent_feature("chr1", position, forward),
                local.adjacent_feature("chr1", position, forward)
            );
        }
        // The malformed line is reported the same way.
        assert!(
            served
                .diagnostics()
                .is_some_and(|diagnostics| diagnostics.malformed_lines == 1)
        );
    }

    #[test]
    fn gene_models_variants_and_signal_match_the_local_file() {
        let gff = write(
            "genes.gff3",
            "##gff-version 3\nchr1\tt\tgene\t101\t900\t.\t+\t.\tID=g1;Name=ALPHA\nchr1\tt\tmRNA\t101\t900\t.\t+\t.\tID=t1;Parent=g1;Name=ALPHA-201\nchr1\tt\texon\t101\t200\t.\t+\t.\tParent=t1\nchr1\tt\texon\t701\t900\t.\t+\t.\tParent=t1\n",
        );
        let (mut local, mut served) = pair(&gff, TrackSpecKind::Gff3);
        assert_same_queries(local.as_mut(), &mut served, &[(0, 1_000), (150, 160)]);

        let vcf = write(
            "calls.vcf",
            "##fileformat=VCFv4.2\n##contig=<ID=chr1,length=100000>\n##FORMAT=<ID=GT,Number=1,Type=String,Description=\"Genotype\">\n#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\tFORMAT\ts1\ts2\nchr1\t150\trs1\tA\tG\t50\tPASS\t.\tGT\t0/1\t1/1\nchr1\t800\t.\tAT\tA\t20\tq10\t.\tGT\t0/0\t./.\n",
        );
        let (mut local, mut served) = pair(&vcf, TrackSpecKind::VcfOrBcf);
        assert_same_queries(local.as_mut(), &mut served, &[(0, 1_000), (100, 200)]);

        let signal = write(
            "signal.bedgraph",
            "chr1\t0\t100\t1.5\nchr1\t100\t250\t-2\nchr1\t400\t500\t7.25\n",
        );
        let (mut local, mut served) = pair(&signal, TrackSpecKind::BedGraph);
        assert_same_queries(local.as_mut(), &mut served, &[(0, 1_000), (90, 110)]);
    }

    #[test]
    fn a_missing_track_is_reported() {
        let missing = fixture().join("missing.bed");
        let client = Client::new(Arc::new(InProcess), VERSION);
        let error = ServedTrack::open(
            client,
            &TrackSpec {
                id: TrackId::new(1),
                name: "missing".to_owned(),
                path: PathBuf::from(served(&missing)),
                kind: TrackSpecKind::Bed,
                index_url: None,
            },
        )
        .err()
        .expect("a missing file cannot be opened");
        assert!(error.contains("missing.bed"), "{error}");
    }
}

mod search {
    //! A read search on the server finds exactly what the same search finds locally.

    use super::*;
    use rgv_hts::{
        ReadSearch, ReadSearchArea, ReadSearchEnd, ReadSearchEvent, ReadSearchHit,
        ReadSearchSource, search_reads,
    };
    use std::sync::Mutex;

    fn local(search: &ReadSearch) -> (ReadSearchEnd, Vec<ReadSearchHit>) {
        let hits = Mutex::new(Vec::new());
        let source = ReadSearchSource {
            path: fixture().join("reads.bam"),
            index_path: None,
            reference_path: None,
        };
        let end = search_reads(&source, search, 2, &|| true, &|event| {
            if let ReadSearchEvent::Hit(hit) = event {
                hits.lock().unwrap().push(hit);
            }
        })
        .unwrap();
        let mut hits = hits.into_inner().unwrap();
        hits.sort_by_key(|hit| (hit.start, hit.flags));
        (end, hits)
    }

    fn served_search(search: &ReadSearch) -> (ReadSearchEnd, Vec<ReadSearchHit>, usize) {
        let client = Client::new(Arc::new(InProcess), VERSION);
        let mut hits = Vec::new();
        let mut progress = 0;
        let end = rgv_remote_client::find_reads(
            &client,
            &served(&fixture().join("reads.bam")),
            None,
            None,
            search.clone(),
            &|| true,
            &mut |event| match event {
                ReadSearchEvent::Hit(hit) => hits.push(hit),
                ReadSearchEvent::Progress(_) => progress += 1,
            },
        )
        .unwrap();
        hits.sort_by_key(|hit| (hit.start, hit.flags));
        (end, hits, progress)
    }

    #[test]
    fn searches_on_the_server_match_local_searches() {
        for (names, area) in [
            (
                vec!["read-00042", "read-01999/2"],
                ReadSearchArea::WholeFile,
            ),
            (
                vec!["read-00500"],
                ReadSearchArea::Region {
                    contig: "chr1".to_owned(),
                    start: 18_000,
                    end: 19_000,
                },
            ),
            (
                vec!["read-00500"],
                ReadSearchArea::Region {
                    contig: "chr1".to_owned(),
                    start: 0,
                    end: 1_000,
                },
            ),
            (vec!["nobody"], ReadSearchArea::WholeFile),
        ] {
            let search = ReadSearch {
                names: names.iter().map(|name| (*name).to_owned()).collect(),
                area,
                first_hit_only: false,
            };
            let (local_end, local_hits) = local(&search);
            let (served_end, served_hits, progress) = served_search(&search);
            assert_eq!(served_end, local_end, "{search:?}");
            assert_eq!(served_hits, local_hits, "{search:?}");
            assert!(progress > 0, "a finished search reports its final progress");
        }
        let (_, hits) = local(&ReadSearch {
            names: vec!["read-00042".to_owned()],
            area: ReadSearchArea::WholeFile,
            first_hit_only: false,
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start, 42 * 37);
    }

    #[test]
    fn a_search_of_a_missing_file_reports_why() {
        let client = Client::new(Arc::new(InProcess), VERSION);
        let error = rgv_remote_client::find_reads(
            &client,
            &served(&fixture().join("missing.bam")),
            None,
            None,
            ReadSearch {
                names: vec!["x".to_owned()],
                area: ReadSearchArea::WholeFile,
                first_hit_only: true,
            },
            &|| true,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(error.message.contains("missing.bam"), "{error:?}");
    }
}

mod parallel_coverage {
    //! Coarse coverage tiles computed on the server as their children in parallel equal the
    //! same tiles computed locally from the reads.

    use super::*;
    use rgv_hts::CoverageTileOutcome;
    use rgv_remote_client::{ServedAlignmentSource, ServedLocation};

    /// A server with `threads` workers, so coverage goes down as many levels as they need.
    struct Threads(usize);

    impl Connector for Threads {
        fn connect(&self, _target: &Target) -> io::Result<Link> {
            let (client_reader, server_writer) = io::pipe()?;
            let (server_reader, client_writer) = io::pipe()?;
            let threads = self.0;
            thread::spawn(move || {
                let _ = serve(
                    server_reader,
                    server_writer,
                    ServerConfig {
                        rgv_version: VERSION.to_owned(),
                        build: "test".to_owned(),
                        threads,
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

    const WIDE_CONTIG: i64 = 3_000_000;

    fn write_wide_bam(path: &Path) {
        use rust_htslib::bam::{
            self, Format, Header, Read as _, Record, Writer,
            header::HeaderRecord,
            record::{Cigar, CigarString},
        };
        let mut header = Header::new();
        header.push_record(
            HeaderRecord::new(b"HD")
                .push_tag(b"VN", "1.6")
                .push_tag(b"SO", "coordinate"),
        );
        header.push_record(
            HeaderRecord::new(b"SQ")
                .push_tag(b"SN", "chrW")
                .push_tag(b"LN", WIDE_CONTIG),
        );
        let mut writer = Writer::from_path(path, &header, Format::Bam).unwrap();
        let bases = b"ACGT".repeat(25);
        let qualities = vec![30_u8; 100];
        // Denser in places, and pairs whose mates overlap, so depth varies across children.
        for index in 0..6_000_i64 {
            let start = (index * 499) % (WIDE_CONTIG - 200) + (index % 7) * 13;
            let mut record = Record::new();
            record.set(
                format!("w{index}").as_bytes(),
                Some(&CigarString(vec![
                    Cigar::Match(60),
                    Cigar::Del(5),
                    Cigar::Match(40),
                ])),
                &bases,
                &qualities,
            );
            record.set_tid(0);
            record.set_pos(start);
            record.set_mapq(60);
            record.set_mtid(0);
            record.set_mpos(start + 50);
            record.set_insert_size(150);
            record.set_flags(0x1 | 0x2 | 0x20 | 0x40);
            writer.write(&record).unwrap();
        }
        drop(writer);
        // Coordinate order is required for the index.
        let sorted = path.with_extension("sorted.bam");
        let mut reader = bam::Reader::from_path(path).unwrap();
        let mut records = reader.records().map(Result::unwrap).collect::<Vec<_>>();
        records.sort_by_key(Record::pos);
        let header = Header::from_template(reader.header());
        let mut writer = Writer::from_path(&sorted, &header, Format::Bam).unwrap();
        for record in &records {
            writer.write(record).unwrap();
        }
        drop(writer);
        std::fs::rename(&sorted, path).unwrap();
        bam::index::build(path, None, bam::index::Type::Bai, 1).unwrap();
    }

    #[test]
    fn coarse_tiles_merged_from_parallel_children_match_the_local_source() {
        let path = fixture().join("wide.bam");
        if !path.exists() {
            write_wide_bam(&path);
        }
        let options = AlignmentOpenOptions::default();
        let mut local = ProductionAlignmentSource::open(&path, &options).unwrap();
        let parameters = CoveragePyramidParameters::DEFAULT;
        let never: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
        let length = WIDE_CONTIG as u64;
        for (threads, level) in [2, 16]
            .into_iter()
            .flat_map(|threads| [3, 4, 5].map(|level| (threads, level)))
        {
            let client = Client::new(Arc::new(Threads(threads)), VERSION);
            let location = ServedLocation::parse(&served(&path)).unwrap();
            let mut served = ProductionAlignmentSource::Served(Box::new(
                ServedAlignmentSource::open(client, &location, &options).unwrap(),
            ));
            let request = CoverageTileRequest {
                parameters,
                contig: ContigId::new(0),
                level,
                tiles: parameters.tile_range(level, 0, length, length),
                eligibility: CoverageEligibility::default(),
            };
            let (CoverageTileOutcome::Complete(expected), CoverageTileOutcome::Complete(actual)) = (
                local.coverage_tiles(&request, None, &never).unwrap(),
                served.coverage_tiles(&request, None, &never).unwrap(),
            ) else {
                panic!("level {level} was cancelled");
            };
            assert!(!expected.tiles.is_empty());
            assert_eq!(
                actual.tiles, expected.tiles,
                "level {level} on {threads} threads"
            );
            assert_eq!(
                actual.overlap_collapse_complete,
                expected.overlap_collapse_complete
            );
            assert_eq!(
                actual.mate_overlap_not_collapsed,
                expected.mate_overlap_not_collapsed
            );
            assert!(actual.records_eligible >= expected.records_eligible);
        }
    }
}
