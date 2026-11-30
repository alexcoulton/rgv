use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use rust_htslib::bam::{self, Read as _};

use super::*;

const CHR1: usize = 5_000;
const CHR2: usize = 1_000;
/// Small chunks, so the 5 kb test contig is searched as five chunks like a real chromosome.
const TEST_CHUNK: u64 = 1_000;

fn reference_bases(length: usize, mut state: u64) -> Vec<u8> {
    (0..length)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            b"ACGT"[(state >> 33) as usize % 4]
        })
        .collect()
}

struct Fixture {
    _directory: tempfile::TempDir,
    bam: PathBuf,
    cram: PathBuf,
    reference: PathBuf,
}

/// Reads, by name:
/// - `pairA/1` at chr1:101 and `pairA/2` at chr1:3501 (a pair in different chunks);
/// - `split1` primary at chr1:2001 with an `SA` tag, and its supplementary at chr2:201;
/// - `boundary` at chr1:991, crossing the first chunk boundary (reported once);
/// - `lost1`, unmapped with no position;
/// - fillers `f0`..`f39`.
fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let chr1 = reference_bases(CHR1, 7);
    let chr2 = reference_bases(CHR2, 11);
    let reference = directory.path().join("ref.fa");
    let mut fasta = format!(">chr1\n{}\n", String::from_utf8_lossy(&chr1));
    let offset2 = fasta.len();
    write!(fasta, ">chr2\n{}\n", String::from_utf8_lossy(&chr2)).unwrap();
    std::fs::write(&reference, fasta).unwrap();
    std::fs::write(
        directory.path().join("ref.fa.fai"),
        format!(
            "chr1\t{CHR1}\t6\t{CHR1}\t{}\nchr2\t{CHR2}\t{}\t{CHR2}\t{}\n",
            CHR1 + 1,
            offset2 + 6,
            CHR2 + 1
        ),
    )
    .unwrap();

    let seq = |bases: &[u8], start: usize| {
        String::from_utf8_lossy(&bases[start..start + 50]).into_owned()
    };
    let qual = "I".repeat(50);
    let mut lines = vec![
        "@HD\tVN:1.6\tSO:coordinate".to_owned(),
        format!("@SQ\tSN:chr1\tLN:{CHR1}"),
        format!("@SQ\tSN:chr2\tLN:{CHR2}"),
    ];
    let mut chr1_reads = vec![
        (
            100,
            format!(
                "pairA\t99\tchr1\t101\t60\t50M\t=\t3501\t3450\t{}\t{qual}",
                seq(&chr1, 100)
            ),
        ),
        (
            3500,
            format!(
                "pairA\t147\tchr1\t3501\t60\t50M\t=\t101\t-3450\t{}\t{qual}",
                seq(&chr1, 3500)
            ),
        ),
        (
            2000,
            format!(
                "split1\t0\tchr1\t2001\t60\t30M20S\t*\t0\t0\t{}\t{qual}\tSA:Z:chr2,201,+,30S20M,50,0;",
                seq(&chr1, 2000)
            ),
        ),
        (
            990,
            format!(
                "boundary\t0\tchr1\t991\t60\t50M\t*\t0\t0\t{}\t{qual}",
                seq(&chr1, 990)
            ),
        ),
    ];
    for index in 0..40 {
        let start = 50 + index * 110;
        chr1_reads.push((
            start,
            format!(
                "f{index}\t0\tchr1\t{}\t60\t50M\t*\t0\t0\t{}\t{qual}",
                start + 1,
                seq(&chr1, start)
            ),
        ));
    }
    chr1_reads.sort_by_key(|(start, _)| *start);
    lines.extend(chr1_reads.into_iter().map(|(_, line)| line));
    lines.push(format!(
        "split1\t2048\tchr2\t201\t50\t30H20M\t*\t0\t0\t{}\t{}\tSA:Z:chr1,2001,+,30M20S,60,0;",
        &seq(&chr2, 200)[..20],
        &qual[..20]
    ));
    lines.push(format!(
        "lost1\t4\t*\t0\t0\t*\t*\t0\t0\t{}\t{qual}",
        seq(&chr1, 0)
    ));
    let sam = directory.path().join("reads.sam");
    std::fs::write(&sam, lines.join("\n") + "\n").unwrap();

    let bam = directory.path().join("reads.bam");
    {
        let mut reader = bam::Reader::from_path(&sam).unwrap();
        let header = bam::Header::from_template(reader.header());
        let mut writer = bam::Writer::from_path(&bam, &header, bam::Format::Bam).unwrap();
        for record in reader.records() {
            writer.write(&record.unwrap()).unwrap();
        }
    }
    bam::index::build(&bam, None, bam::index::Type::Bai, 1).unwrap();
    // The CRAM is written by noodles against the reference sequences themselves, as a real
    // CRAM is encoded against its FASTA, with no reference path in its header.
    let cram = directory.path().join("reads.cram");
    write_cram(&sam, &cram, &[("chr1", &chr1), ("chr2", &chr2)]);
    bam::index::build(&cram, None, bam::index::Type::Bai, 1).unwrap();
    Fixture {
        _directory: directory,
        bam,
        cram,
        reference,
    }
}

fn write_cram(sam: &Path, cram: &Path, sequences: &[(&str, &[u8])]) {
    use noodles::{cram as ncram, fasta, sam as nsam};
    use nsam::alignment::io::Write as _;
    let mut reader = nsam::io::reader::Builder::default()
        .build_from_path(sam)
        .unwrap();
    let header = reader.read_header().unwrap();
    let repository = fasta::Repository::new(
        sequences
            .iter()
            .map(|(name, bases)| {
                fasta::Record::new(
                    fasta::record::Definition::new(*name, None),
                    fasta::record::Sequence::from(bases.to_vec()),
                )
            })
            .collect::<Vec<_>>(),
    );
    let mut writer = ncram::io::writer::Builder::default()
        .set_reference_sequence_repository(repository)
        .build_from_writer(std::fs::File::create(cram).unwrap());
    writer.write_header(&header).unwrap();
    for record in reader.record_bufs(&header) {
        writer
            .write_alignment_record(&header, &record.unwrap())
            .unwrap();
    }
    writer.try_finish(&header).unwrap();
}

struct Outcome {
    end: ReadSearchEnd,
    hits: Vec<ReadSearchHit>,
    last_progress: Option<ReadSearchProgress>,
}

fn run(
    source: &ReadSearchSource,
    names: &[&str],
    area: ReadSearchArea,
    first_hit_only: bool,
    threads: usize,
) -> Outcome {
    let hits = Mutex::new(Vec::new());
    let progress = Mutex::new(None);
    let end = search_in_chunks(
        source,
        &ReadSearch {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            area,
            first_hit_only,
        },
        threads,
        TEST_CHUNK,
        &|| true,
        &|event| match event {
            ReadSearchEvent::Hit(hit) => hits.lock().unwrap().push(hit),
            ReadSearchEvent::Progress(value) => {
                let mut progress = progress.lock().unwrap();
                if progress.is_none_or(|old: ReadSearchProgress| value.done >= old.done) {
                    *progress = Some(value);
                }
            }
        },
    )
    .unwrap();
    let mut hits = hits.into_inner().unwrap();
    hits.sort_by(|a, b| (&a.contig, a.start, a.flags).cmp(&(&b.contig, b.start, b.flags)));
    Outcome {
        end,
        hits,
        last_progress: progress.into_inner().unwrap(),
    }
}

fn sources(fixture: &Fixture) -> [ReadSearchSource; 2] {
    [
        ReadSearchSource {
            path: fixture.bam.clone(),
            index_path: None,
            reference_path: None,
        },
        ReadSearchSource {
            path: fixture.cram.clone(),
            index_path: None,
            reference_path: Some(fixture.reference.clone()),
        },
    ]
}

fn placements(hits: &[ReadSearchHit]) -> Vec<(Option<&str>, u64, String)> {
    hits.iter()
        .map(|hit| (hit.contig.as_deref(), hit.start, hit.kind()))
        .collect()
}

#[test]
fn names_are_compared_without_mate_suffixes_comments_or_at_signs() {
    assert_eq!(normalize_read_name(b"pairA/1"), b"pairA");
    assert_eq!(normalize_read_name(b"@pairA/2 1:N:0:ACGT"), b"pairA");
    assert_eq!(
        normalize_read_name(b"A00123:8:H5:1:1101:1234:5678"),
        b"A00123:8:H5:1:1101:1234:5678"
    );
    assert_eq!(normalize_read_name(b"read/3"), b"read/3");
    assert_eq!(normalize_read_name(b"/1"), b"/1");
}

#[test]
fn a_whole_file_search_finds_every_alignment_of_a_read_on_every_contig() {
    let fixture = fixture();
    for source in sources(&fixture) {
        for threads in [1, 4] {
            let outcome = run(
                &source,
                &["pairA/1", "split1"],
                ReadSearchArea::WholeFile,
                false,
                threads,
            );
            assert_eq!(
                outcome.end,
                ReadSearchEnd::Complete,
                "{}",
                source.path.display()
            );
            assert_eq!(
                placements(&outcome.hits),
                vec![
                    (Some("chr1"), 100, "primary, read 1".to_owned()),
                    (Some("chr1"), 2000, "primary".to_owned()),
                    (Some("chr1"), 3500, "primary, read 2".to_owned()),
                    (Some("chr2"), 200, "supplementary".to_owned()),
                ],
                "{} on {threads} threads",
                source.path.display()
            );
            let progress = outcome.last_progress.unwrap();
            assert_eq!(progress.done, progress.total);
            assert!(progress.records_read >= 46);
            let split = outcome.hits.iter().find(|hit| hit.start == 2000).unwrap();
            assert_eq!(
                split.supplementary.as_deref(),
                Some("chr2,201,+,30S20M,50,0;")
            );
        }
    }
}

#[test]
fn unmapped_reads_are_found_by_a_whole_file_search_only() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let whole = run(&source, &["lost1"], ReadSearchArea::WholeFile, false, 2);
        assert_eq!(
            placements(&whole.hits),
            vec![(None, 0, "unmapped".to_owned())]
        );
        let region = run(
            &source,
            &["lost1"],
            ReadSearchArea::Region {
                contig: "chr1".to_owned(),
                start: 0,
                end: CHR1 as u64,
            },
            false,
            2,
        );
        assert!(region.hits.is_empty());
    }
}

#[test]
fn a_read_crossing_a_chunk_boundary_is_reported_once() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let outcome = run(&source, &["boundary"], ReadSearchArea::WholeFile, false, 3);
        assert_eq!(
            placements(&outcome.hits),
            vec![(Some("chr1"), 990, "primary".to_owned())]
        );
        assert_eq!(outcome.hits[0].end, 1040);
    }
}

#[test]
fn a_region_search_finds_only_reads_starting_in_the_region() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let outcome = run(
            &source,
            &["pairA"],
            ReadSearchArea::Region {
                contig: "chr1".to_owned(),
                start: 3_000,
                end: 4_000,
            },
            false,
            2,
        );
        assert_eq!(outcome.end, ReadSearchEnd::Complete);
        assert_eq!(
            placements(&outcome.hits),
            vec![(Some("chr1"), 3500, "primary, read 2".to_owned())]
        );
        assert_eq!(outcome.hits[0].mate_contig.as_deref(), Some("chr1"));
        assert_eq!(outcome.hits[0].mate_start, Some(100));
    }
}

#[test]
fn a_first_hit_search_stops_after_one_hit() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let outcome = run(&source, &["pairA"], ReadSearchArea::WholeFile, true, 1);
        assert_eq!(outcome.end, ReadSearchEnd::StoppedAtFirstHit);
        assert_eq!(outcome.hits.len(), 1);
    }
}

#[test]
fn a_missing_name_completes_without_hits_and_an_unknown_contig_is_an_error() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let outcome = run(&source, &["nobody"], ReadSearchArea::WholeFile, false, 2);
        assert_eq!(outcome.end, ReadSearchEnd::Complete);
        assert!(outcome.hits.is_empty());
        let error = search_reads(
            &source,
            &ReadSearch {
                names: vec!["pairA".to_owned()],
                area: ReadSearchArea::Region {
                    contig: "chrZ".to_owned(),
                    start: 0,
                    end: 10,
                },
                first_hit_only: false,
            },
            1,
            &|| true,
            &|_| {},
        )
        .unwrap_err();
        assert!(matches!(error, ReadSearchError::UnknownContig(_)));
    }
}

#[test]
fn a_cancelled_search_reports_cancelled() {
    let fixture = fixture();
    let calls = AtomicUsize::new(0);
    for source in sources(&fixture) {
        let end = search_in_chunks(
            &source,
            &ReadSearch {
                names: vec!["nobody".to_owned()],
                area: ReadSearchArea::WholeFile,
                first_hit_only: false,
            },
            2,
            TEST_CHUNK,
            &|| {
                calls.fetch_add(1, Ordering::Relaxed);
                false
            },
            &|_| {},
        )
        .unwrap();
        assert_eq!(end, ReadSearchEnd::Cancelled);
    }
}

#[test]
fn a_hit_leads_to_its_supplementary_alignments_without_another_scan() {
    let fixture = fixture();
    for source in sources(&fixture) {
        let hit = alignment_at(&source, "split1", "chr1", 2000, None)
            .unwrap()
            .unwrap();
        let tag = hit.supplementary.unwrap();
        assert_eq!(
            parse_supplementary_tag(&tag),
            vec![SupplementaryEntry {
                contig: "chr2".to_owned(),
                start: 200,
                reverse: false,
                cigar: "30S20M".to_owned(),
                mapping_quality: 50,
            }]
        );
        let other = alignment_at(&source, "split1", "chr2", 200, None)
            .unwrap()
            .unwrap();
        assert_eq!(other.kind(), "supplementary");
        assert!(
            alignment_at(&source, "split1", "chr1", 2001, None)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn malformed_supplementary_entries_are_skipped() {
    let entries =
        parse_supplementary_tag("chr2,201,+,30S20M,50,0;bad;chr3,x,+,5M,1,0;chr4,1,-,5M,7,0;");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].contig, "chr4");
    assert_eq!(entries[1].start, 0);
    assert!(entries[1].reverse);
}

#[test]
fn a_cram_is_searched_by_name_without_its_reference() {
    let fixture = fixture();
    // Name-only decoding needs no bases, so a CRAM whose reference has gone is still searchable.
    std::fs::rename(
        &fixture.reference,
        fixture.reference.with_extension("moved"),
    )
    .unwrap();
    let source = ReadSearchSource {
        path: fixture.cram.clone(),
        index_path: None,
        reference_path: None,
    };
    let outcome = run(
        &source,
        &["split1", "lost1"],
        ReadSearchArea::WholeFile,
        false,
        2,
    );
    assert_eq!(
        placements(&outcome.hits),
        vec![
            (None, 0, "unmapped".to_owned()),
            (Some("chr1"), 2000, "primary".to_owned()),
            (Some("chr2"), 200, "supplementary".to_owned()),
        ]
    );
    // Without the reference, tags are not re-read (that could fetch reference sequence).
    assert!(outcome.hits.iter().all(|hit| hit.supplementary.is_none()));
}
