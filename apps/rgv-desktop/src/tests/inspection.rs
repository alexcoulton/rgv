use crate::display::alignment::parse_style_tag;
use crate::display::auxiliary::genomic_distance_to_interval;
use crate::inspection::document::{InspectorActionId, InspectorProvenance, InspectorValue};
use crate::inspection::model::{
    BoundedSequenceCopy, ChainDiagramSegment, InspectorSnapshot, SelectedSupplementaryChain,
    VariantAlignmentEvidence, VariantInspectorSnapshot,
};
use crate::inspection::read::{
    SubstitutionCountSource, aligned_event_sequence, alignment_edit_fields, alignment_edit_summary,
    alignment_inspector_document, auxiliary_tags_text, bounded_aligned_sequence_copy,
    bounded_auxiliary_value, bounded_oriented_sequence_copy, bounded_sequence_copy, format_cigar,
    inspector_cigar_value, modified_base_calls_text, read_event_details, sequence_copy_hover,
    truncate_string_to_bytes,
};
use crate::inspection::rna::{
    JunctionAnnotationContext, SashimiExportBundle, SashimiExportTrack,
    junction_annotation_context, junction_bed_export, paint_supplementary_chain_diagram,
    sashimi_export_display, sashimi_export_shared_maximum, sashimi_svg_export,
    segment_read_coordinates, selected_supplementary_chain, supplementary_chain_diagram,
    supplementary_chain_inspector_document,
};
use crate::inspection::variant::{
    bounded_variant_allele, format_genotype, variant_allele_evidence_summary, variant_details_text,
    variant_evidence_export_tsv, variant_export_file_name, variant_genotype_export_tsv,
    variant_genotype_group_label, variant_genotype_group_rank, variant_inspector_fields,
    variant_inspector_presentation_document,
};
use crate::launch::{
    RunMarker, autosave_directory, autosave_group_prefix, autosave_snapshot_path,
    discover_recovery_candidates, prune_autosaves,
};
use crate::ui::track_settings::build_variant_predicate;
use crate::{
    AUXILIARY_TAGS_COPY_BYTES, AUXILIARY_VALUE_DISPLAY_BYTES, MAX_RNA_EXPORT_BYTES,
    MAX_VARIANT_EXPORT_BYTES, SEQUENCE_COPY_BASES, VARIANT_ALLELE_PREVIEW_BASES,
    VariantPredicateOperator, apply_accessibility_preferences,
};
use rgv_core::{
    ContigId, DesktopSettings, GenomicInterval, JunctionDisplayMode, SashimiCountMode,
    SashimiScaleMode, SessionFilters, TrackCollection, TrackConfig, TrackId, TrackKind,
    TrackSource, VariantFieldComparison, VariantFieldPredicate, VariantFieldScope,
    VariantGenotypeGrouping, VariantMissingValueRule, VariantTrackSettings, Viewport,
};
use rgv_engine::{TrackSnapshot, TrackSnapshotData};
use rgv_hts::{
    AlignmentRecord, AuxValue, CigarOpKind, ReferenceSlice, SequenceData, SupplementarySegment,
};
use rgv_layout::{JunctionAnnotationLookup, JunctionAnnotationStatus, JunctionArcComponent};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn pathological_cigar_is_summarized_without_losing_exact_copy_text() {
    let cigar = (0..70_000)
        .map(|index| rgv_hts::CigarOp {
            kind: if index % 2 == 0 {
                CigarOpKind::Match
            } else {
                CigarOpKind::Insertion
            },
            len: 1,
        })
        .collect::<Vec<_>>();
    let exact = format_cigar(&cigar);
    let summary = inspector_cigar_value(&cigar, &exact);
    assert!(summary.starts_with("70000 operations"));
    assert!(summary.contains("70000 bp query span"));
    assert!(summary.contains("35000 bp reference span"));
    assert!(summary.len() < 320);
    assert!(exact.len() > 100_000);
}

#[test]
fn ordinary_cigar_remains_inline() {
    let cigar = vec![rgv_hts::CigarOp {
        kind: CigarOpKind::Match,
        len: 100,
    }];
    let exact = format_cigar(&cigar);
    assert_eq!(inspector_cigar_value(&cigar, &exact), "100M");
}

#[test]
fn junction_inspector_names_the_focused_component_and_its_support() {
    let junction = rgv_hts::JunctionEvidence {
        positive_depth: 7,
        negative_depth: 3,
        unknown_depth: 2,
        ..rgv_hts::JunctionEvidence::default()
    };
    assert_eq!(
        crate::inspection::inspector_controller::focused_junction_component_value(
            JunctionArcComponent::Positive,
            &junction,
        ),
        "positive strand · 7 supporting reads"
    );
    assert_eq!(
        crate::inspection::inspector_controller::focused_junction_component_value(
            JunctionArcComponent::Negative,
            &junction,
        ),
        "negative strand · 3 supporting reads"
    );
    assert_eq!(
        crate::inspection::inspector_controller::focused_junction_component_value(
            JunctionArcComponent::Unknown,
            &junction,
        ),
        "unknown strand · 2 supporting reads"
    );
}

#[test]
fn junction_annotation_requires_adjacent_exons_from_the_same_transcript() {
    let mut configs = TrackCollection::default();
    configs.push(TrackConfig::new(
        TrackId::new(7),
        "Genes".to_owned(),
        TrackKind::GeneModel,
        TrackSource::Local {
            path: "genes.gtf".to_owned(),
        },
    ));
    let exon = |start, end, transcript: &str, gene: &str| rgv_hts::FeatureRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        name: Some(gene.to_owned()),
        feature_type: Some("exon".to_owned()),
        score: None,
        strand: rgv_hts::Strand::Forward,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes: vec![
            ("transcript_id".to_owned(), transcript.to_owned()),
            ("gene_name".to_owned(), gene.to_owned()),
        ],
    };
    let snapshots = vec![TrackSnapshot {
        id: TrackId::new(7),
        name: "Genes".to_owned(),
        data: TrackSnapshotData::Features(vec![
            exon(100, 200, "tx1", "GENE1"),
            exon(300, 400, "tx1", "GENE1"),
            exon(500, 600, "tx2", "GENE2"),
        ]),
        contig_absent: false,
        nearest: None,
    }];
    let loaded = GenomicInterval::new(ContigId::new(0), 0, 1_000).unwrap();
    let viewport = GenomicInterval::new(ContigId::new(0), 50, 900).unwrap();
    let context = junction_annotation_context(
        &configs,
        &snapshots,
        &BTreeMap::from([(TrackId::new(7), loaded)]),
        viewport,
    );
    assert_eq!(
        context.status(200, 300),
        JunctionAnnotationStatus::Annotated
    );
    assert_eq!(context.labels(200, 300), &["GENE1"]);
    assert_eq!(context.status(400, 500), JunctionAnnotationStatus::Novel);

    let incomplete = junction_annotation_context(
        &configs,
        &snapshots,
        &BTreeMap::from([(TrackId::new(7), viewport)]),
        viewport,
    );
    assert_eq!(
        incomplete.status(400, 500),
        JunctionAnnotationStatus::Unknown
    );
}

#[test]
fn junction_annotation_keeps_the_transcripts_of_one_gene_apart() {
    // GTF and GFF3 transcripts are drawn as one record each, with their exons as blocks and
    // the gene's name: junctions join exons of one transcript, never of two.
    let mut configs = TrackCollection::default();
    configs.push(TrackConfig::new(
        TrackId::new(7),
        "Genes".to_owned(),
        TrackKind::GeneModel,
        TrackSource::Local {
            path: "genes.gtf".to_owned(),
        },
    ));
    let transcript = |blocks: Vec<(u64, u64)>, transcript: &str| rgv_hts::FeatureRecord {
        contig: "chr1".to_owned(),
        start: blocks[0].0,
        end: blocks[blocks.len() - 1].1,
        name: Some("GENE1".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: rgv_hts::Strand::Forward,
        blocks,
        coding_interval: None,
        peak: None,
        attributes: vec![
            ("gene_name".to_owned(), "GENE1".to_owned()),
            ("transcript_id".to_owned(), transcript.to_owned()),
        ],
    };
    let snapshots = vec![TrackSnapshot {
        id: TrackId::new(7),
        name: "Genes".to_owned(),
        data: TrackSnapshotData::Features(vec![
            transcript(vec![(100, 200), (300, 400)], "tx1"),
            transcript(vec![(150, 250), (500, 600)], "tx2"),
        ]),
        contig_absent: false,
        nearest: None,
    }];
    let loaded = GenomicInterval::new(ContigId::new(0), 0, 1_000).unwrap();
    let viewport = GenomicInterval::new(ContigId::new(0), 50, 900).unwrap();
    let context = junction_annotation_context(
        &configs,
        &snapshots,
        &BTreeMap::from([(TrackId::new(7), loaded)]),
        viewport,
    );
    assert_eq!(
        context.status(200, 300),
        JunctionAnnotationStatus::Annotated
    );
    assert_eq!(
        context.status(250, 500),
        JunctionAnnotationStatus::Annotated
    );
    assert_eq!(context.status(250, 300), JunctionAnnotationStatus::Novel);
    assert_eq!(context.status(400, 500), JunctionAnnotationStatus::Novel);
}

#[test]
fn rna_exports_preserve_filters_annotation_scaling_and_bounds() {
    let interval = GenomicInterval::new(ContigId::new(0), 100, 400).unwrap();
    let junctions = rgv_hts::JunctionSummary {
        junctions: vec![rgv_hts::JunctionEvidence {
            start: 200,
            end: 300,
            depth: 10,
            minimum_left_flank: 12,
            minimum_right_flank: 14,
            positive_depth: 10,
            tagged_positive_depth: 10,
            ..rgv_hts::JunctionEvidence::default()
        }],
        provenance: rgv_hts::JunctionProvenance {
            eligible_records: 20,
            spliced_records: 10,
            supporting_spliced_records: 10,
            junction_observations_examined: 10,
            junction_observations_retained: 10,
            minimum_flank: 8,
            normalization_mapped_records: Some(1_000_000),
            all_eligible_records: true,
            ..rgv_hts::JunctionProvenance::default()
        },
    };
    let filters = SessionFilters {
        minimum_junction_depth: 5,
        minimum_junction_flank: 8,
        junction_display_mode: JunctionDisplayMode::Expanded,
        sashimi_scale_mode: SashimiScaleMode::Shared,
        sashimi_count_mode: SashimiCountMode::CountsPerMillion,
        ..SessionFilters::default()
    };
    let track = SashimiExportTrack {
        id: TrackId::new(1),
        name: "RNA sample".to_owned(),
        junctions,
        filters,
        presentation: None,
    };
    let annotations = JunctionAnnotationContext {
        lookup: JunctionAnnotationLookup::new([(200, 300)], 1, true),
        labels: BTreeMap::from([((200, 300), vec!["GENE1".to_owned()])]),
        source_records_truncated: false,
    };
    let bed = junction_bed_export(&track, "chr1", interval, &annotations);
    assert!(bed.contains("# filters\tminimum_depth=5\tminimum_flank=8"));
    assert!(bed.contains("chr1\t200\t300\tjunction_201_300"));
    // Every junction is listed with its drawn strand, strand source, motif and lane state.
    assert!(bed.contains("\tannotated\tGENE1\ttag\tunavailable\tshown\n"));
    assert!(bed.contains("chr1\t200\t300\tjunction_201_300\t10\t+\t"));
    assert!(bed.len() <= MAX_RNA_EXPORT_BYTES);

    let bundle = SashimiExportBundle {
        tracks: vec![
            track.clone(),
            SashimiExportTrack {
                id: TrackId::new(2),
                name: "RNA sample 2".to_owned(),
                ..track
            },
        ],
        omitted_tracks: 2,
        viewport: Viewport::new(interval, 800.0).unwrap(),
        contig_name: "chr&1".to_owned(),
        annotations,
    };
    assert_eq!(
        sashimi_export_shared_maximum(&bundle, SashimiCountMode::CountsPerMillion),
        Some(10.0)
    );
    let (display, width, height) = sashimi_export_display(&bundle);
    assert_eq!(width, 800);
    assert!(height > 300);
    assert!(!display.rectangles.is_empty());
    let svg = sashimi_svg_export(&display, width, height, &bundle);
    assert!(svg.contains("locus chr&amp;1:101-400"));
    assert!(svg.contains("RNA sample"));
    assert!(svg.ends_with("</svg>\n"));
    assert!(svg.len() <= MAX_RNA_EXPORT_BYTES);
}

#[test]
fn variant_picking_distance_and_genotype_formatting_preserve_half_open_phasing() {
    assert_eq!(genomic_distance_to_interval(99, 100, 110), 1);
    assert_eq!(genomic_distance_to_interval(100, 100, 110), 0);
    assert_eq!(genomic_distance_to_interval(109, 100, 110), 0);
    assert_eq!(genomic_distance_to_interval(110, 100, 110), 1);
    let genotype = rgv_hts::VariantGenotype {
        sample_index: 0,
        alleles: vec![
            rgv_hts::VariantGenotypeAllele {
                index: Some(0),
                phased: false,
            },
            rgv_hts::VariantGenotypeAllele {
                index: Some(1),
                phased: true,
            },
            rgv_hts::VariantGenotypeAllele {
                index: None,
                phased: false,
            },
        ],
        fields: Vec::new(),
    };
    assert_eq!(format_genotype(&genotype), "GT=0|1/.");
    assert_eq!(
        bounded_variant_allele(&vec![b'A'; VARIANT_ALLELE_PREVIEW_BASES + 7]),
        format!("{}… (+7 bases)", "A".repeat(VARIANT_ALLELE_PREVIEW_BASES))
    );
}

#[test]
fn variant_predicate_drafts_are_typed_and_genotype_groups_are_stable() {
    assert_eq!(
        build_variant_predicate(
            VariantFieldScope::Info,
            "AF",
            VariantPredicateOperator::GreaterOrEqual,
            "0.2",
            VariantMissingValueRule::Exclude,
        )
        .unwrap(),
        VariantFieldPredicate {
            scope: VariantFieldScope::Info,
            key: "AF".to_owned(),
            comparison: VariantFieldComparison::GreaterOrEqual(0.2),
            missing: VariantMissingValueRule::Exclude,
        }
    );
    assert!(
        build_variant_predicate(
            VariantFieldScope::Format,
            "DP",
            VariantPredicateOperator::GreaterThan,
            "not-a-number",
            VariantMissingValueRule::Include,
        )
        .is_err()
    );
    let genotype = rgv_hts::VariantGenotype {
        sample_index: 0,
        alleles: vec![
            rgv_hts::VariantGenotypeAllele {
                index: Some(1),
                phased: false,
            },
            rgv_hts::VariantGenotypeAllele {
                index: Some(1),
                phased: true,
            },
        ],
        fields: Vec::new(),
    };
    assert_eq!(variant_genotype_group_rank(&genotype), 2);
    assert_eq!(variant_genotype_group_label(&genotype), "Hom-alt");
}

#[test]
fn variant_alignment_summary_is_observational_and_allele_specific_when_exact() {
    let mut record = rgv_hts::VariantRecord {
        contig: "chr1".to_owned(),
        start: 100,
        end: 101,
        id: None,
        reference: b"A".to_vec(),
        alternates: vec![b"T".to_vec()],
        quality: None,
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: Vec::new(),
        variant_types: vec![rgv_hts::VariantType::Snv],
        breakends: vec![rgv_hts::BreakendPartner {
            alternate_index: 0,
            contig: "chr2".to_owned(),
            position: 300,
            local_join_after_position: true,
            partner_join_after_position: false,
        }],
        breakpoint_orientations: vec![rgv_hts::BreakpointOrientation {
            local_join_after_position: false,
            partner_join_after_position: true,
            support: Some(8),
        }],
    };
    let bin = rgv_hts::PileupBin {
        alleles: rgv_hts::AlleleSupport {
            a: 8,
            t: 3,
            deletion: 2,
            insertion: 1,
            ..rgv_hts::AlleleSupport::default()
        },
        ..rgv_hts::PileupBin::default()
    };
    assert_eq!(
        variant_allele_evidence_summary(&record, 1, &bin),
        "ALT T: 3 of 11 base observations"
    );
    record.reference = b"AT".to_vec();
    record.alternates = vec![b"A".to_vec()];
    record.variant_types = vec![rgv_hts::VariantType::Deletion];
    assert_eq!(
        variant_allele_evidence_summary(&record, 1, &bin),
        "2 deletion observations"
    );
    let inspector = VariantInspectorSnapshot {
        track_name: "calls\tcohort".to_owned(),
        query: Arc::new(rgv_hts::VariantQuery {
            header: rgv_hts::VariantHeader {
                samples: vec!["sample-1".to_owned()],
                ..rgv_hts::VariantHeader::default()
            },
            records: vec![record.clone()],
            provenance: rgv_hts::VariantQueryProvenance::default(),
        }),
        record_index: 0,
        selected_sample_index: None,
        settings: VariantTrackSettings::default(),
    };
    let variant_tsv = variant_genotype_export_tsv(&inspector);
    assert!(variant_tsv.contains("# RGV selected variant and genotype export v1"));
    assert!(variant_tsv.contains("calls cohort"));
    assert!(variant_tsv.contains("breakend\t1\tafter\tchr2\t301\tbefore"));
    assert!(variant_tsv.contains("breakpoint_orientation\t1\tbefore\tafter\t8"));
    assert!(variant_tsv.len() <= MAX_VARIANT_EXPORT_BYTES);
    let details = variant_details_text(&variant_inspector_fields(&inspector, &record), &record);
    assert!(details.contains("local join after -> chr2:301 partner join before"));
    assert!(details.contains("local join before -> partner join after · support 8"));
    let evidence = VariantAlignmentEvidence {
        track_id: TrackId::new(1),
        track_name: "reads".to_owned(),
        position: 100,
        bin_start: 100,
        bin_end: 101,
        depth: 11,
        forward_depth: 6,
        reverse_depth: 5,
        allele_summary: "2 deletion observations".to_owned(),
        modification_series: 0,
        modification_calls: 0,
        pair_templates_sampled: 20,
        retained_records: 11,
        complete_individual_reads: true,
        complete_pileup: true,
    };
    let evidence_tsv = variant_evidence_export_tsv(&inspector, &[evidence]);
    assert!(evidence_tsv.contains("not an RGV variant call"));
    assert!(evidence_tsv.contains("reads\t101\t101\t11"));
    assert_eq!(
        variant_export_file_name(&inspector.query.records[0], "evidence"),
        "rgv-chr1-101-evidence.tsv"
    );
}

#[test]
fn read_event_details_and_preview_follow_cigar_coordinates() {
    let mut bases = vec![b'A'; 5];
    bases.extend(std::iter::repeat_n(b'C', 1_000));
    bases.extend(std::iter::repeat_n(b'G', 5));
    bases.extend_from_slice(b"TTTT");
    let record = AlignmentRecord {
        contig: ContigId::new(0),
        start: 100,
        end: 610,
        flags: rgv_hts::AlignmentFlags::from_bits(0),
        mapping_quality: Some(60),
        mate_contig: None,
        mate_start: None,
        template_length: 0,
        read_name: b"event-read".to_vec(),
        cigar: vec![
            rgv_hts::CigarOp {
                kind: CigarOpKind::SequenceMatch,
                len: 5,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::Insertion,
                len: 1_000,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::SequenceMatch,
                len: 5,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::Deletion,
                len: 500,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::SoftClip,
                len: 4,
            },
        ],
        sequence: SequenceData::Present {
            qualities: Some(vec![40; bases.len()]),
            bases,
        },
        auxiliary_fields: Vec::new(),
    };

    let insertion = read_event_details(&record, 1, None, None, "chr1").unwrap();
    assert_eq!(
        insertion.copy_sequence.as_deref().map(str::len),
        Some(1_000)
    );
    assert!(
        insertion
            .fields
            .iter()
            .any(|(label, value)| { label == "Sequence preview" && value.contains("+880 bases") })
    );
    let deletion = read_event_details(&record, 3, None, None, "chr1").unwrap();
    assert!(deletion.copy_sequence.is_none());
    assert!(
        deletion
            .fields
            .contains(&("Event locus".to_owned(), "chr1:111-610".to_owned()))
    );
    let clip = read_event_details(&record, 4, None, None, "chr1").unwrap();
    assert_eq!(clip.copy_sequence.as_deref(), Some("TTTT"));
    assert_eq!(
        aligned_event_sequence(b"AACG", Some(&[10, 20, 30, 40]), 0..2),
        (b"AA".to_vec(), Some(vec![10, 20]))
    );
}

#[test]
fn individual_substitution_selection_reports_exact_read_and_reference_evidence() {
    let interval = GenomicInterval::new(ContigId::new(0), 100, 110).unwrap();
    let reference = ReferenceSlice {
        interval,
        bases: vec![b'A'; 10],
    };
    let mut observed = vec![b'A'; 10];
    observed[4] = b'G';
    let record = AlignmentRecord {
        contig: ContigId::new(0),
        start: 100,
        end: 110,
        flags: rgv_hts::AlignmentFlags::from_bits(0),
        mapping_quality: Some(60),
        mate_contig: None,
        mate_start: None,
        template_length: 0,
        read_name: b"substitution-read".to_vec(),
        cigar: vec![rgv_hts::CigarOp {
            kind: CigarOpKind::Match,
            len: 10,
        }],
        sequence: SequenceData::Present {
            bases: observed,
            qualities: Some(vec![37; 10]),
        },
        auxiliary_fields: Vec::new(),
    };

    let details = read_event_details(&record, 0, Some(4), Some(&reference), "chr1").unwrap();
    for expected in [
        ("Selected event", "Base substitution"),
        ("Event locus", "chr1:105"),
        ("Aligned read position", "5"),
        ("Reference base", "A"),
        ("Observed base", "G"),
        ("Base quality", "37"),
        ("Substitution evidence", "read/reference comparison"),
    ] {
        assert!(
            details
                .fields
                .contains(&(expected.0.to_owned(), expected.1.to_owned()))
        );
    }
    assert_eq!(details.copy_sequence.as_deref(), Some("G"));

    let mut explicit = record.clone();
    explicit.cigar[0].kind = CigarOpKind::SequenceMismatch;
    let explicit_details = read_event_details(&explicit, 0, Some(3), None, "chr1").unwrap();
    assert!(explicit_details.fields.contains(&(
        "Substitution evidence".to_owned(),
        "explicit CIGAR X (unvalidated: a base is unavailable)".to_owned(),
    )));

    let conflict_reference = ReferenceSlice {
        interval,
        bases: vec![b'A'; 10],
    };
    let conflict =
        read_event_details(&explicit, 0, Some(3), Some(&conflict_reference), "chr1").unwrap();
    for expected in [
        ("Selected event", "Alignment encoding conflict"),
        ("Reference base", "A"),
        ("Observed base", "A"),
        ("CIGAR assertion", "X (mismatch)"),
        ("Observed comparison", "bases agree (A = A)"),
        (
            "Validation",
            "CIGAR X asserts a mismatch, but the loaded read and reference bases agree",
        ),
    ] {
        assert!(
            conflict
                .fields
                .contains(&(expected.0.to_owned(), expected.1.to_owned()))
        );
    }

    let mut contradicted_match = record.clone();
    contradicted_match.cigar[0].kind = CigarOpKind::SequenceMatch;
    let contradicted_match_details =
        read_event_details(&contradicted_match, 0, Some(4), Some(&reference), "chr1").unwrap();
    assert!(contradicted_match_details.fields.contains(&(
        "Selected event".to_owned(),
        "Alignment encoding conflict".to_owned(),
    )));
    assert!(
        contradicted_match_details
            .fields
            .contains(&("CIGAR assertion".to_owned(), "= (match)".to_owned()))
    );
}

#[test]
fn inspector_sequence_and_tag_copy_actions_are_bounded_and_oriented() {
    let forward = bounded_oriented_sequence_copy(b"AACG", false);
    assert_eq!(forward.text, "AACG");
    assert_eq!((forward.copied_bases, forward.total_bases), (4, 4));

    let reverse = bounded_oriented_sequence_copy(b"AACG", true);
    assert_eq!(reverse.text, "CGTT");
    assert_eq!((reverse.copied_bases, reverse.total_bases), (4, 4));

    let aligned = bounded_aligned_sequence_copy(b"AACG");
    assert_eq!(aligned.text, "AACG");

    let long_sequence = vec![b'A'; SEQUENCE_COPY_BASES + 17];
    let bounded = bounded_sequence_copy(&long_sequence);
    assert_eq!(bounded.text.len(), SEQUENCE_COPY_BASES);
    assert_eq!(bounded.copied_bases, SEQUENCE_COPY_BASES);
    assert_eq!(bounded.total_bases, SEQUENCE_COPY_BASES + 17);
    assert!(sequence_copy_hover(Some(&bounded), "read").contains("use export"));

    let tags = vec![
        ("AA".to_owned(), "A".repeat(600_000)),
        ("BB".to_owned(), "B".repeat(600_000)),
    ];
    let copied = auxiliary_tags_text(&tags);
    assert!(copied.starts_with("AA:"));
    assert!(copied.ends_with("1 tags omitted at the clipboard limit"));
    assert!(copied.len() < AUXILIARY_TAGS_COPY_BYTES);

    let unicode = "é".repeat(AUXILIARY_VALUE_DISPLAY_BYTES);
    let preview = bounded_auxiliary_value(&unicode);
    assert!(preview.is_char_boundary(preview.len()));
    assert!(preview.contains("bytes)"));
    let mut editor = "é".repeat(1_000);
    truncate_string_to_bytes(&mut editor, 1_024);
    assert_eq!(editor.len(), 1_024);
    assert!(editor.is_char_boundary(editor.len()));
}

#[test]
fn selected_chain_includes_current_and_declared_segments_with_error_provenance() {
    let record = AlignmentRecord {
        contig: ContigId::new(0),
        start: 100,
        end: 200,
        flags: rgv_hts::AlignmentFlags::from_bits(0),
        mapping_quality: Some(60),
        mate_contig: None,
        mate_start: None,
        template_length: 0,
        read_name: b"split-read".to_vec(),
        cigar: vec![rgv_hts::CigarOp {
            kind: CigarOpKind::Match,
            len: 100,
        }],
        sequence: SequenceData::NotLoaded,
        auxiliary_fields: vec![
            rgv_hts::AuxField {
                tag: *b"NM",
                value: AuxValue::Unsigned(2),
            },
            rgv_hts::AuxField {
                tag: *b"SA",
                value: AuxValue::String("chr2,501,-,25S75M,40,3;broken;".to_owned()),
            },
        ],
    };
    let chain = selected_supplementary_chain(&record, "chr1").unwrap();
    assert_eq!(chain.read_name, b"split-read");
    assert_eq!(chain.segments.len(), 2);
    assert_eq!(chain.segments[0].reference_name, "chr1");
    assert_eq!(chain.segments[0].edit_distance, 2);
    assert_eq!(chain.segments[1].reference_name, "chr2");
    assert_eq!((chain.segments[1].start, chain.segments[1].end), (500, 575));
    assert!(chain.segments[1].reverse);
    assert_eq!(chain.malformed_entries, 1);

    let diagram = supplementary_chain_diagram(&chain);
    assert_eq!(diagram.read_length, 100);
    assert_eq!(diagram.alignment_order, vec![0, 1]);
    assert_eq!(diagram.read_order, vec![1, 0]);
    assert_eq!(
        diagram.segments[1],
        ChainDiagramSegment {
            segment_index: 1,
            read_start: 0,
            read_end: 75,
            read_length: 100,
        }
    );
    assert_eq!(
        segment_read_coordinates(
            &[
                rgv_hts::CigarOp {
                    kind: CigarOpKind::HardClip,
                    len: 10,
                },
                rgv_hts::CigarOp {
                    kind: CigarOpKind::SoftClip,
                    len: 10,
                },
                rgv_hts::CigarOp {
                    kind: CigarOpKind::Match,
                    len: 80,
                },
            ],
            false,
        ),
        (20, 100, 100)
    );
}

#[test]
fn alignment_edit_summary_separates_substitutions_and_indels() {
    let mut record = AlignmentRecord {
        contig: ContigId::new(0),
        start: 100,
        end: 120,
        flags: rgv_hts::AlignmentFlags::from_bits(0),
        mapping_quality: Some(60),
        mate_contig: None,
        mate_start: None,
        template_length: 0,
        read_name: b"edits".to_vec(),
        cigar: vec![
            rgv_hts::CigarOp {
                kind: CigarOpKind::Match,
                len: 10,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::Insertion,
                len: 2,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::Deletion,
                len: 3,
            },
            rgv_hts::CigarOp {
                kind: CigarOpKind::Insertion,
                len: 1,
            },
        ],
        sequence: SequenceData::NotLoaded,
        auxiliary_fields: vec![rgv_hts::AuxField {
            tag: *b"NM",
            value: AuxValue::Unsigned(12),
        }],
    };
    let summary = alignment_edit_summary(&record);
    assert_eq!(summary.substitutions, Some(6));
    assert_eq!(
        summary.substitution_source,
        Some(SubstitutionCountSource::Nm)
    );
    assert_eq!((summary.insertion_bases, summary.insertion_events), (3, 2));
    assert_eq!((summary.deletion_bases, summary.deletion_events), (3, 1));
    assert_eq!(summary.edit_distance, Some(12));

    record.auxiliary_fields = vec![rgv_hts::AuxField {
        tag: *b"MD",
        value: AuxValue::String("10A5^AC3T0G4".to_owned()),
    }];
    let summary = alignment_edit_summary(&record);
    assert_eq!(summary.substitutions, Some(3));
    assert_eq!(
        summary.substitution_source,
        Some(SubstitutionCountSource::Md)
    );

    record.cigar.push(rgv_hts::CigarOp {
        kind: CigarOpKind::SequenceMismatch,
        len: 4,
    });
    record.auxiliary_fields.clear();
    let summary = alignment_edit_summary(&record);
    assert_eq!(summary.substitutions, Some(4));
    assert_eq!(
        summary.substitution_source,
        Some(SubstitutionCountSource::ExplicitCigar)
    );

    let fields = alignment_edit_fields(&record);
    assert!(fields.iter().any(|(label, value)| {
        label == "Base substitutions" && value == "4 (from explicit CIGAR X operations)"
    }));
    assert!(
        fields
            .iter()
            .any(|(label, value)| label == "Insertions" && value == "3 bases across 2 events")
    );
}

#[test]
fn supplementary_chain_segments_expose_complete_accessibility_names() {
    let chain = SelectedSupplementaryChain {
        read_name: b"split-read".to_vec(),
        segments: vec![SupplementarySegment {
            reference_name: "chr2".to_owned(),
            start: 500,
            end: 575,
            reverse: true,
            cigar: vec![rgv_hts::CigarOp {
                kind: CigarOpKind::Match,
                len: 75,
            }],
            mapping_quality: Some(40),
            edit_distance: 3,
        }],
        active_segment: 0,
        malformed_entries: 0,
        truncated: false,
        invalid_tag_type: false,
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    let output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 180.0),
            )),
            ..egui::RawInput::default()
        },
        |ui| {
            let _ = paint_supplementary_chain_diagram(ui, &chain);
        },
    );
    let update = output.platform_output.accesskit_update.unwrap();
    assert!(update.nodes.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::Button
            && node.label().is_some_and(|label| {
                label.contains("Supplementary alignment segment 1")
                    && label.contains("chr2")
                    && label.contains("strand −")
            })
            && node.toggled() == Some(egui::accesskit::Toggled::True)
    }));
    let document = supplementary_chain_inspector_document(&chain, 0);
    assert!(
        document
            .all_fields()
            .any(|field| { matches!(&field.value, InspectorValue::SupplementaryChainDiagram(_)) })
    );
    let table = document
        .all_fields()
        .find_map(|field| match &field.value {
            InspectorValue::Table(table) => Some(table),
            _ => None,
        })
        .unwrap();
    assert_eq!(table.rows[0].last().map(String::as_str), Some("75M"));
    assert!(document.actions.iter().any(|action| {
        matches!(action.id, InspectorActionId::OpenChainSegment(0)) && !action.enabled
    }));
}

#[test]
fn accessibility_preferences_apply_scale_contrast_and_reduced_motion() {
    let context = egui::Context::default();
    let settings = DesktopSettings {
        interface_scale_percent: 150,
        high_contrast: true,
        reduced_motion: true,
        ..DesktopSettings::default()
    };

    apply_accessibility_preferences(&context, &settings);
    let _ = context.run_ui(egui::RawInput::default(), |_| {});

    assert!((context.zoom_factor() - 1.5).abs() < f32::EPSILON);
    let style = context.style_of(egui::Theme::Light);
    assert_eq!(
        style.visuals.override_text_color,
        Some(egui::Color32::BLACK)
    );
    assert_eq!(
        style.visuals.selection.bg_fill,
        egui::Color32::from_rgb(0, 64, 160)
    );
    assert!(style.animation_time.abs() < f32::EPSILON);
}

#[test]
fn supplementary_flag_alone_still_creates_an_explicit_single_segment_chain() {
    let record = AlignmentRecord {
        contig: ContigId::new(0),
        start: 100,
        end: 200,
        flags: rgv_hts::AlignmentFlags::from_bits(0x800),
        mapping_quality: Some(60),
        mate_contig: None,
        mate_start: None,
        template_length: 0,
        read_name: b"orphan-supplementary".to_vec(),
        cigar: vec![rgv_hts::CigarOp {
            kind: CigarOpKind::Match,
            len: 100,
        }],
        sequence: SequenceData::NotLoaded,
        auxiliary_fields: Vec::new(),
    };
    let chain = selected_supplementary_chain(&record, "chr1").unwrap();
    assert_eq!(chain.segments.len(), 1);
    assert!(!chain.invalid_tag_type);
}

#[test]
fn run_marker_detects_unclean_exit_and_clears_on_finish() {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let first = RunMarker::start(&settings);
    assert!(!first.previous_unclean_exit());
    drop(first);

    let mut recovered = RunMarker::start(&settings);
    assert!(recovered.previous_unclean_exit());
    recovered.finish();
    assert_eq!(
        std::fs::read_dir(directory.path()).unwrap().count(),
        0,
        "the per-process marker is removed on a clean exit"
    );
}

#[test]
fn autosave_names_are_stable_and_retention_is_scoped_per_project() {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let first_project = directory.path().join("tumour review.json");
    let second_project = directory.path().join("normal.json");
    let first_prefix = autosave_group_prefix(Some(&first_project));
    let second_prefix = autosave_group_prefix(Some(&second_project));
    assert!(first_prefix.starts_with("tumour_review-"));
    assert_ne!(first_prefix, second_prefix);

    let autosaves = autosave_directory(&settings);
    std::fs::create_dir(&autosaves).unwrap();
    for millisecond in 1..=4 {
        let (path, prefix) = autosave_snapshot_path(
            &settings,
            Some(&first_project),
            "instance",
            UNIX_EPOCH + Duration::from_millis(millisecond),
        );
        assert_eq!(prefix, first_prefix);
        std::fs::write(path, b"snapshot").unwrap();
    }
    let (other, _) = autosave_snapshot_path(
        &settings,
        Some(&second_project),
        "instance",
        UNIX_EPOCH + Duration::from_millis(1),
    );
    std::fs::write(&other, b"other").unwrap();

    prune_autosaves(&autosaves, &first_prefix, 2).unwrap();
    let candidates = discover_recovery_candidates(&settings);
    assert_eq!(candidates.len(), 3);
    assert!(candidates.contains(&other));
    assert_eq!(
        candidates
            .iter()
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&first_prefix)
            })
            .count(),
        2
    );
}

#[test]
fn custom_style_tags_follow_sam_tag_syntax() {
    assert_eq!(parse_style_tag("NM"), Some(*b"NM"));
    assert_eq!(parse_style_tag("X1"), Some(*b"X1"));
    assert_eq!(parse_style_tag("1X"), None);
    assert_eq!(parse_style_tag("ABC"), None);
}

#[test]
fn alignment_document_preserves_bam_evidence_actions_and_complete_bounded_values() {
    let fields = vec![
        ("Track".to_owned(), "tumour reads".to_owned()),
        ("Alignment segment".to_owned(), "Primary".to_owned()),
        (
            "Read".to_owned(),
            "read-with-a-very-long-stable-name".to_owned(),
        ),
        ("Position".to_owned(), "chr2:101-250".to_owned()),
        ("MAPQ".to_owned(), "missing".to_owned()),
        ("CIGAR".to_owned(), "summarized CIGAR".to_owned()),
        ("Selected event".to_owned(), "Insertion".to_owned()),
    ];
    let sequence = "ACGT".repeat(80);
    let cigar = "1M1I".repeat(100);
    let snapshot = InspectorSnapshot {
        fields: fields.clone(),
        auxiliary: vec![
            ("XX".to_owned(), "first".to_owned()),
            ("XX".to_owned(), "second".to_owned()),
        ],
        event_sequence: Some("TGCA".to_owned()),
        cigar: Some(cigar.clone()),
        read_sequence: Some(BoundedSequenceCopy {
            text: sequence.clone(),
            copied_bases: sequence.len(),
            total_bases: sequence.len() + 20,
        }),
    };

    let document = alignment_inspector_document(&snapshot, "read:1", None, true, 1);

    assert_eq!(document.header.source.as_deref(), Some("tumour reads"));
    assert_eq!(
        document
            .header
            .location
            .as_ref()
            .map(|location| location.start),
        Some(100)
    );
    assert!(
        document
            .sections
            .iter()
            .any(|section| section.id == "selected-event")
    );
    assert_eq!(
        document
            .raw_fields
            .iter()
            .map(|field| field.label.as_str())
            .collect::<Vec<_>>(),
        vec!["XX", "XX"]
    );
    assert_eq!(document.flatten_automation_fields(), fields);
    assert!(
        document.sections[0]
            .fields
            .iter()
            .all(|field| field.label != "Track"
                && field.label != "Read"
                && field.label != "Position")
    );
    assert!(
        document.sections[0]
            .fields
            .iter()
            .all(|field| !matches!(field.value, InspectorValue::Missing { .. }))
    );
    assert_eq!(
        document
            .all_fields()
            .find(|field| field.id == "cigar")
            .unwrap()
            .complete_copy_value(),
        cigar
    );
    let read_sequence = document
        .all_fields()
        .find(|field| field.id == "read-sequence")
        .unwrap();
    assert_eq!(read_sequence.complete_copy_value(), sequence);
    assert!(matches!(
        read_sequence.provenance,
        InspectorProvenance::Truncated { total: Some(_), .. }
    ));
    assert!(
        document
            .actions
            .iter()
            .any(|action| { action.id == InspectorActionId::OpenMate && action.enabled })
    );
    assert!(
        document.actions.iter().any(|action| {
            action.id == InspectorActionId::CopyVisibleReference && !action.enabled
        })
    );
}

#[test]
fn variant_document_preserves_custom_info_multiallelic_copy_and_large_sample_bounds() {
    let sample_count = 600;
    let long_alternate = vec![b'T'; VARIANT_ALLELE_PREVIEW_BASES + 7];
    let record = rgv_hts::VariantRecord {
        contig: "chr9".to_owned(),
        start: 999,
        end: 1_000,
        id: None,
        reference: b"A".to_vec(),
        alternates: vec![b"C".to_vec(), long_alternate.clone()],
        quality: None,
        filters: Vec::new(),
        info: vec![
            rgv_hts::VariantField {
                key: "CUSTOM".to_owned(),
                value: rgv_hts::VariantValue::Strings(vec!["alpha".to_owned(), "beta".to_owned()]),
                truncated: false,
            },
            rgv_hts::VariantField {
                key: "BOUNDED".to_owned(),
                value: rgv_hts::VariantValue::Strings(vec!["loaded-prefix".to_owned()]),
                truncated: true,
            },
        ],
        genotypes: (0..sample_count)
            .map(|sample_index| rgv_hts::VariantGenotype {
                sample_index,
                alleles: vec![
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(0),
                        phased: false,
                    },
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(u32::from(sample_index % 2 == 0)),
                        phased: false,
                    },
                ],
                fields: Vec::new(),
            })
            .collect(),
        variant_types: vec![rgv_hts::VariantType::Snv],
        breakends: Vec::new(),
        breakpoint_orientations: Vec::new(),
    };
    let inspector = VariantInspectorSnapshot {
        track_name: "cohort".to_owned(),
        query: Arc::new(rgv_hts::VariantQuery {
            header: rgv_hts::VariantHeader {
                samples: (0..sample_count)
                    .map(|index| format!("sample-{index:04}"))
                    .collect(),
                ..rgv_hts::VariantHeader::default()
            },
            records: vec![record.clone()],
            provenance: rgv_hts::VariantQueryProvenance {
                total_samples: sample_count,
                selected_samples: sample_count,
                ..rgv_hts::VariantQueryProvenance::default()
            },
        }),
        record_index: 0,
        selected_sample_index: None,
        settings: VariantTrackSettings {
            genotype_grouping: VariantGenotypeGrouping::Genotype,
            ..VariantTrackSettings::default()
        },
    };

    let document = variant_inspector_presentation_document(&inspector, &record, &[], None, "", 1);
    let alternate = document
        .all_fields()
        .find(|field| field.label == "ALT")
        .unwrap();
    let copied_alternates = alternate.complete_copy_value();
    assert!(copied_alternates.starts_with("C,"));
    assert_eq!(copied_alternates.len(), long_alternate.len() + 2);
    assert!(matches!(
        alternate.provenance,
        InspectorProvenance::Truncated { total: Some(_), .. }
    ));
    assert_eq!(
        document
            .raw_fields
            .iter()
            .map(|field| field.label.as_str())
            .collect::<Vec<_>>(),
        vec!["CUSTOM", "BOUNDED"]
    );
    assert!(matches!(
        document.raw_fields[1].provenance,
        InspectorProvenance::Truncated { total: None, .. }
    ));
    let table = document
        .all_fields()
        .find_map(|field| match &field.value {
            InspectorValue::Table(table) if field.id == "genotype-table" => Some(table),
            _ => None,
        })
        .unwrap();
    assert_eq!(table.rows.len(), 512);
    assert_eq!(table.total_rows, sample_count);
    assert_eq!(table.omitted_rows, sample_count - 512);
    let filtered =
        variant_inspector_presentation_document(&inspector, &record, &[], None, "sample-0599", 1);
    let filtered_table = filtered
        .all_fields()
        .find_map(|field| match &field.value {
            InspectorValue::Table(table) if field.id == "genotype-table" => Some(table),
            _ => None,
        })
        .unwrap();
    assert_eq!(filtered_table.total_rows, 1);
    assert_eq!(filtered_table.omitted_rows, 0);
    assert_eq!(filtered_table.rows[0][0], "sample-0599");
    assert_eq!(
        document.flatten_automation_fields(),
        vec![
            ("Track".to_owned(), "cohort".to_owned()),
            ("Locus".to_owned(), "chr9:1000-1000".to_owned()),
            ("ID".to_owned(), "missing".to_owned()),
            ("Type".to_owned(), "SNV".to_owned()),
            ("REF".to_owned(), "A".to_owned()),
            (
                "ALT".to_owned(),
                format!("C,{}… (+7 bases)", "T".repeat(VARIANT_ALLELE_PREVIEW_BASES))
            ),
            ("QUAL".to_owned(), "missing".to_owned()),
            ("FILTER".to_owned(), "PASS".to_owned()),
        ]
    );
}

#[test]
fn the_read_inspector_says_why_an_alignment_has_no_modification_calls() {
    let aux = |tag: &[u8; 2], value: rgv_hts::AuxValue| rgv_hts::AuxField { tag: *tag, value };
    let alignment = |flags: u16, cigar: Vec<rgv_hts::CigarOp>, fields: Vec<rgv_hts::AuxField>| {
        AlignmentRecord {
            contig: ContigId::new(0),
            start: 100,
            end: 106,
            flags: rgv_hts::AlignmentFlags::from_bits(flags),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: b"modified".to_vec(),
            cigar,
            sequence: SequenceData::Present {
                bases: b"ACGCAC".to_vec(),
                qualities: None,
            },
            auxiliary_fields: fields,
        }
    };
    let matched = || {
        vec![rgv_hts::CigarOp {
            kind: CigarOpKind::Match,
            len: 6,
        }]
    };
    let tags = |mm: &str, ml: Vec<u64>| {
        vec![
            aux(b"MM", rgv_hts::AuxValue::String(mm.to_owned())),
            aux(b"ML", rgv_hts::AuxValue::UnsignedArray(ml)),
        ]
    };
    // A primary with calls names how many and of what.
    assert_eq!(
        modified_base_calls_text(&alignment(
            0,
            matched(),
            tags("C+m?,0,0;A+a?,0;", vec![200, 10, 30])
        )),
        "3 calls (5mC, 6mA)"
    );
    // A tag-less supplementary alignment.
    assert_eq!(
        modified_base_calls_text(&alignment(0x800, matched(), Vec::new())),
        "No base-modification calls on this alignment (supplementary alignments often omit \
         MM/ML tags)"
    );
    assert_eq!(
        modified_base_calls_text(&alignment(0, matched(), Vec::new())),
        "No base-modification calls on this alignment"
    );
    // MM copied onto a hard-clipped supplementary alignment cannot be placed.
    let mut clipped = matched();
    clipped.insert(
        0,
        rgv_hts::CigarOp {
            kind: CigarOpKind::HardClip,
            len: 4,
        },
    );
    let text = modified_base_calls_text(&alignment(0x800, clipped, tags("C+m?,0;", vec![200])));
    assert!(
        text.starts_with("No base-modification calls on this alignment: its MM/ML tags describe")
            && text.contains("hard-clipped")
            && text.ends_with("(supplementary alignments often omit MM/ML tags)"),
        "{text}"
    );
    // A tag that assesses a modification but calls no base, and an unreadable one.
    assert_eq!(
        modified_base_calls_text(&alignment(0, matched(), tags("C+m?;", Vec::new()))),
        "No base-modification calls on this alignment (its MM tag assesses 5mC but calls no base)"
    );
    assert!(
        modified_base_calls_text(&alignment(0, matched(), tags("C+m?,0;", vec![1, 2])))
            .starts_with(
                "No base-modification calls on this alignment: its MM/ML tags are unreadable"
            )
    );
}

#[test]
fn the_modifications_lane_hover_names_the_site_its_context_and_every_state() {
    use crate::inspection::inspector_controller::{grouped_position, modification_lane_site};
    use rgv_hts::{
        BaseModificationStrand, ImplicitModificationMode, ModificationBin, ModificationCode,
        ModificationSeries, ModificationSeriesKey, ModificationSummary, ReferenceSlice,
    };
    const M: ModificationCode = ModificationCode::Letter(b'm');
    const H: ModificationCode = ModificationCode::Letter(b'h');
    let interval =
        rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 219_200, 219_264).unwrap();
    let series = |code, haplotype, bins: Vec<(usize, u32, u32)>| {
        let mut dense = vec![ModificationBin::default(); 64];
        for (index, modified, called) in bins {
            dense[index] = ModificationBin {
                modified_calls: modified,
                canonical_observations: called,
                ..ModificationBin::default()
            };
        }
        ModificationSeries {
            key: ModificationSeriesKey {
                canonical_base: b'C',
                code,
                modification_strand: BaseModificationStrand::Forward,
                implicit_mode: ImplicitModificationMode::Unknown,
                haplotype,
            },
            bins: dense,
        }
    };
    // chr20:219,219 (offset 18): 40 called reads over two haplotypes, 12 5mC and one 5hmC.
    // Offset 30: 10 called, 8 5mC.
    let summary = ModificationSummary {
        bin_count: 64,
        series: vec![
            series(M, Some(1), vec![(18, 7, 20), (30, 8, 10)]),
            series(M, Some(2), vec![(18, 5, 20)]),
            series(H, Some(1), vec![(18, 1, 20)]),
            series(H, Some(2), vec![(18, 0, 20)]),
        ],
        provenance: rgv_hts::ModificationProvenance::default(),
    };
    let mut bases = vec![b'A'; 64];
    bases[18] = b'C';
    bases[19] = b'g';
    let reference = ReferenceSlice { interval, bases };
    let options = rgv_alignment_scene::CpuModificationProjectionOptions {
        probability_weighted: false,
        hidden_codes: Vec::new(),
        shown_code: None,
    };
    let text = |position, bin_bases| {
        let (locus, context, tally) = modification_lane_site(
            "chr20",
            interval,
            &summary,
            position,
            bin_bases,
            Some(&reference),
        )
        .unwrap();
        let shown = rgv_alignment_scene::modification_lane_code(&tally, &options)
            .and_then(|entry| entry.code);
        rgv_render::modification_style::modification_site_text(&locus, context, &tally, shown)
    };
    assert_eq!(
        text(219_218, 1).as_deref(),
        Some("chr20:219,219 CpG · 5mC 12/40 reads (30%) · 5hmC 1/40 · unmodified 27/40")
    );
    // Zoomed out: the 16-base bin pools its sites (total modified over total called).
    assert_eq!(
        text(219_230, 16).as_deref(),
        Some("chr20:219,217-219,232 · 5mC 20/50 reads (40%) · 5hmC 1/40 · unmodified 29/50")
    );
    // Nothing called there.
    assert_eq!(text(219_201, 1), None);
    assert_eq!(grouped_position(1_234_567), "1,234,567");
    assert_eq!(grouped_position(999), "999");
}

#[test]
fn variant_inspector_focuses_clicked_sample_and_honours_cohort_sort_and_attribute_filter() {
    let record = rgv_hts::VariantRecord {
        contig: "chr1".to_owned(),
        start: 120,
        end: 121,
        id: Some("rs42".to_owned()),
        reference: b"A".to_vec(),
        alternates: vec![b"G".to_vec()],
        quality: Some(95.0),
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: vec![
            rgv_hts::VariantGenotype {
                sample_index: 0,
                alleles: vec![
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(0),
                        phased: false,
                    },
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(0),
                        phased: false,
                    },
                ],
                fields: vec![rgv_hts::VariantField {
                    key: "DP".to_owned(),
                    value: rgv_hts::VariantValue::Integers(vec![Some(12)]),
                    truncated: false,
                }],
            },
            rgv_hts::VariantGenotype {
                sample_index: 1,
                alleles: vec![
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(0),
                        phased: false,
                    },
                    rgv_hts::VariantGenotypeAllele {
                        index: Some(1),
                        phased: true,
                    },
                ],
                fields: vec![
                    rgv_hts::VariantField {
                        key: "DP".to_owned(),
                        value: rgv_hts::VariantValue::Integers(vec![Some(48)]),
                        truncated: false,
                    },
                    rgv_hts::VariantField {
                        key: "CN".to_owned(),
                        value: rgv_hts::VariantValue::Floats(vec![Some(3.0)]),
                        truncated: false,
                    },
                ],
            },
        ],
        variant_types: vec![rgv_hts::VariantType::Snv],
        breakends: Vec::new(),
        breakpoint_orientations: Vec::new(),
    };
    let metadata =
        rgv_core::SampleMetadataTable::from_tsv("sample\tcohort\nS1\tctrl\nS2\tcase\n").unwrap();
    let inspector = VariantInspectorSnapshot {
        track_name: "cohort.vcf.gz".to_owned(),
        query: Arc::new(rgv_hts::VariantQuery {
            header: rgv_hts::VariantHeader {
                samples: vec!["S1".to_owned(), "S2".to_owned()],
                ..rgv_hts::VariantHeader::default()
            },
            records: vec![record.clone()],
            provenance: rgv_hts::VariantQueryProvenance {
                total_samples: 2,
                selected_samples: 2,
                ..rgv_hts::VariantQueryProvenance::default()
            },
        }),
        record_index: 0,
        selected_sample_index: Some(1),
        settings: VariantTrackSettings {
            show_genotypes: true,
            sample_sort: rgv_core::VariantSampleSort {
                mode: rgv_core::VariantSampleSortMode::DepthAtLocus,
                direction: rgv_core::VariantSortDirection::Descending,
                locus: Some(rgv_core::VariantSampleSortLocus {
                    contig: "chr1".to_owned(),
                    position: 120,
                }),
                anchor: None,
            },
            sample_attribute_filter: Some(rgv_core::VariantSampleAttributeFilter {
                column: "cohort".to_owned(),
                value: "case".to_owned(),
                operator: rgv_core::VariantSampleAttributeOperator::Equals,
            }),
            ..VariantTrackSettings::default()
        },
    };
    let document =
        variant_inspector_presentation_document(&inspector, &record, &[], Some(&metadata), "", 1);
    let selected = document
        .sections
        .iter()
        .find(|section| section.id == "selected-sample")
        .expect("focused sample section should be present");
    assert_eq!(selected.title, "Selected sample · S2");
    assert!(selected.fields.iter().any(|f| f.label == "DP"));
    assert!(selected.fields.iter().any(|f| f.label == "CN"));
    assert!(selected.fields.iter().any(|f| f.label == "cohort"));

    let genotypes_section = document
        .sections
        .iter()
        .find(|section| section.id == "genotypes")
        .expect("genotypes section should exist");
    let InspectorValue::Table(table) = &genotypes_section.fields[0].value else {
        panic!("expected genotypes table");
    };
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0][0], "S2");
}

fn latch_fixture_genotype(
    sample_index: usize,
    alleles: [Option<u32>; 2],
    depth: i32,
) -> rgv_hts::VariantGenotype {
    rgv_hts::VariantGenotype {
        sample_index,
        alleles: alleles
            .into_iter()
            .map(|index| rgv_hts::VariantGenotypeAllele {
                index,
                phased: false,
            })
            .collect(),
        fields: vec![rgv_hts::VariantField {
            key: "DP".to_owned(),
            value: rgv_hts::VariantValue::Integers(vec![Some(depth)]),
            truncated: false,
        }],
    }
}

/// Three samples; one variant at chr1:120 with genotypes and a `SCORE`, one at chr1:900 whose
/// genotypes the reader left out.
fn latch_fixture_query(formats: &[&str], sample_count: usize) -> rgv_hts::VariantQuery {
    let schema = |id: &str, value_type| rgv_hts::VariantFieldSchema {
        id: id.to_owned(),
        number: "1".to_owned(),
        value_type,
        description: String::new(),
    };
    let record = |start: u64, score: f32, genotypes| rgv_hts::VariantRecord {
        contig: "chr1".to_owned(),
        start,
        end: start + 1,
        id: None,
        reference: b"A".to_vec(),
        alternates: vec![b"G".to_vec()],
        quality: None,
        filters: Vec::new(),
        info: vec![rgv_hts::VariantField {
            key: "SCORE".to_owned(),
            value: rgv_hts::VariantValue::Floats(vec![Some(score)]),
            truncated: false,
        }],
        genotypes,
        variant_types: vec![rgv_hts::VariantType::Snv],
        breakends: Vec::new(),
        breakpoint_orientations: Vec::new(),
    };
    rgv_hts::VariantQuery {
        header: rgv_hts::VariantHeader {
            samples: (1..=sample_count)
                .map(|index| format!("S{index}"))
                .collect(),
            filters: Vec::new(),
            info: vec![schema("SCORE", rgv_hts::VariantValueType::Float)],
            formats: formats
                .iter()
                .map(|id| schema(id, rgv_hts::VariantValueType::Integer))
                .collect(),
        },
        records: vec![
            record(
                120,
                2.0,
                vec![
                    latch_fixture_genotype(0, [Some(0), Some(0)], 10),
                    latch_fixture_genotype(1, [Some(0), Some(1)], 45),
                    latch_fixture_genotype(2, [Some(1), Some(1)], 25),
                ],
            ),
            record(900, 8.0, Vec::new()),
        ],
        provenance: rgv_hts::VariantQueryProvenance::default(),
    }
}

#[test]
fn a_sort_anchor_is_captured_once_its_variant_is_loaded_and_then_kept() {
    use crate::inspection::variant_context::latch_variant_settings;
    let query = latch_fixture_query(&["GT", "DP"], 3);
    let mut settings = VariantTrackSettings {
        sample_sort: rgv_core::VariantSampleSort {
            mode: rgv_core::VariantSampleSortMode::DepthAtLocus,
            direction: rgv_core::VariantSortDirection::Descending,
            locus: Some(rgv_core::VariantSampleSortLocus {
                contig: "chr1".to_owned(),
                position: 120,
            }),
            anchor: None,
        },
        auto_configure_pending: false,
        ..VariantTrackSettings::default()
    };

    // The anchor is not in this query: nothing is captured, and in particular not the
    // neighbouring variant.
    let mut away = query.clone();
    away.records.remove(0);
    assert!(!latch_variant_settings(&mut settings, &[&away]));
    assert_eq!(settings.sample_sort.anchor, None);

    // Loaded: captured. The order is then the same with or without the anchor in view.
    assert!(latch_variant_settings(&mut settings, &[&query]));
    let anchor = settings.sample_sort.anchor.clone().unwrap();
    assert_eq!(anchor.samples, ["S1", "S2", "S3"]);
    assert_eq!(anchor.depth, [Some(10.0), Some(45.0), Some(25.0)]);
    let order = |query| {
        rgv_layout::variant_sample_order(query, &settings, None, None, None)
            .rows
            .into_iter()
            .map(|(sample, _)| sample)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&query), [1, 2, 0]);
    assert_eq!(order(&away), [1, 2, 0]);

    // A second pass has nothing left to do, so it reports no change and the document is not
    // dirtied on every redraw; the cheap pre-check agrees and skips the track outright.
    assert!(!latch_variant_settings(&mut settings, &[&query]));
    assert!(!crate::inspection::variant_context::variant_settings_may_need_latching(&settings));
    assert!(
        crate::inspection::variant_context::variant_settings_may_need_latching(
            &VariantTrackSettings::default()
        )
    );
    assert_eq!(settings.sample_sort.anchor, Some(anchor));

    // An anchor whose genotypes were not loaded is not snapshotted as if it had none.
    settings.sample_sort.anchor = None;
    settings.sample_sort.locus.as_mut().unwrap().position = 900;
    assert!(!latch_variant_settings(&mut settings, &[&query]));
    assert_eq!(settings.sample_sort.anchor, None);
}

#[test]
fn a_numeric_colour_field_is_ranged_once_and_not_again_on_pan() {
    use crate::inspection::variant_context::latch_variant_settings;
    let query = latch_fixture_query(&["GT", "DP"], 3);
    let mut settings = VariantTrackSettings {
        color_mode: rgv_core::VariantColorMode::InfoField {
            key: "SCORE".to_owned(),
        },
        auto_configure_pending: false,
        ..VariantTrackSettings::default()
    };
    assert!(latch_variant_settings(&mut settings, &[&query]));
    let range = settings.field_color_ranges["INFO/SCORE"];
    assert_eq!((range.min, range.max), (2.0, 8.0));

    // A later view holding only one of the records must not narrow the stored range.
    let mut panned = query.clone();
    panned.records.remove(1);
    assert!(!latch_variant_settings(&mut settings, &[&panned]));
    assert_eq!(settings.field_color_ranges["INFO/SCORE"], range);

    // A view where every value is equal gives no usable range, so none is stored yet.
    let mut unranged = VariantTrackSettings {
        color_mode: settings.color_mode.clone(),
        auto_configure_pending: false,
        ..VariantTrackSettings::default()
    };
    assert!(!latch_variant_settings(&mut unranged, &[&panned]));
    assert!(unranged.field_color_ranges.is_empty());
}

#[test]
fn a_new_variant_track_is_configured_from_its_header_exactly_once() {
    use crate::inspection::variant_context::{latch_variant_settings, new_track_display_mode};
    assert_eq!(
        new_track_display_mode(3),
        rgv_core::FeatureDisplayMode::Expanded
    );
    assert_eq!(
        new_track_display_mode(41),
        rgv_core::FeatureDisplayMode::Squished
    );
    assert_eq!(
        new_track_display_mode(2_504),
        rgv_core::FeatureDisplayMode::Collapsed
    );

    // A methylation VCF (MR and GB declared) starts coloured by methylation rate.
    let methylation = latch_fixture_query(&["GT", "MR", "GB"], 3);
    let mut settings = VariantTrackSettings::default();
    assert!(settings.auto_configure_pending);
    // No data yet: the track stays pending rather than being configured from nothing.
    assert!(!latch_variant_settings(&mut settings, &[]));
    assert!(settings.auto_configure_pending);
    assert!(latch_variant_settings(&mut settings, &[&methylation]));
    assert!(!settings.auto_configure_pending);
    assert_eq!(
        settings.genotype_color_mode,
        rgv_core::VariantGenotypeColorMode::MethylationRate
    );
    assert_eq!(
        settings.display_mode,
        rgv_core::FeatureDisplayMode::Expanded
    );

    // A large cohort starts collapsed; an ordinary VCF keeps genotype colouring.
    let cohort = latch_fixture_query(&["GT", "DP"], 500);
    let mut settings = VariantTrackSettings::default();
    assert!(latch_variant_settings(&mut settings, &[&cohort]));
    assert_eq!(
        settings.display_mode,
        rgv_core::FeatureDisplayMode::Collapsed
    );
    assert_eq!(
        settings.genotype_color_mode,
        rgv_core::VariantGenotypeColorMode::Genotype
    );

    // Once configured, the user's later choices are theirs: switching back to Expanded or to
    // genotype colours on a methylation file is not undone.
    settings.display_mode = rgv_core::FeatureDisplayMode::Expanded;
    assert!(!latch_variant_settings(&mut settings, &[&cohort]));
    assert_eq!(
        settings.display_mode,
        rgv_core::FeatureDisplayMode::Expanded
    );

    // A track restored from an older session is never auto-configured.
    let mut restored = VariantTrackSettings::legacy();
    assert!(!latch_variant_settings(&mut restored, &[&methylation]));
    assert_eq!(
        restored.genotype_color_mode,
        rgv_core::VariantGenotypeColorMode::Genotype
    );
}

#[test]
fn the_matrix_gutter_note_reports_the_most_serious_condition() {
    use crate::display::auxiliary_lanes::variant_matrix_note;
    let mut layout = rgv_layout::VariantLayout::default();
    assert_eq!(variant_matrix_note(&layout), None);
    layout.genotype_cells_aggregated = 4;
    assert_eq!(variant_matrix_note(&layout).unwrap().0, "Variants combined");
    layout.genotype_cells_dropped = 2;
    assert_eq!(
        variant_matrix_note(&layout).unwrap().0,
        "Matrix too large to draw"
    );
    layout.genotype_cells_not_loaded = 7;
    let (label, detail) = variant_matrix_note(&layout).unwrap();
    assert_eq!(label, "Genotypes not loaded");
    assert!(detail.starts_with("7 cells"), "{detail}");
}

#[test]
fn the_inspector_names_the_source_of_each_frequency_and_never_calls_unloaded_a_no_call() {
    let mut query = latch_fixture_query(&["GT", "DP"], 3);
    query.records[0].info.push(rgv_hts::VariantField {
        key: "AF".to_owned(),
        value: rgv_hts::VariantValue::Floats(vec![Some(0.0004)]),
        truncated: false,
    });
    let inspector = |record_index: usize| VariantInspectorSnapshot {
        track_name: "cohort.vcf.gz".to_owned(),
        query: Arc::new(query.clone()),
        record_index,
        selected_sample_index: Some(1),
        settings: VariantTrackSettings::default(),
    };
    let field_text = |record_index: usize, section: &str, id: &str| {
        let document = variant_inspector_presentation_document(
            &inspector(record_index),
            &query.records[record_index],
            &[],
            None,
            "",
            1,
        );
        document
            .sections
            .iter()
            .find(|candidate| candidate.id == section)
            .and_then(|section| section.fields.iter().find(|field| field.id == id))
            .map(|field| format!("{:?}", field.value))
    };
    // AF is annotated; allele and carrier fractions come from the three loaded genotypes
    // (3 of 6 alleles, 2 of 3 samples).
    let frequency = field_text(0, "variant-summary", "variant-allele-frequency").unwrap();
    assert!(frequency.contains("from INFO/AF"), "{frequency}");
    assert!(frequency.contains("4.00e-4"), "{frequency}");
    let fraction = field_text(0, "variant-summary", "variant-allele-fraction").unwrap();
    assert!(
        fraction.contains("0.5000") && fraction.contains("loaded genotypes"),
        "{fraction}"
    );
    let carriers = field_text(0, "variant-summary", "variant-carrier-fraction").unwrap();
    assert!(carriers.contains("0.6667"), "{carriers}");

    // The second record has no loaded genotypes: no count-derived value is invented, and the
    // selected sample reads as not loaded.
    assert_eq!(
        field_text(1, "variant-summary", "variant-allele-fraction"),
        None
    );
    let genotype = field_text(1, "selected-sample", "selected-sample-gt").unwrap();
    assert!(genotype.contains("Not loaded"), "{genotype}");
    assert!(!genotype.contains("No call"), "{genotype}");
}

#[test]
fn a_half_called_genotype_is_a_partial_call_not_missing() {
    let genotype = latch_fixture_genotype(0, [None, Some(1)], 5);
    assert_eq!(variant_genotype_group_label(&genotype), "Partial call");
    let missing = latch_fixture_genotype(0, [None, None], 5);
    assert_eq!(variant_genotype_group_label(&missing), "Missing");
}

#[test]
fn a_variant_tooltip_names_the_cell_and_never_reports_an_unloaded_genotype_as_a_call() {
    use crate::inspection::variant_context::variant_tooltip_lines;
    use rgv_session::selection::VariantSelection;
    let query = latch_fixture_query(&["GT", "DP"], 3);
    let texts = |record_index: usize, sample_index: Option<usize>| {
        variant_tooltip_lines(
            &query,
            &VariantSelection {
                track_id: rgv_core::TrackId::new(1),
                record_index,
                sample_index,
            },
        )
        .into_iter()
        .map(|line| line.text)
        .collect::<Vec<_>>()
    };

    // A genotype cell: variant and sample in the heading, then the call and its FORMAT values.
    let cell = texts(0, Some(1));
    assert_eq!(cell[0], "chr1:121 A>G · S2");
    assert_eq!(cell[1], "GT=0/1 (Het)");
    assert!(cell.contains(&"DP 45".to_owned()), "{cell:?}");
    assert_eq!(cell.last().unwrap(), "Click for details");

    // The second record's genotypes were not loaded.
    let unloaded = texts(1, Some(1));
    assert!(
        unloaded[1].starts_with("Genotype not loaded"),
        "{unloaded:?}"
    );
    assert!(
        !unloaded
            .iter()
            .any(|line| line.contains("No call") || line.contains("./."))
    );

    // The site band: no sample, the locus and filter instead.
    let site = texts(0, None);
    assert_eq!(site[0], "chr1:121 A>G · chr1:121");
    assert!(site.contains(&"Filter PASS".to_owned()), "{site:?}");
    assert!(
        site.iter()
            .any(|line| line.starts_with("Allele frequency 0.5000"))
    );

    // The card splits the first line into heading and subtitle and keeps the click hint.
    let lines = variant_tooltip_lines(
        &query,
        &VariantSelection {
            track_id: rgv_core::TrackId::new(1),
            record_index: 0,
            sample_index: Some(1),
        },
    );
    let card = crate::ui::read_hover::TooltipCard::new(&lines).unwrap();
    assert_eq!(card.heading.text, "chr1:121 A>G");
    assert_eq!(card.subtitle.as_deref(), Some("S2"));
    assert!(card.hint.starts_with("Click for details"));

    assert!(texts(99, None).is_empty());
}
