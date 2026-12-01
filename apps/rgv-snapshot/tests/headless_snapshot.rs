//! End to end with no window and no GPU device: a session over `benchmarks/data/mixed.bam` and
//! small BED and VCF fixtures settles through the headless presenter, presents reads, coverage
//! and feature names, and the `rgv-snapshot` binary writes a PNG and an SVG of it.
//!
//! `benchmarks/data/mixed.bam` is a local benchmark file; like the other tests that read it, these
//! skip when it is absent.

use rgv_core::{GenomicInterval, PanelId};
use rgv_engine::TrackSnapshotData;
use rgv_snapshot::{SnapshotRequest, open_host, render_display_list};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const LOCUS: &str = "chr1:900001-920000";
const WIDTH: u32 = 1200;
const HEIGHT: u32 = 800;

fn manifest_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn mixed_bam() -> Option<PathBuf> {
    let path = manifest_path("../../benchmarks/data/mixed.bam");
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipping: {} is absent", path.display());
        None
    }
}

fn request(bam: PathBuf) -> SnapshotRequest {
    SnapshotRequest {
        session_file: None,
        reference: None,
        tracks: vec![
            bam,
            manifest_path("tests/fixtures/features.bed"),
            manifest_path("tests/fixtures/variants.vcf"),
        ],
        locus: Some(LOCUS.to_owned()),
        width: WIDTH,
        height: HEIGHT,
    }
}

#[test]
fn a_headless_session_settles_and_presents_reads_coverage_and_features() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    let mut host = open_host(&request(bam)).unwrap();
    host.settle(Duration::from_secs(120)).unwrap();

    let presentation = host.presentation(PanelId::new(1)).unwrap();
    assert_eq!(presentation.contig_name, "chr1");
    let interval = presentation.viewport.interval();
    assert_eq!((interval.start(), interval.end()), (900_000, 920_000));
    assert!(!presentation.pending.any(), "{:?}", presentation.pending);

    // Reads: the alignment lane committed a complete, current scene with records in it.
    assert_eq!(presentation.alignment.len(), 1);
    let lane = &presentation.alignment[0];
    assert!(lane.settled, "{:?}", lane.phase);
    assert!(lane.visible_complete && lane.scene_contracts_current);
    assert!(!lane.reads_refused && lane.unavailable.is_none());
    let scene = lane.scene.as_ref().expect("a committed scene");
    let records = scene.reads().evidence().record_count();
    assert!(records > 1_000, "{records} records");
    assert_eq!(host.presented_frames(PanelId::new(1)).len(), 1);

    // Coverage at known positions, from the scene's exact depth summaries.
    for position in [905_000, 915_000] {
        let site = GenomicInterval::new(interval.contig(), position, position + 1).unwrap();
        let depth = scene.summaries().maximum_depth(site).unwrap();
        assert!(depth > 0, "no coverage at {position}");
        assert!(
            usize::try_from(depth).unwrap() <= records,
            "depth {depth} at {position} exceeds the {records} records"
        );
    }

    // Feature names from the BED and VCF lanes.
    let names = |track: &str| -> Vec<String> {
        let lane = presentation
            .tracks
            .iter()
            .find(|lane| lane.name == track)
            .unwrap_or_else(|| panic!("no {track} lane"));
        match lane.snapshot.as_ref().map(|snapshot| &snapshot.data) {
            Some(TrackSnapshotData::Features(features)) => features
                .iter()
                .filter_map(|feature| feature.name.clone())
                .collect(),
            Some(TrackSnapshotData::Variants(query)) => query
                .records
                .iter()
                .filter_map(|record| record.id.clone())
                .collect(),
            other => panic!("unexpected {track} answer {other:?}"),
        }
    };
    assert_eq!(
        names("features.bed"),
        ["SNAPSHOT_FEATURE", "SECOND_FEATURE"]
    );
    assert_eq!(names("variants.vcf"), ["SNAPSHOT_SNV", "SECOND_SNV"]);

    // The drawn view: read rectangles fill the reads pane, labels name the features.
    let display = render_display_list(&host).unwrap();
    let layout = presentation.lanes.as_ref().unwrap();
    let reads = layout.reads.pane_rect;
    let read_rectangles = display
        .rectangles
        .iter()
        .filter(|rectangle| {
            rectangle.y >= reads.top
                && rectangle.y < reads.bottom
                && rectangle.x >= layout.canvas.left
        })
        .count();
    assert!(read_rectangles > 100, "{read_rectangles} read rectangles");
    for label in ["SNAPSHOT_FEATURE", "SECOND_FEATURE", "SNAPSHOT_SNV", LOCUS] {
        assert!(
            display.texts.iter().any(|text| text.text == label),
            "missing label {label}"
        );
    }
}

#[test]
fn the_binary_writes_a_png_and_an_svg_without_a_window() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    for name in ["view.png", "view.svg"] {
        let out = directory.path().join(name);
        let output = Command::new(env!("CARGO_BIN_EXE_rgv-snapshot"))
            .arg("--track")
            .arg(&bam)
            .arg("--track")
            .arg(manifest_path("tests/fixtures/features.bed"))
            .arg("--track")
            .arg(manifest_path("tests/fixtures/variants.vcf"))
            .args(["--locus", LOCUS, "--width", "1200", "--height", "800"])
            .args(["--timeout", "120", "--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            out.metadata().unwrap().len() > 10_000,
            "{name} is too small"
        );
    }

    let image = image::open(directory.path().join("view.png"))
        .unwrap()
        .to_rgba8();
    assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
    let drawn = image
        .pixels()
        .filter(|pixel| pixel.0[..3] != [255, 255, 255])
        .count();
    let total = (WIDTH * HEIGHT) as usize;
    assert!(drawn * 10 > total, "only {drawn} of {total} pixels drawn");
    // The coverage lane is filled under 905,000 (the ruler is 24 points, the lane header 22,
    // the coverage sublane 60): x = gutter + (905,000 - 900,000) / bases per point.
    let bases_per_point = 20_000.0 / f64::from(WIDTH - 160);
    let x = 160 + (5_000.0 / bases_per_point) as u32;
    assert_ne!(image.get_pixel(x, 100).0[..3], [255, 255, 255]);

    let svg = std::fs::read_to_string(directory.path().join("view.svg")).unwrap();
    assert!(svg.starts_with("<?xml") && svg.trim_end().ends_with("</svg>"));
    assert!(svg.matches("<rect").count() > 100);
    assert!(svg.contains(">SNAPSHOT_FEATURE<") && svg.contains(">SNAPSHOT_SNV<"));
}

#[test]
fn an_unsettled_view_fails_with_what_it_was_waiting_for() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    let mut host = open_host(&request(bam)).unwrap();
    let error = host.settle(Duration::ZERO).unwrap_err().to_string();
    assert!(error.contains("did not settle"), "{error}");
    assert!(error.contains("panel 1"), "{error}");
}

#[test]
fn a_view_needs_a_reference_or_alignments() {
    let request = SnapshotRequest {
        session_file: None,
        reference: None,
        tracks: vec![manifest_path("tests/fixtures/features.bed")],
        locus: Some(LOCUS.to_owned()),
        width: WIDTH,
        height: HEIGHT,
    };
    let error = open_host(&request).err().expect("refused").to_string();
    assert!(error.contains("nothing to draw against"), "{error}");
}

/// Opens the benchmark BAM with the three-sample cohort VCF and returns the settled host.
fn cohort_host(bam: PathBuf) -> rgv_session::headless::HeadlessHost {
    let mut host = open_host(&SnapshotRequest {
        session_file: None,
        reference: None,
        tracks: vec![bam, manifest_path("tests/fixtures/cohort.vcf")],
        locus: Some(LOCUS.to_owned()),
        width: WIDTH,
        height: HEIGHT,
    })
    .unwrap();
    host.settle(Duration::from_secs(120)).unwrap();
    host
}

#[test]
fn a_cohort_vcf_draws_its_genotype_matrix_as_the_desktop_does() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    let host = cohort_host(bam);
    let presentation = host.presentation(PanelId::new(1)).unwrap();
    let layout = presentation.lanes.as_ref().unwrap();
    let lane = layout
        .annotation
        .lanes
        .iter()
        .find(|lane| lane.name == "cohort.vcf")
        .expect("a cohort lane");
    let content = lane.content_rect.expect("lane content");
    // A newly added track shows genotypes, so the lane holds a site band and three rows
    // rather than the fixed annotation height.
    assert!(content.height() > 60.0, "lane is {} tall", content.height());

    let display = render_display_list(&host).unwrap();
    let in_lane = |rectangle: &&rgv_layout::RectPrimitive| {
        rectangle.x >= layout.canvas.left
            && rectangle.y >= content.top
            && rectangle.y < content.bottom
    };
    let near = |channel: f32, expected: f32| (channel - expected).abs() < 0.01;
    let count = |red: f32, green: f32, blue: f32| {
        display
            .rectangles
            .iter()
            .filter(in_lane)
            .filter(|rectangle| {
                near(rectangle.color.red, red)
                    && near(rectangle.color.green, green)
                    && near(rectangle.color.blue, blue)
            })
            .count()
    };
    // PROBAND is hom-alt at the first variant and nowhere else; FATHER and PROBAND are each
    // het once; MOTHER is hom-ref twice; FATHER is a no-call at the second variant.
    assert_eq!(count(0.86, 0.24, 0.22), 1, "hom-alt cells");
    assert_eq!(count(0.16, 0.56, 0.88), 2, "het cells");
    assert_eq!(count(0.75, 0.84, 0.93), 2, "hom-ref cells");
    assert_eq!(count(0.80, 0.82, 0.85), 1, "no-call cells");

    // Sample names label the rows in the gutter, in file order top to bottom.
    let row_y = |sample: &str| {
        display
            .texts
            .iter()
            .find(|text| text.text == sample)
            .unwrap_or_else(|| panic!("no gutter label for {sample}"))
            .y
    };
    assert!(row_y("PROBAND") < row_y("FATHER") && row_y("FATHER") < row_y("MOTHER"));
    assert!(row_y("PROBAND") > content.top && row_y("MOTHER") < content.bottom);
}

#[test]
fn a_session_file_carries_variant_settings_into_the_headless_figure() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    // A session whose variant track is sorted by sample name and coloured by allele frequency:
    // the figure must follow the session, not the defaults of a newly added track.
    let local = |path: PathBuf| rgv_core::TrackSource::Local {
        path: path.display().to_string(),
    };
    let mut document = rgv_core::SessionDocument::new(rgv_core::SessionLocus {
        contig: "chr1".to_owned(),
        start: 900_000,
        end: 920_000,
    });
    document
        .alignment_tracks
        .push(rgv_core::SessionAlignmentTrack::new(
            rgv_core::TrackId::new(1),
            "mixed.bam".to_owned(),
            local(bam),
        ));
    let mut track = rgv_core::TrackConfig::new(
        rgv_core::TrackId::new(2),
        "cohort.vcf".to_owned(),
        rgv_core::TrackKind::Variant,
        local(manifest_path("tests/fixtures/cohort.vcf")),
    );
    track.variant.sample_sort.mode = rgv_core::VariantSampleSortMode::SampleName;
    track.variant.color_mode = rgv_core::VariantColorMode::AlleleFrequency { bars: false };
    document.tracks.push(track);
    document.normalize_presentation();
    let directory = tempfile::tempdir().unwrap();
    let session_path = directory.path().join("cohort.rgv.json");
    document.write(&session_path).unwrap();

    let mut host = open_host(&SnapshotRequest {
        session_file: Some(session_path),
        reference: None,
        tracks: Vec::new(),
        locus: Some(LOCUS.to_owned()),
        width: WIDTH,
        height: HEIGHT,
    })
    .unwrap();
    host.settle(Duration::from_secs(120)).unwrap();
    let display = render_display_list(&host).unwrap();
    let row_y = |sample: &str| {
        display
            .texts
            .iter()
            .find(|text| text.text == sample)
            .unwrap()
            .y
    };
    // Sorted by name: FATHER, MOTHER, PROBAND.
    assert!(row_y("FATHER") < row_y("MOTHER") && row_y("MOTHER") < row_y("PROBAND"));
    // The rare second variant (AF 0.1%) takes the orange rarity stop in the site band.
    assert!(display.rectangles.iter().any(|rectangle| {
        (rectangle.color.red - 245.0 / 255.0).abs() < 0.01
            && (rectangle.color.green - 130.0 / 255.0).abs() < 0.01
            && (rectangle.color.blue - 30.0 / 255.0).abs() < 0.01
    }));
}

#[test]
fn tracks_that_omit_the_chr_prefix_are_drawn_on_a_chr_named_genome() {
    let Some(bam) = mixed_bam() else {
        return;
    };
    // The BAM names its contig `chr1`; these two files call it `1`.
    let directory = tempfile::tempdir().unwrap();
    let bed = directory.path().join("ensembl.bed");
    std::fs::write(&bed, "1\t904000\t906000\tNOCHR_FEATURE\n").unwrap();
    let vcf = directory.path().join("ensembl.vcf");
    std::fs::write(
        &vcf,
        "##fileformat=VCFv4.2\n##contig=<ID=1,length=248956422>\n\
         #CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\n\
         1\t908001\tNOCHR_SNV\tA\tT\t50\tPASS\t.\n",
    )
    .unwrap();
    let mut host = open_host(&SnapshotRequest {
        session_file: None,
        reference: None,
        tracks: vec![bam, bed, vcf],
        locus: Some(LOCUS.to_owned()),
        width: WIDTH,
        height: HEIGHT,
    })
    .unwrap();
    host.settle(Duration::from_secs(120)).unwrap();
    let display = render_display_list(&host).unwrap();
    for label in ["NOCHR_FEATURE", "NOCHR_SNV"] {
        assert!(
            display.texts.iter().any(|text| text.text == label),
            "{label} is missing: the track was queried under the wrong contig name"
        );
    }
}
