//! Postcard round trips of the types `rgv-serve` sends over the wire (ADR 0010).

use std::{fmt::Debug, num::NonZeroUsize};

use rgv_core::{ContigId, GenomicInterval, OverlappingMatePolicy};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    AlignmentFilter, AlignmentFlags, AlignmentHeaderMetadata, AlignmentReadGroup, AlignmentRecord,
    AlignmentReferenceSequence, AlleleSupport, AuxComparison, AuxField, AuxPredicate, AuxValue,
    BaseModificationStrand, CigarOp, CigarOpKind, CoverageBin, CoverageEligibility,
    CoveragePyramidParameters, CoverageTile, CoverageTileId, ExactDepthRun, FilterValue,
    ImplicitModificationMode, IndividualReadStatus, JunctionEvidence, JunctionProvenance,
    JunctionSummary, ModificationBin, ModificationCode, ModificationProvenance, ModificationSeries,
    ModificationSeriesKey, ModificationSummary, PairSummary, PileupBin, PileupProvenance,
    PileupSummary, QualityWeightedAlleleSupport, QueryDetail, QueryOptions, QueryStats,
    ReferenceSlice, SequenceData, TemplateLengthBounds, UltimaTagOrientation,
};

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) -> T {
    let bytes = postcard::to_stdvec(value).expect("encodes");
    let decoded: T = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(&decoded, value);
    decoded
}

fn record() -> AlignmentRecord {
    AlignmentRecord {
        contig: ContigId::new(2),
        start: 10,
        end: 24,
        flags: AlignmentFlags::from_bits(0x63),
        mapping_quality: Some(60),
        mate_contig: Some(ContigId::new(2)),
        mate_start: Some(42),
        template_length: -32,
        read_name: b"read-1".to_vec(),
        cigar: vec![
            CigarOp {
                kind: CigarOpKind::SoftClip,
                len: 2,
            },
            CigarOp {
                kind: CigarOpKind::Match,
                len: 6,
            },
            CigarOp {
                kind: CigarOpKind::ReferenceSkip,
                len: 4,
            },
            CigarOp {
                kind: CigarOpKind::SequenceMismatch,
                len: 4,
            },
        ],
        sequence: SequenceData::Present {
            bases: b"NNACGTACGTAA".to_vec(),
            qualities: Some(vec![30; 12]),
        },
        auxiliary_fields: vec![
            AuxField {
                tag: *b"RG",
                value: AuxValue::String("sample-a".to_owned()),
            },
            AuxField {
                tag: *b"NM",
                value: AuxValue::Unsigned(3),
            },
            AuxField {
                tag: *b"XS",
                value: AuxValue::Character(b'+'),
            },
            AuxField {
                tag: *b"AS",
                value: AuxValue::Signed(-7),
            },
            AuxField {
                tag: *b"de",
                value: AuxValue::Float(0.25),
            },
            AuxField {
                tag: *b"XD",
                value: AuxValue::Double(-1.5e300),
            },
            AuxField {
                tag: *b"XH",
                value: AuxValue::HexByteArray("1AE301".to_owned()),
            },
            AuxField {
                tag: *b"ML",
                value: AuxValue::UnsignedArray(vec![1, 127, 255]),
            },
            AuxField {
                tag: *b"XB",
                value: AuxValue::SignedArray(vec![-3, 0, i64::MAX]),
            },
            AuxField {
                tag: *b"fx",
                value: AuxValue::FloatArray(vec![0.5, f32::MIN_POSITIVE]),
            },
        ],
    }
}

#[test]
fn alignment_records_round_trip_with_sequence_qualities_and_aux_values() {
    let full = record();
    round_trip(&full);
    for sequence in [
        SequenceData::NotLoaded,
        SequenceData::Missing,
        SequenceData::Present {
            bases: b"ACGT".to_vec(),
            qualities: None,
        },
    ] {
        round_trip(&AlignmentRecord {
            sequence,
            mapping_quality: None,
            mate_contig: None,
            mate_start: None,
            ..full.clone()
        });
    }
}

#[test]
fn byte_fields_encode_as_byte_strings() {
    // Bases go out as a length prefix followed by the raw bytes, one byte per base.
    let slice = ReferenceSlice {
        interval: GenomicInterval::new(ContigId::new(0), 100, 104).unwrap(),
        bases: b"ACGT".to_vec(),
    };
    let bytes = postcard::to_stdvec(&slice).unwrap();
    assert!(bytes.ends_with(&[4, b'A', b'C', b'G', b'T']));
    round_trip(&slice);
}

#[test]
fn query_options_round_trip_with_a_filter() {
    let options = QueryOptions {
        detail: QueryDetail::Sequence,
        retained_auxiliary_tags: vec![*b"HP", *b"RG"],
        layout_requires_sequence: true,
        max_records: NonZeroUsize::new(12_345).unwrap(),
        coverage_bins: NonZeroUsize::new(777).unwrap(),
        collect_alleles: true,
        collect_modifications: true,
        overlapping_mate_policy: OverlappingMatePolicy::CountBoth,
        minimum_base_quality: 13,
        minimum_junction_flank: 8,
        include_secondary: true,
        include_reference: true,
        filter: AlignmentFilter {
            minimum_mapping_quality: Some(20),
            required_flags: 0x1,
            excluded_flags: 0x400 | 0x200,
            auxiliary: vec![
                AuxPredicate {
                    tag: *b"HP",
                    comparison: AuxComparison::Equal,
                    value: Some(FilterValue::Integer(2)),
                },
                AuxPredicate {
                    tag: *b"de",
                    comparison: AuxComparison::LessOrEqual,
                    value: Some(FilterValue::Float(0.05)),
                },
                AuxPredicate {
                    tag: *b"RG",
                    comparison: AuxComparison::NotEqual,
                    value: Some(FilterValue::String("tumour".to_owned())),
                },
                AuxPredicate {
                    tag: *b"SA",
                    comparison: AuxComparison::Exists,
                    value: None,
                },
            ],
        },
        ..QueryOptions::default()
    };
    let decoded = round_trip(&options);
    assert_eq!(decoded.fingerprint(), options.fingerprint());
    round_trip(&CoverageEligibility::from_query_options(&options));
}

#[test]
fn query_stats_and_header_metadata_round_trip() {
    round_trip(&QueryStats {
        records_seen: 10,
        records_filtered_user: 3,
        records_eligible: 7,
        complete_read_limit: 5,
        individual_reads: IndividualReadStatus::TooDense { limit: 5 },
        truncated: true,
        ..QueryStats::default()
    });
    round_trip(&AlignmentHeaderMetadata {
        read_groups: vec![AlignmentReadGroup {
            id: b"rg\xff1".to_vec(),
            platform: Some("ULTIMA".to_owned()),
            maximum_homopolymer_length: Some(12),
            ultima_tag_orientation: Some(UltimaTagOrientation::Synthesis),
        }],
        read_groups_omitted: 1,
        reference_sequences: vec![AlignmentReferenceSequence {
            name: "chr1".to_owned(),
            length: 248_956_422,
            md5: Some("6aef897c3d6ff0c78aff06ac189178dd".to_owned()),
            uri: None,
        }],
        reference_sequences_omitted: 0,
    });
}

#[test]
fn pileup_summaries_round_trip_with_bins_and_modifications() {
    let alleles = AlleleSupport {
        a: 4,
        c: 1,
        g: 0,
        t: 9,
        n: 1,
        deletion: 2,
        insertion: 3,
    };
    let bin = PileupBin {
        depth: 17,
        forward_depth: 9,
        reverse_depth: 8,
        alleles,
        forward_alleles: alleles,
        bisulfite_reverse_alleles: alleles,
        quality_weighted: QualityWeightedAlleleSupport {
            a: 4_000_000,
            c: 900_000,
            g: 0,
            t: 8_500_000,
            n: 1,
        },
        base_quality_sum: 510,
        base_quality_observations: 17,
        missing_base_quality_observations: 1,
        mapping_quality_sum: 1_020,
        mapping_quality_observations: 17,
        ..PileupBin::default()
    };
    let key = |code, strand| ModificationSeriesKey {
        canonical_base: b'C',
        code,
        modification_strand: strand,
        implicit_mode: ImplicitModificationMode::Unknown,
        haplotype: Some(1),
    };
    let summary = PileupSummary {
        bins: vec![bin, PileupBin::default(), bin],
        minimum_base_quality: 10,
        provenance: PileupProvenance {
            eligible_records: 20,
            rendered_records: 17,
            all_eligible_records: true,
            allele_observations_available: true,
            overlapping_mate_policy: OverlappingMatePolicy::CountOnce,
            overlap_collapse_complete: true,
            collapsed_mate_bases: 44,
            exact_depth_complete: false,
            depth_segments_omitted: 2,
        },
        modifications: ModificationSummary {
            bin_count: 3,
            series: vec![
                ModificationSeries {
                    key: key(
                        ModificationCode::Letter(b'm'),
                        BaseModificationStrand::Forward,
                    ),
                    bins: vec![
                        ModificationBin {
                            modified_calls: 3,
                            canonical_observations: 5,
                            forward_modified_calls: 3,
                            probability_sum: 600,
                            probability_observations: 5,
                            ..ModificationBin::default()
                        };
                        3
                    ],
                },
                ModificationSeries {
                    key: key(
                        ModificationCode::Chebi(76_792),
                        BaseModificationStrand::Reverse,
                    ),
                    bins: vec![ModificationBin::default(); 3],
                },
            ],
            provenance: ModificationProvenance {
                eligible_records: 20,
                records_with_modification_tags: 12,
                decoded_calls: 30,
                malformed_records: 1,
                unavailable_records: 0,
                dropped_series: 0,
                all_eligible_records: true,
            },
        },
    };
    round_trip(&summary);
}

#[test]
fn junction_and_pair_summaries_round_trip() {
    round_trip(&JunctionSummary {
        junctions: vec![
            JunctionEvidence {
                start: 1_000,
                end: 2_500,
                depth: 12,
                minimum_left_flank: 8,
                maximum_right_flank: 70,
                positive_depth: 11,
                tagged_positive_depth: 11,
                invalid_strand_depth: 1,
                first_of_pair_forward_depth: 6,
                ..JunctionEvidence::default()
            },
            JunctionEvidence {
                start: 3_000,
                end: 3_100,
                depth: 1,
                unknown_depth: 1,
                ..JunctionEvidence::default()
            },
        ],
        provenance: JunctionProvenance {
            eligible_records: 40,
            spliced_records: 13,
            minimum_flank: 8,
            normalization_mapped_records: Some(1_000_000),
            all_eligible_records: true,
            ..JunctionProvenance::default()
        },
    });
    round_trip(&PairSummary {
        eligible_proper_templates: 300,
        sampled_templates: 256,
        median_template_length: Some(412),
        inferred_bounds: Some(TemplateLengthBounds {
            minimum: Some(100),
            maximum: None,
        }),
        all_eligible_records: false,
    });
}

#[test]
fn coverage_tiles_round_trip() {
    let parameters = CoveragePyramidParameters::DEFAULT;
    round_trip(&parameters);
    let id = CoverageTileId::new(ContigId::new(0), 0, 0);
    let runs = [
        ExactDepthRun {
            start: 5,
            end: 40,
            depth: 3,
            forward_depth: 2,
            reverse_depth: 1,
            mapping_quality_sum: 180,
            mapping_quality_observations: 3,
        },
        ExactDepthRun {
            start: 60,
            end: 70,
            depth: 9,
            forward_depth: 9,
            reverse_depth: 0,
            mapping_quality_sum: 540,
            mapping_quality_observations: 9,
        },
    ];
    let tile = CoverageTile::from_depth_runs(id, parameters, 100, &runs).unwrap();
    assert!(tile.bins().iter().any(|bin| bin.maximum_depth == 9));
    round_trip(&tile);
}

/// The wire layout of [`CoveragePyramidParameters`], without its validation.
#[derive(Serialize)]
struct RawParameters {
    base_bin_bases: u32,
    level_factor: u32,
    tile_bins: u32,
}

/// The wire layout of [`CoverageTile`], without its validation.
#[derive(Serialize)]
struct RawTile {
    id: CoverageTileId,
    parameters: RawParameters,
    contig_length: u64,
    bins: Vec<CoverageBin>,
}

#[test]
fn invalid_coverage_pyramid_parameters_are_rejected_on_decode() {
    let valid = RawParameters {
        base_bin_bases: 16,
        level_factor: 4,
        tile_bins: 1_024,
    };
    let bytes = postcard::to_stdvec(&valid).unwrap();
    assert_eq!(
        postcard::from_bytes::<CoveragePyramidParameters>(&bytes).unwrap(),
        CoveragePyramidParameters::DEFAULT
    );
    for invalid in [
        RawParameters {
            base_bin_bases: 0,
            ..valid
        },
        RawParameters {
            level_factor: 1,
            ..valid
        },
        RawParameters {
            tile_bins: 1_023,
            ..valid
        },
    ] {
        let bytes = postcard::to_stdvec(&invalid).unwrap();
        assert!(postcard::from_bytes::<CoveragePyramidParameters>(&bytes).is_err());
    }
}

#[test]
fn invalid_coverage_tiles_are_rejected_on_decode() {
    let id = CoverageTileId::new(ContigId::new(0), 0, 0);
    // 100 bases in 16-base bins: seven bins, the last covering four bases.
    let raw = |bins: Vec<CoverageBin>| RawTile {
        id,
        parameters: RawParameters {
            base_bin_bases: 16,
            level_factor: 4,
            tile_bins: 1_024,
        },
        contig_length: 100,
        bins,
    };
    let constant = CoverageBin {
        depth_sum: 32,
        minimum_depth: 2,
        maximum_depth: 2,
    };
    let mut bins = vec![constant; 6];
    bins.push(CoverageBin {
        depth_sum: 8,
        minimum_depth: 2,
        maximum_depth: 2,
    });
    let bytes = postcard::to_stdvec(&raw(bins.clone())).unwrap();
    let decoded: CoverageTile = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(decoded.bins(), bins.as_slice());

    let mut short = bins.clone();
    short.pop();
    let mut inconsistent = bins.clone();
    inconsistent[0].minimum_depth = 3;
    let mut overfull = bins.clone();
    overfull[1].depth_sum = 33;
    let mut outside = raw(bins);
    outside.id = CoverageTileId::new(ContigId::new(0), 0, 1);
    for invalid in [raw(short), raw(inconsistent), raw(overfull), outside] {
        let bytes = postcard::to_stdvec(&invalid).unwrap();
        assert!(postcard::from_bytes::<CoverageTile>(&bytes).is_err());
    }
}

#[test]
fn alignment_batches_travel_as_their_logical_records() {
    use crate::{AlignmentBatch, AlignmentSourcePosition, alignment::FilteredRecordReason};

    let mut batch = AlignmentBatch::default();
    for index in 0..5_u64 {
        let mut read = record();
        read.start += index * 3;
        read.end += index * 3;
        read.read_name = format!("read-{index}").into_bytes();
        if index == 2 {
            read.sequence = SequenceData::NotLoaded;
        }
        batch
            .push_with_source_position(
                &read,
                AlignmentSourcePosition::bam_virtual_offset(index << 16),
            )
            .unwrap();
    }
    batch.push_filtered_record(5, 9, FilteredRecordReason::Secondary);
    batch.push_filtered_record(
        7,
        8,
        FilteredRecordReason::User {
            duplicate: true,
            qc_failed: false,
        },
    );
    batch.mark_filtered_record_spans_incomplete();

    let decoded = round_trip(&batch);
    assert!(decoded.validate());
    assert!(!decoded.filtered_record_spans_complete());
    for index in 0..batch.len() {
        assert_eq!(decoded.source_position(index), batch.source_position(index));
        assert_eq!(decoded.stable_id(index), batch.stable_id(index));
    }

    // A projection carries only its own records, not the storage it shares.
    let projection = batch.project(&[1, 3]).unwrap();
    let bytes = postcard::to_stdvec(&projection).unwrap();
    let decoded: AlignmentBatch = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, projection);
    assert_eq!(decoded.len(), 2);
    assert!(!decoded.is_projection());
    assert_eq!(decoded.read_name(1), Some(&b"read-3"[..]));
    assert!(bytes.len() < postcard::to_stdvec(&batch).unwrap().len());
}
