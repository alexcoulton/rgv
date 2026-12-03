use crate::inspection::document::{
    InspectorAction, InspectorActionId, InspectorBadge, InspectorDocument, InspectorEndpoint,
    InspectorField, InspectorLocation, InspectorNotice, InspectorProvenance, InspectorSection,
    InspectorTone, InspectorValue,
};
use crate::inspection::model::{
    CopyNumberInspectorSnapshot, FeatureInspectorSnapshot, GwasInspectorSnapshot,
    InteractionInspectorSnapshot, MutationInspectorSnapshot, QuantitativeInspectorSnapshot,
};
use crate::inspection::read::{
    MAX_FEATURE_INSPECTOR_ATTRIBUTES, MAX_FEATURE_INSPECTOR_BLOCKS,
    MAX_FEATURE_INSPECTOR_VALUE_BYTES, inspector_fields_text,
};
use crate::ui::track_settings::{
    effective_copy_number_semantics_for_settings, quantitative_arithmetic_value,
};
use rgv_core::{
    CopyNumberSortMode, CopyNumberValueMode, GwasColorMode, InteractionDisplayMode,
    QuantitativeArithmetic, QuantitativeScaleMode, QuantitativeScaleTransform,
};
use rgv_layout::copy_number_sample_order;
use std::fmt::Write as _;

fn feature_attribute<'a>(record: &'a rgv_hts::FeatureRecord, keys: &[&str]) -> Option<&'a str> {
    record
        .attributes
        .iter()
        .find(|(key, _)| keys.iter().any(|candidate| key == candidate))
        .map(|(_, value)| value.as_str())
}

fn feature_attribute_values(record: &rgv_hts::FeatureRecord, key: &str) -> Vec<String> {
    record
        .attributes
        .iter()
        .filter(|(candidate, _)| candidate == key)
        .map(|(_, value)| value.clone())
        .collect()
}

/// A record's attributes as its source wrote them: without the representative-transcript
/// choice the viewer adds, which the panel shows as its own section.
fn source_attributes(record: &rgv_hts::FeatureRecord) -> impl Iterator<Item = &(String, String)> {
    record
        .attributes
        .iter()
        .filter(|(key, _)| key != rgv_model::TRANSCRIPT_CHOICE_ATTRIBUTE)
}

/// "Representative: ENST… (reason: MANE Select)" for a transcript of a multi-transcript gene.
pub(crate) fn representative_transcript_text(record: &rgv_hts::FeatureRecord) -> Option<String> {
    let choice = record.transcript_choice()?;
    let this = if choice.is_representative() {
        " · this transcript"
    } else {
        ""
    };
    Some(format!(
        "{} (reason: {}){this}",
        choice.representative,
        choice.reason.description()
    ))
}

/// The section listing the gene's transcripts, with the representative and why it was chosen.
fn gene_transcripts_section(inspector: &FeatureInspectorSnapshot) -> Option<InspectorSection> {
    let record = &inspector.record;
    let choice = record.transcript_choice()?;
    let mut fields = vec![
        InspectorField::new(
            "representative-transcript",
            "Representative",
            InspectorValue::Text(representative_transcript_text(record)?),
        )
        .with_copy_value(choice.representative)
        .with_provenance(InspectorProvenance::Parsed),
    ];
    let listed = &inspector.gene_transcripts.transcripts;
    if !listed.is_empty() {
        fields.push(
            InspectorField::new(
                "gene-transcripts",
                format!("Transcripts ({})", choice.count),
                InspectorValue::List(listed.clone()),
            )
            .with_provenance(if listed.len() < choice.count {
                InspectorProvenance::Truncated {
                    displayed: listed.len(),
                    total: Some(choice.count),
                    reason: "transcripts in the loaded region".to_owned(),
                }
            } else {
                InspectorProvenance::Source
            }),
        );
    }
    Some(InspectorSection::new("gene-transcripts", "Gene transcripts", 15).with_fields(fields))
}

fn semantic_identifier_field(id: &str, label: &str, value: Option<&str>) -> Option<InspectorField> {
    value.map(|value| {
        InspectorField::new(id, label, InspectorValue::Identifier(value.to_owned()))
            .with_copy_value(value)
            .with_provenance(InspectorProvenance::Parsed)
    })
}

fn feature_tag_label(tag: &str) -> String {
    match tag {
        "basic" => "Basic".to_owned(),
        value if value.starts_with("appris_principal") => {
            let level = value
                .trim_start_matches("appris_principal")
                .trim_start_matches('_');
            if level.is_empty() {
                "APPRIS principal".to_owned()
            } else {
                format!("APPRIS principal {level}")
            }
        }
        value if value.starts_with("CCDS") => value.to_owned(),
        value => value.replace('_', " "),
    }
}

fn bounded_feature_attribute_display(value: &str) -> (String, bool) {
    if value.len() <= MAX_FEATURE_INSPECTOR_VALUE_BYTES {
        return (value.to_owned(), false);
    }
    let mut end = MAX_FEATURE_INSPECTOR_VALUE_BYTES.saturating_sub('…'.len_utf8());
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    (format!("{}…", &value[..end]), true)
}

fn complete_feature_details_text(
    legacy_fields: &[(String, String)],
    record: &rgv_hts::FeatureRecord,
) -> String {
    let core_end = legacy_fields
        .iter()
        .position(|(label, _)| label.starts_with("Attribute · "))
        .unwrap_or(legacy_fields.len());
    let mut details = inspector_fields_text(&legacy_fields[..core_end]);
    if record.blocks.len() > MAX_FEATURE_INSPECTOR_BLOCKS {
        let _ = write!(details, "\nComplete blocks ({})", record.blocks.len());
        for (index, (start, end)) in record.blocks.iter().enumerate() {
            let _ = write!(details, "\nBlock {}: {}-{}", index + 1, start + 1, end);
        }
    }
    for (index, (key, value)) in source_attributes(record).enumerate() {
        let _ = write!(details, "\nAttribute {} · {key}: {value}", index + 1);
    }
    details
}

fn add_standard_document_actions(document: &mut InspectorDocument) {
    document.actions.extend([
        InspectorAction::new(InspectorActionId::CopyDetails, "Copy details").primary(),
        InspectorAction::new(InspectorActionId::ClearSelection, "Clear selection").low_emphasis(),
    ]);
}

fn take_inspector_fields(
    fields: &mut Vec<InspectorField>,
    mut predicate: impl FnMut(&InspectorField) -> bool,
) -> Vec<InspectorField> {
    let mut selected = Vec::new();
    let mut remaining = Vec::new();
    for field in std::mem::take(fields) {
        if predicate(&field) {
            selected.push(field);
        } else {
            remaining.push(field);
        }
    }
    *fields = remaining;
    selected
}

#[allow(clippy::too_many_lines)]
pub(crate) fn feature_inspector_fields(
    inspector: &FeatureInspectorSnapshot,
) -> Vec<(String, String)> {
    feature_inspector_document(inspector).flatten_automation_fields()
}

#[allow(clippy::too_many_lines)]
pub(crate) fn feature_inspector_document(
    inspector: &FeatureInspectorSnapshot,
) -> InspectorDocument {
    let record = &inspector.record;
    let legacy_fields = feature_inspector_legacy_fields(inspector);
    let identity = record.presentation_identity();
    let gene_name = identity.display_symbol;
    let transcript_name = feature_attribute(record, &["transcript_name"]);
    let transcript_label = transcript_name.or(identity.transcript_id);
    let title = identity
        .label()
        .or(transcript_name)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            record
                .feature_type
                .clone()
                .unwrap_or_else(|| "Feature".to_owned())
        });
    let feature_type = record.feature_type.as_deref().unwrap_or("Feature");
    let exon_number = feature_attribute(record, &["exon_number"]);
    let subtitle = transcript_label.map_or_else(
        || feature_type.to_owned(),
        |transcript| {
            exon_number.map_or_else(
                || format!("{feature_type} · {transcript}"),
                |exon| format!("{feature_type} · {transcript} · exon {exon}"),
            )
        },
    );
    let strand = match record.strand {
        rgv_hts::Strand::Forward => "+ strand",
        rgv_hts::Strand::Reverse => "− strand",
        rgv_hts::Strand::Unstranded => "unstranded",
    };
    let length = record.end.saturating_sub(record.start);
    let location_display = format!(
        "{}:{}–{} · {strand} · {length} bp",
        record.contig,
        record.start.saturating_add(1),
        record.end,
    );
    let mut document = InspectorDocument::new(
        format!(
            "feature:{}:{}:{}:{}",
            inspector.track_name, record.contig, record.start, record.end
        ),
        title,
    );
    document.header.subtitle = Some(subtitle);
    document.header.location = Some(InspectorLocation {
        contig: record.contig.clone(),
        start: record.start,
        end: record.end,
        strand: Some(record.strand),
        display: location_display,
    });
    document.header.source = Some(inspector.track_name.clone());
    document.header.badges.push(InspectorBadge {
        label: feature_type.to_owned(),
        tone: InspectorTone::Informative,
    });

    if let Some(part) = inspector.part {
        // What is selected within the feature, above everything about the feature itself.
        let segments = part.segments(record);
        let mut selected = InspectorSection::new("selected-part", "Selected part", -10);
        selected.fields.push(InspectorField::new(
            "part",
            "Part",
            InspectorValue::Text(part.describe(record)),
        ));
        selected.fields.push(InspectorField::new(
            "part-location",
            "Location",
            InspectorValue::Text(
                segments
                    .iter()
                    .map(|(start, end)| {
                        format!("{}:{}-{}", record.contig, start.saturating_add(1), end)
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ));
        selected.fields.push(InspectorField::new(
            "part-length",
            "Length",
            InspectorValue::Text(format!("{} bp", part.length(record))),
        ));
        document.sections.push(selected);
    }
    let mut overview = InspectorSection::new("overview", "Overview", 0);
    overview.fields.push(InspectorField::new(
        "track",
        "Track",
        InspectorValue::Text(inspector.track_name.clone()),
    ));
    if let Some(score) = record.score {
        overview.fields.push(InspectorField::new(
            "score",
            "Score",
            InspectorValue::Number {
                display: score.to_string(),
                value: Some(f64::from(score)),
            },
        ));
    }
    if let Some((start, end)) = record.coding_interval {
        overview.fields.push(InspectorField::new(
            "coding-interval",
            "Coding sequence",
            InspectorValue::GenomicLocation(InspectorLocation {
                contig: record.contig.clone(),
                start,
                end,
                strand: Some(record.strand),
                display: format!("{}:{}–{}", record.contig, start + 1, end),
            }),
        ));
    }
    if !record.blocks.is_empty() {
        overview.fields.push(InspectorField::new(
            "exon-count",
            "Exon count",
            InspectorValue::Number {
                display: record.blocks.len().to_string(),
                value: Some(record.blocks.len() as f64),
            },
        ));
        let blocks = record
            .blocks
            .iter()
            .take(MAX_FEATURE_INSPECTOR_BLOCKS)
            .map(|(start, end)| format!("{}–{}", start + 1, end))
            .collect::<Vec<_>>();
        overview.fields.push(
            InspectorField::new(
                "blocks",
                if feature_type == "PSL alignment" {
                    "Alignment blocks"
                } else {
                    "Blocks / exons"
                },
                InspectorValue::List(blocks),
            )
            .with_provenance(if record.blocks.len() > MAX_FEATURE_INSPECTOR_BLOCKS {
                InspectorProvenance::Truncated {
                    displayed: MAX_FEATURE_INSPECTOR_BLOCKS,
                    total: Some(record.blocks.len()),
                    reason: "panel block limit".to_owned(),
                }
            } else {
                InspectorProvenance::Source
            }),
        );
    }
    if feature_type == "transcript" {
        let model_status =
            record
                .coding_interval
                .map_or("Non-coding model", |(coding_start, coding_end)| {
                    if record
                        .blocks
                        .iter()
                        .any(|(start, end)| *start < coding_start || *end > coding_end)
                    {
                        "Coding model with UTR segments"
                    } else {
                        "Coding model"
                    }
                });
        overview.fields.push(
            InspectorField::new(
                "coding-status",
                "CDS / UTR status",
                InspectorValue::Status {
                    label: model_status.to_owned(),
                    tone: InspectorTone::Informative,
                },
            )
            .with_provenance(InspectorProvenance::Parsed),
        );
    }
    document.sections.push(overview);

    let gene_fields = [
        semantic_identifier_field("gene-name", "Gene symbol", gene_name),
        semantic_identifier_field("gene-id", "Gene ID", identity.gene_id),
        feature_attribute(record, &["gene_type", "gene_biotype"]).map(|value| {
            InspectorField::new(
                "gene-biotype",
                "Biotype",
                InspectorValue::Status {
                    label: value.replace('_', " "),
                    tone: InspectorTone::Neutral,
                },
            )
            .with_provenance(InspectorProvenance::Parsed)
        }),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !gene_fields.is_empty() {
        document
            .sections
            .push(InspectorSection::new("gene", "Gene", 10).with_fields(gene_fields));
    }

    if let Some(section) = gene_transcripts_section(inspector) {
        document.sections.push(section);
    }

    let transcript_fields = [
        semantic_identifier_field("transcript-name", "Transcript name", transcript_name),
        semantic_identifier_field("transcript-id", "Transcript ID", identity.transcript_id),
        feature_attribute(record, &["transcript_type", "transcript_biotype"]).map(|value| {
            InspectorField::new(
                "transcript-biotype",
                "Biotype",
                InspectorValue::Status {
                    label: value.replace('_', " "),
                    tone: InspectorTone::Neutral,
                },
            )
            .with_provenance(InspectorProvenance::Parsed)
        }),
        feature_attribute(record, &["transcript_support_level"]).map(|value| {
            InspectorField::new(
                "transcript-support-level",
                "Support level",
                InspectorValue::Status {
                    label: value.to_owned(),
                    tone: InspectorTone::Positive,
                },
            )
            .with_provenance(InspectorProvenance::Parsed)
        }),
        feature_attribute(record, &["landmark_selection_policy"]).map(|value| {
            InspectorField::new(
                "representative-selection",
                "Representative selection",
                InspectorValue::Text(value.to_owned()),
            )
            .with_provenance(InspectorProvenance::Parsed)
        }),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !transcript_fields.is_empty() {
        document.sections.push(
            InspectorSection::new("transcript", "Transcript", 20).with_fields(transcript_fields),
        );
    }

    let mut context_fields = [
        semantic_identifier_field(
            "exon-id",
            "Exon identifier",
            feature_attribute(record, &["exon_id"]),
        ),
        semantic_identifier_field("exon-number", "Exon number", exon_number),
        semantic_identifier_field(
            "protein-id",
            "Protein identifier",
            feature_attribute(record, &["protein_id"]),
        ),
        semantic_identifier_field(
            "ccds-id",
            "CCDS",
            feature_attribute(record, &["ccdsid", "ccds_id"]),
        ),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if matches!(
        feature_type.to_ascii_lowercase().as_str(),
        "exon" | "cds" | "utr"
    ) {
        context_fields.insert(
            0,
            InspectorField::new(
                "feature-context-type",
                "Context",
                InspectorValue::Status {
                    label: feature_type.to_owned(),
                    tone: InspectorTone::Informative,
                },
            )
            .with_provenance(InspectorProvenance::Parsed),
        );
    }
    if !context_fields.is_empty()
        || matches!(
            feature_type.to_ascii_lowercase().as_str(),
            "exon" | "cds" | "utr"
        )
    {
        document.sections.push(
            InspectorSection::new("feature-context", "Feature context", 30)
                .with_fields(context_fields),
        );
    }

    let tags = feature_attribute_values(record, "tag")
        .into_iter()
        .map(|tag| feature_tag_label(&tag))
        .collect::<Vec<_>>();
    if !tags.is_empty() {
        document
            .sections
            .push(InspectorSection::new("tags", "Tags", 40).with_fields(vec![
                InspectorField::new("tags", "Tags", InspectorValue::Tags(tags))
                    .with_provenance(InspectorProvenance::Parsed),
            ]));
    }

    let source_fields = [
        ("source-assembly", "Assembly", "landmark_assembly"),
        (
            "source-provider",
            "Annotation provider",
            "landmark_provider",
        ),
        ("source-release", "Release", "landmark_release"),
        ("source-bundle", "Bundle", "landmark_bundle_id"),
        (
            "source-bundle-version",
            "Resource version",
            "landmark_bundle_version",
        ),
        ("source-format", "Asset format", "landmark_asset_format"),
        ("source-checksum", "Asset SHA-256", "landmark_asset_sha256"),
        ("source-citation", "Citation", "landmark_citation"),
        ("source-license", "Licence", "landmark_license"),
        (
            "source-license-url",
            "Citation / licence link",
            "landmark_license_url",
        ),
    ]
    .into_iter()
    .filter_map(|(id, label, key)| {
        feature_attribute(record, &[key]).map(|value| {
            InspectorField::new(id, label, InspectorValue::Text(value.to_owned()))
                .with_copy_value(value)
                .with_provenance(InspectorProvenance::Parsed)
        })
    })
    .collect::<Vec<_>>();
    if !source_fields.is_empty() {
        document.sections.push(
            InspectorSection::new("landmark-source", "Source and provenance", 50)
                .with_fields(source_fields),
        );
    }

    if let Some(peak) = record.peak {
        let mut peak_fields = vec![InspectorField::new(
            "signal-value",
            "Signal value",
            InspectorValue::Number {
                display: peak.signal_value.to_string(),
                value: Some(f64::from(peak.signal_value)),
            },
        )];
        for (id, label, value) in [
            ("peak-p-value", "p-value (−log10)", peak.p_value),
            ("peak-q-value", "q-value (−log10 FDR)", peak.q_value),
        ] {
            if let Some(value) = value {
                peak_fields.push(InspectorField::new(
                    id,
                    label,
                    InspectorValue::Number {
                        display: value.to_string(),
                        value: Some(f64::from(value)),
                    },
                ));
            }
        }
        if let Some(summit) = peak.summit {
            peak_fields.push(InspectorField::new(
                "peak-summit",
                "Called summit",
                InspectorValue::GenomicLocation(InspectorLocation {
                    contig: record.contig.clone(),
                    start: summit,
                    end: summit.saturating_add(1),
                    strand: Some(record.strand),
                    display: format!("{}:{}", record.contig, summit + 1),
                }),
            ));
        }
        document.sections.push(
            InspectorSection::new("peak-statistics", "Peak statistics", 35)
                .with_fields(peak_fields),
        );
    }

    document.raw_fields = source_attributes(record)
        .take(MAX_FEATURE_INSPECTOR_ATTRIBUTES)
        .enumerate()
        .map(|(index, (key, complete_value))| {
            let (display_value, truncated) = bounded_feature_attribute_display(complete_value);
            InspectorField::new(
                format!("raw-attribute-{index}"),
                key,
                InspectorValue::RawKeyValue {
                    key: key.clone(),
                    value: display_value,
                },
            )
            .with_copy_value(complete_value)
            .with_provenance(if truncated {
                InspectorProvenance::Truncated {
                    displayed: MAX_FEATURE_INSPECTOR_VALUE_BYTES,
                    total: Some(complete_value.len()),
                    reason: "panel value limit".to_owned(),
                }
            } else {
                InspectorProvenance::Source
            })
        })
        .collect();
    if record.attributes.len() > MAX_FEATURE_INSPECTOR_ATTRIBUTES {
        document.notices.push(InspectorNotice {
            id: "raw-attribute-limit".to_owned(),
            tone: InspectorTone::Warning,
            message: format!(
                "{} raw attributes are available in the record; {} are shown because the panel is bounded.",
                record.attributes.len(),
                MAX_FEATURE_INSPECTOR_ATTRIBUTES,
            ),
        });
    }
    document.actions = vec![
        InspectorAction::new(InspectorActionId::CopyDetails, "Copy details").primary(),
        InspectorAction::new(
            InspectorActionId::AddFeatureToReview,
            "Add feature to review queue",
        ),
        InspectorAction::new(InspectorActionId::ClearSelection, "Clear selection").low_emphasis(),
    ];
    // The sequence as the feature's strand reads it.
    let mut sequence_actions = vec![InspectorAction::new(
        InspectorActionId::CopyFeatureSequence(rgv_layout::FeatureSequencePart::Span),
        if record.blocks.len() > 1 {
            "Copy genomic sequence"
        } else {
            "Copy sequence"
        },
    )];
    if record.blocks.len() > 1 {
        sequence_actions.push(InspectorAction::new(
            InspectorActionId::CopyFeatureSequence(rgv_layout::FeatureSequencePart::Spliced),
            "Copy spliced sequence",
        ));
    }
    if !rgv_layout::coding_segments(record).is_empty() {
        sequence_actions.push(InspectorAction::new(
            InspectorActionId::CopyFeatureSequence(rgv_layout::FeatureSequencePart::Coding),
            "Copy coding sequence",
        ));
    }
    if let Some(part) = inspector.part {
        // The selected part first: it is what the user is looking at.
        sequence_actions.insert(
            0,
            InspectorAction::new(
                InspectorActionId::CopyFeatureSequence(rgv_layout::FeatureSequencePart::Part(part)),
                format!("Copy {} sequence", part.short_name(record)),
            ),
        );
    }
    document.actions.splice(1..1, sequence_actions);
    if let Some(target) = &inspector.gene_transcripts.toggle {
        document.actions.insert(
            1,
            InspectorAction::new(
                InspectorActionId::ToggleGeneTranscripts,
                crate::inspection::gene_transcripts::gene_transcripts_toggle_label(target),
            ),
        );
    }
    if feature_attribute(record, &["landmark_asset_role"]) == Some("representative_genes")
        && let Some(bundle_id) = feature_attribute(record, &["landmark_bundle_id"])
    {
        document.actions.insert(
            1,
            InspectorAction::new(
                InspectorActionId::ShowAllTranscriptsForGene(bundle_id.to_owned()),
                "Show all transcripts for this gene",
            ),
        );
    }
    present_feature(&mut document, record);
    document.preserve_automation_fields(&legacy_fields);
    if record.blocks.len() > MAX_FEATURE_INSPECTOR_BLOCKS
        || record.attributes.len() > MAX_FEATURE_INSPECTOR_ATTRIBUTES
        || record
            .attributes
            .iter()
            .any(|(_, value)| value.len() > MAX_FEATURE_INSPECTOR_VALUE_BYTES)
    {
        document.preserve_copy_details(complete_feature_details_text(&legacy_fields, record));
    }
    document
}

#[allow(clippy::too_many_lines)]
fn feature_inspector_legacy_fields(inspector: &FeatureInspectorSnapshot) -> Vec<(String, String)> {
    let record = &inspector.record;
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        (
            "Name".to_owned(),
            record.name.clone().unwrap_or_else(|| "unnamed".to_owned()),
        ),
        (
            "Type".to_owned(),
            record
                .feature_type
                .clone()
                .unwrap_or_else(|| "feature".to_owned()),
        ),
        (
            "Location".to_owned(),
            format!(
                "{}:{}-{} ({} bp; one-based display)",
                record.contig,
                record.start.saturating_add(1),
                record.end,
                record.end.saturating_sub(record.start)
            ),
        ),
        (
            "Strand".to_owned(),
            match record.strand {
                rgv_hts::Strand::Forward => "+",
                rgv_hts::Strand::Reverse => "-",
                rgv_hts::Strand::Unstranded => "unstranded",
            }
            .to_owned(),
        ),
        (
            "Score".to_owned(),
            record
                .score
                .map_or_else(|| "not supplied".to_owned(), |score| score.to_string()),
        ),
    ];
    if let Some(part) = inspector.part {
        // What is selected within the feature, ahead of the feature's own facts.
        fields.splice(
            0..0,
            [
                ("Selected part".to_owned(), part.describe(record)),
                (
                    "Part location".to_owned(),
                    part.segments(record)
                        .iter()
                        .map(|(start, end)| {
                            format!("{}:{}-{}", record.contig, start.saturating_add(1), end)
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                (
                    "Part length".to_owned(),
                    format!("{} bp", part.length(record)),
                ),
            ],
        );
    }
    if let Some(url) = &inspector.url {
        fields.push(("Link".to_owned(), url.clone()));
    }
    if let Some((start, end)) = record.coding_interval {
        fields.push((
            "Coding sequence".to_owned(),
            format!("{}-{} (one-based display)", start.saturating_add(1), end),
        ));
    } else if record.feature_type.as_deref() == Some("transcript") {
        fields.push(("Coding sequence".to_owned(), "non-coding / none".to_owned()));
    }
    if !record.blocks.is_empty() {
        let mut exons = record
            .blocks
            .iter()
            .take(MAX_FEATURE_INSPECTOR_BLOCKS)
            .map(|(start, end)| format!("{}-{}", start.saturating_add(1), end))
            .collect::<Vec<_>>()
            .join(", ");
        if record.blocks.len() > MAX_FEATURE_INSPECTOR_BLOCKS {
            let _ = write!(
                exons,
                " … [{} more omitted]",
                record.blocks.len() - MAX_FEATURE_INSPECTOR_BLOCKS
            );
        }
        let block_label = if record.feature_type.as_deref() == Some("PSL alignment") {
            "Alignment blocks"
        } else {
            "Exons"
        };
        fields.push((format!("{block_label} ({})", record.blocks.len()), exons));
    }
    if let Some(representative) = representative_transcript_text(record) {
        fields.push(("Representative".to_owned(), representative));
        if !inspector.gene_transcripts.transcripts.is_empty() {
            fields.push((
                format!(
                    "Gene transcripts ({})",
                    record.transcript_choice().map_or(0, |choice| choice.count)
                ),
                inspector.gene_transcripts.transcripts.join(", "),
            ));
        }
    }
    if let Some(peak) = record.peak {
        fields.extend([
            ("Signal value".to_owned(), peak.signal_value.to_string()),
            (
                "p-value (-log10)".to_owned(),
                peak.p_value
                    .map_or_else(|| "not supplied".to_owned(), |value| value.to_string()),
            ),
            (
                "q-value (-log10 FDR)".to_owned(),
                peak.q_value
                    .map_or_else(|| "not supplied".to_owned(), |value| value.to_string()),
            ),
            (
                "Called summit".to_owned(),
                peak.summit.map_or_else(
                    || "not supplied".to_owned(),
                    |summit| {
                        format!(
                            "{}:{} (offset {} bp)",
                            record.contig,
                            summit.saturating_add(1),
                            summit.saturating_sub(record.start)
                        )
                    },
                ),
            ),
        ]);
    }
    for (key, value) in source_attributes(record).take(MAX_FEATURE_INSPECTOR_ATTRIBUTES) {
        let (value, _) = bounded_feature_attribute_display(value);
        fields.push((format!("Attribute · {key}"), value));
    }
    if record.attributes.len() > MAX_FEATURE_INSPECTOR_ATTRIBUTES {
        fields.push((
            "Attribute provenance".to_owned(),
            format!(
                "{} additional attributes omitted from this inspector",
                record.attributes.len() - MAX_FEATURE_INSPECTOR_ATTRIBUTES
            ),
        ));
    }
    fields
}

pub(crate) fn interaction_inspector_fields(
    inspector: &InteractionInspectorSnapshot,
) -> Vec<(String, String)> {
    interaction_inspector_document(inspector).flatten_automation_fields()
}

pub(crate) fn interaction_inspector_document(
    inspector: &InteractionInspectorSnapshot,
) -> InspectorDocument {
    let record = &inspector.query.records[inspector.record_index];
    let legacy_fields = interaction_inspector_legacy_fields(inspector);
    let mut document = InspectorDocument::from_legacy_fields(
        format!(
            "interaction:{}:{}:{}:{}",
            inspector.track_name, record.source.contig, record.source.start, record.source.end
        ),
        record
            .name
            .clone()
            .unwrap_or_else(|| "Interaction".to_owned()),
        legacy_fields.clone(),
    );
    document.header.subtitle = Some(if record.directional {
        "Directed genomic interaction".to_owned()
    } else {
        "Undirected genomic interaction".to_owned()
    });
    document.header.source = Some(inspector.track_name.clone());
    document.header.badges.push(InspectorBadge {
        label: "Interaction".to_owned(),
        tone: InspectorTone::Informative,
    });
    let mut fields = std::mem::take(&mut document.sections[0].fields);
    let endpoints = take_inspector_fields(&mut fields, |field| {
        matches!(field.label.as_str(), "Source" | "Target")
    });
    let provenance = take_inspector_fields(&mut fields, |field| field.label == "Query provenance");
    let display = take_inspector_fields(&mut fields, |field| field.label == "Display provenance");
    document.sections = vec![
        InspectorSection::new("interaction-summary", "Interaction", 0).with_fields(fields),
        InspectorSection::new("interaction-endpoints", "Endpoints", 10).with_fields(endpoints),
        InspectorSection::new("interaction-display", "Display context", 30)
            .collapsed()
            .with_fields(display),
        InspectorSection::new("interaction-provenance", "Query provenance", 40)
            .collapsed()
            .with_fields(provenance),
    ];
    if let Some(end) = inspector.end {
        // What is selected within the interaction, above everything about the interaction.
        let (endpoint, other) = end.of(record);
        let place = |endpoint: &rgv_hts::InteractionEndpoint| {
            format!(
                "{}:{}-{}",
                endpoint.contig,
                endpoint.start.saturating_add(1),
                endpoint.end
            )
        };
        document.sections.push(
            InspectorSection::new("selected-part", "Selected part", -10).with_fields(vec![
                InspectorField::new("part", "Part", InspectorValue::Text(end.label().to_owned())),
                InspectorField::new(
                    "part-location",
                    "Location",
                    InspectorValue::Text(place(endpoint)),
                ),
                InspectorField::new(
                    "part-other-end",
                    "Other end",
                    InspectorValue::Text(place(other)),
                ),
            ]),
        );
    }
    document.header.location = document
        .sections
        .iter()
        .flat_map(|section| &section.fields)
        .find_map(|field| match &field.value {
            InspectorValue::GenomicLocation(location) => Some(location.clone()),
            _ => None,
        });
    if inspector.query.provenance.records_truncated {
        document.notices.push(InspectorNotice {
            id: "interaction-query-bound".to_owned(),
            tone: InspectorTone::Warning,
            message: "The interaction query reached its record bound; this record is retained but the visible set is incomplete.".to_owned(),
        });
    }
    document.actions.extend([
        InspectorAction::new(
            InspectorActionId::OpenInteractionEndpoint(InspectorEndpoint::Source),
            "Open source endpoint",
        ),
        InspectorAction::new(
            InspectorActionId::OpenInteractionEndpoint(InspectorEndpoint::Target),
            "Open target endpoint",
        ),
    ]);
    add_standard_document_actions(&mut document);
    present_interaction(&mut document, inspector);
    document.preserve_automation_fields(&legacy_fields);
    document
}

pub(crate) fn interaction_inspector_presentation_document(
    inspector: &InteractionInspectorSnapshot,
    available_panel_slots: usize,
) -> InspectorDocument {
    let mut document = interaction_inspector_document(inspector);
    if available_panel_slots == 0 {
        for action in &mut document.actions {
            if matches!(action.id, InspectorActionId::OpenInteractionEndpoint(_)) {
                *action = action
                    .clone()
                    .disabled("The workspace already has the maximum number of panels");
            }
        }
    }
    document
}

fn interaction_inspector_legacy_fields(
    inspector: &InteractionInspectorSnapshot,
) -> Vec<(String, String)> {
    let record = &inspector.query.records[inspector.record_index];
    let endpoint = |endpoint: &rgv_hts::InteractionEndpoint| {
        format!(
            "{}:{}-{}{}{}",
            endpoint.contig,
            endpoint.start.saturating_add(1),
            endpoint.end,
            endpoint
                .name
                .as_deref()
                .map_or_else(String::new, |name| format!(" · {name}")),
            match endpoint.strand {
                rgv_hts::Strand::Forward => " · +",
                rgv_hts::Strand::Reverse => " · -",
                rgv_hts::Strand::Unstranded => "",
            },
        )
    };
    let provenance = inspector.query.provenance;
    let selected_end = inspector.end.map(|end| {
        (
            "Selected part".to_owned(),
            format!("{} · {}", end.label(), endpoint(end.of(record).0)),
        )
    });
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        (
            "Name".to_owned(),
            record.name.clone().unwrap_or_else(|| "unnamed".to_owned()),
        ),
        ("Source".to_owned(), endpoint(&record.source)),
        ("Target".to_owned(), endpoint(&record.target)),
        (
            "Directionality".to_owned(),
            if record.directional {
                "source to target"
            } else {
                "undirected"
            }
            .to_owned(),
        ),
        (
            "Score / value".to_owned(),
            format!(
                "{} / {}",
                record
                    .score
                    .map_or_else(|| "missing".to_owned(), |value| value.to_string()),
                record
                    .value
                    .map_or_else(|| "missing".to_owned(), |value| value.to_string()),
            ),
        ),
        (
            "Experiment".to_owned(),
            record
                .experiment
                .clone()
                .unwrap_or_else(|| "not supplied".to_owned()),
        ),
        (
            "Display provenance".to_owned(),
            format!(
                "{} · minimum score {} · scale {} · labels {}",
                match inspector.settings.display_mode {
                    InteractionDisplayMode::Arcs => "arcs",
                    InteractionDisplayMode::Blocks => "blocks",
                },
                inspector
                    .settings
                    .minimum_score
                    .map_or_else(|| "none".to_owned(), |value| value.to_string()),
                inspector
                    .settings
                    .fixed_maximum_score
                    .map_or_else(|| "automatic".to_owned(), |value| format!("fixed {value}")),
                if inspector.settings.show_labels {
                    "shown"
                } else {
                    "hidden"
                },
            ),
        ),
        (
            "Query provenance".to_owned(),
            format!(
                "{} endpoint entries examined · {} duplicate entries ignored · {} filtered{}",
                provenance.endpoint_entries_examined,
                provenance.duplicate_entries_ignored,
                provenance.records_filtered,
                if provenance.records_truncated {
                    " · record cap reached"
                } else {
                    " · complete"
                },
            ),
        ),
    ];
    // After the track and name, so the legacy order of the rest is unchanged.
    if let Some(selected_end) = selected_end {
        fields.insert(2, selected_end);
    }
    fields
}

pub(crate) fn endpoint_center_position(start: u64, end: u64) -> u64 {
    start.saturating_add(end.saturating_sub(start) / 2)
}

#[allow(clippy::too_many_lines)]
pub(crate) fn quantitative_inspector_fields(
    inspector: &QuantitativeInspectorSnapshot,
) -> Vec<(String, String)> {
    quantitative_inspector_document(inspector).flatten_automation_fields()
}

pub(crate) fn quantitative_inspector_document(
    inspector: &QuantitativeInspectorSnapshot,
) -> InspectorDocument {
    let record = &inspector.query.records[inspector.record_index];
    let legacy_fields = quantitative_inspector_legacy_fields(inspector);
    let mut document = InspectorDocument::from_legacy_fields(
        format!(
            "quantitative:{}:{}:{}",
            inspector.track_name, inspector.record_index, inspector.selected_position
        ),
        "Quantitative value",
        legacy_fields.clone(),
    );
    document.header.subtitle = Some(format!(
        "Source interval {}–{}",
        record.start.saturating_add(1),
        record.end
    ));
    document.header.source = Some(inspector.track_name.clone());
    let mut fields = std::mem::take(&mut document.sections[0].fields);
    for field in &mut fields {
        if field.label == "Source value" {
            if !matches!(field.value, InspectorValue::Missing { .. }) {
                field.provenance = InspectorProvenance::Source;
            }
        } else if field.label == "Derived value" {
            field.provenance = if matches!(field.value, InspectorValue::Missing { .. }) {
                InspectorProvenance::Missing(
                    "the requested arithmetic result could not be computed".to_owned(),
                )
            } else {
                InspectorProvenance::Aggregated(
                    "computed from the selected arithmetic operand".to_owned(),
                )
            };
        } else if matches!(field.label.as_str(), "Displayed scale" | "Window function") {
            field.provenance = InspectorProvenance::Aggregated(
                "display transformation; source value is retained separately".to_owned(),
            );
        }
    }
    let source = take_inspector_fields(&mut fields, |field| {
        matches!(
            field.label.as_str(),
            "Track" | "Selected position" | "Source interval" | "Source value"
        )
    });
    let derived = take_inspector_fields(&mut fields, |field| {
        matches!(
            field.label.as_str(),
            "Arithmetic" | "Operand value" | "Derived value"
        )
    });
    let provenance = take_inspector_fields(&mut fields, |field| {
        matches!(
            field.label.as_str(),
            "Window provenance" | "Query provenance"
        )
    });
    document.sections =
        vec![InspectorSection::new("quantitative-source", "Source value", 0).with_fields(source)];
    if !derived.is_empty() {
        document.sections.push(
            InspectorSection::new("quantitative-derived", "Derived value", 10).with_fields(derived),
        );
    }
    document.sections.push(
        InspectorSection::new("quantitative-display", "Display transformation", 20)
            .collapsed()
            .with_fields(fields),
    );
    document.sections.push(
        InspectorSection::new("quantitative-provenance", "Provenance", 30)
            .collapsed()
            .with_fields(provenance),
    );
    if inspector.query.provenance.records_truncated {
        document.notices.push(InspectorNotice {
            id: "quantitative-query-bound".to_owned(),
            tone: InspectorTone::Warning,
            message: "The quantitative query reached its source-record bound; the selected source interval remains exact.".to_owned(),
        });
    }
    add_standard_document_actions(&mut document);
    present_signal(&mut document, inspector);
    document.preserve_automation_fields(&legacy_fields);
    document
}

#[allow(clippy::too_many_lines)]
fn quantitative_inspector_legacy_fields(
    inspector: &QuantitativeInspectorSnapshot,
) -> Vec<(String, String)> {
    let record = &inspector.query.records[inspector.record_index];
    let settings = &inspector.settings;
    let scale = match settings.scale_mode {
        QuantitativeScaleMode::Automatic => "per-track automatic".to_owned(),
        QuantitativeScaleMode::Fixed => format!(
            "fixed {} to {}",
            settings.fixed_minimum, settings.fixed_maximum
        ),
        QuantitativeScaleMode::Shared => "shared visible compatible tracks".to_owned(),
    };
    let transform = match settings.scale_transform {
        QuantitativeScaleTransform::Linear => "linear",
        QuantitativeScaleTransform::SignedLog10 => "signed log10(1 + |value|)",
    };
    let window = settings.window_function.description();
    let provenance = inspector.query.provenance;
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        (
            "Selected position".to_owned(),
            inspector.selected_position.saturating_add(1).to_string(),
        ),
        (
            "Source interval".to_owned(),
            format!(
                "{}-{} ({} bp)",
                record.start.saturating_add(1),
                record.end,
                record.end.saturating_sub(record.start)
            ),
        ),
        (
            "Source value".to_owned(),
            if record.value.is_finite() {
                format!("{}", record.value)
            } else {
                "non-finite / treated as missing".to_owned()
            },
        ),
        ("Baseline".to_owned(), settings.baseline.to_string()),
        (
            "Displayed scale".to_owned(),
            format!("{scale} · {transform}"),
        ),
        (
            "Window provenance".to_owned(),
            format!(
                "{window}; selected value is the exact source interval, not its rendered aggregate"
            ),
        ),
        (
            "Query provenance".to_owned(),
            format!(
                "{} retained / {} examined · {} non-finite{}{}",
                provenance.records_retained,
                provenance.records_examined,
                provenance.non_finite_records,
                if provenance.records_truncated {
                    " · source record cap reached"
                } else {
                    " · complete"
                },
                provenance
                    .summary_reduction_bases
                    .map(|bases| format!(
                        " · values are means from the file's {bases}-base zoom summaries; zoom in for exact values"
                    ))
                    .unwrap_or_default()
            ),
        ),
    ];
    if let Some(rgv_hts::QuantitativeSourceMetadata::Tdf(metadata)) =
        &inspector.query.source_metadata
    {
        fields.push((
            "TDF channel".to_owned(),
            metadata.selected_track_name.clone(),
        ));
        fields.push((
            "TDF channels".to_owned(),
            format!(
                "{} of {}{}",
                metadata.selected_track_index + 1,
                metadata.track_count,
                if metadata.track_count > 1 {
                    " · every embedded channel is opened as an independent track"
                } else {
                    ""
                }
            ),
        ));
        fields.push(("TDF dataset".to_owned(), metadata.dataset.clone()));
        fields.push((
            "TDF resolution".to_owned(),
            metadata.zoom.map_or_else(
                || "raw / unwindowed".to_owned(),
                |zoom| format!("zoom {zoom} · {}", metadata.window_function),
            ),
        ));
        fields.push((
            "TDF format".to_owned(),
            format!(
                "version {} · {}{}",
                metadata.version,
                metadata.data_type,
                if metadata.compressed {
                    " · compressed tiles"
                } else {
                    ""
                }
            ),
        ));
        if let Some(genome_id) = &metadata.genome_id {
            fields.push(("TDF genome".to_owned(), genome_id.clone()));
        }
    }
    if settings.arithmetic != QuantitativeArithmetic::None {
        let operation = match settings.arithmetic {
            QuantitativeArithmetic::None => unreachable!(),
            QuantitativeArithmetic::Add => "add",
            QuantitativeArithmetic::Subtract => "subtract",
            QuantitativeArithmetic::Multiply => "multiply",
            QuantitativeArithmetic::Divide => "divide",
        };
        let operand = inspector.operand.as_ref();
        fields.push((
            "Arithmetic".to_owned(),
            format!(
                "{operation} {}",
                operand.map_or("unavailable operand", |operand| operand.name.as_str())
            ),
        ));
        let derived = operand.and_then(|operand| {
            quantitative_arithmetic_value(record.value, operand.value?, settings.arithmetic)
        });
        fields.push((
            "Operand value".to_owned(),
            operand.and_then(|operand| operand.value).map_or_else(
                || "missing at selected position".to_owned(),
                |value| value.to_string(),
            ),
        ));
        fields.push((
            "Derived value".to_owned(),
            derived.map_or_else(
                || {
                    if settings.arithmetic == QuantitativeArithmetic::Divide
                        && operand.and_then(|operand| operand.value) == Some(0.0)
                    {
                        "missing (division by zero)".to_owned()
                    } else {
                        "missing because both finite operands are required".to_owned()
                    }
                },
                |value| value.to_string(),
            ),
        ));
    }
    fields
}

pub(crate) fn gwas_inspector_fields(inspector: &GwasInspectorSnapshot) -> Vec<(String, String)> {
    gwas_inspector_document(inspector).flatten_automation_fields()
}

pub(crate) fn gwas_inspector_document(inspector: &GwasInspectorSnapshot) -> InspectorDocument {
    let record = &inspector.query.records[inspector.record_index];
    let legacy_fields = gwas_inspector_legacy_fields(inspector);
    let mut document = InspectorDocument::from_legacy_fields(
        format!(
            "gwas:{}:{}:{}",
            inspector.track_name, record.contig, record.position
        ),
        &record.identifier,
        legacy_fields.clone(),
    );
    document.header.subtitle = Some("GWAS association".to_owned());
    document.header.source = Some(inspector.track_name.clone());
    document.header.location = Some(InspectorLocation {
        contig: record.contig.clone(),
        start: record.position,
        end: record.position.saturating_add(1),
        strand: None,
        display: format!("{}:{}", record.contig, record.position + 1),
    });
    document.raw_fields = record
        .fields
        .iter()
        .enumerate()
        .map(|(index, (key, value))| {
            InspectorField::new(
                format!("source-column-{index}"),
                key,
                InspectorValue::RawKeyValue {
                    key: key.clone(),
                    value: value.clone(),
                },
            )
            .with_copy_value(value)
        })
        .collect();
    let mut fields = std::mem::take(&mut document.sections[0].fields);
    let provenance = take_inspector_fields(&mut fields, |field| field.label == "Query provenance");
    let display = take_inspector_fields(&mut fields, |field| field.label == "Display");
    fields.retain(|field| !field.label.starts_with("Source column · "));
    document.sections = vec![
        InspectorSection::new("gwas-association", "Association", 0).with_fields(fields),
        InspectorSection::new("gwas-display", "Display context", 20)
            .collapsed()
            .with_fields(display),
        InspectorSection::new("gwas-provenance", "Query provenance", 30)
            .collapsed()
            .with_fields(provenance),
    ];
    if inspector.query.provenance.records_truncated {
        document.notices.push(InspectorNotice {
            id: "gwas-query-bound".to_owned(),
            tone: InspectorTone::Warning,
            message: "The GWAS query applied its positional strongest-point bound; the selected record retains all loaded source columns.".to_owned(),
        });
    }
    add_standard_document_actions(&mut document);
    present_association(&mut document, inspector);
    document.preserve_automation_fields(&legacy_fields);
    document
}

fn gwas_inspector_legacy_fields(inspector: &GwasInspectorSnapshot) -> Vec<(String, String)> {
    let record = &inspector.query.records[inspector.record_index];
    let provenance = inspector.query.provenance;
    let exact_p = record
        .fields
        .iter()
        .find(|(key, _)| {
            matches!(
                key.trim_start_matches('#').to_ascii_lowercase().as_str(),
                "p" | "pval" | "p-value" | "pvalue" | "p.value"
            )
        })
        .map_or_else(|| record.p_value.to_string(), |(_, value)| value.clone());
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        ("Association".to_owned(), record.identifier.clone()),
        (
            "Location".to_owned(),
            format!(
                "{}:{} (one-based display)",
                record.contig,
                record.position + 1
            ),
        ),
        ("Exact source p-value".to_owned(), exact_p),
        (
            "-log10(p)".to_owned(),
            if record.minus_log10_p.is_infinite() {
                "+infinity (source p-value is zero; displayed at scale maximum)".to_owned()
            } else {
                record.minus_log10_p.to_string()
            },
        ),
        (
            "Display".to_owned(),
            format!(
                "{} px points · maximum -log10(p) {} · {} colours",
                inspector.settings.point_size,
                if inspector.settings.automatic_maximum {
                    "from the data".to_owned()
                } else {
                    inspector.settings.maximum_score.to_string()
                },
                match inspector.settings.color_mode {
                    GwasColorMode::Chromosome => "chromosome palette",
                    GwasColorMode::Alternating => "alternating chromosome",
                    GwasColorMode::Uniform => "uniform",
                }
            ),
        ),
        (
            "Query provenance".to_owned(),
            format!(
                "{} retained / {} examined · {} missing-p rows ignored{}",
                provenance.records_retained,
                provenance.records_examined,
                provenance.source_rows_ignored,
                if provenance.records_truncated {
                    " · positional strongest-point cap applied"
                } else {
                    " · complete"
                }
            ),
        ),
    ];
    fields.extend(
        record
            .fields
            .iter()
            .map(|(key, value)| (format!("Source column · {key}"), value.clone())),
    );
    fields
}

pub(crate) fn copy_number_inspector_fields(
    inspector: &CopyNumberInspectorSnapshot,
) -> Vec<(String, String)> {
    copy_number_inspector_document(inspector).flatten_automation_fields()
}

pub(crate) fn copy_number_inspector_document(
    inspector: &CopyNumberInspectorSnapshot,
) -> InspectorDocument {
    let legacy_fields = copy_number_inspector_legacy_fields(inspector);
    let segment = &inspector.query.segments[inspector.segment_index];
    let sample = inspector
        .query
        .samples
        .get(segment.sample_index)
        .map_or("Copy number", String::as_str);
    let mut document = InspectorDocument::from_legacy_fields(
        format!(
            "copy-number:{}:{}",
            inspector.track_name, inspector.segment_index
        ),
        sample,
        legacy_fields.clone(),
    );
    document.header.source = Some(inspector.track_name.clone());
    document.header.badges.push(InspectorBadge {
        label: "Copy number".to_owned(),
        tone: InspectorTone::Informative,
    });
    let mut fields = std::mem::take(&mut document.sections[0].fields);
    if inspector.settings.value_mode == CopyNumberValueMode::Automatic
        && let Some(field) = fields
            .iter_mut()
            .find(|field| field.label == "Value interpretation")
    {
        field.provenance = InspectorProvenance::Inferred(
            "value semantics inferred from the loaded source".to_owned(),
        );
    }
    let provenance = take_inspector_fields(&mut fields, |field| field.label == "Query provenance");
    let ordering = take_inspector_fields(&mut fields, |field| {
        matches!(field.label.as_str(), "Row order" | "Sort locus")
    });
    document.sections = vec![
        InspectorSection::new("copy-number-segment", "Segment", 0).with_fields(fields),
        InspectorSection::new("copy-number-order", "Display order", 20)
            .collapsed()
            .with_fields(ordering),
        InspectorSection::new("copy-number-provenance", "Query provenance", 30)
            .collapsed()
            .with_fields(provenance),
    ];
    if inspector.query.provenance.records_truncated
        || inspector.query.provenance.sort_records_truncated
    {
        document.notices.push(InspectorNotice {
            id: "copy-number-query-bound".to_owned(),
            tone: InspectorTone::Warning,
            message: "The copy-number query or sort evidence reached a resource bound; the selected segment value remains exact.".to_owned(),
        });
    }
    add_standard_document_actions(&mut document);
    present_copy_number(&mut document, inspector);
    document.preserve_automation_fields(&legacy_fields);
    document
}

fn copy_number_inspector_legacy_fields(
    inspector: &CopyNumberInspectorSnapshot,
) -> Vec<(String, String)> {
    let segment = &inspector.query.segments[inspector.segment_index];
    let sample = inspector
        .query
        .samples
        .get(segment.sample_index)
        .map_or("unavailable", String::as_str);
    let semantics = effective_copy_number_semantics_for_settings(
        &inspector.settings,
        inspector.query.inferred_value_semantics,
    );
    let order = copy_number_sample_order(
        inspector.query.samples.len(),
        &inspector.query.sample_sort_values,
        inspector.settings.sort_mode,
    );
    // The rank in the track's own order; attribute sorting and filtering reorder the rows
    // by the sample table, which this view does not hold, so no rank is given then.
    let rank = order
        .iter()
        .position(|candidate| *candidate == segment.sample_index)
        .map(|rank| rank.saturating_add(1))
        .filter(|_| inspector.settings.cohort.is_default());
    let provenance = inspector.query.provenance;
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        ("Sample".to_owned(), sample.to_owned()),
        (
            "Segment".to_owned(),
            format!(
                "{}-{} ({} bp; one-based display)",
                segment.start.saturating_add(1),
                segment.end,
                segment.end.saturating_sub(segment.start)
            ),
        ),
        ("Value".to_owned(), segment.value.to_string()),
        (
            "Markers".to_owned(),
            segment
                .marker_count
                .map_or_else(|| "not supplied".to_owned(), |count| count.to_string()),
        ),
        (
            "Value interpretation".to_owned(),
            match semantics {
                rgv_hts::CopyNumberValueSemantics::LogRatio => {
                    "log ratio; neutral baseline 0".to_owned()
                }
                rgv_hts::CopyNumberValueSemantics::Absolute => {
                    "absolute copy number; neutral baseline 2".to_owned()
                }
            },
        ),
        (
            "Row order".to_owned(),
            match inspector.settings.sort_mode {
                CopyNumberSortMode::FileOrder => format!("file order; row {}", rank.unwrap_or(0)),
                CopyNumberSortMode::Amplification => {
                    format!("amplification descending; row {}", rank.unwrap_or(0))
                }
                CopyNumberSortMode::Deletion => {
                    format!("deletion ascending; row {}", rank.unwrap_or(0))
                }
            },
        ),
        (
            "Query provenance".to_owned(),
            format!(
                "{} retained / {} examined · {} ignored source rows{}",
                provenance.records_retained,
                provenance.records_examined,
                provenance.source_rows_ignored,
                if provenance.records_truncated {
                    " · segment cap reached"
                } else {
                    " · complete"
                }
            ),
        ),
    ];
    if let Some(locus) = &inspector.settings.sort_locus
        && inspector.settings.sort_mode != CopyNumberSortMode::FileOrder
    {
        fields.push((
            "Sort locus".to_owned(),
            format!(
                "{}:{}-{} · base-weighted mean{}",
                locus.contig,
                locus.start.saturating_add(1),
                locus.end,
                if provenance.sort_records_truncated {
                    " · capped"
                } else {
                    ""
                }
            ),
        ));
    }
    fields
}

pub(crate) fn mutation_inspector_fields(
    inspector: &MutationInspectorSnapshot,
) -> Vec<(String, String)> {
    mutation_inspector_document(inspector).flatten_automation_fields()
}

#[allow(clippy::too_many_lines)]
pub(crate) fn mutation_inspector_document(
    inspector: &MutationInspectorSnapshot,
) -> InspectorDocument {
    let record = &inspector.query.records[inspector.record_index];
    let legacy_fields = mutation_inspector_legacy_fields(inspector);
    let mut document = InspectorDocument::from_legacy_fields(
        format!(
            "mutation:{}:{}:{}",
            inspector.track_name, inspector.contig, inspector.record_index
        ),
        if record.gene.is_empty() {
            "Mutation"
        } else {
            &record.gene
        },
        legacy_fields.clone(),
    );
    document.header.subtitle = Some(format!(
        "{} · {}",
        record.classification, record.variant_type
    ));
    document.header.source = Some(inspector.track_name.clone());
    document.header.location = Some(InspectorLocation {
        contig: inspector.contig.clone(),
        start: record.start,
        end: record.end.max(record.start.saturating_add(1)),
        strand: None,
        display: if record.insertion_boundary {
            format!(
                "{}: insertion boundary {}–{}",
                inspector.contig, record.source_start, record.source_end
            )
        } else {
            format!(
                "{}:{}–{}",
                inspector.contig, record.source_start, record.source_end
            )
        },
    });
    document.header.badges.push(InspectorBadge {
        label: "Mutation".to_owned(),
        tone: InspectorTone::Informative,
    });
    document.raw_fields = record
        .annotations
        .iter()
        .enumerate()
        .map(|(index, annotation)| {
            let key = inspector
                .query
                .headers
                .get(usize::from(annotation.column_index))
                .cloned()
                .unwrap_or_else(|| format!("MAF column {}", annotation.column_index + 1));
            InspectorField::new(
                format!("maf-annotation-{index}"),
                &key,
                InspectorValue::RawKeyValue {
                    key: key.clone(),
                    value: annotation.value.clone(),
                },
            )
            .with_copy_value(&annotation.value)
            .with_provenance(if annotation.truncated {
                InspectorProvenance::Truncated {
                    displayed: annotation.value.len(),
                    total: None,
                    reason: "source annotation resource limit".to_owned(),
                }
            } else {
                InspectorProvenance::Source
            })
        })
        .collect();
    let mut fields = std::mem::take(&mut document.sections[0].fields);
    let provenance = take_inspector_fields(&mut fields, |field| field.label == "Query provenance");
    fields.retain(|field| {
        !field.label.starts_with("MAF · ") && !field.label.starts_with("MAF column ")
    });
    document.sections = vec![
        InspectorSection::new("mutation-summary", "Mutation", 0).with_fields(fields),
        InspectorSection::new("mutation-provenance", "Query provenance", 30)
            .collapsed()
            .with_fields(provenance),
    ];
    let omitted_annotations = record.annotation_values_omitted;
    let provenance = inspector.query.provenance;
    if omitted_annotations > 0
        || provenance.header_columns_omitted > 0
        || provenance.annotation_values_truncated > 0
        || provenance.records_truncated
    {
        document.notices.push(InspectorNotice {
            id: "mutation-resource-bounds".to_owned(),
            tone: InspectorTone::Warning,
            message: format!(
                "Bounded mutation evidence: {omitted_annotations} record annotations omitted · {} header columns omitted · {} values truncated{}",
                provenance.header_columns_omitted,
                provenance.annotation_values_truncated,
                if provenance.records_truncated {
                    " · record limit reached"
                } else {
                    ""
                }
            ),
        });
    }
    add_standard_document_actions(&mut document);
    present_mutation(&mut document, inspector);
    document.preserve_automation_fields(&legacy_fields);
    document
}

fn mutation_inspector_legacy_fields(
    inspector: &MutationInspectorSnapshot,
) -> Vec<(String, String)> {
    let record = &inspector.query.records[inspector.record_index];
    let sample = inspector
        .query
        .samples
        .get(record.sample_index)
        .map_or("unavailable", String::as_str);
    let provenance = inspector.query.provenance;
    let mut fields = vec![
        ("Track".to_owned(), inspector.track_name.clone()),
        ("Sample".to_owned(), sample.to_owned()),
        (
            "Mutation".to_owned(),
            if record.insertion_boundary {
                format!(
                    "{}: Start_Position {} / End_Position {} (insertion boundary)",
                    inspector.contig, record.source_start, record.source_end
                )
            } else {
                format!(
                    "{}:{}-{} (one-based display)",
                    inspector.contig, record.source_start, record.source_end
                )
            },
        ),
        ("Gene".to_owned(), record.gene.clone()),
        ("Classification".to_owned(), record.classification.clone()),
        ("Variant type".to_owned(), record.variant_type.clone()),
        ("Reference allele".to_owned(), record.reference.clone()),
        (
            "Tumour allele 1".to_owned(),
            record.tumor_allele_one.clone(),
        ),
        (
            "Tumour allele 2".to_owned(),
            record.tumor_allele_two.clone(),
        ),
    ];
    for annotation in &record.annotations {
        let label = inspector
            .query
            .headers
            .get(usize::from(annotation.column_index))
            .map_or_else(
                || format!("MAF column {}", usize::from(annotation.column_index) + 1),
                |header| format!("MAF · {header}"),
            );
        fields.push((
            label,
            if annotation.truncated {
                format!("{}… [value truncated]", annotation.value)
            } else {
                annotation.value.clone()
            },
        ));
    }
    fields.push((
        "Query provenance".to_owned(),
        format!(
            "{} retained / {} examined · {} ignored source rows{}",
            provenance.records_retained,
            provenance.records_examined,
            provenance.source_rows_ignored,
            if provenance.records_truncated {
                " · mutation cap reached"
            } else {
                " · complete"
            }
        ),
    ));
    fields.push((
        "Annotation provenance".to_owned(),
        format!(
            "{} omitted header columns · {} truncated/omitted values · {:.2} MiB retained source annotations",
            provenance.header_columns_omitted,
            provenance.annotation_values_truncated,
            provenance.source_annotation_bytes as f64 / (1_024.0 * 1_024.0)
        ),
    ));
    fields
}

/// Sets what is said first about a GWAS association: its p-value and strength as tiles, its
/// strength against the significance line as a scale, and how it stands among its
/// neighbours.
fn present_association(document: &mut InspectorDocument, inspector: &GwasInspectorSnapshot) {
    use crate::inspection::document::{InspectorStat, InspectorVisual, InspectorVisualKind};
    use crate::inspection::presentation::{counted, drop_fields, set_stats};
    /// −log10 of 5 × 10⁻⁸, the conventional genome-wide line.
    const SIGNIFICANCE: f32 = 7.301;
    const NEIGHBOURHOOD: u64 = 500_000;
    let record = &inspector.query.records[inspector.record_index];
    document.header.kind = Some("Association".to_owned());
    document.header.subtitle = None;
    document.header.size = None;
    if record.minus_log10_p >= SIGNIFICANCE {
        document.header.badges.push(InspectorBadge {
            label: "Genome-wide significant".to_owned(),
            tone: InspectorTone::Positive,
        });
    } else if record.minus_log10_p >= 5.0 {
        document.header.badges.push(InspectorBadge {
            label: "Suggestive".to_owned(),
            tone: InspectorTone::Neutral,
        });
    }
    let column = |names: &[&str]| {
        record.fields.iter().find_map(|(key, value)| {
            names
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name))
                .then(|| value.clone())
                .filter(|value| !value.trim().is_empty())
        })
    };
    set_stats(
        document,
        vec![
            Some(InspectorStat::new(
                "P value",
                format!("{:.1e}", record.p_value),
            )),
            Some(InspectorStat::new(
                "−log10 p",
                format!("{:.1}", record.minus_log10_p),
            )),
            column(&["beta", "effect", "b"])
                .map(|effect| InspectorStat::new("Effect", effect))
                .or_else(|| {
                    column(&["or", "odds_ratio", "oddsratio"])
                        .map(|ratio| InspectorStat::new("Odds ratio", ratio))
                }),
        ],
    );
    let top = if inspector.settings.maximum_score > 0.0 {
        inspector.settings.maximum_score
    } else {
        15.0
    }
    .max(record.minus_log10_p)
    .max(SIGNIFICANCE + 1.0);
    document.visual = Some(InspectorVisual {
        title: "Strength".to_owned(),
        note: Some(format!("−log10 p = {:.1}", record.minus_log10_p)),
        kind: InspectorVisualKind::Scale {
            fraction: record.minus_log10_p / top,
            range: None,
            threshold: Some(SIGNIFICANCE / top),
            diverging: false,
            labels: [
                "0".to_owned(),
                "significance line, 7.3".to_owned(),
                format!("{top:.0}"),
            ],
        },
        caption: None,
    });
    // Among what is loaded: whether anything nearby is stronger, and how many nearby pass
    // the line.
    let nearby = inspector
        .query
        .records
        .iter()
        .enumerate()
        .filter(|(index, other)| {
            *index != inspector.record_index
                && other.contig == record.contig
                && other.position.abs_diff(record.position) <= NEIGHBOURHOOD
        })
        .map(|(_, other)| other.minus_log10_p)
        .collect::<Vec<_>>();
    let stronger = nearby
        .iter()
        .filter(|score| **score > record.minus_log10_p)
        .count() as u64;
    let significant = nearby
        .iter()
        .filter(|score| **score >= SIGNIFICANCE)
        .count() as u64;
    document.sections.insert(
        1.min(document.sections.len()),
        InspectorSection::new("gwas-nearby", "Nearby, among what is loaded", 10).with_fields(vec![
            InspectorField::new(
                "stronger",
                "Stronger within 500 kb",
                InspectorValue::Text(if stronger == 0 {
                    "None: this is the lead".to_owned()
                } else {
                    counted(stronger, "association")
                }),
            )
            .with_provenance(InspectorProvenance::Aggregated(
                "counted over the associations loaded for this view".to_owned(),
            )),
            InspectorField::new(
                "significant",
                "Significant within 500 kb",
                InspectorValue::Text(if significant == 0 {
                    "None".to_owned()
                } else {
                    counted(significant, "other")
                }),
            ),
        ]),
    );
    // The header names it and the tiles give its strength.
    drop_fields(document, &["Track", "Location", "Association", "-log10(p)"]);
    if let Some(summary) = document.sections.first_mut() {
        "Details".clone_into(&mut summary.title);
    }
}

/// Sets what is said first about a copy-number segment: its value, the copies that means
/// and its markers as tiles, its place between loss and gain as a scale, and how the other
/// samples stand at the same place.
fn present_copy_number(document: &mut InspectorDocument, inspector: &CopyNumberInspectorSnapshot) {
    use crate::inspection::document::{InspectorStat, InspectorVisual, InspectorVisualKind};
    use crate::inspection::presentation::{drop_fields, grouped, set_stats, span_label};
    let segment = &inspector.query.segments[inspector.segment_index];
    let settings = &inspector.settings;
    document.header.kind = Some("Copy number".to_owned());
    document.header.badges.clear();
    document.header.size = Some(span_label(segment.end.saturating_sub(segment.start)));
    let state = |value: f32| {
        if value <= settings.deletion_threshold {
            -1
        } else if value >= settings.amplification_threshold {
            1
        } else {
            0
        }
    };
    document.header.badges.push(match state(segment.value) {
        -1 => InspectorBadge {
            label: "Loss".to_owned(),
            tone: InspectorTone::Informative,
        },
        1 => InspectorBadge {
            label: "Gain".to_owned(),
            tone: InspectorTone::Warning,
        },
        _ => InspectorBadge {
            label: "Neutral".to_owned(),
            tone: InspectorTone::Neutral,
        },
    });
    // A log ratio is about zero; an absolute copy number about two.
    let log_ratio = match settings.value_mode {
        CopyNumberValueMode::LogRatio => true,
        CopyNumberValueMode::Absolute => false,
        CopyNumberValueMode::Automatic => settings.deletion_threshold < 0.0 || segment.value < 0.0,
    };
    set_stats(
        document,
        vec![
            Some(InspectorStat::new(
                if log_ratio { "Log2 ratio" } else { "Copies" },
                format!("{:.2}", segment.value).replace('-', "−"),
            )),
            log_ratio.then(|| {
                InspectorStat::new(
                    "Copies, about",
                    format!("{:.1}", 2.0 * 2.0_f32.powf(segment.value)),
                )
            }),
            segment
                .marker_count
                .map(|markers| InspectorStat::new("Markers", grouped(markers))),
        ],
    );
    let (low, high) = if log_ratio { (-2.0, 2.0) } else { (0.0, 4.0) };
    document.visual = Some(InspectorVisual {
        title: "On the scale".to_owned(),
        note: Some("loss · neutral · gain".to_owned()),
        kind: InspectorVisualKind::Scale {
            fraction: ((segment.value - low) / (high - low)).clamp(0.0, 1.0),
            range: None,
            threshold: None,
            diverging: true,
            labels: if log_ratio {
                ["−2".to_owned(), "0".to_owned(), "+2".to_owned()]
            } else {
                ["0".to_owned(), "2".to_owned(), "4".to_owned()]
            },
        },
        caption: None,
    });
    // The other samples at the middle of this segment, among what is loaded.
    let middle = segment.start + (segment.end - segment.start) / 2;
    let mut states = vec![None; inspector.query.samples.len()];
    for other in &inspector.query.segments {
        if other.start <= middle
            && middle < other.end
            && let Some(slot) = states.get_mut(other.sample_index)
        {
            *slot = Some(state(other.value));
        }
    }
    let with = |wanted: i32| {
        states
            .iter()
            .filter(|state| **state == Some(wanted))
            .count()
    };
    let samples = states.iter().flatten().count();
    if samples > 1 {
        document.sections.insert(
            1.min(document.sections.len()),
            InspectorSection::new("copy-number-cohort", "Across the samples here", 10).with_fields(
                vec![
                    InspectorField::new(
                        "losses",
                        "With a loss",
                        InspectorValue::Text(format!("{} of {samples}", with(-1))),
                    ),
                    InspectorField::new(
                        "gains",
                        "With a gain",
                        InspectorValue::Text(format!("{} of {samples}", with(1))),
                    ),
                    InspectorField::new(
                        "neutral",
                        "Neutral",
                        InspectorValue::Text(format!("{} of {samples}", with(0))),
                    ),
                ],
            ),
        );
    }
    drop_fields(document, &["Track", "Sample", "Value", "Markers"]);
    if let Some(summary) = document.sections.first_mut() {
        "Details".clone_into(&mut summary.title);
    }
}

/// Sets what is said first about a mutation: the gene and protein change as its name, its
/// read support as tiles and a bar, and how often the gene is hit across the samples.
fn present_mutation(document: &mut InspectorDocument, inspector: &MutationInspectorSnapshot) {
    use crate::inspection::document::{InspectorPart, InspectorStat};
    use crate::inspection::presentation::{
        GREEN, MATCH_COLOR, drop_fields, grouped, parts_visual, percent, set_stats,
    };
    let record = &inspector.query.records[inspector.record_index];
    let annotation = |names: &[&str]| {
        record.annotations.iter().find_map(|annotation| {
            let header = inspector
                .query
                .headers
                .get(usize::from(annotation.column_index))?;
            (names.iter().any(|name| header.eq_ignore_ascii_case(name))
                && !annotation.value.trim().is_empty()
                && annotation.value != ".")
                .then(|| annotation.value.clone())
        })
    };
    document.header.kind = Some("Mutation".to_owned());
    document.header.subtitle = None;
    document.header.badges.clear();
    // Named by its gene and what it does to the protein; failing those, by the kind of
    // change, which then is not repeated as a tag. A plain .mut file has no gene column of
    // its own, so one that names itself the gene is taken from its extra columns.
    let gene = if record.gene.is_empty() {
        annotation(&["gene", "gene_symbol", "symbol"]).unwrap_or_default()
    } else {
        record.gene.clone()
    };
    let change = annotation(&["HGVSp_Short", "Protein_Change", "HGVSp"]);
    let kind_of_change = record.classification.replace('_', " ");
    let titled_by_kind = change.is_none() && gene.is_empty() && !kind_of_change.is_empty();
    document.header.title = match (gene.is_empty(), change) {
        (false, Some(change)) => format!("{gene} {change}"),
        (false, None) => gene,
        (true, Some(change)) => change,
        (true, None) if titled_by_kind => kind_of_change.clone(),
        (true, None) => document.header.title.clone(),
    };
    let tags = [
        (!titled_by_kind).then_some(kind_of_change),
        Some(record.variant_type.clone()),
    ];
    for label in tags.into_iter().flatten().filter(|label| !label.is_empty()) {
        document.header.badges.push(InspectorBadge {
            label,
            tone: InspectorTone::Neutral,
        });
    }
    if let Some(sample) = inspector.query.samples.get(record.sample_index) {
        document.header.badges.push(InspectorBadge {
            label: sample.clone(),
            tone: InspectorTone::Neutral,
        });
    }
    let count = |names: &[&str]| annotation(names).and_then(|value| value.parse::<u64>().ok());
    let alternate = count(&["t_alt_count"]);
    let reference = count(&["t_ref_count"]);
    let depth = count(&["t_depth"]).or_else(|| Some(alternate? + reference?));
    set_stats(
        document,
        vec![
            alternate
                .zip(depth)
                .filter(|(_, depth)| *depth > 0)
                .map(|(alternate, depth)| {
                    InspectorStat::new(
                        "Allele fraction",
                        percent(alternate as f64, depth as f64).trim_end_matches('%'),
                    )
                    .with_unit("%")
                }),
            alternate.map(|reads| InspectorStat::new("Variant reads", grouped(reads))),
            depth.map(|depth| InspectorStat::new("Depth", grouped(depth))),
        ],
    );
    if let Some((alternate, depth)) = alternate.zip(depth).filter(|(_, depth)| *depth > 0) {
        let reference = reference.unwrap_or_else(|| depth.saturating_sub(alternate));
        document.visual = Some(parts_visual(
            "Tumour reads",
            None,
            vec![
                InspectorPart::new(
                    "Reference",
                    grouped(reference),
                    reference as f32,
                    MATCH_COLOR,
                ),
                InspectorPart::new("Variant", grouped(alternate), alternate as f32, GREEN),
            ],
            true,
            None,
        ));
    }
    // The same gene across the samples, among the mutations loaded for this view.
    if !record.gene.is_empty() && inspector.query.samples.len() > 1 {
        let hit = inspector
            .query
            .records
            .iter()
            .filter(|other| other.gene == record.gene)
            .map(|other| other.sample_index)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        document.sections.insert(
            1.min(document.sections.len()),
            InspectorSection::new("mutation-cohort", "In what is loaded", 10).with_fields(vec![
                InspectorField::new(
                    "gene-hit",
                    format!("Samples with a {} mutation here", record.gene),
                    InspectorValue::Text(format!("{hit} of {}", inspector.query.samples.len())),
                ),
            ]),
        );
    }
    // The header gives its place, its sample and what kind of change it is; a file that
    // leaves a column empty leaves no row for it.
    drop_fields(
        document,
        &[
            "Track",
            "Sample",
            "Classification",
            "Variant type",
            "Mutation",
            "Gene",
        ],
    );
    crate::inspection::presentation::drop_empty_answers(document);
    crate::inspection::presentation::tuck_away(
        document,
        "mutation-annotation-provenance",
        "Annotation provenance",
        &["Annotation provenance"],
    );
    if let Some(summary) = document.sections.first_mut() {
        "Details".clone_into(&mut summary.title);
    }
}

/// Sets what is said first about a feature: its kind, its size beside its place, its exons
/// and lengths as tiles, and its exons and introns as a bar.
fn present_feature(document: &mut InspectorDocument, record: &rgv_hts::FeatureRecord) {
    use crate::inspection::document::{InspectorPart, InspectorStat};
    use crate::inspection::presentation::{
        DEEP_BLUE, MATCH_COLOR, SPLICE_COLOR, counted, drop_fields, grouped, parts_visual,
        set_stats, span_label,
    };
    let kind = record.feature_type.as_deref().unwrap_or("Feature");
    document.header.kind = Some(match kind.to_ascii_lowercase().as_str() {
        "mrna" | "transcript" | "primary_transcript" => "Transcript".to_owned(),
        "cds" => "Coding sequence".to_owned(),
        other => other.replace('_', " "),
    });
    let length = record.end.saturating_sub(record.start);
    document.header.size = Some(span_label(length));
    // The kind is said once, above the name.
    let said =
        |label: &str| label.eq_ignore_ascii_case(kind) || label.eq_ignore_ascii_case("feature");
    document.header.badges.retain(|badge| !said(&badge.label));
    if document.header.subtitle.as_deref().is_some_and(said) {
        document.header.subtitle = None;
    }
    if let Some(location) = &mut document.header.location {
        // The strand and the length are said beside it, not in it.
        if let Some((place, _)) = location.display.split_once(" · ") {
            location.display = place.to_owned();
        }
    }
    match record.strand {
        rgv_hts::Strand::Forward => document.header.badges.push(InspectorBadge {
            label: "Forward strand".to_owned(),
            tone: InspectorTone::Neutral,
        }),
        rgv_hts::Strand::Reverse => document.header.badges.push(InspectorBadge {
            label: "Reverse strand".to_owned(),
            tone: InspectorTone::Neutral,
        }),
        rgv_hts::Strand::Unstranded => {}
    }
    let mut blocks = record.blocks.clone();
    blocks.sort_unstable();
    let exonic = blocks
        .iter()
        .map(|(start, end)| end.saturating_sub(*start))
        .sum::<u64>();
    let coding = record.coding_interval.map(|(coding_start, coding_end)| {
        blocks
            .iter()
            .map(|(start, end)| {
                (*end)
                    .min(coding_end)
                    .saturating_sub((*start).max(coding_start))
            })
            .sum::<u64>()
    });
    let tile = |label: &str, bases: u64| {
        let text = span_label(bases);
        let (value, unit) = text.split_once(' ').unwrap_or((text.as_str(), ""));
        InspectorStat::new(label, value).with_unit(unit)
    };
    if blocks.len() > 1 {
        set_stats(
            document,
            vec![
                Some(InspectorStat::new("Exons", grouped(blocks.len() as u64))),
                Some(tile("Transcript", exonic)),
                coding
                    .filter(|bases| *bases > 0)
                    .map(|bases| InspectorStat::new("Protein", grouped(bases / 3)).with_unit("aa")),
            ],
        );
        // Exons at their own lengths; introns drawn short, so the exons can be seen.
        let introns = blocks.len() - 1;
        let intron_weight = (exonic as f32 / introns as f32).max(1.0);
        let mut parts = Vec::with_capacity(blocks.len() * 2);
        for (index, (start, end)) in blocks.iter().enumerate() {
            if index > 0 {
                let gap = start.saturating_sub(blocks[index - 1].1);
                parts.push(InspectorPart::new(
                    "Intron",
                    String::new(),
                    (gap as f32).min(intron_weight),
                    SPLICE_COLOR,
                ));
            }
            let is_coding = record
                .coding_interval
                .is_some_and(|(coding_start, coding_end)| {
                    *end > coding_start && *start < coding_end
                });
            parts.push(InspectorPart::new(
                "Exon",
                String::new(),
                end.saturating_sub(*start) as f32,
                if is_coding { DEEP_BLUE } else { MATCH_COLOR },
            ));
        }
        document.visual = Some(parts_visual(
            "Structure",
            Some(counted(blocks.len() as u64, "exon")),
            parts,
            false,
            Some(
                if coding.is_some_and(|bases| bases > 0) {
                    "Coding exons in blue; introns drawn short."
                } else {
                    "Introns drawn short."
                }
                .to_owned(),
            ),
        ));
    } else {
        set_stats(
            document,
            vec![
                Some(tile("Length", length)),
                record
                    .score
                    .map(|score| InspectorStat::new("Score", format!("{score}"))),
            ],
        );
    }
    drop_fields(document, &["Track", "Location", "Strand", "Type"]);
    if blocks.len() <= 1 && record.score.is_some() {
        // The tile says it.
        drop_fields(document, &["Score"]);
    }
}

/// Sets what is said first about an interaction: its score and the distance it spans as
/// tiles, and how many other interactions share one of its ends.
fn present_interaction(document: &mut InspectorDocument, inspector: &InteractionInspectorSnapshot) {
    use crate::inspection::document::InspectorStat;
    use crate::inspection::presentation::{counted, drop_fields, set_stats, span_label};
    let record = &inspector.query.records[inspector.record_index];
    document.header.kind = Some("Interaction".to_owned());
    document.header.badges.clear();
    document.header.subtitle = Some(
        if record.directional {
            "Directed"
        } else {
            "Undirected"
        }
        .to_owned(),
    );
    let same_contig = record.source.contig == record.target.contig;
    document.header.badges.push(InspectorBadge {
        label: if same_contig {
            "Same chromosome"
        } else {
            "Between chromosomes"
        }
        .to_owned(),
        tone: if same_contig {
            InspectorTone::Neutral
        } else {
            InspectorTone::Warning
        },
    });
    let middle = |end: &rgv_hts::InteractionEndpoint| end.start + (end.end - end.start) / 2;
    let distance = same_contig.then(|| middle(&record.source).abs_diff(middle(&record.target)));
    // Its place is the whole of what it joins, when that is one stretch of one chromosome.
    if same_contig {
        let start = record.source.start.min(record.target.start);
        let end = record.source.end.max(record.target.end);
        document.header.location = Some(InspectorLocation {
            contig: record.source.contig.clone(),
            start,
            end,
            strand: None,
            display: format!("{}:{}–{}", record.source.contig, start + 1, end),
        });
        document.header.size = Some(span_label(end - start));
    } else {
        document.header.location = None;
        document.header.size = None;
    }
    set_stats(
        document,
        vec![
            record
                .score
                .map(|score| InspectorStat::new("Score", format!("{score}"))),
            distance.map(|bases| {
                let text = span_label(bases);
                let (value, unit) = text.split_once(' ').unwrap_or((text.as_str(), ""));
                InspectorStat::new("Distance", value).with_unit(unit)
            }),
            record
                .value
                .map(|value| InspectorStat::new("Value", format!("{value:.3}"))),
        ],
    );
    // Other interactions, among those loaded, with an end on one of this one's ends.
    let overlaps = |a: &rgv_hts::InteractionEndpoint, b: &rgv_hts::InteractionEndpoint| {
        a.contig == b.contig && a.start < b.end && b.start < a.end
    };
    let sharing = inspector
        .query
        .records
        .iter()
        .enumerate()
        .filter(|(index, other)| {
            *index != inspector.record_index
                && [&other.source, &other.target]
                    .into_iter()
                    .any(|end| overlaps(end, &record.source) || overlaps(end, &record.target))
        })
        .count() as u64;
    if let Some(summary) = document.sections.first_mut() {
        "Details".clone_into(&mut summary.title);
        summary.fields.push(
            InspectorField::new(
                "shared-ends",
                "Sharing an end with it",
                InspectorValue::Text(if sharing == 0 {
                    "None among those loaded".to_owned()
                } else {
                    counted(sharing, "other interaction")
                }),
            )
            .with_provenance(InspectorProvenance::Aggregated(
                "counted over the interactions loaded for this view".to_owned(),
            )),
        );
    }
    if let Some(ends) = document
        .sections
        .iter_mut()
        .find(|section| section.id == "interaction-endpoints")
    {
        "The two ends".clone_into(&mut ends.title);
    }
    drop_fields(document, &["Track", "Directionality", "Name"]);
    if record.score.is_some() || record.value.is_some() {
        // The tiles say them.
        drop_fields(document, &["Score / value"]);
    }
    crate::inspection::presentation::drop_empty_answers(document);
}

/// Sets what is said first about a signal value: the value as its name, where it stands
/// among the values in view as tiles and a scale.
fn present_signal(document: &mut InspectorDocument, inspector: &QuantitativeInspectorSnapshot) {
    use crate::inspection::document::{InspectorStat, InspectorVisual, InspectorVisualKind};
    use crate::inspection::presentation::{drop_fields, set_stats, span_label};
    let record = &inspector.query.records[inspector.record_index];
    let number = |value: f32| {
        let text = if value.abs() >= 100.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.2}")
        };
        text.replace('-', "−")
    };
    document.header.kind = Some("Signal".to_owned());
    document.header.title = number(record.value);
    document.header.subtitle = None;
    // Where the value is from: one base, or the stretch the source gave it for.
    let bases = record.end.saturating_sub(record.start);
    document.header.size = Some(if bases <= 1 {
        format!("at position {}", record.start + 1)
    } else {
        format!(
            "over {}–{} · {}",
            record.start + 1,
            record.end,
            span_label(bases)
        )
    });
    let finite = inspector
        .query
        .records
        .iter()
        .map(|record| record.value)
        .filter(|value| value.is_finite());
    let (lowest, highest) = finite
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        });
    if lowest.is_finite() && highest > lowest {
        set_stats(
            document,
            vec![
                Some(InspectorStat::new("Value", number(record.value))),
                Some(InspectorStat::new("Lowest in view", number(lowest))),
                Some(InspectorStat::new("Highest in view", number(highest))),
            ],
        );
        document.visual = Some(InspectorVisual {
            title: "Against the view".to_owned(),
            note: None,
            kind: InspectorVisualKind::Scale {
                fraction: (record.value - lowest) / (highest - lowest),
                range: None,
                threshold: None,
                diverging: false,
                labels: [number(lowest), String::new(), number(highest)],
            },
            caption: None,
        });
    } else {
        set_stats(
            document,
            vec![Some(InspectorStat::new("Value", number(record.value)))],
        );
    }
    drop_fields(document, &["Track"]);
}
