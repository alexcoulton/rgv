use rgv_core::{ContigId, GenomicInterval, VariantColorMode};

use super::*;

fn viewport() -> Viewport {
    Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 200).unwrap(),
        1_000.0,
    )
    .unwrap()
}

#[test]
fn bed_blocks_are_rendered_as_connected_exons() {
    let feature = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("tx".to_owned()),
        feature_type: None,
        score: None,
        strand: Strand::Forward,
        blocks: vec![(110, 130), (170, 190)],
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    };
    let (display, stats) = layout_features(&[feature], viewport(), TrackLayoutOptions::default());
    assert_eq!(stats.rendered_records, 1);
    assert!(display.rectangles.len() > 3);
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::ChevronRight)
    );
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::DirectionalTerminalRight)
    );
}

#[test]
fn gene_models_render_utrs_thinner_than_coding_exons() {
    let feature = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("GENE1".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(110, 140), (160, 190)],
        coding_interval: Some((125, 175)),
        peak: None,
        attributes: Vec::new(),
    };
    let (display, _) = layout_features(&[feature], viewport(), TrackLayoutOptions::default());
    assert!(display.rectangles.len() > 5);
    let exon_height = display.rectangles[1].height;
    let coding_height = display.rectangles[2].height;
    assert!(coding_height > exon_height);
}

#[test]
fn reverse_transcripts_use_left_chevrons_and_unstranded_features_remain_neutral() {
    let transcript = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("reverse".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Reverse,
        blocks: vec![(110, 130), (170, 190)],
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    };
    let neutral = FeatureRecord {
        strand: Strand::Unstranded,
        name: Some("neutral".to_owned()),
        start: 111,
        end: 189,
        blocks: vec![(111, 131), (169, 189)],
        ..transcript.clone()
    };
    let (reverse, _) = layout_features(&[transcript], viewport(), TrackLayoutOptions::default());
    assert!(
        reverse
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::ChevronLeft)
    );
    assert!(
        reverse
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::DirectionalTerminalLeft)
    );
    let (neutral, _) = layout_features(&[neutral], viewport(), TrackLayoutOptions::default());
    assert!(
        neutral
            .rectangles
            .iter()
            .all(|rectangle| rectangle.shape == RectShape::Rectangle)
    );
}

#[test]
fn component_features_use_compact_chevrons_instead_of_full_terminal_wedges() {
    let exon = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 120,
        end: 160,
        name: Some("component-exon".to_owned()),
        feature_type: Some("exon".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    };
    let (display, _) = layout_features(&[exon], viewport(), TrackLayoutOptions::default());
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::ChevronRight)
    );
    assert!(display.rectangles.iter().all(|rectangle| {
        !matches!(
            rectangle.shape,
            RectShape::DirectionalTerminalLeft | RectShape::DirectionalTerminalRight
        )
    }));
}

#[test]
fn gene_models_render_bounded_gene_labels_when_rows_have_room() {
    let feature = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("GENE1".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(110, 140), (160, 190)],
        coding_interval: Some((125, 175)),
        peak: None,
        attributes: Vec::new(),
    };
    let (display, _) = layout_features(
        &[feature],
        viewport(),
        TrackLayoutOptions {
            height: 48.0,
            maximum_rows: 2,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(display.texts.len(), 1);
    assert_eq!(display.texts[0].text, "GENE1");
}

#[test]
fn gene_model_labels_do_not_overlap_at_overview_scale() {
    let gene = |start, end, name: &str| FeatureRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        name: Some(name.to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(start, end)],
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    };
    let features = [
        gene(110, 111, "GENE_ONE"),
        gene(112, 113, "GENE_TWO"),
        gene(180, 181, "GENE_THREE"),
    ];
    let (display, _) = layout_features(
        &features,
        viewport(),
        TrackLayoutOptions {
            height: 24.0,
            maximum_rows: 1,
            ..TrackLayoutOptions::default()
        },
    );

    assert_eq!(
        display
            .texts
            .iter()
            .map(|text| text.text.as_str())
            .collect::<Vec<_>>(),
        ["GENE_ONE", "GENE_THREE"]
    );
}

#[test]
fn gene_model_label_prefers_symbol_to_transcript_accession() {
    let transcript = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("ENST000001".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(110, 190)],
        coding_interval: None,
        peak: None,
        attributes: vec![
            ("gene_name".to_owned(), "ACTB".to_owned()),
            ("gene_id".to_owned(), "ENSG000001".to_owned()),
            ("transcript_id".to_owned(), "ENST000001".to_owned()),
        ],
    };
    let (display, _) = layout_features(
        &[transcript],
        viewport(),
        TrackLayoutOptions {
            height: 24.0,
            maximum_rows: 1,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(display.texts[0].text, "ACTB");
}

#[test]
fn gff_gene_records_receive_automatic_symbol_labels_but_exons_do_not() {
    let record = |feature_type: &str, start, end| FeatureRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        name: Some("ENSG000001".to_owned()),
        feature_type: Some(feature_type.to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes: vec![("gene_name".to_owned(), "ACTB".to_owned())],
    };
    let (display, _) = layout_features(
        &[record("gene", 110, 150), record("exon", 160, 190)],
        viewport(),
        TrackLayoutOptions {
            height: 48.0,
            maximum_rows: 2,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(
        display
            .texts
            .iter()
            .map(|text| text.text.as_str())
            .collect::<Vec<_>>(),
        ["ACTB"]
    );
}

#[test]
fn subpixel_gene_labels_are_suppressed_until_selected() {
    let transcript = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 100_000,
        end: 100_100,
        name: Some("SMALL".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(100_000, 100_100)],
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    };
    let wide = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 0, 1_000_000).unwrap(),
        1_000.0,
    )
    .unwrap();
    let options = TrackLayoutOptions {
        height: 24.0,
        maximum_rows: 1,
        ..TrackLayoutOptions::default()
    };
    let (ordinary, _) = layout_features(std::slice::from_ref(&transcript), wide, options);
    let (selected, _) = layout_features(
        &[transcript],
        wide,
        TrackLayoutOptions {
            selected_record: Some(0),
            ..options
        },
    );
    assert!(ordinary.texts.is_empty());
    assert_eq!(selected.texts[0].text, "SMALL");
}

#[test]
fn overview_gene_models_suppress_subpixel_exons_but_keep_a_landmark_and_direction() {
    let transcript = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 1_000,
        end: 9_000,
        name: Some("GENE_OVERVIEW".to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: (0..100)
            .map(|index| {
                let start = 1_000 + index * 80;
                (start, start + 10)
            })
            .collect(),
        coding_interval: Some((1_010, 8_990)),
        peak: None,
        attributes: Vec::new(),
    };
    let wide = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 0, 1_000_000).unwrap(),
        1_000.0,
    )
    .unwrap();
    let (display, stats) = layout_features(
        &[transcript],
        wide,
        TrackLayoutOptions {
            height: 48.0,
            maximum_rows: 2,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(stats.rendered_records, 1);
    assert!(display.rectangles.len() <= 3);
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::ChevronRight)
    );
}

#[test]
fn selected_gene_label_survives_normal_collision_suppression() {
    let gene = |name: &str| FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some(name.to_owned()),
        feature_type: Some("transcript".to_owned()),
        score: None,
        strand: Strand::Forward,
        blocks: vec![(110, 140), (160, 190)],
        coding_interval: Some((120, 180)),
        peak: None,
        attributes: Vec::new(),
    };
    let (display, _) = layout_features(
        &[gene("FIRST"), gene("SELECTED")],
        viewport(),
        TrackLayoutOptions {
            height: 12.0,
            maximum_rows: 1,
            selected_record: Some(1),
            feature_display_mode: FeatureDisplayMode::Collapsed,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(
        display
            .texts
            .iter()
            .map(|text| text.text.as_str())
            .collect::<Vec<_>>(),
        ["SELECTED"]
    );
}

#[test]
fn narrow_peaks_render_the_called_summit() {
    let feature = FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: Some("peak".to_owned()),
        feature_type: Some("narrowPeak".to_owned()),
        score: Some(500.0),
        strand: Strand::Unstranded,
        blocks: Vec::new(),
        coding_interval: None,
        peak: Some(rgv_model::PeakMetrics {
            signal_value: 12.0,
            p_value: Some(5.0),
            q_value: None,
            summit: Some(150),
        }),
        attributes: Vec::new(),
    };
    let (display, _) = layout_features(&[feature], viewport(), TrackLayoutOptions::default());
    assert_eq!(display.rectangles.len(), 2);
    assert!((display.rectangles[1].width - 2.0).abs() < f32::EPSILON);
    assert!((display.rectangles[1].x - 499.0).abs() < f32::EPSILON);
}

#[test]
fn feature_display_modes_are_collapsed_squished_and_expanded() {
    let features = (0..3)
        .map(|index| FeatureRecord {
            contig: "chr1".to_owned(),
            start: 110 + index,
            end: 180 + index,
            name: Some(format!("feature-{index}")),
            feature_type: None,
            score: None,
            strand: Strand::Unstranded,
            blocks: Vec::new(),
            coding_interval: None,
            peak: None,
            attributes: Vec::new(),
        })
        .collect::<Vec<_>>();
    let expanded = layout_features(
        &features,
        viewport(),
        TrackLayoutOptions {
            maximum_rows: 1,
            feature_display_mode: FeatureDisplayMode::Expanded,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(expanded.1.rendered_records, 1);
    assert_eq!(expanded.1.hidden_records, 2);

    let squished = layout_features(
        &features,
        viewport(),
        TrackLayoutOptions {
            maximum_rows: 1,
            feature_display_mode: FeatureDisplayMode::Squished,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(squished.1.rendered_records, 2);
    assert_eq!(squished.1.hidden_records, 1);

    let collapsed = layout_features(
        &features,
        viewport(),
        TrackLayoutOptions {
            maximum_rows: 1,
            feature_display_mode: FeatureDisplayMode::Collapsed,
            ..TrackLayoutOptions::default()
        },
    );
    assert_eq!(collapsed.1.rendered_records, 3);
    assert_eq!(collapsed.1.hidden_records, 0);
    let block_rows = collapsed
        .0
        .rectangles
        .iter()
        .skip(1)
        .step_by(2)
        .map(|rectangle| rectangle.y)
        .collect::<Vec<_>>();
    assert_eq!(block_rows.len(), 3);
    assert!(
        block_rows
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() < f32::EPSILON)
    );
}

#[test]
fn quantitative_layout_supports_signed_values() {
    let records = [
        QuantitativeRecord {
            start: 100,
            end: 150,
            value: 2.0,
        },
        QuantitativeRecord {
            start: 150,
            end: 200,
            value: -1.0,
        },
    ];
    let settings = QuantitativeTrackSettings {
        window_function: QuantitativeWindowFunction::Raw,
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let (display, stats) = layout_quantitative(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
        None,
    );
    assert_eq!(stats.rendered_records, 2);
    assert_eq!(stats.quantitative_minimum, Some(-1.0));
    assert_eq!(stats.quantitative_maximum, Some(2.0));
    assert_eq!(display.rectangles.len(), 3); // baseline and two bars
    assert!(display.rectangles[1].y < display.rectangles[2].y);
}

#[test]
fn quantitative_mean_is_weighted_by_genomic_overlap() {
    let viewport = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 104).unwrap(),
        1.0,
    )
    .unwrap();
    let records = [
        QuantitativeRecord {
            start: 100,
            end: 101,
            value: 2.0,
        },
        QuantitativeRecord {
            start: 101,
            end: 104,
            value: 4.0,
        },
    ];
    let settings = QuantitativeTrackSettings::default();
    assert_eq!(
        quantitative_data_range(&records, viewport, &settings),
        Some(QuantitativeRange {
            minimum: 0.0,
            maximum: 3.5,
        })
    );
}

#[test]
fn quantitative_missing_windows_are_explicit_and_bounded() {
    let records = [QuantitativeRecord {
        start: 100,
        end: 150,
        value: 2.0,
    }];
    let settings = QuantitativeTrackSettings {
        missing_mode: QuantitativeMissingMode::Marker,
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let (display, stats) = layout_quantitative(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
        None,
    );
    assert_eq!(stats.rendered_records, 50);
    assert_eq!(stats.missing_windows, 50);
    assert!(stats.aggregated);
    assert_eq!(display.rectangles.len(), 101); // baseline, values, and missing markers
}

#[test]
fn quantitative_fixed_and_shared_ranges_override_automatic_range() {
    let records = [QuantitativeRecord {
        start: 100,
        end: 200,
        value: 2.0,
    }];
    let fixed = QuantitativeTrackSettings {
        scale_mode: QuantitativeScaleMode::Fixed,
        fixed_minimum: -10.0,
        fixed_maximum: 20.0,
        ..QuantitativeTrackSettings::default()
    };
    let (_, fixed_stats) = layout_quantitative(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &fixed,
        None,
    );
    assert_eq!(fixed_stats.quantitative_minimum, Some(-10.0));
    assert_eq!(fixed_stats.quantitative_maximum, Some(20.0));

    let shared = QuantitativeTrackSettings {
        scale_mode: QuantitativeScaleMode::Shared,
        ..QuantitativeTrackSettings::default()
    };
    let (_, shared_stats) = layout_quantitative(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &shared,
        Some(QuantitativeRange {
            minimum: -5.0,
            maximum: 8.0,
        }),
    );
    assert_eq!(shared_stats.quantitative_minimum, Some(-5.0));
    assert_eq!(shared_stats.quantitative_maximum, Some(8.0));
}

#[test]
fn raw_quantitative_layout_covers_the_viewport_beyond_its_record_cap() {
    let raw = QuantitativeTrackSettings {
        window_function: QuantitativeWindowFunction::Raw,
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let covered_pixels = |display: &DisplayList| {
        let mut covered = vec![false; 1_000];
        for rectangle in display.rectangles.iter().filter(|r| r.object_id != 0) {
            let first = rectangle.x.max(0.0) as usize;
            let last = ((rectangle.x + rectangle.width).min(1_000.0)) as usize;
            covered[first.min(1_000)..last].fill(true);
        }
        covered
    };

    // Within the cap: one window per record, identified by record index.
    let few = (0..100_u64)
        .map(|base| QuantitativeRecord {
            start: 100 + base,
            end: 101 + base,
            value: 1.0 + base as f32,
        })
        .collect::<Vec<_>>();
    let (display, stats) =
        layout_quantitative(&few, viewport(), TrackLayoutOptions::default(), &raw, None);
    assert!(!stats.aggregated);
    assert_eq!(stats.rendered_records, 100);
    assert_eq!(stats.hidden_records, 0);
    assert!(covered_pixels(&display).iter().all(|covered| *covered));

    // Beyond the cap, with the records in genomic order: the first
    // MAX_RAW_QUANTITATIVE_RECORDS all fall in the left half of the viewport,
    // which is all the previous prefix truncation would have drawn.
    let per_base = MAX_RAW_QUANTITATIVE_RECORDS / 50;
    let mut dense = Vec::new();
    for base in 0..100_u64 {
        for copy in 0..per_base {
            dense.push(QuantitativeRecord {
                start: 100 + base,
                end: 101 + base,
                // One trough per base among positive values.
                value: if copy == 3 { -9.0 } else { 2.0 },
            });
        }
    }
    assert!(dense.len() > MAX_RAW_QUANTITATIVE_RECORDS);
    assert!(dense[MAX_RAW_QUANTITATIVE_RECORDS - 1].start <= 150);
    let (display, stats) = layout_quantitative(
        &dense,
        viewport(),
        TrackLayoutOptions::default(),
        &raw,
        None,
    );
    assert!(stats.aggregated);
    assert_eq!(stats.rendered_records, 100);
    assert_eq!(stats.missing_windows, 0);
    assert!(covered_pixels(&display).iter().all(|covered| *covered));
    // The fallback keeps the extreme rather than averaging it away.
    assert_eq!(stats.quantitative_minimum, Some(-9.0));
    assert_eq!(
        quantitative_data_range(&dense, viewport(), &raw),
        Some(QuantitativeRange {
            minimum: -9.0,
            maximum: 0.0
        })
    );
}

#[test]
fn quantitative_arithmetic_segments_exact_overlaps_and_reports_missing_values() {
    let left = [QuantitativeRecord {
        start: 0,
        end: 10,
        value: 4.0,
    }];
    let right = [QuantitativeRecord {
        start: 2,
        end: 8,
        value: 2.0,
    }];
    let composition =
        compose_quantitative_records(&left, &right, QuantitativeArithmetic::Subtract, 0, 10, 100);
    assert_eq!(
        composition.records,
        vec![QuantitativeRecord {
            start: 2,
            end: 8,
            value: 2.0,
        }]
    );
    assert_eq!(composition.provenance.missing_operand_segments, 2);
    assert!(!composition.provenance.records_truncated);
}

#[test]
fn quantitative_arithmetic_uses_narrowest_overlap_and_marks_division_by_zero() {
    let left = [
        QuantitativeRecord {
            start: 0,
            end: 10,
            value: 1.0,
        },
        QuantitativeRecord {
            start: 2,
            end: 4,
            value: 5.0,
        },
    ];
    let right = [
        QuantitativeRecord {
            start: 0,
            end: 5,
            value: 1.0,
        },
        QuantitativeRecord {
            start: 5,
            end: 10,
            value: 0.0,
        },
    ];
    let added =
        compose_quantitative_records(&left, &right, QuantitativeArithmetic::Add, 0, 10, 100);
    assert_eq!(
        added.records,
        vec![
            QuantitativeRecord {
                start: 0,
                end: 2,
                value: 2.0,
            },
            QuantitativeRecord {
                start: 2,
                end: 4,
                value: 6.0,
            },
            QuantitativeRecord {
                start: 4,
                end: 5,
                value: 2.0,
            },
            QuantitativeRecord {
                start: 5,
                end: 10,
                value: 1.0,
            },
        ]
    );
    let divided =
        compose_quantitative_records(&left, &right, QuantitativeArithmetic::Divide, 0, 10, 100);
    assert_eq!(divided.provenance.divide_by_zero_segments, 1);
    assert_eq!(divided.records.last().unwrap().end, 5);
}

#[test]
fn copy_number_order_is_deterministic_and_places_missing_samples_last() {
    let values = vec![Some(1.0), Some(3.0), None, Some(3.0)];
    assert_eq!(
        copy_number_sample_order(4, &values, CopyNumberSortMode::Amplification),
        vec![1, 3, 0, 2]
    );
    assert_eq!(
        copy_number_sample_order(4, &values, CopyNumberSortMode::Deletion),
        vec![0, 1, 3, 2]
    );
    assert_eq!(
        copy_number_sample_order(4, &values, CopyNumberSortMode::FileOrder),
        vec![0, 1, 2, 3]
    );
}

#[test]
fn copy_number_layout_only_materializes_visible_sample_rows() {
    let query = CopyNumberQuery {
        samples: (0..5).map(|index| format!("sample-{index}")).collect(),
        segments: (0..5)
            .map(|sample_index| rgv_model::CopyNumberSegment {
                sample_index,
                start: 100,
                end: 200,
                marker_count: Some(10),
                value: 1.0 + sample_index as f32,
            })
            .collect(),
        sample_sort_values: vec![None; 5],
        inferred_value_semantics: CopyNumberValueSemantics::Absolute,
        provenance: rgv_model::CopyNumberQueryProvenance::default(),
    };
    let settings = CopyNumberTrackSettings {
        row_height: 10.0,
        ..CopyNumberTrackSettings::default()
    };
    let layout = layout_copy_number(
        &query,
        viewport(),
        TrackLayoutOptions {
            top: 0.0,
            height: copy_number_track_height(5, 10.0),
            ..TrackLayoutOptions::default()
        },
        &settings,
        &QuantitativeTrackSettings::default(),
        None,
        44.0,
        64.0,
    );
    assert_eq!(
        layout
            .visible_rows
            .iter()
            .map(|row| row.sample_index)
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    assert_eq!(layout.stats.rendered_records, 2);
    assert_eq!(layout.stats.hidden_records, 3);
    assert!((layout.baseline - 2.0).abs() < f32::EPSILON);
    assert_eq!(layout.value_semantics, CopyNumberValueSemantics::Absolute);
    assert!((copy_number_track_height(5, 10.0) - 74.0).abs() < f32::EPSILON);
}

#[test]
fn mutation_layout_virtualizes_samples_and_marks_repeated_calls() {
    let mutation = |sample_index, gene: &str| rgv_model::MutationRecord {
        sample_index,
        start: 120,
        end: 121,
        source_start: 121,
        source_end: 121,
        insertion_boundary: false,
        gene: gene.to_owned(),
        classification: "Missense_Mutation".to_owned(),
        variant_type: "SNP".to_owned(),
        reference: "C".to_owned(),
        tumor_allele_one: "C".to_owned(),
        tumor_allele_two: "T".to_owned(),
        annotations: Vec::new(),
        annotation_values_omitted: 0,
    };
    let query = rgv_model::MutationQuery {
        headers: Vec::new(),
        samples: vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
        records: vec![
            mutation(0, "TP53"),
            mutation(1, "KRAS"),
            mutation(1, "KRAS"),
        ],
        provenance: rgv_model::MutationQueryProvenance::default(),
    };
    let layout = layout_mutations(
        &query,
        viewport(),
        TrackLayoutOptions {
            top: 0.0,
            height: mutation_track_height(3, 16.0),
            ..TrackLayoutOptions::default()
        },
        &MutationTrackSettings::default(),
        40.0,
        56.0,
    );

    assert_eq!(layout.visible_rows.len(), 1);
    assert_eq!(layout.visible_rows[0].sample_index, 1);
    assert_eq!(layout.stats.rendered_records, 2);
    assert!(layout.display_list.rectangles.len() >= 6);
    assert_eq!(layout.display_list.texts.len(), 2);
    assert!((mutation_track_height(3, 16.0) - 72.0).abs() < f32::EPSILON);
}

#[test]
fn interaction_layout_draws_intrachromosomal_arcs_and_cross_contig_markers() {
    let endpoint = |contig: &str, start, end, name: &str| rgv_model::InteractionEndpoint {
        contig: contig.to_owned(),
        start,
        end,
        name: Some(name.to_owned()),
        strand: Strand::Unstranded,
    };
    let records = [
        InteractionRecord {
            source: endpoint("chr1", 110, 120, "a"),
            target: endpoint("chr1", 180, 190, "b"),
            name: Some("intra".to_owned()),
            score: Some(100.0),
            value: None,
            experiment: None,
            color: Some([10, 20, 30, 255]),
            directional: false,
        },
        InteractionRecord {
            source: endpoint("chr1", 130, 140, "local"),
            target: endpoint("chr2", 500, 510, "remote"),
            name: Some("cross".to_owned()),
            score: Some(50.0),
            value: None,
            experiment: None,
            color: None,
            directional: true,
        },
    ];
    let (display, stats) = layout_interactions(
        &records,
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings::default(),
    );
    assert_eq!(stats.rendered_records, 2);
    // One smooth arc primitive for the intrachromosomal record, not a polyline.
    let arcs = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.shape == RectShape::JunctionArcUp)
        .collect::<Vec<_>>();
    assert_eq!(arcs.len(), 1);
    let baseline = TrackLayoutOptions::default().top + TrackLayoutOptions::default().height - 5.0;
    // Endpoint centres 115 and 185 at ten pixels per base, meeting the baseline.
    assert!((arcs[0].x - 150.0).abs() < 1e-3);
    assert!((arcs[0].width - 700.0).abs() < 1e-3);
    assert!((arcs[0].y + arcs[0].height - baseline).abs() < 1e-3);
    assert!(arcs[0].height > 3.0);
    assert_eq!(
        arcs[0].object_id,
        TrackLayoutOptions::default().object_id_base
    );
    assert!(display.rectangles.len() >= 5);
    assert_eq!(display.texts.len(), 2);
    assert!(display.texts[1].text.contains("chr2:501"));
    assert!(display.texts[1].text.contains("->"));
}

#[test]
fn cross_contig_undirected_interactions_use_a_neutral_join_label() {
    let endpoint = |contig: &str, start| rgv_model::InteractionEndpoint {
        contig: contig.to_owned(),
        start,
        end: start + 4,
        name: None,
        strand: Strand::Unstranded,
    };
    let record = InteractionRecord {
        source: endpoint("chr1", 120),
        target: endpoint("chr2", 500),
        name: None,
        score: Some(1.0),
        value: None,
        experiment: None,
        color: None,
        directional: false,
    };
    let (display, _) = layout_interactions(
        &[record],
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings::default(),
    );
    assert!(display.texts.iter().any(|text| text.text.contains("<->")));
}

#[test]
fn directed_interactions_point_to_the_semantic_target_in_either_genomic_order() {
    let endpoint = |start, strand| rgv_model::InteractionEndpoint {
        contig: "chr1".to_owned(),
        start,
        end: start + 4,
        name: None,
        strand,
    };
    let records = [
        InteractionRecord {
            source: endpoint(110, Strand::Forward),
            target: endpoint(180, Strand::Reverse),
            name: None,
            score: Some(1.0),
            value: None,
            experiment: None,
            color: None,
            directional: true,
        },
        InteractionRecord {
            source: endpoint(180, Strand::Reverse),
            target: endpoint(110, Strand::Forward),
            name: None,
            score: Some(1.0),
            value: None,
            experiment: None,
            color: None,
            directional: true,
        },
    ];
    for display_mode in [InteractionDisplayMode::Arcs, InteractionDisplayMode::Blocks] {
        let (display, _) = layout_interactions(
            &records,
            "chr1",
            viewport(),
            TrackLayoutOptions::default(),
            &InteractionTrackSettings {
                display_mode,
                show_labels: false,
                ..InteractionTrackSettings::default()
            },
        );
        let first_target = display.rectangles.iter().any(|rectangle| {
            rectangle.object_id == TrackLayoutOptions::default().object_id_base
                && rectangle.shape == RectShape::DirectionalTerminalRight
        });
        let second_target = display.rectangles.iter().any(|rectangle| {
            rectangle.object_id == TrackLayoutOptions::default().object_id_base + 1
                && rectangle.shape == RectShape::DirectionalTerminalLeft
        });
        assert!(first_target, "missing right target in {display_mode:?}");
        assert!(second_target, "missing left target in {display_mode:?}");
    }
}

#[test]
fn directed_interactions_keep_an_outward_target_marker_when_the_target_is_clipped() {
    let endpoint = |start, end| rgv_model::InteractionEndpoint {
        contig: "chr1".to_owned(),
        start,
        end,
        name: None,
        strand: Strand::Unstranded,
    };
    let records = [
        InteractionRecord {
            source: endpoint(130, 134),
            target: endpoint(80, 90),
            name: None,
            score: Some(1.0),
            value: None,
            experiment: None,
            color: None,
            directional: true,
        },
        InteractionRecord {
            source: endpoint(160, 164),
            target: endpoint(210, 220),
            name: None,
            score: Some(1.0),
            value: None,
            experiment: None,
            color: None,
            directional: true,
        },
    ];
    let (display, _) = layout_interactions(
        &records,
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings {
            show_labels: false,
            ..InteractionTrackSettings::default()
        },
    );
    let object_id_base = TrackLayoutOptions::default().object_id_base;
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.object_id == object_id_base && rectangle.shape == RectShape::ChevronLeft
    }));
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.object_id == object_id_base + 1 && rectangle.shape == RectShape::ChevronRight
    }));
}

#[test]
fn undirected_interactions_use_endpoint_strands_without_inventing_source_target_direction() {
    let record = InteractionRecord {
        source: rgv_model::InteractionEndpoint {
            contig: "chr1".to_owned(),
            start: 110,
            end: 114,
            name: None,
            strand: Strand::Forward,
        },
        target: rgv_model::InteractionEndpoint {
            contig: "chr1".to_owned(),
            start: 180,
            end: 184,
            name: None,
            strand: Strand::Reverse,
        },
        name: None,
        score: Some(1.0),
        value: None,
        experiment: None,
        color: None,
        directional: false,
    };
    let (display, _) = layout_interactions(
        &[record],
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings {
            show_labels: false,
            ..InteractionTrackSettings::default()
        },
    );
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::DirectionalTerminalRight)
    );
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::DirectionalTerminalLeft)
    );
}

#[test]
fn interaction_layout_obeys_filter_fixed_scale_and_hard_record_cap() {
    let records = (0..MAX_RENDERED_INTERACTIONS + 10)
        .map(|index| InteractionRecord {
            source: rgv_model::InteractionEndpoint {
                contig: "chr1".to_owned(),
                start: 100 + u64::try_from(index % 20).unwrap(),
                end: 101 + u64::try_from(index % 20).unwrap(),
                name: None,
                strand: Strand::Unstranded,
            },
            target: rgv_model::InteractionEndpoint {
                contig: "chr1".to_owned(),
                start: 180,
                end: 181,
                name: None,
                strand: Strand::Unstranded,
            },
            name: None,
            score: Some(if index == 0 { 1.0 } else { 10.0 }),
            value: None,
            experiment: None,
            color: None,
            directional: false,
        })
        .collect::<Vec<_>>();
    let settings = InteractionTrackSettings {
        minimum_score: Some(5.0),
        fixed_maximum_score: Some(20.0),
        show_labels: false,
        ..InteractionTrackSettings::default()
    };
    let (_, stats) = layout_interactions(
        &records,
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
    );
    assert_eq!(stats.rendered_records, MAX_RENDERED_INTERACTIONS);
    assert_eq!(stats.hidden_records, 10);
}

#[test]
fn interaction_cap_counts_only_records_drawable_in_the_viewport() {
    let record = |contig: &str, start: u64, target: u64| InteractionRecord {
        source: rgv_model::InteractionEndpoint {
            contig: contig.to_owned(),
            start,
            end: start + 1,
            name: None,
            strand: Strand::Unstranded,
        },
        target: rgv_model::InteractionEndpoint {
            contig: contig.to_owned(),
            start: target,
            end: target + 1,
            name: None,
            strand: Strand::Unstranded,
        },
        name: None,
        score: Some(10.0),
        value: None,
        experiment: None,
        color: None,
        directional: false,
    };
    // More than the cap of other-contig and off-screen records come first in
    // file order; the fifty visible records follow them.
    let mut records = (0..MAX_RENDERED_INTERACTIONS as u64)
        .map(|index| record("chr2", 100 + index % 50, 150))
        .collect::<Vec<_>>();
    records.extend(
        (0..MAX_RENDERED_INTERACTIONS as u64).map(|index| record("chr1", 5_000 + index, 6_000)),
    );
    let first_visible = records.len();
    records.extend((0..50_u64).map(|index| record("chr1", 110 + index, 190)));
    let settings = InteractionTrackSettings {
        show_labels: false,
        ..InteractionTrackSettings::default()
    };
    let options = TrackLayoutOptions::default();
    let (display, stats) = layout_interactions(&records, "chr1", viewport(), options, &settings);
    assert_eq!(stats.rendered_records, 50);
    assert_eq!(stats.hidden_records, records.len() - 50);
    let arcs = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.shape == RectShape::JunctionArcUp)
        .collect::<Vec<_>>();
    assert_eq!(arcs.len(), 50);
    assert_eq!(
        arcs[0].object_id,
        options.object_id_base + u32::try_from(first_visible).unwrap()
    );
}

#[test]
fn interaction_arcs_with_distant_endpoints_stay_bounded_and_finite() {
    let endpoint = |start: u64| rgv_model::InteractionEndpoint {
        contig: "chr1".to_owned(),
        start,
        end: start + 1,
        name: None,
        strand: Strand::Unstranded,
    };
    let records = [InteractionRecord {
        source: endpoint(0),
        target: endpoint(30_000_000_000),
        name: None,
        score: Some(1.0),
        value: None,
        experiment: None,
        color: None,
        directional: false,
    }];
    let (display, stats) = layout_interactions(
        &records,
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings::default(),
    );
    assert_eq!(stats.rendered_records, 1);
    let arc = display
        .rectangles
        .iter()
        .find(|rectangle| rectangle.shape == RectShape::JunctionArcUp)
        .unwrap();
    // The arc still spans the whole viewport but within a bounded margin.
    assert!(arc.x < 0.0 && arc.x >= -4_000.0);
    assert!(arc.x + arc.width > 1_000.0 && arc.x + arc.width <= 5_000.0);
    assert!(display.rectangles.iter().all(|rectangle| {
        rectangle.x.is_finite() && rectangle.width.is_finite() && rectangle.x.abs() <= 5_000.0
    }));
}

fn plain_feature(start: u64, end: u64, name: &str, feature_type: Option<&str>) -> FeatureRecord {
    FeatureRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        name: Some(name.to_owned()),
        feature_type: feature_type.map(ToOwned::to_owned),
        score: None,
        strand: Strand::Unstranded,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    }
}

/// Top of the row holding record `index`, read back from its primitives.
fn feature_row_top(
    display: &DisplayList,
    options: TrackLayoutOptions,
    index: usize,
) -> Option<f32> {
    let object_id = options.object_id_base + u32::try_from(index).unwrap();
    display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id == object_id)
        .map(|rectangle| rectangle.y)
        .min_by(f32::total_cmp)
}

#[test]
fn feature_rows_are_stable_while_panning_and_independent_of_input_order() {
    let options = TrackLayoutOptions {
        maximum_rows: 4,
        height: 96.0,
        ..TrackLayoutOptions::default()
    };
    let features = [
        plain_feature(100, 150, "a", None),
        plain_feature(140, 190, "b", None),
        plain_feature(160, 199, "c", None),
    ];
    let pan = |start: u64| {
        Viewport::new(
            GenomicInterval::new(ContigId::new(0), start, start + 100).unwrap(),
            1_000.0,
        )
        .unwrap()
    };
    let (before, _) = layout_features(&features, pan(100), options);
    // After panning, `a` has left the viewport. Packing only the visible
    // features would promote `b` to the first row and push `c` down.
    let (after, stats) = layout_features(&features, pan(155), options);
    assert_eq!(stats.rendered_records, 2);
    assert_eq!(feature_row_top(&after, options, 0), None);
    for index in [1, 2] {
        assert_eq!(
            feature_row_top(&before, options, index),
            feature_row_top(&after, options, index),
            "feature {index} changed rows while panning"
        );
    }
    assert!(feature_row_top(&before, options, 1) > feature_row_top(&before, options, 0));
    assert_eq!(
        feature_row_top(&before, options, 2),
        feature_row_top(&before, options, 0)
    );

    // The same records in reverse file order occupy the same rows, and none
    // is lost to a row that an earlier, later-starting record already claimed.
    let reversed = [
        features[2].clone(),
        features[1].clone(),
        features[0].clone(),
    ];
    let (shuffled, stats) = layout_features(&reversed, pan(100), options);
    assert_eq!(stats.hidden_records, 0);
    for (index, original) in [(0, 2), (1, 1), (2, 0)] {
        assert_eq!(
            feature_row_top(&shuffled, options, index),
            feature_row_top(&before, options, original)
        );
    }
}

#[test]
fn abutting_features_are_padded_onto_separate_rows() {
    let options = TrackLayoutOptions {
        maximum_rows: 4,
        ..TrackLayoutOptions::default()
    };
    // One base per pixel: features must be two pixels apart to share a row.
    let wide = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 0, 1_000).unwrap(),
        1_000.0,
    )
    .unwrap();
    let features = [
        plain_feature(100, 200, "left", None),
        plain_feature(200, 300, "abutting", None),
        plain_feature(202, 300, "separated", None),
    ];
    let (display, _) = layout_features(&features, wide, options);
    let row = |index| feature_row_top(&display, options, index).unwrap();
    assert!(row(1) > row(0));
    assert!((row(2) - row(0)).abs() < f32::EPSILON);
}

#[test]
fn features_that_fit_no_row_leave_a_visible_overflow_indicator() {
    let options = TrackLayoutOptions {
        maximum_rows: 2,
        ..TrackLayoutOptions::default()
    };
    let mut features = (0..5)
        .map(|index| plain_feature(120 + index, 140 + index, "stacked", None))
        .collect::<Vec<_>>();
    features.push(plain_feature(180, 190, "clear", None));
    let (display, stats) = layout_features(&features, viewport(), options);
    assert_eq!(stats.rendered_records, 3);
    assert_eq!(stats.hidden_records, 3);
    let bottom = options.top + options.height;
    let indicators = display
        .rectangles
        .iter()
        .filter(|rectangle| {
            rectangle.object_id == 0 && (rectangle.y + rectangle.height - bottom).abs() < 1e-3
        })
        .collect::<Vec<_>>();
    // The three hidden features 122..142, 123..143, 124..144 merge into one strip.
    assert_eq!(indicators.len(), 1);
    assert!((indicators[0].x - 220.0).abs() < 1e-3);
    assert!((indicators[0].width - 220.0).abs() < 1e-3);
    assert_eq!(stats.primitive_count, display.rectangles.len());

    // Nothing is marked when everything fits.
    let (display, stats) = layout_features(&features[4..], viewport(), options);
    assert_eq!(stats.hidden_records, 0);
    assert!(
        display
            .rectangles
            .iter()
            .all(|rectangle| rectangle.object_id != 0)
    );
}

#[test]
fn named_features_without_a_feature_type_are_labelled() {
    let options = TrackLayoutOptions {
        maximum_rows: 2,
        ..TrackLayoutOptions::default()
    };
    let features = [
        plain_feature(110, 150, "peak_1", None),
        plain_feature(160, 190, "exon_part", Some("exon")),
        plain_feature(160, 190, "GENE", Some("gene")),
    ];
    let (display, _) = layout_features(&features, viewport(), options);
    let labels = display
        .texts
        .iter()
        .map(|text| text.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["peak_1", "GENE"]);

    let mut unnamed = plain_feature(110, 150, "", None);
    unnamed.name = None;
    let (display, _) = layout_features(&[unnamed], viewport(), options);
    assert!(display.texts.is_empty());
}

#[test]
fn layout_object_ids_never_saturate_onto_another_record() {
    let options = TrackLayoutOptions {
        object_id_base: u32::MAX - 1,
        maximum_rows: 4,
        ..TrackLayoutOptions::default()
    };
    let features = [
        plain_feature(110, 120, "a", None),
        plain_feature(130, 140, "b", None),
        plain_feature(150, 160, "c", None),
        plain_feature(170, 180, "d", None),
    ];
    let (display, stats) = layout_features(&features, viewport(), options);
    assert_eq!(stats.rendered_records, 4);
    let ids = display
        .rectangles
        .iter()
        .map(|rectangle| rectangle.object_id)
        .collect::<std::collections::BTreeSet<_>>();
    // Records 2 and 3 no longer both claim u32::MAX; they are unpickable.
    assert_eq!(
        ids.into_iter().collect::<Vec<_>>(),
        [0, u32::MAX - 1, u32::MAX]
    );
    let leftmost = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id == u32::MAX)
        .map(|rectangle| rectangle.x)
        .fold(f32::INFINITY, f32::min);
    assert!((leftmost - 300.0).abs() < 1e-3);
}

#[test]
fn variants_extending_beyond_the_viewport_use_clipped_geometry() {
    let variant = |start: u64, end: u64| VariantRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        id: None,
        reference: b"N".to_vec(),
        alternates: vec![b"<DEL>".to_vec()],
        quality: None,
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: Vec::new(),
        variant_types: vec![rgv_model::VariantType::Complex],
        breakends: Vec::new(),
        breakpoint_orientations: Vec::new(),
    };
    let options = TrackLayoutOptions {
        selected_record: Some(0),
        ..TrackLayoutOptions::default()
    };
    let settings = VariantTrackSettings::default();
    // A deletion that starts far to the left and ends far to the right.
    let (display, stats) = layout_variants(
        &[variant(0, 30_000_000_000)],
        viewport(),
        options,
        &settings,
    );
    assert_eq!(stats.rendered_records, 1);
    let baseline = options.top + options.height - 4.0;
    let span = display
        .rectangles
        .iter()
        .find(|rectangle| (rectangle.y - baseline).abs() < 1e-3)
        .unwrap();
    assert!((span.x - 0.0).abs() < 1e-3);
    assert!((span.width - 1_000.0).abs() < 1e-3);
    for rectangle in &display.rectangles {
        assert!(rectangle.x >= -10.0 && rectangle.x + rectangle.width <= 1_010.0);
    }
    // The start marker is not drawn at the clipped edge it does not occupy.
    assert!(
        display
            .rectangles
            .iter()
            .all(|rectangle| (rectangle.y - (options.top + 1.0)).abs() > 1e-3)
    );

    // A variant starting inside the viewport keeps its marker and clips its tail.
    let (display, _) = layout_variants(
        &[variant(150, 30_000_000_000)],
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
    );
    let head = display
        .rectangles
        .iter()
        .find(|rectangle| (rectangle.y - (options.top + 1.0)).abs() < 1e-3)
        .unwrap();
    // A symbolic `<DEL>` is drawn from the base after POS (the VCF specification makes POS
    // the base preceding the event), so its head is at base 151: x = 510, less the 4 px
    // half-width of the marker.
    assert!((head.x - 506.0).abs() < 1e-3);
    let span = display
        .rectangles
        .iter()
        .find(|rectangle| (rectangle.y - baseline).abs() < 1e-3)
        .unwrap();
    assert!((span.x - 510.0).abs() < 1e-3);
    assert!((span.width - 490.0).abs() < 1e-3);
}

#[test]
fn genotype_colour_uses_selected_cohort_calls_instead_of_variant_type() {
    let record = VariantRecord {
        contig: "chr1".to_owned(),
        start: 120,
        end: 121,
        id: None,
        reference: b"A".to_vec(),
        alternates: vec![b"T".to_vec()],
        quality: Some(50.0),
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: vec![rgv_model::VariantGenotype {
            sample_index: 0,
            alleles: vec![
                rgv_model::VariantGenotypeAllele {
                    index: Some(0),
                    phased: false,
                },
                rgv_model::VariantGenotypeAllele {
                    index: Some(1),
                    phased: false,
                },
            ],
            fields: Vec::new(),
        }],
        variant_types: vec![rgv_model::VariantType::Snv],
        breakends: Vec::new(),
        breakpoint_orientations: Vec::new(),
    };
    assert_eq!(genotype_color(&record), Rgba::new(0.94, 0.54, 0.12, 0.96));
    let settings = VariantTrackSettings {
        color_mode: VariantColorMode::Genotype,
        ..VariantTrackSettings::default()
    };
    let (display, stats) = layout_variants(
        &[record],
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
    );
    assert_eq!(stats.rendered_records, 1);
    assert_eq!(
        display.rectangles[1].color,
        Rgba::new(0.94, 0.54, 0.12, 0.96)
    );
}

#[test]
fn breakend_and_symbolic_sv_orientation_reaches_layout_shapes() {
    let breakend = VariantRecord {
        contig: "chr1".to_owned(),
        start: 120,
        end: 121,
        id: Some("bnd".to_owned()),
        reference: b"N".to_vec(),
        alternates: vec![b"N]chr1:181]".to_vec()],
        quality: None,
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: Vec::new(),
        variant_types: vec![rgv_model::VariantType::Breakend],
        breakends: vec![rgv_model::BreakendPartner {
            alternate_index: 0,
            contig: "chr1".to_owned(),
            position: 180,
            local_join_after_position: true,
            partner_join_after_position: false,
        }],
        breakpoint_orientations: Vec::new(),
    };
    let symbolic = VariantRecord {
        start: 130,
        end: 170,
        id: Some("inv".to_owned()),
        alternates: vec![b"<INV>".to_vec()],
        variant_types: vec![rgv_model::VariantType::Inversion],
        breakends: Vec::new(),
        breakpoint_orientations: vec![rgv_model::BreakpointOrientation {
            local_join_after_position: false,
            partner_join_after_position: true,
            support: Some(8),
        }],
        ..breakend.clone()
    };
    let (display, _) = layout_variants(
        &[breakend, symbolic],
        viewport(),
        TrackLayoutOptions::default(),
        &VariantTrackSettings::default(),
    );
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::BreakendJoinAfter)
    );
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.shape == RectShape::BreakendJoinBefore)
    );
}

#[test]
fn every_breakend_join_side_combination_reaches_both_display_endpoints() {
    let join_sides = [(false, false), (false, true), (true, false), (true, true)];
    let records = join_sides
        .iter()
        .enumerate()
        .map(
            |(index, &(local_join_after_position, partner_join_after_position))| {
                let start = 110 + u64::try_from(index).unwrap() * 10;
                let partner_position = 170 + u64::try_from(index).unwrap() * 5;
                VariantRecord {
                    contig: "chr1".to_owned(),
                    start,
                    end: start + 1,
                    id: Some(format!("bnd-{index}")),
                    reference: b"N".to_vec(),
                    alternates: vec![b"N]chr1:181]".to_vec()],
                    quality: None,
                    filters: Vec::new(),
                    info: Vec::new(),
                    genotypes: Vec::new(),
                    variant_types: vec![rgv_model::VariantType::Breakend],
                    breakends: vec![rgv_model::BreakendPartner {
                        alternate_index: 0,
                        contig: "chr1".to_owned(),
                        position: partner_position,
                        local_join_after_position,
                        partner_join_after_position,
                    }],
                    breakpoint_orientations: Vec::new(),
                }
            },
        )
        .collect::<Vec<_>>();
    let options = TrackLayoutOptions::default();
    let (display, _) = layout_variants(
        &records,
        viewport(),
        options,
        &VariantTrackSettings::default(),
    );

    for (index, &(local_after, partner_after)) in join_sides.iter().enumerate() {
        let object_id = options.object_id_base + u32::try_from(index).unwrap();
        let shapes = display
            .rectangles
            .iter()
            .filter(|rectangle| rectangle.object_id == object_id)
            .map(|rectangle| rectangle.shape)
            .collect::<Vec<_>>();
        let local_shape = if local_after {
            RectShape::BreakendJoinAfter
        } else {
            RectShape::BreakendJoinBefore
        };
        let partner_shape = if partner_after {
            RectShape::BreakendJoinAfter
        } else {
            RectShape::BreakendJoinBefore
        };
        assert!(shapes.contains(&local_shape));
        assert!(shapes.contains(&partner_shape));
        if local_shape == partner_shape {
            assert!(shapes.iter().filter(|shape| **shape == local_shape).count() >= 2);
        }
    }
}

#[test]
fn offscreen_breakend_label_keeps_both_join_sides_inside_the_viewport() {
    let record = VariantRecord {
        contig: "chr1".to_owned(),
        start: 100,
        end: 101,
        id: Some("edge-bnd".to_owned()),
        reference: b"N".to_vec(),
        alternates: vec![b"N]chr1:301]".to_vec()],
        quality: None,
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: Vec::new(),
        variant_types: vec![rgv_model::VariantType::Breakend],
        breakends: vec![rgv_model::BreakendPartner {
            alternate_index: 0,
            contig: "chr1".to_owned(),
            position: 300,
            local_join_after_position: true,
            partner_join_after_position: false,
        }],
        breakpoint_orientations: Vec::new(),
    };
    let (display, _) = layout_variants(
        &[record],
        viewport(),
        TrackLayoutOptions::default(),
        &VariantTrackSettings::default(),
    );
    let label = display.texts.first().expect("offscreen partner label");
    assert!(label.text.contains("ALT 1 after <-> chr1:301 before"));
    let approximate_half_width = label.text.chars().count() as f32 * label.font_size * 0.31;
    assert!(label.x >= approximate_half_width);
    assert!(label.x + approximate_half_width <= viewport().pixel_width() as f32);
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.shape == RectShape::BreakendJoinBefore
            && rectangle.x + rectangle.width >= viewport().pixel_width() as f32
    }));
}

#[test]
fn multiple_offscreen_and_cross_contig_breakend_partners_get_bounded_edge_markers() {
    let record = VariantRecord {
        contig: "chr1".to_owned(),
        start: 150,
        end: 151,
        id: Some("multi-bnd".to_owned()),
        reference: b"N".to_vec(),
        alternates: vec![
            b"]chr1:51]N".to_vec(),
            b"N[chr1:251[".to_vec(),
            b"N]chr2:401]".to_vec(),
        ],
        quality: None,
        filters: Vec::new(),
        info: Vec::new(),
        genotypes: Vec::new(),
        variant_types: vec![rgv_model::VariantType::Breakend],
        breakends: vec![
            rgv_model::BreakendPartner {
                alternate_index: 0,
                contig: "chr1".to_owned(),
                position: 50,
                local_join_after_position: false,
                partner_join_after_position: true,
            },
            rgv_model::BreakendPartner {
                alternate_index: 1,
                contig: "chr1".to_owned(),
                position: 250,
                local_join_after_position: true,
                partner_join_after_position: false,
            },
            rgv_model::BreakendPartner {
                alternate_index: 2,
                contig: "chr2".to_owned(),
                position: 400,
                local_join_after_position: true,
                partner_join_after_position: true,
            },
        ],
        breakpoint_orientations: Vec::new(),
    };
    let (display, _) = layout_variants(
        &[record],
        viewport(),
        TrackLayoutOptions::default(),
        &VariantTrackSettings::default(),
    );
    assert_eq!(display.texts.len(), 3);
    assert!(display.texts[0].text.starts_with("ALT 1 before"));
    assert!(display.texts[1].text.starts_with("ALT 2 after"));
    assert!(display.texts[2].text.starts_with("ALT 3 after"));
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.x == 0.0 && rectangle.shape == RectShape::BreakendJoinAfter
    }));
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.x + rectangle.width >= viewport().pixel_width() as f32
            && rectangle.shape == RectShape::BreakendJoinBefore
    }));
    assert!(display.rectangles.iter().any(|rectangle| {
        rectangle.x + rectangle.width >= viewport().pixel_width() as f32
            && rectangle.shape == RectShape::BreakendJoinAfter
    }));
}

#[test]
fn gwas_layout_transforms_p_values_and_preserves_selectable_point_identity() {
    let records = vec![
        rgv_model::GwasRecord {
            contig: "chr1".to_owned(),
            position: 125,
            identifier: "rs-low".to_owned(),
            p_value: 0.1,
            minus_log10_p: 1.0,
            fields: Vec::new(),
        },
        rgv_model::GwasRecord {
            contig: "chr1".to_owned(),
            position: 175,
            identifier: "rs-high".to_owned(),
            p_value: 1e-30,
            minus_log10_p: 30.0,
            fields: Vec::new(),
        },
    ];
    let settings = GwasTrackSettings {
        color_mode: GwasColorMode::Uniform,
        uniform_color: [10, 20, 30, 255],
        maximum_score: 25.0,
        automatic_maximum: false,
        point_size: 5.0,
        ..GwasTrackSettings::default()
    };
    let options = TrackLayoutOptions {
        selected_record: Some(1),
        ..TrackLayoutOptions::default()
    };
    let (display, stats) = layout_gwas(&records, viewport(), options, &settings);
    assert_eq!(stats.rendered_records, 2);
    assert_eq!(stats.quantitative_maximum, Some(25.0));
    // Axis, first point, selection halo, selected point.
    assert_eq!(display.rectangles.len(), 4);
    assert!((display.rectangles[1].width - 5.0).abs() < f32::EPSILON);
    assert_eq!(
        display.rectangles[3].color,
        rgba_from_bytes([10, 20, 30, 255])
    );
    assert!(display.rectangles[3].y < display.rectangles[1].y);
    assert_eq!(display.rectangles[3].object_id, options.object_id_base + 1);
}

#[test]
fn gwas_chromosome_and_alternating_colours_are_stable() {
    let chromosome = GwasTrackSettings::default();
    assert_ne!(
        gwas_point_color("chr1", &chromosome),
        gwas_point_color("chr2", &chromosome)
    );
    let alternating = GwasTrackSettings {
        color_mode: GwasColorMode::Alternating,
        alternating_color_one: [1, 2, 3, 255],
        alternating_color_two: [4, 5, 6, 255],
        ..GwasTrackSettings::default()
    };
    assert_eq!(
        gwas_point_color("1", &alternating),
        rgba_from_bytes([1, 2, 3, 255])
    );
    assert_eq!(
        gwas_point_color("chr2", &alternating),
        rgba_from_bytes([4, 5, 6, 255])
    );
    assert!(
        (gwas_point_y(f32::INFINITY, 10.0, 100.0, 25.0) - gwas_point_y(25.0, 10.0, 100.0, 25.0))
            .abs()
            < f32::EPSILON
    );
}

/// Timing probe, not a correctness test: run with
/// `cargo test --release -p rgv-layout -- --ignored feature_layout_cost --nocapture`.
#[test]
#[ignore = "timing probe"]
fn feature_layout_cost() {
    for count in [500_u64, 5_000, 50_000] {
        let features = (0..count)
            .map(|index| {
                let start = index * 40;
                FeatureRecord {
                    contig: "chr1".to_owned(),
                    start,
                    end: start + 900,
                    name: Some(format!("GENE{index}")),
                    feature_type: Some("transcript".to_owned()),
                    score: None,
                    strand: Strand::Forward,
                    blocks: (0..6)
                        .map(|block| (start + block * 150, start + block * 150 + 80))
                        .collect(),
                    coding_interval: Some((start + 100, start + 800)),
                    peak: None,
                    attributes: Vec::new(),
                }
            })
            .collect::<Vec<_>>();
        let viewport = Viewport::new(
            GenomicInterval::new(ContigId::new(0), 0, count * 40 + 900).unwrap(),
            1280.0,
        )
        .unwrap();
        let started = std::time::Instant::now();
        let iterations = 20;
        for _ in 0..iterations {
            let (display, _) = layout_features(&features, viewport, TrackLayoutOptions::default());
            std::hint::black_box(display);
        }
        println!(
            "{count} features: {:.3} ms per layout",
            started.elapsed().as_secs_f64() * 1e3 / f64::from(iterations)
        );
    }
}

#[test]
fn a_feature_takes_its_own_colour_then_the_tracks_then_the_strand_default() {
    let feature = |strand: Strand, attributes: Vec<(String, String)>| FeatureRecord {
        contig: "chr1".to_owned(),
        start: 110,
        end: 190,
        name: None,
        feature_type: None,
        score: None,
        strand,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes,
    };
    let rgb = |color: Rgba| {
        [color.red, color.green, color.blue].map(|channel| (channel * 255.0).round() as u8)
    };
    let plain = TrackLayoutOptions::default();
    let coloured = TrackLayoutOptions {
        feature_color: Some([10, 20, 30]),
        feature_alt_color: Some([200, 100, 0]),
        ..TrackLayoutOptions::default()
    };
    let forward = feature(Strand::Forward, Vec::new());
    let reverse = feature(Strand::Reverse, Vec::new());

    // No track colour: the two strands differ.
    assert_ne!(
        feature_base_color(&forward, &plain),
        feature_base_color(&reverse, &plain)
    );
    // Track colour, with the alternate for the reverse strand only.
    assert_eq!(rgb(feature_base_color(&forward, &coloured)), [10, 20, 30]);
    assert_eq!(rgb(feature_base_color(&reverse, &coloured)), [200, 100, 0]);
    let single = TrackLayoutOptions {
        feature_alt_color: None,
        ..coloured
    };
    assert_eq!(rgb(feature_base_color(&reverse, &single)), [10, 20, 30]);

    // The file's colour for a feature wins over both: BED itemRgb and a GFF colour attribute.
    let item = feature(
        Strand::Reverse,
        vec![("item_rgb".to_owned(), "255,0,128".to_owned())],
    );
    assert_eq!(rgb(feature_base_color(&item, &coloured)), [255, 0, 128]);
    let gff = feature(
        Strand::Forward,
        vec![("Color".to_owned(), "#00FF80".to_owned())],
    );
    assert_eq!(rgb(feature_base_color(&gff, &plain)), [0, 255, 128]);

    // And it is what gets drawn.
    let (display, _) = layout_features(&[item], viewport(), coloured);
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rgb(rectangle.color) == [255, 0, 128])
    );
}

fn stranded_feature(name: &str, start: u64, end: u64, strand: Strand) -> FeatureRecord {
    FeatureRecord {
        contig: "chr1".to_owned(),
        start,
        end,
        name: Some(name.to_owned()),
        feature_type: None,
        score: None,
        strand,
        blocks: Vec::new(),
        coding_interval: None,
        peak: None,
        attributes: Vec::new(),
    }
}

/// The top of the tallest rectangle drawn for each record, in record order.
fn feature_tops(display: &DisplayList, options: TrackLayoutOptions, count: usize) -> Vec<f32> {
    (0..count)
        .map(|index| {
            let id = crate::offset_object_id(options.object_id_base, index);
            display
                .rectangles
                .iter()
                .filter(|rectangle| rectangle.object_id == id)
                .map(|rectangle| rectangle.y)
                .fold(f32::INFINITY, f32::min)
        })
        .collect()
}

#[test]
fn features_grouped_by_strand_keep_reverse_features_in_the_lower_rows() {
    // Three features that do not overlap would all share row 0.
    let features = [
        stranded_feature("f1", 110, 120, Strand::Forward),
        stranded_feature("r1", 130, 140, Strand::Reverse),
        stranded_feature("u1", 150, 160, Strand::Unstranded),
        stranded_feature("r2", 135, 170, Strand::Reverse),
    ];
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 120.0,
        ..TrackLayoutOptions::default()
    };
    let (flat, _) = layout_features(&features, viewport(), options);
    let flat = feature_tops(&flat, options, features.len());
    assert!(flat[0] == flat[1] && flat[1] == flat[2], "{flat:?}");

    let grouped = TrackLayoutOptions {
        group_features_by_strand: true,
        ..options
    };
    let (display, stats) = layout_features(&features, viewport(), grouped);
    assert_eq!(stats.rendered_records, 4);
    let tops = feature_tops(&display, grouped, features.len());
    // Forward and unstranded on the top row; the two overlapping reverse features on the two
    // rows directly under it.
    let row = options.height / 12.0;
    assert!(tops[0] == tops[2], "{tops:?}");
    assert!((tops[1] - tops[0] - row).abs() < 0.01, "{tops:?}");
    assert!((tops[3] - tops[0] - 2.0 * row).abs() < 0.01, "{tops:?}");
    assert!((tops[1] - tops[3]).abs() > 1.0, "{tops:?}");
}

#[test]
fn feature_names_can_be_hidden_resized_and_taken_from_another_field() {
    let mut record = stranded_feature("NAME", 120, 180, Strand::Forward);
    record.attributes = vec![("gene_id".to_owned(), "ENSG01".to_owned())];
    let features = [record];
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 480.0,
        ..TrackLayoutOptions::default()
    };
    let texts = |options: TrackLayoutOptions, presentation: Option<&FeaturePresentation>| {
        layout_presented_features(&features, viewport(), options, None, presentation)
            .0
            .texts
            .into_iter()
            .map(|text| (text.text, text.font_size))
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(options, None), [("NAME".to_owned(), 9.0)]);
    let hidden = TrackLayoutOptions {
        hide_feature_names: true,
        ..options
    };
    assert!(texts(hidden, None).is_empty());
    // A selected feature is still named.
    let selected = TrackLayoutOptions {
        selected_record: Some(0),
        ..hidden
    };
    assert_eq!(texts(selected, None).len(), 1);
    let large = TrackLayoutOptions {
        feature_font_size: 14.0,
        ..options
    };
    assert_eq!(texts(large, None), [("NAME".to_owned(), 14.0)]);

    let settings = |field: &str| rgv_core::FeatureTrackSettings {
        label_field: Some(field.to_owned()),
        ..rgv_core::FeatureTrackSettings::default()
    };
    let by_gene = FeaturePresentation::for_track(&features, &settings("GENE_ID"), false).unwrap();
    assert_eq!(texts(options, Some(&by_gene))[0].0, "ENSG01");
    // A record without the field keeps its usual label.
    let missing = FeaturePresentation::for_track(&features, &settings("biotype"), false).unwrap();
    assert_eq!(texts(options, Some(&missing))[0].0, "NAME");
    // No gene model and no field: nothing to present.
    assert!(
        FeaturePresentation::for_track(
            &features,
            &rgv_core::FeatureTrackSettings::default(),
            false
        )
        .is_none()
    );
}

#[test]
fn exons_alternate_in_shade_and_a_low_score_is_paler() {
    let mut record = stranded_feature("tx", 110, 190, Strand::Forward);
    record.blocks = vec![(110, 125), (140, 155), (170, 190)];
    record.score = Some(200.0);
    let features = [record];
    let options = TrackLayoutOptions::default();
    let id = crate::offset_object_id(options.object_id_base, 0);
    // The exon blocks (each 150 points or more wide here), left to right.
    let exons = |options: TrackLayoutOptions| {
        let (display, _) = layout_features(&features, viewport(), options);
        let mut blocks = display
            .rectangles
            .into_iter()
            .filter(|rectangle| {
                rectangle.object_id == id && rectangle.width >= 100.0 && rectangle.height > 2.5
            })
            .collect::<Vec<_>>();
        blocks.sort_by(|left, right| left.x.total_cmp(&right.x));
        blocks
    };
    let plain = exons(options);
    assert_eq!(plain.len(), 3);
    assert!(plain.iter().all(|block| block.color == plain[0].color));

    let alternate = exons(TrackLayoutOptions {
        alternate_exon_colors: true,
        ..options
    });
    assert_eq!(alternate[0].color, plain[0].color);
    assert_eq!(alternate[2].color, plain[0].color);
    assert!(alternate[1].color.red < plain[0].color.red);

    let shaded = exons(TrackLayoutOptions {
        shade_features_by_score: true,
        ..options
    });
    assert!(shaded[0].color.alpha < plain[0].color.alpha);
    assert_eq!(shaded[0].color.red, plain[0].color.red);
}

#[test]
fn a_view_wider_than_the_visibility_window_draws_density_and_nothing_pickable() {
    let features = [
        stranded_feature("a", 110, 130, Strand::Forward),
        stranded_feature("b", 120, 140, Strand::Reverse),
        stranded_feature("c", 180, 190, Strand::Forward),
    ];
    let settings = rgv_core::FeatureTrackSettings {
        visibility_window: Some(50),
        ..rgv_core::FeatureTrackSettings::default()
    };
    let base = TrackLayoutOptions {
        height: 60.0,
        ..TrackLayoutOptions::default()
    };
    // A view of 100 bases is wider than the window, whatever interval is laid out.
    let options = base.with_feature_settings(&settings, 100);
    assert!(options.feature_density_view);
    let (display, stats) = layout_features(&features, viewport(), options);
    assert_eq!(stats.rendered_records, 0);
    assert!(display.texts.is_empty());
    assert!(!display.rectangles.is_empty());
    assert!(
        display
            .rectangles
            .iter()
            .all(|rectangle| rectangle.object_id == crate::NO_OBJECT_ID)
    );
    // The tallest column is where two features overlap (bases 120 to 130).
    let tallest = display
        .rectangles
        .iter()
        .max_by(|left, right| left.height.total_cmp(&right.height))
        .unwrap();
    assert!(tallest.x >= 199.0 && tallest.x + tallest.width <= 301.0);
    // A view the window holds draws the features, over the same laid-out interval.
    let narrow = base.with_feature_settings(&settings, 50);
    assert!(!narrow.feature_density_view);
    assert_eq!(
        layout_features(&features, viewport(), narrow)
            .1
            .rendered_records,
        3
    );
}

#[test]
fn a_feature_link_is_its_own_url_or_the_track_template() {
    let settings = rgv_core::FeatureTrackSettings {
        url_template: Some("https://example.org/gene/$$?x=1".to_owned()),
        ..rgv_core::FeatureTrackSettings::default()
    };
    let mut record = stranded_feature("A B/1", 1, 2, Strand::Forward);
    assert_eq!(
        crate::feature_url(&record, &settings).as_deref(),
        Some("https://example.org/gene/A%20B%2F1?x=1")
    );
    assert!(crate::feature_url(&record, &rgv_core::FeatureTrackSettings::default()).is_none());
    record.attributes = vec![("URL".to_owned(), "https://own.example/1".to_owned())];
    assert_eq!(
        crate::feature_url(&record, &settings).as_deref(),
        Some("https://own.example/1")
    );
    // Only web addresses are offered.
    record.attributes = vec![("url".to_owned(), "file:///etc/passwd".to_owned())];
    assert_eq!(
        crate::feature_url(&record, &settings).as_deref(),
        Some("https://example.org/gene/A%20B%2F1?x=1")
    );
}

#[test]
fn fitted_feature_rows_fill_the_lane_and_none_is_left_out() {
    let stack = |count: usize| {
        (0..count)
            .map(|index| stranded_feature(&format!("f{index}"), 120, 180, Strand::Forward))
            .collect::<Vec<_>>()
    };
    // A lane of 126 points has 120 for its rows above the bottom padding.
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 120.0 + FITTED_LANE_BOTTOM_PADDING,
        fit_rows: true,
        ..TrackLayoutOptions::default()
    };
    // Thirty features over one another: thirty rows of four points, every one drawn.
    let features = stack(30);
    let (display, stats) = layout_features(&features, viewport(), options);
    assert_eq!(stats.feature_rows, 30);
    assert_eq!(stats.rendered_records, 30);
    assert_eq!(stats.hidden_records, 0);
    let tops = feature_tops(&display, options, features.len());
    assert!((tops[0] - 0.0).abs() < 0.01);
    assert!((tops[29] - 116.0).abs() < 0.01);
    assert!(
        display
            .rectangles
            .iter()
            .all(|rectangle| rectangle.object_id != crate::NO_OBJECT_ID)
    );
    // Nothing reaches into the padding at the bottom of the lane.
    assert!(
        display
            .rectangles
            .iter()
            .all(|rectangle| rectangle.y >= -0.01 && rectangle.y + rectangle.height <= 120.01)
    );

    // Two rows fill the same lane: sixty points each, with no space left under them.
    let two = stack(2);
    let (display, stats) = layout_features(&two, viewport(), options);
    assert_eq!(stats.feature_rows, 2);
    let tops = feature_tops(&display, options, two.len());
    assert!((tops[1] - tops[0] - 60.0).abs() < 0.01);
    let lowest = display
        .rectangles
        .iter()
        .map(|rectangle| rectangle.y + rectangle.height)
        .fold(0.0_f32, f32::max);
    assert!(lowest > 110.0 && lowest <= 120.01, "{lowest}");
    // Squished, the same rows carry no names.
    assert_eq!(display.texts.len(), 2);
    let squished = options.with_display_mode(FeatureDisplayMode::Squished);
    assert!(
        layout_features(&two, viewport(), squished)
            .0
            .texts
            .is_empty()
    );

    // More rows than points: every feature is still drawn, the rows run together.
    let many = stack(400);
    let (display, stats) = layout_features(&many, viewport(), options);
    assert_eq!(stats.rendered_records, 400);
    assert_eq!(stats.hidden_records, 0);
    assert!(display.rectangles.iter().all(|rectangle| {
        // The thinnest marks keep a height of two points, so the last row's may reach
        // that far past its row, where the lane's own clip cuts them.
        rectangle.height > 0.0 && rectangle.y + rectangle.height <= 122.5
    }));

    // Without fitting, a lane keeps its twelve rows and marks what lies beyond them.
    let fixed = TrackLayoutOptions {
        fit_rows: false,
        ..options
    };
    let (display, stats) = layout_features(&features, viewport(), fixed);
    assert_eq!(stats.rendered_records, 12);
    assert_eq!(stats.hidden_records, 18);
    assert!(
        display
            .rectangles
            .iter()
            .any(|rectangle| rectangle.object_id == crate::NO_OBJECT_ID)
    );
}

#[test]
fn fitted_cohort_rows_fill_the_lane_above_its_bottom_padding() {
    assert!((fitted_row_height(96.0, 8) - 12.0).abs() < 0.01);
    assert!((fitted_row_height(96.0, 3) - 32.0).abs() < 0.01);
    assert!((fitted_row_height(96.0, 960) - 0.1).abs() < 0.001);
    assert!((cohort_row_height(false, 120.0, 24.0, 8, 14.0) - 14.0).abs() < 0.01);
    // 120 less the 24 of the header and the bottom padding, among eight samples.
    assert!(
        (cohort_row_height(true, 120.0, 24.0, 8, 14.0) - (96.0 - FITTED_LANE_BOTTOM_PADDING) / 8.0)
            .abs()
            < 0.01
    );

    // Four samples in a lane with 40 points for them: all four are drawn, ten points each,
    // and the last ends where the padding begins.
    let query = cohort_copy_number();
    let settings = CopyNumberTrackSettings {
        row_height: 20.0,
        show_values: false,
        ..CopyNumberTrackSettings::default()
    };
    let rows_bottom = COPY_NUMBER_HEADER_HEIGHT + 40.0;
    let options = TrackLayoutOptions {
        top: 0.0,
        height: rows_bottom + FITTED_LANE_BOTTOM_PADDING,
        fit_rows: true,
        ..TrackLayoutOptions::default()
    };
    let quiet = QuantitativeTrackSettings {
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let layout = layout_copy_number(
        &query,
        viewport(),
        options,
        &settings,
        &quiet,
        None,
        0.0,
        1_000.0,
    );
    assert_eq!(layout.visible_rows.len(), 4);
    assert!(
        layout
            .visible_rows
            .iter()
            .all(|row| (row.bottom - row.top - 10.0).abs() < 0.01)
    );
    assert!((layout.visible_rows[3].bottom - rows_bottom).abs() < 0.01);
    // A taller lane makes the rows taller than the track's row height setting: they fill it.
    let tall = layout_copy_number(
        &query,
        viewport(),
        TrackLayoutOptions {
            height: COPY_NUMBER_HEADER_HEIGHT + 200.0 + FITTED_LANE_BOTTOM_PADDING,
            ..options
        },
        &settings,
        &quiet,
        None,
        0.0,
        1_000.0,
    );
    assert!((tall.visible_rows[0].bottom - tall.visible_rows[0].top - 50.0).abs() < 0.01);
    // Unfitted, rows keep their set height and run past the lane.
    let unfitted = layout_copy_number(
        &query,
        viewport(),
        TrackLayoutOptions {
            fit_rows: false,
            ..options
        },
        &settings,
        &quiet,
        None,
        0.0,
        1_000.0,
    );
    assert!((unfitted.visible_rows[3].bottom - (COPY_NUMBER_HEADER_HEIGHT + 80.0)).abs() < 0.01);
}

/// A view of ten bases, one pixel wide in all: every record falls under the one window.
fn one_window_viewport() -> Viewport {
    Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 110).unwrap(),
        1.0,
    )
    .unwrap()
}

#[test]
fn quantitative_order_statistics_are_weighted_by_the_bases_each_value_covers() {
    // Ten bases: value 1 on five, 4 on three, -9 on one and 20 on one.
    let records = [
        QuantitativeRecord {
            start: 100,
            end: 105,
            value: 1.0,
        },
        QuantitativeRecord {
            start: 105,
            end: 108,
            value: 4.0,
        },
        QuantitativeRecord {
            start: 108,
            end: 109,
            value: -9.0,
        },
        QuantitativeRecord {
            start: 109,
            end: 110,
            value: 20.0,
        },
    ];
    let value = |function| {
        let (windows, aggregated) = quantitative_windows(&records, one_window_viewport(), function);
        assert!(aggregated);
        assert_eq!(windows.len(), 1);
        windows[0].value.unwrap()
    };
    // In order by value: -9 (1 base), 1 (5), 4 (3), 20 (1).
    assert_eq!(value(QuantitativeWindowFunction::Median), 1.0);
    assert_eq!(value(QuantitativeWindowFunction::Percentile2), -9.0);
    assert_eq!(value(QuantitativeWindowFunction::Percentile10), -9.0);
    assert_eq!(value(QuantitativeWindowFunction::Percentile90), 4.0);
    assert_eq!(value(QuantitativeWindowFunction::Percentile98), 20.0);
    assert_eq!(value(QuantitativeWindowFunction::AbsoluteMaximum), 20.0);
    assert_eq!(value(QuantitativeWindowFunction::Count), 4.0);
    assert_eq!(value(QuantitativeWindowFunction::Minimum), -9.0);

    // The same functions on precomputed summaries say they are approximate; the mean does not.
    let approximate = |function| {
        layout_quantitative_with_context(
            &records,
            one_window_viewport(),
            TrackLayoutOptions::default(),
            &QuantitativeTrackSettings {
                window_function: function,
                ..QuantitativeTrackSettings::default()
            },
            None,
            QuantitativeLayoutContext {
                reference: None,
                summary_reduction_bases: Some(1_000),
            },
        )
        .1
        .approximate
    };
    assert!(approximate(QuantitativeWindowFunction::Median));
    assert!(approximate(QuantitativeWindowFunction::Count));
    assert!(!approximate(QuantitativeWindowFunction::Mean));
    let exact = layout_quantitative(
        &records,
        one_window_viewport(),
        TrackLayoutOptions::default(),
        &QuantitativeTrackSettings {
            window_function: QuantitativeWindowFunction::Median,
            ..QuantitativeTrackSettings::default()
        },
        None,
    );
    assert!(!exact.1.approximate);
}

#[test]
fn quantitative_axis_flips_and_guide_lines_are_drawn_within_the_scale() {
    let records = [QuantitativeRecord {
        start: 100,
        end: 200,
        value: 8.0,
    }];
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 100.0,
        ..TrackLayoutOptions::default()
    };
    let settings = QuantitativeTrackSettings {
        scale_mode: QuantitativeScaleMode::Fixed,
        fixed_minimum: 0.0,
        fixed_maximum: 10.0,
        show_range_labels: true,
        guide_lines: vec![5.0, 50.0],
        ..QuantitativeTrackSettings::default()
    };
    let (upright, _) = layout_quantitative(&records, viewport(), options, &settings, None);
    // The bar runs from value 8 (y 20) down to the baseline at the bottom.
    let bar = upright
        .rectangles
        .iter()
        .find(|rectangle| rectangle.object_id != 0)
        .unwrap();
    assert!((bar.y - 20.0).abs() < 0.01 && (bar.height - 80.0).abs() < 0.01);
    // One guide line, at 5; the one at 50 is off the scale.
    let guides = upright
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id == 0 && (rectangle.y - 50.0).abs() < 0.01)
        .count();
    assert_eq!(guides, 1);
    assert!(
        upright
            .texts
            .iter()
            .any(|text| text.text == "5.00" || text.text == "5")
    );
    assert_eq!(upright.texts.last().unwrap().y, 92.0);

    let flipped_settings = QuantitativeTrackSettings {
        flip_y: true,
        ..settings
    };
    let (flipped, _) = layout_quantitative(&records, viewport(), options, &flipped_settings, None);
    // Flipped, the baseline is at the top and the bar hangs down to y 80.
    let bar = flipped
        .rectangles
        .iter()
        .find(|rectangle| rectangle.object_id != 0)
        .unwrap();
    assert!(bar.y.abs() < 0.01 && (bar.height - 80.0).abs() < 0.01);
    // The range labels swap ends: the minimum is written at the top.
    let top_label = flipped
        .texts
        .iter()
        .find(|text| (text.y - 8.0).abs() < 0.01)
        .unwrap();
    let bottom_label = upright
        .texts
        .iter()
        .find(|text| (text.y - 92.0).abs() < 0.01)
        .unwrap();
    assert_eq!(top_label.text, bottom_label.text);
}

#[test]
fn a_three_stop_heatmap_runs_through_the_middle_colour_at_the_baseline() {
    let records = [
        QuantitativeRecord {
            start: 100,
            end: 110,
            value: -10.0,
        },
        QuantitativeRecord {
            start: 110,
            end: 120,
            value: 0.0,
        },
        QuantitativeRecord {
            start: 120,
            end: 130,
            value: 5.0,
        },
        QuantitativeRecord {
            start: 130,
            end: 140,
            value: 10.0,
        },
    ];
    let settings = QuantitativeTrackSettings {
        display_mode: QuantitativeDisplayMode::Heatmap,
        window_function: QuantitativeWindowFunction::Raw,
        scale_mode: QuantitativeScaleMode::Fixed,
        fixed_minimum: -10.0,
        fixed_maximum: 10.0,
        positive_color: [255, 0, 0, 255],
        negative_color: [0, 0, 255, 255],
        heatmap_mid_color: Some([255, 255, 255, 255]),
        opacity: 1.0,
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let (display, _) = layout_quantitative(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &settings,
        None,
    );
    let colors = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id != 0)
        .map(|rectangle| rectangle.color)
        .collect::<Vec<_>>();
    assert_eq!(colors.len(), 4);
    assert_eq!(colors[0], Rgba::new(0.0, 0.0, 1.0, 1.0));
    assert_eq!(colors[1], Rgba::new(1.0, 1.0, 1.0, 1.0));
    // Half way to the maximum: half way from white to red.
    assert!((colors[2].green - 0.5).abs() < 0.01 && (colors[2].red - 1.0).abs() < 0.01);
    assert_eq!(colors[3], Rgba::new(1.0, 0.0, 0.0, 1.0));
}

#[test]
fn dyn_seq_colours_and_letters_each_base_at_base_resolution_only() {
    let reference = rgv_model::ReferenceSlice {
        interval: GenomicInterval::new(ContigId::new(0), 100, 110).unwrap(),
        bases: b"ACGTacgtNN".to_vec(),
    };
    let records = (100..110)
        .map(|start| QuantitativeRecord {
            start,
            end: start + 1,
            value: 10.0,
        })
        .collect::<Vec<_>>();
    let settings = QuantitativeTrackSettings {
        display_mode: QuantitativeDisplayMode::DynSeq,
        show_range_labels: false,
        ..QuantitativeTrackSettings::default()
    };
    let context = QuantitativeLayoutContext {
        reference: Some(&reference),
        summary_reduction_bases: None,
    };
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 60.0,
        ..TrackLayoutOptions::default()
    };
    // Ten bases over 200 pixels: 20 pixels a base.
    let close = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 110).unwrap(),
        200.0,
    )
    .unwrap();
    let (display, _) =
        layout_quantitative_with_context(&records, close, options, &settings, None, context);
    let letters = display
        .texts
        .iter()
        .map(|text| text.text.as_str())
        .collect::<String>();
    assert_eq!(letters, "ACGTACGTNN");
    let bars = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id != 0)
        .collect::<Vec<_>>();
    // The same base, either case, has one colour; different bases differ.
    assert_eq!(bars[0].color, bars[4].color);
    assert_ne!(bars[0].color, bars[1].color);
    // Zoomed out the bars are plain and unlettered.
    let distant = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 100, 110).unwrap(),
        20.0,
    )
    .unwrap();
    let (far, _) =
        layout_quantitative_with_context(&records, distant, options, &settings, None, context);
    assert!(far.texts.is_empty());
}

fn loop_record(source: (u64, u64), target: (u64, u64), score: f32) -> InteractionRecord {
    let endpoint = |(start, end): (u64, u64)| rgv_model::InteractionEndpoint {
        contig: "chr1".to_owned(),
        start,
        end,
        name: None,
        strand: Strand::Unstranded,
    };
    InteractionRecord {
        source: endpoint(source),
        target: endpoint(target),
        name: None,
        score: Some(score),
        value: None,
        experiment: None,
        color: None,
        directional: false,
    }
}

fn arcs(display: &DisplayList) -> Vec<&RectPrimitive> {
    display
        .rectangles
        .iter()
        .filter(|rectangle| {
            matches!(
                rectangle.shape,
                RectShape::JunctionArcUp | RectShape::JunctionArcDown
            )
        })
        .collect()
}

#[test]
fn interaction_arcs_nest_by_span_hang_downwards_and_thicken() {
    // A long weak loop and a short strong one inside it.
    let records = [
        loop_record((110, 112), (190, 192), 1.0),
        loop_record((140, 142), (160, 162), 10.0),
    ];
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 100.0,
        ..TrackLayoutOptions::default()
    };
    let layout = |settings: &InteractionTrackSettings| {
        layout_interactions(&records, "chr1", viewport(), options, settings).0
    };
    let quiet = InteractionTrackSettings {
        show_labels: false,
        ..InteractionTrackSettings::default()
    };
    // By score, the short strong loop is the taller arc.
    let proportional = layout(&quiet);
    let by_score = arcs(&proportional);
    assert_eq!(by_score.len(), 2);
    assert!(by_score[1].height > by_score[0].height);
    assert!(
        by_score
            .iter()
            .all(|arc| arc.shape == RectShape::JunctionArcUp)
    );

    // Nested, the long loop is taller and the short one sits inside it.
    let nested = layout(&InteractionTrackSettings {
        arc_height: InteractionArcHeight::Nested,
        ..quiet.clone()
    });
    let by_span = arcs(&nested);
    assert!(by_span[0].height > by_span[1].height);
    assert!(by_span[0].x < by_span[1].x);
    assert!(by_span[0].x + by_span[0].width > by_span[1].x + by_span[1].width);

    // Downwards, arcs start at a baseline near the top of the lane.
    let down = layout(&InteractionTrackSettings {
        arc_direction: InteractionArcDirection::Down,
        ..quiet.clone()
    });
    let hanging = arcs(&down);
    assert!(
        hanging
            .iter()
            .all(|arc| arc.shape == RectShape::JunctionArcDown)
    );
    assert!(hanging.iter().all(|arc| (arc.y - 6.0).abs() < 0.01));

    // Thickness three draws each arc three times, a point apart.
    let thick = layout(&InteractionTrackSettings {
        line_thickness: 3,
        ..quiet.clone()
    });
    let lines = arcs(&thick);
    assert_eq!(lines.len(), 6);
    assert!((lines[0].y - lines[1].y - 1.0).abs() < 0.01);

    // Without blocks only arcs are drawn for the records.
    let bare = layout(&InteractionTrackSettings {
        show_blocks: false,
        ..quiet
    });
    assert!(
        bare.rectangles
            .iter()
            .all(|rectangle| rectangle.shape == RectShape::JunctionArcUp)
    );
}

#[test]
fn interactions_are_filtered_by_which_ends_are_in_view_and_take_the_track_colour() {
    // The view is 100 to 200: one loop inside it, one with an end in it, one passing over it.
    let mut own = loop_record((120, 122), (180, 182), 1.0);
    own.color = Some([255, 0, 0, 255]);
    let records = [
        own,
        loop_record((150, 152), (400, 402), 1.0),
        loop_record((10, 12), (400, 402), 1.0),
    ];
    let count = |filter| {
        layout_interactions(
            &records,
            "chr1",
            viewport(),
            TrackLayoutOptions::default(),
            &InteractionTrackSettings {
                endpoint_filter: filter,
                show_labels: false,
                ..InteractionTrackSettings::default()
            },
        )
        .1
        .rendered_records
    };
    assert_eq!(count(InteractionEndpointFilter::All), 3);
    assert_eq!(count(InteractionEndpointFilter::OneEndInView), 2);
    assert_eq!(count(InteractionEndpointFilter::BothEndsInView), 1);

    let (display, _) = layout_interactions(
        &records,
        "chr1",
        viewport(),
        TrackLayoutOptions::default(),
        &InteractionTrackSettings {
            color: Some([0, 0, 255]),
            opacity: 0.5,
            show_labels: false,
            ..InteractionTrackSettings::default()
        },
    );
    let drawn = arcs(&display);
    // The record with its own colour keeps it; the others take the track's. Both are
    // drawn at the track's opacity.
    assert!(drawn[0].color.red > 0.99 && drawn[0].color.blue < 0.01);
    assert!(drawn[1].color.blue > 0.99 && drawn[1].color.red < 0.01);
    assert!((drawn[0].color.alpha - 0.5).abs() < 0.01);
    assert!(drawn[1].color.alpha < 0.5);
}

/// Four samples over 100 to 200: two gained, one lost, one neutral, on a log-ratio scale.
fn cohort_copy_number() -> CopyNumberQuery {
    CopyNumberQuery {
        samples: ["S1", "S2", "S3", "S4"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        segments: [0.8_f32, 0.5, -0.9, 0.02]
            .into_iter()
            .enumerate()
            .map(|(sample_index, value)| rgv_model::CopyNumberSegment {
                sample_index,
                start: 100,
                end: 200,
                marker_count: None,
                value,
            })
            .collect(),
        sample_sort_values: vec![None; 4],
        inferred_value_semantics: CopyNumberValueSemantics::LogRatio,
        provenance: rgv_model::CopyNumberQueryProvenance::default(),
    }
}

fn cohort_table() -> rgv_core::SampleMetadataTable {
    rgv_core::SampleMetadataTable::from_tsv(
        "sample\ttissue\tage\nS1\tliver\t60\nS2\tbrain\t9\nS3\tliver\t35\nS4\tbrain\t50\n",
    )
    .unwrap()
}

fn cohort_mutation(sample_index: usize, classification: &str) -> rgv_model::MutationRecord {
    rgv_model::MutationRecord {
        sample_index,
        start: 150,
        end: 151,
        source_start: 151,
        source_end: 151,
        insertion_boundary: false,
        gene: "TP53".to_owned(),
        classification: classification.to_owned(),
        variant_type: "SNP".to_owned(),
        reference: "C".to_owned(),
        tumor_allele_one: "C".to_owned(),
        tumor_allele_two: "T".to_owned(),
        annotations: Vec::new(),
        annotation_values_omitted: 0,
    }
}

#[test]
fn copy_number_rows_follow_the_sample_table_and_the_frequency_band_counts_drawn_samples() {
    let query = cohort_copy_number();
    let table = cohort_table();
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 400.0,
        ..TrackLayoutOptions::default()
    };
    let layout = |settings: &CopyNumberTrackSettings| {
        layout_copy_number_with_context(
            &query,
            viewport(),
            options,
            settings,
            &QuantitativeTrackSettings::default(),
            None,
            0.0,
            400.0,
            CopyNumberLayoutContext {
                sample_metadata: Some(&table),
                mutations: None,
            },
        )
    };
    // Grouped by tissue and sorted by age within it: brain (S2, S4), then liver (S3, S1).
    let grouped = CopyNumberTrackSettings {
        row_height: 10.0,
        cohort: rgv_core::CohortSampleSettings {
            sort_columns: vec!["age".to_owned()],
            group_column: Some("tissue".to_owned()),
            ..rgv_core::CohortSampleSettings::default()
        },
        ..CopyNumberTrackSettings::default()
    };
    let drawn = layout(&grouped);
    assert_eq!(drawn.sample_order, [1, 3, 2, 0]);
    assert_eq!(
        drawn
            .visible_rows
            .iter()
            .map(|row| row.sample_index)
            .collect::<Vec<_>>(),
        [1, 3, 2, 0]
    );
    // One separator, above the first liver row (row 2).
    let rows_top = copy_number_rows_offset(&grouped);
    assert!(drawn.display_list.rectangles.iter().any(|rectangle| {
        rectangle.object_id == 0
            && rectangle.height == 1.0
            && (rectangle.y - (rows_top + 20.0 - 0.5)).abs() < 0.01
    }));

    // Filtered to liver, with the frequency band: of two samples, one gained and one lost.
    let filtered = CopyNumberTrackSettings {
        frequency_summary: true,
        cohort: rgv_core::CohortSampleSettings {
            filters: vec![rgv_core::VariantSampleAttributeFilter {
                column: "tissue".to_owned(),
                value: "liver".to_owned(),
                operator: rgv_core::VariantSampleAttributeOperator::Equals,
            }],
            ..rgv_core::CohortSampleSettings::default()
        },
        ..grouped.clone()
    };
    let drawn = layout(&filtered);
    assert_eq!(drawn.sample_order, [0, 2]);
    assert_eq!(
        copy_number_rows_offset(&filtered),
        COPY_NUMBER_HEADER_HEIGHT + COPY_NUMBER_FREQUENCY_BAND_HEIGHT
    );
    let middle = COPY_NUMBER_HEADER_HEIGHT + COPY_NUMBER_FREQUENCY_BAND_HEIGHT * 0.5;
    let half = COPY_NUMBER_FREQUENCY_BAND_HEIGHT * 0.5 - 2.0;
    let band = drawn
        .display_list
        .rectangles
        .iter()
        .filter(|rectangle| {
            rectangle.object_id == 0
                && rectangle.height > 1.5
                && rectangle.y + rectangle.height <= middle + half + 0.01
        })
        .collect::<Vec<_>>();
    // One bar up and one down, each half the band's reach: one sample of two.
    assert_eq!(band.len(), 2);
    assert!(
        band.iter()
            .all(|bar| (bar.height - half * 0.5).abs() < 0.01)
    );
    assert!(
        band.iter()
            .any(|bar| (bar.y + bar.height - middle).abs() < 0.01)
    );
    assert!(band.iter().any(|bar| (bar.y - middle).abs() < 0.01));

    // A neutral sample (0.02) is neither amplified nor deleted at the 0.1 thresholds, so
    // among all four samples two are amplified and one deleted.
    let all = layout(&CopyNumberTrackSettings {
        frequency_summary: true,
        row_height: 10.0,
        ..CopyNumberTrackSettings::default()
    });
    let heights = all
        .display_list
        .rectangles
        .iter()
        .filter(|rectangle| {
            rectangle.object_id == 0
                && rectangle.height > 1.5
                && rectangle.y + rectangle.height <= middle + half + 0.01
        })
        .map(|bar| bar.height)
        .collect::<Vec<_>>();
    assert!(
        heights
            .iter()
            .any(|height| (height - half * 0.5).abs() < 0.01)
    );
    assert!(
        heights
            .iter()
            .any(|height| (height - half * 0.25).abs() < 0.01)
    );
}

#[test]
fn copy_number_rows_draw_as_bars_points_or_lines_and_carry_overlaid_mutations() {
    let query = cohort_copy_number();
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 400.0,
        ..TrackLayoutOptions::default()
    };
    let cells = |mode| {
        let settings = CopyNumberTrackSettings {
            display_mode: mode,
            row_height: 22.0,
            show_values: false,
            ..CopyNumberTrackSettings::default()
        };
        layout_copy_number(
            &query,
            viewport(),
            options,
            &settings,
            &QuantitativeTrackSettings {
                show_range_labels: false,
                ..QuantitativeTrackSettings::default()
            },
            None,
            0.0,
            400.0,
        )
        .display_list
        .rectangles
        .into_iter()
        .filter(|rectangle| rectangle.object_id != 0)
        .collect::<Vec<_>>()
    };
    let heat = cells(rgv_core::CopyNumberDisplayMode::Heatmap);
    assert!(heat.iter().all(|cell| (cell.height - 20.0).abs() < 0.01));
    // Bars start at the neutral value: the gained sample's bar is above the lost one's.
    let bars = cells(rgv_core::CopyNumberDisplayMode::Bar);
    assert_eq!(bars.len(), 4);
    assert!(bars[0].height > bars[1].height);
    let row = |index: usize| COPY_NUMBER_HEADER_HEIGHT + index as f32 * 22.0;
    assert!(bars[0].y - row(0) < bars[2].y - row(2));
    let points = cells(rgv_core::CopyNumberDisplayMode::Points);
    assert!(
        points
            .iter()
            .all(|point| point.width <= 4.0 && point.height <= 4.0)
    );
    let lines = cells(rgv_core::CopyNumberDisplayMode::Line);
    assert!(lines.iter().all(|line| (line.height - 1.5).abs() < 0.01));

    // Mutations of another track are marked on the rows of the samples they share by name.
    let mutations = rgv_model::MutationQuery {
        headers: Vec::new(),
        samples: vec!["S3".to_owned(), "elsewhere".to_owned()],
        records: vec![
            cohort_mutation(0, "Missense_Mutation"),
            cohort_mutation(1, "Missense_Mutation"),
        ],
        provenance: rgv_model::MutationQueryProvenance::default(),
    };
    let mutation_settings = MutationTrackSettings {
        class_colors: [("missense_mutation".to_owned(), [255, 0, 255])]
            .into_iter()
            .collect(),
        ..MutationTrackSettings::default()
    };
    let settings = CopyNumberTrackSettings {
        row_height: 22.0,
        show_values: false,
        ..CopyNumberTrackSettings::default()
    };
    let overlaid = layout_copy_number_with_context(
        &query,
        viewport(),
        options,
        &settings,
        &QuantitativeTrackSettings::default(),
        None,
        0.0,
        400.0,
        CopyNumberLayoutContext {
            sample_metadata: None,
            mutations: Some((&mutations, &mutation_settings)),
        },
    );
    let marks = overlaid
        .display_list
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.color == Rgba::new(1.0, 0.0, 1.0, 1.0))
        .collect::<Vec<_>>();
    // One mark, on S3's row (the third), in the colour the mutation track gives the class.
    assert_eq!(marks.len(), 1);
    assert!(marks[0].y > row(2) && marks[0].y < row(3));
}

#[test]
fn mutation_rows_follow_the_sample_table_and_classes_take_their_set_colours() {
    let query = rgv_model::MutationQuery {
        headers: Vec::new(),
        samples: ["S1", "S2", "S3", "S4"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        records: vec![
            cohort_mutation(0, "Missense_Mutation"),
            cohort_mutation(1, "Silent"),
            cohort_mutation(3, "Silent"),
        ],
        provenance: rgv_model::MutationQueryProvenance::default(),
    };
    let table = cohort_table();
    let settings = MutationTrackSettings {
        row_height: 20.0,
        show_gene_labels: false,
        cohort: rgv_core::CohortSampleSettings {
            sort_columns: vec!["age".to_owned()],
            filters: vec![rgv_core::VariantSampleAttributeFilter {
                column: "tissue".to_owned(),
                value: "brain".to_owned(),
                operator: rgv_core::VariantSampleAttributeOperator::Equals,
            }],
            ..rgv_core::CohortSampleSettings::default()
        },
        class_colors: [("SILENT".to_owned(), [10, 200, 30])].into_iter().collect(),
        ..MutationTrackSettings::default()
    };
    let options = TrackLayoutOptions {
        top: 0.0,
        height: 300.0,
        ..TrackLayoutOptions::default()
    };
    let layout = layout_mutations_with_samples(
        &query,
        viewport(),
        options,
        &settings,
        0.0,
        300.0,
        Some(&table),
    );
    // Only the brain samples, youngest first: S2 then S4. S1's mutation is not drawn.
    assert_eq!(
        layout
            .visible_rows
            .iter()
            .map(|row| row.sample_index)
            .collect::<Vec<_>>(),
        [1, 3]
    );
    let drawn = |record: usize| {
        let id = crate::offset_object_id(options.object_id_base, record);
        layout
            .display_list
            .rectangles
            .iter()
            .find(|rectangle| rectangle.object_id == id)
    };
    assert!(drawn(0).is_none());
    let (first, second) = (drawn(1).unwrap(), drawn(2).unwrap());
    assert!((second.y - first.y - 20.0).abs() < 0.01);
    assert_eq!(
        first.color,
        Rgba::new(10.0 / 255.0, 200.0 / 255.0, 30.0 / 255.0, 1.0)
    );
    // Without the table the file's own rows are drawn.
    let plain = layout_mutations(&query, viewport(), options, &settings, 0.0, 300.0);
    assert_eq!(plain.visible_rows.len(), 4);
}

#[test]
fn a_gwas_scale_follows_the_data_points_grow_with_significance_and_the_axis_can_be_hidden() {
    let record = |position: u64, score: f32| GwasRecord {
        contig: "chr1".to_owned(),
        position,
        identifier: format!("rs{position}"),
        p_value: 10.0_f64.powf(-f64::from(score)),
        minus_log10_p: score,
        fields: Vec::new(),
    };
    let records = [record(120, 2.0), record(150, 7.3), record(180, 0.0)];
    let automatic = GwasTrackSettings {
        point_size: 2.0,
        ..GwasTrackSettings::default()
    };
    // New tracks scale to the data: the top is the largest score rounded up.
    assert!(automatic.automatic_maximum);
    assert_eq!(gwas_display_maximum(&records, &automatic), 8.0);
    let (display, stats) = layout_gwas(
        &records,
        viewport(),
        TrackLayoutOptions::default(),
        &automatic,
    );
    assert_eq!(stats.quantitative_maximum, Some(8.0));
    assert_eq!(display.texts[0].text, "8.0");
    // A fixed maximum is used as it is.
    let fixed = GwasTrackSettings {
        automatic_maximum: false,
        maximum_score: 25.0,
        ..automatic.clone()
    };
    assert_eq!(gwas_display_maximum(&records, &fixed), 25.0);

    // Scaled by value, a point grows from the point size to the largest size at the top.
    let scaled = GwasTrackSettings {
        scale_points_by_value: true,
        maximum_point_size: 10.0,
        ..automatic.clone()
    };
    assert_eq!(gwas_point_size(0.0, 8.0, &scaled), 2.0);
    assert_eq!(gwas_point_size(8.0, 8.0, &scaled), 10.0);
    assert_eq!(gwas_point_size(4.0, 8.0, &scaled), 6.0);
    assert_eq!(gwas_point_size(f32::INFINITY, 8.0, &scaled), 10.0);
    assert_eq!(gwas_point_size(8.0, 8.0, &automatic), 2.0);
    let (display, _) = layout_gwas(&records, viewport(), TrackLayoutOptions::default(), &scaled);
    let sizes = display
        .rectangles
        .iter()
        .filter(|rectangle| rectangle.object_id != 0)
        .map(|rectangle| rectangle.width)
        .collect::<Vec<_>>();
    assert!(sizes[1] > sizes[0] && sizes[0] > sizes[2]);

    // Without the axis there is no axis line and no scale label.
    let bare = GwasTrackSettings {
        show_axis: false,
        ..automatic
    };
    let (display, _) = layout_gwas(&records, viewport(), TrackLayoutOptions::default(), &bare);
    assert!(display.texts.is_empty());
    assert_eq!(display.rectangles.len(), 3);
}

#[test]
fn every_value_reaches_a_window_when_windows_are_not_whole_bases() {
    // One value per base, with a spike every 97 bases.
    let records = (900_u64..2300)
        .map(|base| QuantitativeRecord {
            start: base,
            end: base + 1,
            value: 10.0 + if base % 97 == 0 { 25.0 } else { 0.0 },
        })
        .collect::<Vec<_>>();
    // 842 bases over 750, 600 and 421 pixels: windows of 1.12, 1.4 and exactly 2 bases.
    for width in [750.0, 600.0, 421.0, 842.0] {
        let viewport = Viewport::new(
            GenomicInterval::new(ContigId::new(0), 983, 1825).unwrap(),
            width,
        )
        .unwrap();
        for function in [
            QuantitativeWindowFunction::Mean,
            QuantitativeWindowFunction::Maximum,
            QuantitativeWindowFunction::Count,
        ] {
            let (windows, _) = quantitative_windows(&records, viewport, function);
            // Every window lies over data, so every window has a value.
            assert!(
                windows.iter().all(|window| window.value.is_some()),
                "{width} {function:?}"
            );
        }
        // The maximum finds every spike in view; the count adds up to the bases in view.
        let (windows, _) =
            quantitative_windows(&records, viewport, QuantitativeWindowFunction::Maximum);
        let spikes = windows
            .iter()
            .filter(|window| window.value == Some(35.0))
            .count();
        assert_eq!(
            spikes,
            (983_u64..1825).filter(|base| base % 97 == 0).count()
        );
        let (windows, _) =
            quantitative_windows(&records, viewport, QuantitativeWindowFunction::Count);
        let counted = windows
            .iter()
            .filter_map(|window| window.value)
            .sum::<f32>();
        assert!((counted - 842.0).abs() < 0.5, "{width} {counted}");
        // The window over a base is the one plotted there.
        let (start, end, value) = quantitative_window_at(
            &records,
            viewport,
            QuantitativeWindowFunction::Maximum,
            1067,
        )
        .unwrap();
        assert!(start <= 1067 && 1067 < end);
        assert_eq!(value, 35.0);
    }
}

#[test]
fn the_frequency_at_a_position_counts_the_drawn_samples_either_way() {
    // Values 0.8, 0.5, -0.9 and 0.02 over 100 to 200.
    let query = cohort_copy_number();
    let settings = CopyNumberTrackSettings::default();
    assert_eq!(copy_number_baseline(&query, &settings), 0.0);
    assert_eq!(
        copy_number_frequency_at(&query, &settings, None, 150),
        (2, 1, 4)
    );
    assert_eq!(
        copy_number_frequency_at(&query, &settings, None, 250),
        (0, 0, 4)
    );
    // A higher bar for amplification leaves one sample over it.
    let strict = CopyNumberTrackSettings {
        amplification_threshold: 0.6,
        ..settings.clone()
    };
    assert_eq!(
        copy_number_frequency_at(&query, &strict, None, 150),
        (1, 1, 4)
    );
    // Filtered to the liver samples (S1 at 0.8, S3 at -0.9): one each of two.
    let liver = CopyNumberTrackSettings {
        cohort: rgv_core::CohortSampleSettings {
            filters: vec![rgv_core::VariantSampleAttributeFilter {
                column: "tissue".to_owned(),
                value: "liver".to_owned(),
                operator: rgv_core::VariantSampleAttributeOperator::Equals,
            }],
            ..rgv_core::CohortSampleSettings::default()
        },
        ..settings
    };
    assert_eq!(
        copy_number_frequency_at(&query, &liver, Some(&cohort_table()), 150),
        (1, 1, 2)
    );
}

#[test]
fn selecting_a_feature_in_thin_fitted_rows_moves_nothing() {
    let features = (0..12_u64)
        .map(|index| FeatureRecord {
            contig: "chr1".to_owned(),
            start: 100 + index * 10,
            end: 600 + index * 10,
            name: Some(format!("f{index}")),
            feature_type: None,
            score: None,
            strand: Strand::Forward,
            blocks: Vec::new(),
            coding_interval: None,
            peak: None,
            attributes: Vec::new(),
        })
        .collect::<Vec<_>>();
    let viewport = Viewport::new(
        GenomicInterval::new(ContigId::new(0), 0, 1_000).unwrap(),
        1_000.0,
    )
    .unwrap();
    let options = TrackLayoutOptions {
        height: 120.0,
        fit_rows: true,
        ..TrackLayoutOptions::default()
    };
    let (plain, _, _) = layout_feature_lane(&features, viewport, options, None, None, None);
    let (selected, _, labels) = layout_feature_lane(
        &features,
        viewport,
        TrackLayoutOptions {
            selected_record: Some(5),
            ..options
        },
        None,
        None,
        None,
    );
    // Rows ten points tall have no room for a name: none is drawn, and every feature stays
    // in its row.
    assert!(labels.is_empty());
    assert!(selected.texts.is_empty());
    let tops = |display: &DisplayList| {
        let mut tops = display
            .rectangles
            .iter()
            .map(|rectangle| (rectangle.y * 100.0).round() as i64)
            .collect::<Vec<_>>();
        tops.sort_unstable();
        tops.dedup();
        tops
    };
    // The selection adds its own outline and takes nothing away.
    let selected_tops = tops(&selected);
    assert!(tops(&plain).iter().all(|top| selected_tops.contains(top)));
}
