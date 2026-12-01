use crate::display::auxiliary::gwas_record_index_at_point;
use crate::inspection::auxiliary::{
    gwas_inspector_document, gwas_inspector_fields, quantitative_inspector_document,
    quantitative_inspector_fields,
};
use crate::inspection::document::{InspectorProvenance, InspectorValue};
use crate::inspection::model::{
    GwasInspectorSnapshot, QuantitativeInspectorSnapshot, QuantitativeOperandSnapshot,
};
use crate::launch::LaunchOptions;
use crate::sources::{
    DroppedFileKind, DroppedJsonKind, build_tdf_channel_expansion, build_track_specs,
    classify_dropped_file, classify_dropped_json, inferred_desktop_track_kind,
    load_assembly_reporting, session_track_specs, tdf_channel_display_name, track_spec_kind,
};
use crate::{RemoteSourceEditor, RemoteSourceKind, validate_remote_source_editor};
use clap::Parser as _;
use rgv_core::{
    ContigAliases, ContigId, GenomeConfiguration, GenomicInterval, GenomicSourceFormat,
    GwasTrackSettings, QuantitativeArithmetic, QuantitativeDisplayMode, QuantitativeTrackSettings,
    ReferenceDictionary, SessionDocument, SessionLocus, TrackCollection, TrackConfig, TrackFormat,
    TrackId, TrackKind, TrackSource, Viewport, classify_genomic_source,
};
use rgv_engine::TrackSpecKind;
use rgv_layout::gwas_point_y;
use std::path::Path;
use std::sync::Arc;

#[test]
fn session_track_specs_restore_new_feature_formats_by_extension() {
    let source = |path: &str| TrackSource::Local {
        path: path.to_owned(),
    };
    assert_eq!(
        track_spec_kind(TrackKind::GeneModel, &source("genes.genePred.gz"), None),
        Some(TrackSpecKind::GenePred)
    );
    assert_eq!(
        track_spec_kind(TrackKind::GeneModel, &source("genes.refFlat"), None),
        Some(TrackSpecKind::RefFlat)
    );
    assert_eq!(
        track_spec_kind(TrackKind::Feature, &source("peaks.narrowPeak.gz"), None),
        Some(TrackSpecKind::NarrowPeak)
    );
    assert_eq!(
        track_spec_kind(TrackKind::Feature, &source("regions.broadPeak.gz"), None),
        Some(TrackSpecKind::BroadPeak)
    );
    assert_eq!(
        track_spec_kind(TrackKind::Feature, &source("alignments.psl"), None),
        Some(TrackSpecKind::Psl)
    );
    assert_eq!(
        track_spec_kind(TrackKind::Gwas, &source("study.logistic.gz"), None),
        Some(TrackSpecKind::Gwas)
    );
    assert_eq!(
        track_spec_kind(
            TrackKind::Feature,
            &source("ambiguous.bb"),
            Some(TrackFormat::BigNarrowPeak)
        ),
        Some(TrackSpecKind::BigNarrowPeak)
    );
    assert_eq!(
        track_spec_kind(TrackKind::GeneModel, &source("genes.bb"), None),
        Some(TrackSpecKind::BigGenePred)
    );
    assert_eq!(
        track_spec_kind(
            TrackKind::Quantitative,
            &TrackSource::Remote {
                url: "https://example.test/archive.tdf?signature=private#fragment".to_owned(),
            },
            None,
        ),
        Some(TrackSpecKind::Tdf)
    );
    assert_eq!(
        track_spec_kind(
            TrackKind::Variant,
            &TrackSource::Remote {
                url: "https://example.test/calls.vcf.gz?signature=private".to_owned(),
            },
            None,
        ),
        Some(TrackSpecKind::VcfOrBcf)
    );
}

#[test]
fn desktop_track_inference_covers_advertised_compressed_annotations() {
    for (path, expected_kind, expected_track_kind) in [
        ("features.bed.gz", TrackSpecKind::Bed, TrackKind::Feature),
        ("genes.gff3.gz", TrackSpecKind::Gff3, TrackKind::GeneModel),
        ("genes.gtf.gz", TrackSpecKind::Gtf, TrackKind::GeneModel),
        (
            "genes.genePred.gz",
            TrackSpecKind::GenePred,
            TrackKind::GeneModel,
        ),
        (
            "peaks.narrowPeak.gz",
            TrackSpecKind::NarrowPeak,
            TrackKind::Feature,
        ),
        (
            "regions.broadPeak.gz",
            TrackSpecKind::BroadPeak,
            TrackKind::Feature,
        ),
        ("alignments.psl.gz", TrackSpecKind::Psl, TrackKind::Feature),
        ("study.assoc.gz", TrackSpecKind::Gwas, TrackKind::Gwas),
        ("calls.vcf.gz", TrackSpecKind::VcfOrBcf, TrackKind::Variant),
        (
            "somatic.maf.gz",
            TrackSpecKind::MutationMaf,
            TrackKind::Mutation,
        ),
        (
            "somatic.maf.txt",
            TrackSpecKind::MutationMaf,
            TrackKind::Mutation,
        ),
    ] {
        assert_eq!(
            inferred_desktop_track_kind(Path::new(path)).unwrap(),
            (expected_kind, expected_track_kind),
            "{path}",
        );
    }
}

#[test]
fn desktop_track_inference_uses_the_path_of_signed_urls() {
    assert_eq!(
        inferred_desktop_track_kind(Path::new(
            "https://example.test/archive.tdf?token=private#ignored"
        ))
        .unwrap(),
        (TrackSpecKind::Tdf, TrackKind::Quantitative)
    );
    assert_eq!(
        inferred_desktop_track_kind(Path::new(
            "https://example.test/genes.bigGenePred?token=private"
        ))
        .unwrap(),
        (TrackSpecKind::BigGenePred, TrackKind::GeneModel)
    );
}

#[test]
fn every_text_track_format_is_accepted_compressed_and_with_a_generic_suffix() {
    for (path, expected) in [
        ("signal.bedGraph.gz", TrackSpecKind::BedGraph),
        ("signal.wig.gz", TrackSpecKind::Wig),
        ("loops.bedpe.gz", TrackSpecKind::BedPe),
        ("loops.interact.bgz", TrackSpecKind::Interact),
        ("segments.seg.gz", TrackSpecKind::Seg),
        ("segments.seg.txt", TrackSpecKind::Seg),
        ("calls.maf.txt.gz", TrackSpecKind::MutationMaf),
        ("regions.bed.txt", TrackSpecKind::Bed),
        ("study.gwas.tsv", TrackSpecKind::Gwas),
    ] {
        assert_eq!(
            inferred_desktop_track_kind(Path::new(path)).unwrap().0,
            expected,
            "{path}"
        );
    }
    // A generic suffix on a binary format, or on nothing recognisable, is not a track name.
    for path in ["signal.bw.txt", "notes.txt", "archive.2bit.gz"] {
        assert!(
            inferred_desktop_track_kind(Path::new(path)).is_err(),
            "{path}"
        );
    }
}

#[test]
fn a_local_file_with_an_unhelpful_name_is_recognised_by_its_content() {
    use std::io::Write as _;
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8], gzip: bool| {
        let path = directory.path().join(name);
        let mut file = std::fs::File::create(&path).unwrap();
        if gzip {
            let mut encoder =
                flate2::write::GzEncoder::new(&mut file, flate2::Compression::default());
            encoder.write_all(bytes).unwrap();
            encoder.finish().unwrap();
        } else {
            file.write_all(bytes).unwrap();
        }
        path
    };
    let bed = write(
        "regions.dat",
        b"chr1\t10\t20\tname\nchr1\t30\t40\tother\n",
        false,
    );
    let (kind, track_kind, sniffed) = crate::sources::inferred_desktop_track(&bed, None).unwrap();
    assert_eq!(
        (kind, track_kind, sniffed),
        (
            TrackSpecKind::Bed,
            TrackKind::Feature,
            Some(GenomicSourceFormat::Bed)
        )
    );
    // Compressed content is recognised too, whatever the file is called.
    let vcf = write(
        "calls.data",
        b"##fileformat=VCFv4.2\n#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\n",
        true,
    );
    assert_eq!(
        crate::sources::inferred_desktop_track(&vcf, None)
            .unwrap()
            .0,
        TrackSpecKind::VcfOrBcf
    );
    // The stored format reopens the track with the same reader.
    assert_eq!(
        track_spec_kind(
            TrackKind::Feature,
            &TrackSource::Local {
                path: "regions.dat".to_owned(),
            },
            Some(TrackFormat::Source {
                format: GenomicSourceFormat::Bed
            })
        ),
        Some(TrackSpecKind::Bed)
    );
    // A name that says what the file is wins over content, and unrecognised content is refused.
    let named = write("signal.bedGraph", b"##fileformat=VCFv4.2\n", false);
    let (kind, _, sniffed) = crate::sources::inferred_desktop_track(&named, None).unwrap();
    assert_eq!((kind, sniffed), (TrackSpecKind::BedGraph, None));
    let prose = write("readme.dat", b"This is not genomic data.\n", false);
    assert!(crate::sources::inferred_desktop_track(&prose, None).is_err());
}

#[test]
fn remote_source_editor_validates_alignment_companions_without_losing_signed_urls() {
    let editor = RemoteSourceEditor {
        source_url: " https://example.test/reads.cram?signature=private ".to_owned(),
        index_url: "https://index.example.test/reads.custom.crai?signature=index".to_owned(),
        reference_url: "https://example.test/reference.fa?signature=reference".to_owned(),
        reference_index_url: "https://index.example.test/reference.custom.fai".to_owned(),
        ..RemoteSourceEditor::default()
    };
    let request = validate_remote_source_editor(&editor).unwrap();
    assert_eq!(request.kind, RemoteSourceKind::Alignment);
    assert_eq!(
        request.source_url,
        "https://example.test/reads.cram?signature=private"
    );
    assert_eq!(
        request.index_url.as_deref(),
        Some("https://index.example.test/reads.custom.crai?signature=index")
    );
    assert_eq!(
        request.reference_url.as_deref(),
        Some("https://example.test/reference.fa?signature=reference")
    );
}

#[test]
fn remote_source_editor_accepts_range_indexed_and_small_text_auxiliary_formats() {
    for path in [
        "calls.vcf.gz?signature=private",
        "calls.bcf",
        "signal.bw",
        "archive.tdf?signature=private",
        "features.bigBed",
        "genes.bigGenePred",
        "peaks.bigNarrowPeak",
        // Text annotations are downloaded whole rather than read by range request.
        "features.bed.gz",
        "genes.gtf",
    ] {
        let editor = RemoteSourceEditor {
            kind: RemoteSourceKind::IndexedTrack,
            source_url: format!("https://example.test/{path}"),
            ..RemoteSourceEditor::default()
        };
        assert!(validate_remote_source_editor(&editor).is_ok(), "{path}");
    }
    // Text formats without an index are downloaded whole, so these open remotely too.
    for path in [
        "signal.bedGraph",
        "signal.wig.gz",
        "loops.bedpe",
        "segments.seg",
        "calls.maf",
    ] {
        let editor = RemoteSourceEditor {
            kind: RemoteSourceKind::IndexedTrack,
            source_url: format!("https://example.test/{path}"),
            ..RemoteSourceEditor::default()
        };
        assert!(validate_remote_source_editor(&editor).is_ok(), "{path}");
    }
    for path in ["notes.txt", "reads.bam"] {
        let editor = RemoteSourceEditor {
            kind: RemoteSourceKind::IndexedTrack,
            source_url: format!("https://example.test/{path}"),
            ..RemoteSourceEditor::default()
        };
        assert!(validate_remote_source_editor(&editor).is_err(), "{path}");
    }
}

#[test]
fn a_remote_track_keeps_an_explicit_index_url_where_the_format_has_a_separate_index() {
    let request = |path: &str, index: &str| {
        validate_remote_source_editor(&RemoteSourceEditor {
            kind: RemoteSourceKind::IndexedTrack,
            source_url: format!("https://example.test/{path}"),
            index_url: index.to_owned(),
            ..RemoteSourceEditor::default()
        })
    };
    // VCF/BCF and bgzipped text tracks are read through a tabix or CSI index.
    for path in [
        "calls.vcf.gz",
        "calls.bcf",
        "features.bed.gz",
        "genes.gtf.gz",
    ] {
        let request = request(path, "https://signed.example.test/idx/file.tbi?sig=abc").unwrap();
        assert_eq!(
            request.index_url.as_deref(),
            Some("https://signed.example.test/idx/file.tbi?sig=abc"),
            "{path}"
        );
        // It reaches the load, and from there the track's saved configuration.
        let loads = crate::ui::remote_source_loads(request);
        assert!(
            matches!(
                &loads[0].kind,
                rgv_session::action::TrackLoadKind::IndexedAnnotation {
                    remote_index_url: Some(remote_index_url),
                    format: None,
                } if remote_index_url.contains("idx/file.tbi")
            ),
            "{path}: {loads:?}"
        );
    }
    // Without one the track loads as before, from the index beside the data.
    let plain = request("calls.vcf.gz", "").unwrap();
    assert_eq!(plain.index_url, None);
    assert_eq!(
        crate::ui::remote_source_loads(plain)[0].kind,
        rgv_session::action::TrackLoadKind::Annotation
    );
    // Formats that carry their index inside the file refuse one, and a bad URL is an error.
    assert!(request("signal.bw", "https://example.test/x.tbi").is_err());
    assert!(request("archive.tdf", "https://example.test/x.tbi").is_err());
    assert!(request("calls.vcf.gz", "ftp://example.test/x.tbi").is_err());
}

#[test]
fn remote_source_editor_requires_complete_reference_companions() {
    let editor = RemoteSourceEditor {
        source_url: "https://example.test/reads.cram".to_owned(),
        reference_index_url: "https://example.test/reference.custom.fai".to_owned(),
        ..RemoteSourceEditor::default()
    };
    assert!(validate_remote_source_editor(&editor).is_err());
}

#[test]
fn remote_source_editor_ignores_fields_hidden_after_changing_source_type() {
    let editor = RemoteSourceEditor {
        kind: RemoteSourceKind::IndexedTrack,
        source_url: "https://example.test/archive.tdf".to_owned(),
        index_url: String::new(),
        reference_url: "not a visible field".to_owned(),
        reference_index_url: "not a visible field".to_owned(),
        format: None,
        error: None,
    };
    let request = validate_remote_source_editor(&editor).unwrap();
    assert_eq!(request.index_url, None);
    assert_eq!(request.reference_url, None);
    assert_eq!(request.reference_index_url, None);

    let session_editor = RemoteSourceEditor {
        kind: RemoteSourceKind::Session,
        source_url: "https://example.test/sessions/study.xml?token=secret".to_owned(),
        index_url: "not a visible field".to_owned(),
        ..RemoteSourceEditor::default()
    };
    let session_request = validate_remote_source_editor(&session_editor).unwrap();
    assert_eq!(session_request.kind, RemoteSourceKind::Session);
    assert_eq!(session_request.index_url, None);

    assert_eq!(
        crate::sources::classify_dropped_file(std::path::Path::new("reads.sam")),
        crate::sources::DroppedFileKind::Alignment
    );
    assert_eq!(
        crate::sources::classify_dropped_file(std::path::Path::new("genome.fa.gz")),
        crate::sources::DroppedFileKind::Reference
    );
}

#[test]
fn gwas_inspector_preserves_exact_source_p_value_and_all_columns() {
    let inspector = GwasInspectorSnapshot {
        track_name: "association study".to_owned(),
        query: Arc::new(rgv_hts::GwasQuery {
            records: vec![rgv_hts::GwasRecord {
                contig: "chr6".to_owned(),
                position: 99,
                identifier: "rs-test".to_owned(),
                p_value: 1e-300,
                minus_log10_p: 300.0,
                fields: vec![
                    ("CHR".to_owned(), "chr6".to_owned()),
                    ("BP".to_owned(), "100".to_owned()),
                    ("SNP".to_owned(), "rs-test".to_owned()),
                    ("P".to_owned(), "1.0000e-300".to_owned()),
                    ("BETA".to_owned(), "-0.125".to_owned()),
                ],
            }],
            provenance: rgv_hts::GwasQueryProvenance {
                records_examined: 500_000,
                records_retained: 250_000,
                source_rows_ignored: 2,
                records_truncated: true,
            },
        }),
        record_index: 0,
        settings: GwasTrackSettings {
            maximum_score: 25.0,
            automatic_maximum: false,
            ..GwasTrackSettings::default()
        },
    };

    let fields = gwas_inspector_fields(&inspector);
    assert!(fields.contains(&("Exact source p-value".to_owned(), "1.0000e-300".to_owned())));
    assert!(fields.contains(&("Source column · BETA".to_owned(), "-0.125".to_owned())));
    assert!(fields.iter().any(|(label, value)| {
        label == "Query provenance"
            && value.contains("250000 retained / 500000 examined")
            && value.contains("cap applied")
    }));
    let document = gwas_inspector_document(&inspector);
    assert_eq!(
        document
            .raw_fields
            .iter()
            .map(|field| (field.label.as_str(), field.complete_copy_value()))
            .collect::<Vec<_>>(),
        vec![
            ("CHR", "chr6".to_owned()),
            ("BP", "100".to_owned()),
            ("SNP", "rs-test".to_owned()),
            ("P", "1.0000e-300".to_owned()),
            ("BETA", "-0.125".to_owned()),
        ]
    );
    assert!(
        document
            .notices
            .iter()
            .any(|notice| notice.id == "gwas-query-bound")
    );
    assert_eq!(document.flatten_automation_fields(), fields);
}

#[test]
fn gwas_picking_uses_both_point_position_and_transformed_height() {
    let viewport = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 200).unwrap(),
        1_000.0,
    )
    .unwrap();
    let records = vec![
        rgv_hts::GwasRecord {
            contig: "chr1".to_owned(),
            position: 150,
            identifier: "low".to_owned(),
            p_value: 0.1,
            minus_log10_p: 1.0,
            fields: Vec::new(),
        },
        rgv_hts::GwasRecord {
            contig: "chr1".to_owned(),
            position: 150,
            identifier: "high".to_owned(),
            p_value: 1e-20,
            minus_log10_p: 20.0,
            fields: Vec::new(),
        },
    ];
    let settings = GwasTrackSettings::default();
    let x = viewport.pixel_at_genomic(150) as f32;
    // The scale the lane draws with: new tracks take it from the data.
    let high_y = gwas_point_y(
        20.0,
        100.0,
        200.0,
        rgv_layout::gwas_display_maximum(&records, &settings),
    );
    assert_eq!(
        gwas_record_index_at_point(&records, viewport, x, high_y, 100.0, 200.0, &settings),
        Some(1)
    );
    assert_eq!(
        gwas_record_index_at_point(
            &records,
            viewport,
            x + 50.0,
            high_y,
            100.0,
            200.0,
            &settings
        ),
        None
    );
}

#[test]
fn typed_bigbed_cli_and_session_restore_preserve_the_exact_schema() {
    let options = LaunchOptions::try_parse_from([
        "rgv-desktop",
        "--big-gene-pred",
        "genes.bb",
        "--big-narrow-peak",
        "peaks.bb",
    ])
    .unwrap();
    let (specifications, tracks) = build_track_specs(&options);
    assert_eq!(specifications.len(), 2);
    assert_eq!(specifications[0].kind, TrackSpecKind::BigGenePred);
    assert_eq!(specifications[1].kind, TrackSpecKind::BigNarrowPeak);
    assert_eq!(tracks.tracks()[0].kind, TrackKind::GeneModel);
    assert_eq!(tracks.tracks()[0].format, Some(TrackFormat::BigGenePred));
    assert_eq!(tracks.tracks()[1].kind, TrackKind::Feature);
    assert_eq!(tracks.tracks()[1].format, Some(TrackFormat::BigNarrowPeak));

    let mut session = SessionDocument::new(SessionLocus {
        contig: "chr1".to_owned(),
        start: 0,
        end: 100,
    });
    for track in tracks.tracks() {
        session.tracks.push(track.clone());
    }
    let (restored, _) = session_track_specs(&session);
    assert_eq!(restored[0].kind, TrackSpecKind::BigGenePred);
    assert_eq!(restored[1].kind, TrackSpecKind::BigNarrowPeak);
}

#[test]
fn broad_peak_and_psl_cli_use_typed_feature_sources() {
    let options = LaunchOptions::try_parse_from([
        "rgv-desktop",
        "--broad-peak",
        "regions.broadPeak",
        "--psl",
        "alignments.psl",
    ])
    .unwrap();
    let (specifications, tracks) = build_track_specs(&options);
    assert_eq!(specifications.len(), 2);
    assert_eq!(specifications[0].kind, TrackSpecKind::BroadPeak);
    assert_eq!(specifications[1].kind, TrackSpecKind::Psl);
    assert!(
        tracks
            .tracks()
            .iter()
            .all(|track| track.kind == TrackKind::Feature)
    );
}

#[test]
fn gwas_cli_and_session_restore_use_the_first_class_track() {
    let options = LaunchOptions::try_parse_from([
        "rgv-desktop",
        "--gwas",
        "study.assoc.gz",
        "--gwas",
        "replication.gwas",
    ])
    .unwrap();
    let (specifications, tracks) = build_track_specs(&options);
    assert_eq!(specifications.len(), 2);
    assert!(
        specifications
            .iter()
            .all(|specification| specification.kind == TrackSpecKind::Gwas)
    );
    assert!(
        tracks
            .tracks()
            .iter()
            .all(|track| track.kind == TrackKind::Gwas)
    );

    let mut session = SessionDocument::new(SessionLocus {
        contig: "chr6".to_owned(),
        start: 0,
        end: 100,
    });
    session.tracks.push(tracks.tracks()[0].clone());
    let (restored, _) = session_track_specs(&session);
    assert_eq!(restored[0].kind, TrackSpecKind::Gwas);
}

#[test]
fn tdf_cli_and_session_restore_use_the_indexed_quantitative_source() {
    let options =
        LaunchOptions::try_parse_from(["rgv-desktop", "--tdf", "archived-signal.tdf"]).unwrap();
    let (specifications, tracks) = build_track_specs(&options);
    assert_eq!(specifications.len(), 1);
    assert_eq!(specifications[0].kind, TrackSpecKind::Tdf);
    assert_eq!(tracks.tracks()[0].kind, TrackKind::Quantitative);

    let mut session = SessionDocument::new(SessionLocus {
        contig: "chr1".to_owned(),
        start: 0,
        end: 100,
    });
    let mut first = tracks.tracks()[0].clone();
    first.name = "sample one".to_owned();
    first.format = Some(TrackFormat::TdfChannel { index: 0 });
    let mut second = first.clone();
    second.id = TrackId::new(2);
    second.name = "sample two".to_owned();
    second.format = Some(TrackFormat::TdfChannel { index: 1 });
    session.tracks.extend([first, second]);
    let (restored, _) = session_track_specs(&session);
    assert_eq!(restored[0].kind, TrackSpecKind::TdfChannel { index: 0 });
    assert_eq!(restored[1].kind, TrackSpecKind::TdfChannel { index: 1 });
    assert_eq!(
        tdf_channel_display_name("archive.tdf", "", 2),
        "archive.tdf · channel 3"
    );
}

#[test]
fn tdf_channel_expansion_is_source_ordered_and_preserves_settings() {
    let mut parent = TrackConfig::new(
        TrackId::new(5),
        "archive.tdf".to_owned(),
        TrackKind::Quantitative,
        TrackSource::Local {
            path: "archive.tdf".to_owned(),
        },
    );
    parent.quantitative.display_mode = QuantitativeDisplayMode::Line;
    let names = vec![
        "first".to_owned(),
        "selected".to_owned(),
        "third".to_owned(),
    ];
    let expansion =
        build_tdf_channel_expansion(&parent, Path::new("archive.tdf"), &names, 1, 10).unwrap();
    assert_eq!(expansion.selected_name, "selected");
    assert_eq!(
        expansion
            .specifications
            .iter()
            .map(|specification| (specification.id, specification.kind))
            .collect::<Vec<_>>(),
        [
            (TrackId::new(10), TrackSpecKind::TdfChannel { index: 0 }),
            (TrackId::new(11), TrackSpecKind::TdfChannel { index: 2 })
        ]
    );
    assert!(expansion.children.iter().all(|track| {
        track.quantitative.display_mode == QuantitativeDisplayMode::Line
            && matches!(track.format, Some(TrackFormat::TdfChannel { .. }))
    }));

    let mut collection = TrackCollection::default();
    collection.push(parent);
    collection.insert_after(TrackId::new(5), expansion.children);
    assert!(collection.move_track(TrackId::new(5), 1));
    assert_eq!(
        collection
            .tracks()
            .iter()
            .map(|track| track.name.as_str())
            .collect::<Vec<_>>(),
        ["first", "archive.tdf", "third"]
    );
}

#[test]
fn quantitative_inspector_exposes_tdf_channel_and_resolution() {
    let inspector = QuantitativeInspectorSnapshot {
        track_name: "archive".to_owned(),
        query: Arc::new(rgv_hts::QuantitativeQuery {
            records: vec![rgv_hts::QuantitativeRecord {
                start: 100,
                end: 110,
                value: 4.5,
            }],
            provenance: rgv_hts::QuantitativeQueryProvenance {
                records_examined: 1,
                records_retained: 1,
                ..rgv_hts::QuantitativeQueryProvenance::default()
            },
            source_metadata: Some(rgv_hts::QuantitativeSourceMetadata::Tdf(
                rgv_hts::TdfQueryMetadata {
                    version: 4,
                    genome_id: Some("hg38".to_owned()),
                    data_type: "OTHER".to_owned(),
                    selected_track_name: "sample one".to_owned(),
                    selected_track_index: 0,
                    track_count: 2,
                    dataset: "/chr1/z3/mean".to_owned(),
                    zoom: Some(3),
                    window_function: "mean".to_owned(),
                    compressed: true,
                    total_count: None,
                },
            )),
        }),
        record_index: 0,
        selected_position: 105,
        operand: None,
        settings: QuantitativeTrackSettings::default(),
    };
    let fields = quantitative_inspector_fields(&inspector);
    assert!(fields.contains(&("TDF channel".to_owned(), "sample one".to_owned())));
    assert!(fields.iter().any(|(label, value)| {
        label == "TDF resolution" && value.contains("zoom 3") && value.contains("mean")
    }));
    assert!(fields.contains(&("TDF genome".to_owned(), "hg38".to_owned())));
    let document = quantitative_inspector_document(&inspector);
    assert!(
        document
            .sections
            .iter()
            .any(|section| section.id == "quantitative-source")
    );
    assert!(document.all_fields().any(|field| {
        field.label == "Source value" && field.provenance == InspectorProvenance::Source
    }));
    assert!(document.all_fields().any(|field| {
        field.label == "Displayed scale"
            && matches!(field.provenance, InspectorProvenance::Aggregated(_))
    }));
    assert_eq!(document.flatten_automation_fields(), fields);

    let derived = QuantitativeInspectorSnapshot {
        operand: Some(QuantitativeOperandSnapshot {
            name: "control".to_owned(),
            value: Some(1.5),
        }),
        settings: QuantitativeTrackSettings {
            arithmetic: QuantitativeArithmetic::Subtract,
            ..QuantitativeTrackSettings::default()
        },
        ..inspector.clone()
    };
    let derived_document = quantitative_inspector_document(&derived);
    assert!(derived_document.sections.iter().any(|section| {
        section.id == "quantitative-derived"
            && section.fields.iter().any(|field| {
                field.label == "Derived value"
                    && matches!(field.provenance, InspectorProvenance::Aggregated(_))
            })
    }));

    let unavailable_derived = QuantitativeInspectorSnapshot {
        operand: Some(QuantitativeOperandSnapshot {
            name: "control".to_owned(),
            value: None,
        }),
        ..derived
    };
    let unavailable_document = quantitative_inspector_document(&unavailable_derived);
    assert!(unavailable_document.all_fields().any(|field| {
        field.label == "Derived value"
            && matches!(field.value, InspectorValue::Missing { .. })
            && matches!(field.provenance, InspectorProvenance::Missing(_))
    }));
}

#[test]
fn igv_genomes_are_recognised_filtered_and_accepted_at_launch() {
    use crate::workspace::genomes::{HostedGenomes, is_igv_genome_description};

    let directory = tempfile::tempdir().unwrap();
    let igv = directory.path().join("hg38.json");
    std::fs::write(&igv, r#"{"id":"hg38","twoBitURL":"hg38.2bit"}"#).unwrap();
    let other = directory.path().join("session.json");
    std::fs::write(&other, r#"{"schema_version":1}"#).unwrap();
    assert!(is_igv_genome_description(&igv));
    assert!(!is_igv_genome_description(&other));
    assert!(!is_igv_genome_description(
        &directory.path().join("absent.json")
    ));

    let entries = rgv_core::parse_igv_genome_list(
        "Human (GRCh38/hg38)\thttps://x/hg38.json\thg38\n\
         Mouse (GRCm39/mm39)\thttps://x/mm39.json\tmm39\n",
    );
    let ids = |filter: &str| {
        HostedGenomes::matching(&entries, filter)
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(""), ["hg38", "mm39"]);
    assert_eq!(ids(" MOUSE "), ["mm39"]);
    assert_eq!(ids("hg"), ["hg38"]);
    assert!(ids("zebrafish").is_empty());

    let options = LaunchOptions::try_parse_from(["rgv-desktop", "--genome", "hg38"]).unwrap();
    assert_eq!(options.genome.as_deref(), Some("hg38"));
    assert!(
        LaunchOptions::try_parse_from([
            "rgv-desktop",
            "--genome",
            "hg38",
            "--genome-config",
            "genome.json"
        ])
        .is_err()
    );
}

#[test]
fn alignment_sources_are_recognised_as_cram_by_path_or_url() {
    use crate::workspace::alignments::alignment_source_is_cram;

    assert!(alignment_source_is_cram("/data/sample.CRAM"));
    assert!(alignment_source_is_cram(
        "https://example.org/sample.cram?X-Amz-Signature=abc.bam"
    ));
    assert!(!alignment_source_is_cram("/data/sample.bam"));
    assert!(!alignment_source_is_cram(
        "https://example.org/sample.bam?name=x.cram"
    ));
}

#[test]
fn imported_igv_sessions_take_their_reference_from_the_named_genome() {
    use crate::workspace::genomes::apply_genome_to_imported_session;

    let xml = r#"<Session genome="hg38" locus="chr1:100-200" version="8">
        <Resources><Resource path="reads.bam"/></Resources></Session>"#;
    let imported = SessionDocument::import_igv_with_report(xml).unwrap();
    let (mut document, mut report) = (imported.document, imported.report);
    assert!(document.reference.is_none());
    assert_eq!(document.genome_name.as_deref(), Some("hg38"));
    assert!(
        report
            .approximated
            .iter()
            .any(|notice| notice.starts_with("Session.genome identifier"))
    );

    let configuration = GenomeConfiguration {
        schema_version: rgv_core::GENOME_CONFIGURATION_SCHEMA_VERSION,
        name: "Human (GRCh38/hg38)".to_owned(),
        assembly_identity: None,
        reference: TrackSource::Remote {
            url: "https://example.org/hg38.2bit".to_owned(),
        },
        reference_index: Some("/cache/hg38.chrom.sizes".to_owned()),
        cytobands: Some(TrackSource::Local {
            path: "/cache/cytobands.txt".to_owned(),
        }),
        contig_aliases: ContigAliases::from([("1".to_owned(), "chr1".to_owned())]),
        chromosome_order: Vec::new(),
        default_annotations: Vec::new(),
        asset_provenance: Vec::new(),
    };
    apply_genome_to_imported_session(&mut document, &mut report, &configuration);
    assert_eq!(document.reference, Some(configuration.reference.clone()));
    assert_eq!(
        document.remote_reference_index_url.as_deref(),
        Some("/cache/hg38.chrom.sizes")
    );
    assert_eq!(document.cytobands, configuration.cytobands);
    assert_eq!(
        document.contig_aliases.get("1").map(String::as_str),
        Some("chr1")
    );
    assert_eq!(document.genome_name.as_deref(), Some("Human (GRCh38/hg38)"));
    assert!(
        !report
            .approximated
            .iter()
            .any(|notice| notice.starts_with("Session.genome identifier"))
    );
    assert!(
        report
            .imported
            .iter()
            .any(|notice| notice.contains("hosted genome"))
    );
}

#[test]
fn dropped_files_are_classified_by_the_shared_source_table() {
    let kind = |name: &str| classify_dropped_file(Path::new(name));
    assert_eq!(kind("reads.bam"), DroppedFileKind::Alignment);
    assert_eq!(kind("READS.CRAM"), DroppedFileKind::Alignment);
    assert_eq!(kind("genome.fa"), DroppedFileKind::Reference);
    assert_eq!(kind("genome.2bit"), DroppedFileKind::Reference);
    assert_eq!(
        kind("genome.fa.gz"),
        classify_genomic_source("genome.fa.gz").map_or(DroppedFileKind::Track, |classified| {
            if classified.format == GenomicSourceFormat::Fasta {
                DroppedFileKind::Reference
            } else {
                DroppedFileKind::Track
            }
        }),
        "compressed spellings follow the shared table, not a private one"
    );
    assert_eq!(kind("hg38.rgvgenome"), DroppedFileKind::GenomeConfiguration);
    assert_eq!(kind("project.json"), DroppedFileKind::Json);
    assert_eq!(kind("session.xml"), DroppedFileKind::IgvSession);
    assert_eq!(kind("calls.vcf.gz"), DroppedFileKind::Track);
    assert_eq!(kind("notes.txt"), DroppedFileKind::Track);
}

#[test]
fn dropped_json_is_identified_from_one_parse() {
    assert_eq!(
        classify_dropped_json(r#"{"id":"hg38","fastaURL":"https://example.org/hg38.fa"}"#),
        DroppedJsonKind::IgvGenome
    );
    assert_eq!(
        classify_dropped_json(r#"{"name":"mm39","twoBitURL":"mm39.2bit"}"#),
        DroppedJsonKind::IgvGenome
    );
    assert_eq!(
        classify_dropped_json(
            r#"{"schema_version":1,"name":"hg38","reference":{"kind":"local","path":"a.fa"}}"#
        ),
        DroppedJsonKind::GenomeConfiguration
    );
    let session = SessionDocument::new(SessionLocus {
        contig: "chr1".into(),
        start: 0,
        end: 100,
    })
    .to_json()
    .unwrap();
    assert_eq!(classify_dropped_json(&session), DroppedJsonKind::Session);
    // Unparseable or unexpected documents go to the session loader, which reports the error.
    // A session IGV saved as JSON, with a hosted genome id or an expanded reference. The
    // latter has `reference` and no `locus`, and must not be taken for a genome configuration.
    for igv_session in [
        r#"{"genome":"hg19","locus":"chr1:1-100","tracks":[]}"#,
        r#"{"reference":{"fastaURL":"https://example.org/g.fa"},"tracks":[{"type":"wig","url":"a.bw"}]}"#,
    ] {
        assert_eq!(
            classify_dropped_json(igv_session),
            DroppedJsonKind::IgvSession,
            "{igv_session}"
        );
    }
    // An IGV genome description also lists tracks, but names its sequence at the top level.
    assert_eq!(
        classify_dropped_json(r#"{"id":"hg38","fastaURL":"x.fa","tracks":[]}"#),
        DroppedJsonKind::IgvGenome
    );
    assert_eq!(classify_dropped_json("not json"), DroppedJsonKind::Session);
    assert_eq!(classify_dropped_json("[1,2]"), DroppedJsonKind::Session);
    assert_eq!(
        classify_dropped_json(r#"{"fastaURL":"  "}"#),
        DroppedJsonKind::Session
    );
}

#[test]
fn unusable_cytobands_are_reported_instead_of_only_logged() {
    let dictionary = || ReferenceDictionary::from_contigs([("chr1".to_owned(), 1_000)]);
    let directory = tempfile::tempdir().unwrap();

    let (assembly, failure) = load_assembly_reporting("test", dictionary(), None);
    assert!(failure.is_none());
    assert!(!assembly.has_cytobands());

    let missing = directory.path().join("missing.txt");
    let (assembly, failure) = load_assembly_reporting("test", dictionary(), Some(&missing));
    assert!(
        !assembly.has_cytobands(),
        "the plain ideogram is the fallback"
    );
    let failure = failure.expect("a missing cytoband file is reported");
    assert!(failure.contains("Could not load cytobands"));
    assert!(failure.contains("missing.txt"));

    let malformed = directory.path().join("bands.txt");
    std::fs::write(&malformed, "chr1\tnot-a-number\t100\tp1\tgneg\n").unwrap();
    let (_, failure) = load_assembly_reporting("test", dictionary(), Some(&malformed));
    assert!(failure.is_some(), "a malformed cytoband file is reported");

    let valid = directory.path().join("valid.txt");
    std::fs::write(
        &valid,
        "chr1\t0\t500\tp1\tgneg\nchr1\t500\t1000\tq1\tgpos50\n",
    )
    .unwrap();
    let (assembly, failure) = load_assembly_reporting("test", dictionary(), Some(&valid));
    assert_eq!(failure, None);
    assert!(assembly.has_cytobands());
}

#[test]
fn showing_soft_masking_reopens_only_a_locally_read_two_bit_without_its_mask_tables() {
    use crate::action::track_settings::reference_needs_mask_tables;
    // A 2bit this process opened without mask tables: one reload, the first time.
    assert!(reference_needs_mask_tables("/ref/hg38.2bit", false));
    assert!(reference_needs_mask_tables(
        "https://example.org/hg38.2bit?sig=abc",
        false
    ));
    // Already reporting masks: the toggle is a redraw.
    assert!(!reference_needs_mask_tables("/ref/hg38.2bit", true));
    // A FASTA stores masking in its bases, so there is nothing more to read.
    assert!(!reference_needs_mask_tables("/ref/hg38.fa", false));
    assert!(!reference_needs_mask_tables("/ref/hg38.fa.gz", false));
    // A 2bit behind rgv-serve always reports its masking.
    assert!(!reference_needs_mask_tables(
        "rgv+ssh://cluster/ref/hg38.2bit",
        false
    ));
}

#[test]
fn an_unindexed_bam_notice_says_what_happened_and_how_to_avoid_it() {
    let notice =
        crate::workspace::alignment_management::sources::unindexed_bam_notice("sample.bam");
    assert!(notice.starts_with("sample.bam has no .bai or .csi index"));
    assert!(notice.contains("samtools index"));
}

#[test]
fn a_multiple_selection_opens_each_data_file_once_and_no_index_file() {
    let paths = [
        "/data/a.bam",
        "/data/a.bam.bai",
        "/data/b.cram",
        "/data/b.cram.crai",
        "/data/calls.vcf.gz",
        "/data/calls.vcf.gz.TBI",
        "/data/a.bam",
        "/data/genes.gtf.gz.csi",
    ]
    .map(std::path::PathBuf::from)
    .to_vec();
    assert_eq!(
        crate::sources::data_files_to_open(paths),
        ["/data/a.bam", "/data/b.cram", "/data/calls.vcf.gz"].map(std::path::PathBuf::from)
    );
    assert!(crate::sources::data_files_to_open(Vec::new()).is_empty());
}

#[test]
fn a_built_index_is_reported_by_file_name_with_what_to_do_next() {
    let status = crate::app::tasks::index_built_status(
        Path::new("/data/private/run7/reads.bam"),
        Path::new("/data/private/run7/reads.bam.bai"),
    );
    assert_eq!(
        status,
        "Built reads.bam.bai for reads.bam. Open the file again to read it through the index."
    );
    assert!(
        crate::workspace::alignment_management::sources::unindexed_bam_notice("reads.bam")
            .contains("Build index for a file")
    );
}

#[test]
fn a_track_url_that_does_not_name_its_format_takes_a_hint() {
    let editor = |url: &str, format| RemoteSourceEditor {
        kind: RemoteSourceKind::IndexedTrack,
        source_url: url.to_owned(),
        format,
        ..RemoteSourceEditor::default()
    };
    let opaque = "https://example.test/download?id=7";
    // Nothing says what it is: the dialog asks for the format rather than guessing.
    let error = validate_remote_source_editor(&editor(opaque, None)).unwrap_err();
    assert!(error.to_string().contains("choose its format"), "{error}");

    // The chosen format travels with the load and is what the track remembers.
    let request =
        validate_remote_source_editor(&editor(opaque, Some(GenomicSourceFormat::Bed))).unwrap();
    assert_eq!(request.format, Some(GenomicSourceFormat::Bed));
    assert_eq!(
        crate::ui::remote_source_loads(request)[0].kind,
        rgv_session::action::TrackLoadKind::IndexedAnnotation {
            remote_index_url: None,
            format: Some(GenomicSourceFormat::Bed),
        }
    );
    assert_eq!(
        crate::sources::inferred_desktop_track(Path::new(opaque), Some(GenomicSourceFormat::Bed))
            .unwrap(),
        (
            TrackSpecKind::Bed,
            TrackKind::Feature,
            Some(GenomicSourceFormat::Bed)
        )
    );

    // A `format=` parameter does the same without the dialog, and is remembered too, because
    // a saved project does not keep the query.
    let query = "https://example.test/download?id=7&format=bedgraph";
    assert!(validate_remote_source_editor(&editor(query, None)).is_ok());
    assert_eq!(
        crate::sources::inferred_desktop_track(Path::new(query), None).unwrap(),
        (
            TrackSpecKind::BedGraph,
            TrackKind::Quantitative,
            Some(GenomicSourceFormat::BedGraph)
        )
    );

    // A hint that agrees with the name adds nothing to remember; one that differs wins.
    let named = Path::new("https://example.test/regions.bed");
    assert_eq!(
        crate::sources::inferred_desktop_track(named, Some(GenomicSourceFormat::Bed))
            .unwrap()
            .2,
        None
    );
    assert_eq!(
        crate::sources::inferred_desktop_track(named, Some(GenomicSourceFormat::Gff3))
            .unwrap()
            .0,
        TrackSpecKind::Gff3
    );
    // A hint is not carried by the other source kinds.
    let alignment = validate_remote_source_editor(&RemoteSourceEditor {
        source_url: "https://example.test/reads.bam".to_owned(),
        format: Some(GenomicSourceFormat::Bed),
        ..RemoteSourceEditor::default()
    })
    .unwrap();
    assert_eq!(alignment.format, None);
}

/// A bigGenePred file named `.bb` opens as a gene-model track from what its autoSql declares.
#[test]
fn a_bigbed_named_plainly_opens_as_what_its_autosql_declares() {
    let mane = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/validation/assets/grch38/mane.bb");
    if !mane.is_file() {
        eprintln!("skipped: {} is not present", mane.display());
        return;
    }
    let declared = rgv_hts::local_bigbed_declared_format(&mane);
    let (kind, track_kind, remembered) =
        crate::sources::inferred_desktop_track(&mane, None).unwrap();
    match declared {
        rgv_hts::BigBedFeatureFormat::BigGenePred => {
            assert_eq!(
                (kind, track_kind),
                (TrackSpecKind::BigGenePred, TrackKind::GeneModel)
            );
        }
        rgv_hts::BigBedFeatureFormat::BigNarrowPeak => {
            assert_eq!(
                (kind, track_kind),
                (TrackSpecKind::BigNarrowPeak, TrackKind::Feature)
            );
        }
        rgv_hts::BigBedFeatureFormat::Bed => {
            assert_eq!(
                (kind, track_kind),
                (TrackSpecKind::BigBed, TrackKind::Feature)
            );
        }
    }
    assert_eq!(remembered, None);
    // UCSC names this table `manePred`; its columns are bigGenePred's.
    assert_eq!(declared, rgv_hts::BigBedFeatureFormat::BigGenePred);
    // A name that is not a file is left as plain bigBed.
    assert_eq!(
        crate::sources::inferred_desktop_track(Path::new("absent.bb"), None)
            .unwrap()
            .0,
        TrackSpecKind::BigBed
    );
}
