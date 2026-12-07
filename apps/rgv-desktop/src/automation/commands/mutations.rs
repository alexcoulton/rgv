use crate::action::translate::{AlignmentOption, TrackLabelEdit};
use crate::automation::commands::evidence::{automation_locus, bounded_automation_text};
use crate::automation::{
    automation_bool, automation_f32, automation_inspector_export, automation_name,
    automation_optional_name, automation_optional_u64, automation_u8, automation_u32,
    automation_u64,
};
use crate::inspection::model::{InspectorSnapshot, RetainedEvidenceSnapshot};
use crate::{Viewer, ui};
use anyhow::Result;
use rgv_automation::{
    AutomationEvidenceField, AutomationOptionScope, AutomationSelectionGranularity,
    AutomationSelectionKind, AutomationSetting, AutomationViewportOperation,
};
use rgv_core::{
    CoverageScaleTransform, PanelId, PresentationNodeId, ReadStackingMode, TrackId, TrackIntent,
};
use std::time::Instant;

/// Resolves the alignment track a per-track automation setting addresses. A named track must
/// be an open alignment track; an unnamed one is the primary alignment, as before the settings
/// could name a track.
pub(crate) fn automation_alignment_target(
    named: Option<TrackId>,
    primary: TrackId,
    is_alignment_track: impl Fn(TrackId) -> bool,
) -> Result<TrackId> {
    match named {
        None => Ok(primary),
        Some(track_id) if is_alignment_track(track_id) => Ok(track_id),
        Some(track_id) => anyhow::bail!("alignment track {} was not found", track_id.get()),
    }
}

/// Sets one `cohort_*` option from its JSON value. False when `key` is not one.
fn set_cohort_option(
    cohort: &mut rgv_core::CohortSampleSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<bool> {
    match key {
        "cohort_sort_columns" => {
            cohort.sort_columns = match value {
                serde_json::Value::Null => Vec::new(),
                serde_json::Value::Array(columns) => columns
                    .iter()
                    .map(|column| automation_name(column, key))
                    .collect::<Result<Vec<_>>>()?,
                other => automation_name(other, key)?
                    .split(',')
                    .map(|column| column.trim().to_owned())
                    .filter(|column| !column.is_empty())
                    .collect(),
            };
        }
        "cohort_sort_descending" => cohort.sort_descending = automation_bool(value, key)?,
        "cohort_group_column" => {
            cohort.group_column = (!value.is_null())
                .then(|| automation_name(value, key))
                .transpose()?;
        }
        "cohort_filters" => {
            cohort.filters = if value.is_null() {
                Vec::new()
            } else {
                serde_json::from_value(value.clone()).map_err(|error| {
                    anyhow::anyhow!(
                        "{key} is a list of {{\"column\", \"value\", \"operator\"}}: {error}"
                    )
                })?
            };
        }
        "cohort_filter_match_any" => cohort.filter_match_any = automation_bool(value, key)?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// Sets one option of a copy-number track from its JSON value.
pub(crate) fn set_copy_number_option(
    settings: &mut rgv_core::CopyNumberTrackSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    if set_cohort_option(&mut settings.cohort, key, value)? {
        return Ok(());
    }
    match key {
        "copy_number_display_mode" => {
            settings.display_mode = serde_json::from_value(value.clone())
                .map_err(|_| anyhow::anyhow!("{key} is heatmap, bar, points or line"))?;
        }
        "copy_number_frequency_summary" => {
            settings.frequency_summary = automation_bool(value, key)?;
        }
        "copy_number_amplification_threshold" => {
            settings.amplification_threshold = automation_f32(value, key)?;
        }
        "copy_number_deletion_threshold" => {
            settings.deletion_threshold = automation_f32(value, key)?;
        }
        "copy_number_overlay_mutation_track" => {
            settings.overlay_mutation_track = if value.is_null() {
                None
            } else {
                let id = automation_u64(value, key)?;
                anyhow::ensure!(id > 0, "{key} is a positive track id or null");
                Some(TrackId::new(id))
            };
        }
        _ => anyhow::bail!("unknown copy-number option {key}"),
    }
    Ok(())
}

/// Sets one option of a mutation track from its JSON value.
pub(crate) fn set_mutation_option(
    settings: &mut rgv_core::MutationTrackSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    if set_cohort_option(&mut settings.cohort, key, value)? {
        return Ok(());
    }
    match key {
        "mutation_class_colors" => {
            settings.class_colors = if value.is_null() {
                std::collections::BTreeMap::new()
            } else {
                serde_json::from_value(value.clone()).map_err(|error| {
                    anyhow::anyhow!("{key} maps class names to [red, green, blue]: {error}")
                })?
            };
        }
        _ => anyhow::bail!("unknown mutation-track option {key}"),
    }
    Ok(())
}

/// Sets one `interaction_*` option of an interaction track from its JSON value.
pub(crate) fn set_interaction_option(
    settings: &mut rgv_core::InteractionTrackSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    let parsed = |what: &str| anyhow::anyhow!("{key} is not {what}");
    match key {
        "interaction_display_mode" => {
            settings.display_mode =
                serde_json::from_value(value.clone()).map_err(|_| parsed("a layout"))?;
        }
        "interaction_arc_height" => {
            settings.arc_height = serde_json::from_value(value.clone())
                .map_err(|_| parsed("proportional or nested"))?;
        }
        "interaction_endpoint_filter" => {
            settings.endpoint_filter = serde_json::from_value(value.clone())
                .map_err(|_| parsed("all, one_end_in_view or both_ends_in_view"))?;
        }
        "interaction_arc_direction" => {
            settings.arc_direction =
                serde_json::from_value(value.clone()).map_err(|_| parsed("up or down"))?;
        }
        "interaction_show_blocks" => settings.show_blocks = automation_bool(value, key)?,
        "interaction_show_labels" => settings.show_labels = automation_bool(value, key)?,
        "interaction_line_thickness" => {
            settings.line_thickness = u8::try_from(automation_u64(value, key)?)
                .map_err(|_| anyhow::anyhow!("{key} must be from 1 to 5"))?;
        }
        "interaction_opacity" => settings.opacity = automation_f32(value, key)?,
        "interaction_color" => {
            settings.color = if value.is_null() {
                None
            } else {
                let channels = value
                    .as_array()
                    .filter(|channels| channels.len() == 3)
                    .ok_or_else(|| parsed("[red, green, blue]"))?;
                let mut color = [0_u8; 3];
                for (slot, channel) in color.iter_mut().zip(channels) {
                    *slot = channel
                        .as_u64()
                        .and_then(|channel| u8::try_from(channel).ok())
                        .ok_or_else(|| parsed("[red, green, blue] of 0 to 255"))?;
                }
                Some(color)
            };
        }
        _ => anyhow::bail!("unknown interaction-track option {key}"),
    }
    Ok(())
}

/// Sets one `quantitative_*` option of a quantitative track from its JSON value.
pub(crate) fn set_quantitative_option(
    settings: &mut rgv_core::QuantitativeTrackSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    let color = |value: &serde_json::Value| -> Result<[u8; 4]> {
        let channels = value
            .as_array()
            .filter(|channels| matches!(channels.len(), 3 | 4))
            .ok_or_else(|| anyhow::anyhow!("{key} must be [red, green, blue] or with alpha"))?;
        let mut color = [255_u8; 4];
        for (slot, channel) in color.iter_mut().zip(channels) {
            *slot = channel
                .as_u64()
                .and_then(|channel| u8::try_from(channel).ok())
                .ok_or_else(|| anyhow::anyhow!("{key} channels must be 0 to 255"))?;
        }
        Ok(color)
    };
    match key {
        "quantitative_window_function" => {
            settings.window_function = serde_json::from_value(value.clone())
                .map_err(|_| anyhow::anyhow!("{key} is not a window function"))?;
        }
        "quantitative_display_mode" => {
            settings.display_mode = serde_json::from_value(value.clone())
                .map_err(|_| anyhow::anyhow!("{key} is not a display mode"))?;
        }
        "quantitative_flip_y" => settings.flip_y = automation_bool(value, key)?,
        "quantitative_normalize_coverage" => {
            settings.normalize_coverage = automation_bool(value, key)?;
        }
        "quantitative_baseline" => settings.baseline = automation_f32(value, key)?,
        "quantitative_guide_lines" => {
            let lines = match value {
                serde_json::Value::Null => Vec::new(),
                serde_json::Value::Array(values) => values
                    .iter()
                    .map(|value| automation_f32(value, key))
                    .collect::<Result<Vec<_>>>()?,
                other => vec![automation_f32(other, key)?],
            };
            anyhow::ensure!(
                lines.len() <= rgv_core::MAX_QUANTITATIVE_GUIDE_LINES,
                "{key} takes at most {} values",
                rgv_core::MAX_QUANTITATIVE_GUIDE_LINES
            );
            settings.guide_lines = lines;
        }
        "quantitative_heatmap_mid_color" => {
            settings.heatmap_mid_color = (!value.is_null()).then(|| color(value)).transpose()?;
        }
        "quantitative_scale_mode" => {
            settings.scale_mode = serde_json::from_value(value.clone())
                .map_err(|_| anyhow::anyhow!("{key} is automatic, fixed or shared"))?;
        }
        // The range a fixed scale shows, as [minimum, maximum]; it makes the scale fixed.
        "quantitative_fixed_range" => {
            let [minimum, maximum] = value
                .as_array()
                .and_then(|range| <[serde_json::Value; 2]>::try_from(range.clone()).ok())
                .ok_or_else(|| anyhow::anyhow!("{key} is [minimum, maximum]"))?;
            settings.fixed_minimum = automation_f32(&minimum, key)?;
            settings.fixed_maximum = automation_f32(&maximum, key)?;
            settings.scale_mode = rgv_core::QuantitativeScaleMode::Fixed;
        }
        "quantitative_log_scale" => {
            settings.scale_transform = if automation_bool(value, key)? {
                rgv_core::QuantitativeScaleTransform::SignedLog10
            } else {
                rgv_core::QuantitativeScaleTransform::Linear
            };
        }
        "quantitative_positive_color" => settings.positive_color = color(value)?,
        "quantitative_negative_color" => settings.negative_color = color(value)?,
        _ => anyhow::bail!("unknown quantitative-track option {key}"),
    }
    Ok(())
}

/// Sets one `feature_*` option of a feature track from its JSON value.
pub(crate) fn set_feature_option(
    settings: &mut rgv_core::FeatureTrackSettings,
    key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    match key {
        "feature_display_mode" => {
            settings.display_mode = match automation_name(value, key)?.as_str() {
                "collapsed" => rgv_core::FeatureDisplayMode::Collapsed,
                "squished" => rgv_core::FeatureDisplayMode::Squished,
                "expanded" => rgv_core::FeatureDisplayMode::Expanded,
                _ => anyhow::bail!("{key} is collapsed, squished or expanded"),
            };
        }
        // A colour for every feature of the track, as [red, green, blue]; null gives the
        // features back their own.
        "feature_color" | "feature_negative_strand_color" => {
            let color = if value.is_null() {
                None
            } else {
                let channels = value
                    .as_array()
                    .filter(|channels| channels.len() == 3)
                    .ok_or_else(|| anyhow::anyhow!("{key} is [red, green, blue] or null"))?;
                let mut color = [0_u8; 3];
                for (slot, channel) in color.iter_mut().zip(channels) {
                    *slot = channel
                        .as_u64()
                        .and_then(|channel| u8::try_from(channel).ok())
                        .ok_or_else(|| anyhow::anyhow!("{key} channels must be 0 to 255"))?;
                }
                Some(color)
            };
            if key == "feature_color" {
                settings.color = color;
            } else {
                settings.negative_strand_color = color;
            }
        }
        "feature_hide_names" => settings.hide_names = automation_bool(value, key)?,
        "feature_group_by_strand" => settings.group_by_strand = automation_bool(value, key)?,
        "feature_alternate_exon_colors" => {
            settings.alternate_exon_colors = automation_bool(value, key)?;
        }
        "feature_shade_by_score" => settings.shade_by_score = automation_bool(value, key)?,
        "feature_show_amino_acids" => settings.hide_amino_acids = !automation_bool(value, key)?,
        "feature_label_field" => {
            settings.label_field = (!value.is_null())
                .then(|| automation_name(value, key))
                .transpose()?;
        }
        "feature_font_size" => {
            settings.font_size = if value.is_null() {
                None
            } else {
                let size = u8::try_from(automation_u64(value, key)?)
                    .ok()
                    .filter(|size| rgv_core::FeatureTrackSettings::FONT_SIZE_RANGE.contains(size));
                Some(size.ok_or_else(|| anyhow::anyhow!("{key} must be from 6 to 18"))?)
            };
        }
        "feature_visibility_window" => {
            settings.visibility_window = if value.is_null() {
                None
            } else {
                let window = automation_u64(value, key)?;
                anyhow::ensure!(window > 0, "{key} must be at least 1");
                Some(window)
            };
        }
        "feature_url_template" => {
            settings.url_template = if value.is_null() {
                None
            } else {
                let template = automation_name(value, key)?;
                anyhow::ensure!(
                    template.starts_with("https://") || template.starts_with("http://"),
                    "{key} must be an http or https address"
                );
                Some(template)
            };
        }
        _ => anyhow::bail!("unknown feature-track option {key}"),
    }
    Ok(())
}

/// Reads the JSON value of a `set_option` workspace key other than `show_reads`.
pub(crate) fn workspace_alignment_option(
    key: &str,
    value: &serde_json::Value,
) -> Result<AlignmentOption> {
    Ok(match key {
        "show_reference" => AlignmentOption::ShowReference(automation_bool(value, key)?),
        "show_coverage" => AlignmentOption::ShowCoverage(automation_bool(value, key)?),
        "show_junctions" => AlignmentOption::ShowJunctions(automation_bool(value, key)?),
        "show_junction_labels" => AlignmentOption::ShowJunctionLabels(automation_bool(value, key)?),
        "auto_template_length_bounds" => {
            AlignmentOption::AutoTemplateLengthBounds(automation_bool(value, key)?)
        }
        "quick_consensus" => AlignmentOption::QuickConsensus(automation_bool(value, key)?),
        "junction_strand" => {
            AlignmentOption::JunctionStrand(match automation_name(value, key)?.as_str() {
                "combined" => rgv_core::JunctionStrandSelection::Combined,
                "forward" => rgv_core::JunctionStrandSelection::Forward,
                "reverse" => rgv_core::JunctionStrandSelection::Reverse,
                _ => anyhow::bail!("{key} must be combined, forward or reverse"),
            })
        }
        "read_linking" => {
            let name = automation_name(value, key)?;
            AlignmentOption::ReadLinking(match name.as_str() {
                "none" => rgv_core::ReadLinking::None,
                "read_name" => rgv_core::ReadLinking::ReadName,
                tag => match tag.as_bytes() {
                    [first, second]
                        if first.is_ascii_alphabetic() && second.is_ascii_alphanumeric() =>
                    {
                        rgv_core::ReadLinking::Tag([*first, *second])
                    }
                    _ => anyhow::bail!("{key} must be none, read_name or a two-character SAM tag"),
                },
            })
        }
        "one_alignment_per_row" => {
            AlignmentOption::OneAlignmentPerRow(automation_bool(value, key)?)
        }
        "flag_unmapped_mate" => AlignmentOption::FlagUnmappedMate(automation_bool(value, key)?),
        "show_read_center_line" => {
            AlignmentOption::ShowReadCenterLine(automation_bool(value, key)?)
        }
        "show_coverage_center_line" => {
            AlignmentOption::ShowCoverageCenterLine(automation_bool(value, key)?)
        }
        "view_as_pairs" => AlignmentOption::ViewAsPairs(automation_bool(value, key)?),
        "quality_weighted_alleles" => {
            AlignmentOption::QualityWeightedAlleles(automation_bool(value, key)?)
        }
        "shade_read_bases_by_quality" => {
            AlignmentOption::ShadeReadBasesByQuality(automation_bool(value, key)?)
        }
        "flag_zero_mapping_quality" => {
            AlignmentOption::FlagZeroMappingQuality(automation_bool(value, key)?)
        }
        "mapping_quality_shading" => {
            AlignmentOption::MappingQualityShading(match automation_name(value, key)?.as_str() {
                "none" => rgv_core::MappingQualityShading::None,
                "high" => rgv_core::MappingQualityShading::High,
                "low" => rgv_core::MappingQualityShading::Low,
                _ => anyhow::bail!("{key} must be none, high or low"),
            })
        }
        "show_modified_bases" => AlignmentOption::ShowModifiedBases(automation_bool(value, key)?),
        "show_modification_frequency" => {
            AlignmentOption::ShowModificationFrequency(automation_bool(value, key)?)
        }
        "minimum_mapping_quality" => AlignmentOption::MinimumMappingQuality(
            automation_optional_u64(value, key)?
                .map(|value| automation_u8(value, key))
                .transpose()?,
        ),
        "include_secondary" => AlignmentOption::IncludeSecondary(automation_bool(value, key)?),
        "include_supplementary" => {
            AlignmentOption::IncludeSupplementary(automation_bool(value, key)?)
        }
        "base_quality_shading_minimum" => AlignmentOption::BaseQualityShadingMinimum(
            automation_u8(automation_u64(value, key)?, key)?,
        ),
        "base_quality_shading_maximum" => AlignmentOption::BaseQualityShadingMaximum(
            automation_u8(automation_u64(value, key)?, key)?,
        ),
        "minimum_base_quality" => {
            AlignmentOption::MinimumBaseQuality(automation_u8(automation_u64(value, key)?, key)?)
        }
        "minimum_allele_fraction" => {
            AlignmentOption::MinimumAlleleFraction(automation_f32(value, key)?)
        }
        "vertical_density" => AlignmentOption::VerticalDensity(automation_f32(value, key)?),
        "coverage_scale_maximum" => AlignmentOption::CoverageScaleMaximum(
            automation_optional_u64(value, key)?
                .map(|value| automation_u32(value, key))
                .transpose()?,
        ),
        "coverage_scale_transform" => {
            AlignmentOption::CoverageScaleTransform(match automation_name(value, key)?.as_str() {
                "linear" => CoverageScaleTransform::Linear,
                "square_root" => CoverageScaleTransform::SquareRoot,
                "logarithmic" => CoverageScaleTransform::Logarithmic,
                _ => anyhow::bail!("{key} must be linear, square_root or logarithmic"),
            })
        }
        "minimum_clip_size" => {
            AlignmentOption::MinimumClipSize(automation_u32(automation_u64(value, key)?, key)?)
        }
        "modification_strands" => {
            AlignmentOption::ModificationStrands(automation_bool(value, key)?)
        }
        "color_tag_values" => AlignmentOption::ColorTagValues(
            value
                .as_str()
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect(),
        ),
        "modification_cpg_only" => {
            AlignmentOption::ModificationCpgOnly(automation_bool(value, key)?)
        }
        "show_soft_clipped_bases" => {
            AlignmentOption::ShowSoftClippedBases(automation_bool(value, key)?)
        }
        "minimum_indel_size" => {
            AlignmentOption::MinimumIndelSize(automation_u32(automation_u64(value, key)?, key)?)
        }
        "minimum_event_label_size" => AlignmentOption::MinimumEventLabelSize(automation_u32(
            automation_u64(value, key)?,
            key,
        )?),
        _ => anyhow::bail!("unknown workspace option {key}"),
    })
}

impl Viewer {
    pub(crate) fn bump_workspace_revision(&mut self) -> u64 {
        self.session.bump_workspace_revision()
    }

    pub(crate) fn mark_retained_evidence_stale(&mut self, reason: &str) {
        for panel in self.session.panels.iter_mut() {
            if let Some(retained) = &mut panel.retained_evidence {
                retained.selection.stale = true;
                retained.selection.stale_reason = Some(bounded_automation_text(reason, 512));
            }
        }
    }

    pub(crate) fn retain_active_selection(
        &mut self,
        granularity: Option<AutomationSelectionGranularity>,
    ) {
        let Some(mut selection) = self.live_automation_selection_snapshot() else {
            self.session.panels.active_mut().retained_evidence = None;
            return;
        };
        selection.selection_id = uuid::Uuid::new_v4().to_string();
        selection.evidence_revision = self.next_evidence_revision;
        selection.workspace_revision_at_selection = self.session.workspace_revision;
        selection.granularity = granularity;
        if let Some(track_id) = selection.track_id
            && let Some((authority, generation)) = self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == track_id)
                .and_then(|track| {
                    if track.scene_engine.is_some() {
                        self.presented_alignment_lane(selection.panel_id, track_id)
                            .map(|presented| ("scene_target_revision", presented.target_revision))
                    } else {
                        track.projection(selection.panel_id).map(|projection| {
                            ("query_generation", projection.clock.current().get())
                        })
                    }
                })
        {
            selection.provenance.push(AutomationEvidenceField {
                key: authority.to_owned(),
                value: generation.to_string(),
            });
        }
        self.next_evidence_revision = self.next_evidence_revision.saturating_add(1);
        let inspector = match selection.kind {
            AutomationSelectionKind::Read | AutomationSelectionKind::ReadEvent => {
                self.inspector_snapshot()
            }
            AutomationSelectionKind::Pileup => self.pileup_inspector_snapshot(),
            AutomationSelectionKind::Modification => self.modification_inspector_snapshot(),
            AutomationSelectionKind::Junction => self.junction_inspector_snapshot(),
            _ => None,
        };
        selection.presentation_truncated = inspector
            .as_ref()
            .and_then(|inspector| inspector.cigar.as_ref())
            .is_some_and(|cigar| cigar.len() > 256);
        let export = inspector.as_ref().map_or_else(
            || {
                if selection.fields.is_empty() {
                    String::new()
                } else {
                    automation_inspector_export(&InspectorSnapshot {
                        fields: selection
                            .fields
                            .iter()
                            .map(|field| (field.key.clone(), field.value.clone()))
                            .collect(),
                        auxiliary: Vec::new(),
                        event_sequence: None,
                        cigar: None,
                        read_sequence: None,
                    })
                }
            },
            automation_inspector_export,
        );
        self.session.panels.active_mut().retained_evidence = Some(RetainedEvidenceSnapshot {
            selection,
            inspector,
            export,
        });
    }

    /// Applies an automation command that is a pure translation to actions (see
    /// [`crate::action::translate::automation_command_actions`]) and returns the outcome of the
    /// last one.
    pub(crate) fn apply_command_translation(
        &mut self,
        command: &rgv_automation::AutomationCommand,
    ) -> Result<crate::action::ActionOutcome> {
        let focused = self.session.panels.active().id;
        let actions = crate::action::translate::automation_command_actions(command, focused)
            .or_else(|| {
                crate::action::translate::automation_session_actions(&self.session, command)
            })
            .ok_or_else(|| anyhow::anyhow!("the command is not an action translation"))??;
        let mut outcome = crate::action::ActionOutcome::default();
        for action in actions {
            outcome = self.apply_action(action)?;
        }
        Ok(outcome)
    }

    /// The protocol entry point: `change_viewport` documents that its panel becomes the focused
    /// panel, so its translation is a focus change followed by the navigation.
    pub(crate) fn apply_automation_viewport_operation(
        &mut self,
        panel_id: PanelId,
        operation: AutomationViewportOperation,
    ) -> Result<serde_json::Value> {
        self.apply_viewport_operation(panel_id, operation, true)
    }

    /// Pans, zooms or fits `panel_id`. With `focus` false the focused panel is left alone.
    pub(crate) fn apply_viewport_operation(
        &mut self,
        panel_id: PanelId,
        operation: AutomationViewportOperation,
        focus: bool,
    ) -> Result<serde_json::Value> {
        let navigation_started = Instant::now();
        anyhow::ensure!(
            self.session.panels.get(panel_id).is_some(),
            "panel {} was not found",
            panel_id.get()
        );
        let navigation_state = self.automation_navigation_state(panel_id);
        let outcome = if focus {
            self.apply_command_translation(&rgv_automation::AutomationCommand::ChangeViewport {
                panel_id,
                operation,
            })?
        } else {
            self.apply_action(crate::action::translate::change_viewport(
                panel_id, operation,
            ))?
        };
        let next = self.session.panels.panel(panel_id).viewport;
        let interval = outcome.interval.unwrap_or_else(|| next.interval());
        if let Some(runner) = self.automation.as_mut() {
            runner.begin_navigation(panel_id, interval, &navigation_state, navigation_started);
        }
        self.bump_workspace_revision();
        Ok(serde_json::json!({
            "panel_id": panel_id.get(),
            "locus": automation_locus(&self.session.panels.panel(panel_id).contig_name, interval),
            "contig": self.session.panels.panel(panel_id).contig_name,
            "start": interval.start(),
            "end": interval.end(),
            "detail_level": next.detail_level(),
            "workspace_revision": self.session.workspace_revision,
        }))
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_automation_option(
        &mut self,
        scope: &AutomationOptionScope,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<()> {
        self.apply_automation_option_for(scope, key, value, None)
    }

    /// The alignment track a per-track setting addresses: the one the command names, which
    /// must be an open alignment track, else the primary alignment.
    pub(crate) fn automation_alignment_target(&self, named: Option<TrackId>) -> Result<TrackId> {
        automation_alignment_target(named, self.primary_alignment_track_id(), |track_id| {
            self.session
                .alignment_tracks
                .iter()
                .any(|track| track.config.id == track_id)
        })
    }

    /// [`Self::apply_automation_option`] with the alignment track that the per-track keys
    /// (`show_reads`, `vertical_density`, `vertical_scroll_points`) address. `None` keeps their
    /// historical meaning, the primary alignment.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_automation_option_for(
        &mut self,
        scope: &AutomationOptionScope,
        key: &str,
        value: &serde_json::Value,
        alignment_track: Option<TrackId>,
    ) -> Result<()> {
        let alignment_track = self.automation_alignment_target(alignment_track)?;
        match *scope {
            AutomationOptionScope::Workspace if key == "show_reads" => {
                let visible = automation_bool(value, key)?;
                self.apply_track_intents(&[TrackIntent::SetNodeVisibility {
                    target: PresentationNodeId::Track {
                        channel: ui::TrackPane::Reads,
                        track_id: alignment_track,
                    },
                    visible,
                }])?;
                self.rebuild_all_panel_displays();
            }
            // Holds the pointer at a place in the window, so hover can be seen and captured.
            AutomationOptionScope::Workspace if key == "pointer" => {
                // Released before the pointer is let go, so a drag ends where it was held.
                self.automation_pointer_down = value
                    .get("down")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let click = value
                    .get("click")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                self.automation_pointer = if value.is_null() {
                    None
                } else {
                    let coordinate = |name: &str| {
                        value
                            .get(name)
                            .and_then(serde_json::Value::as_f64)
                            .filter(|coordinate| coordinate.is_finite() && *coordinate >= 0.0)
                            .ok_or_else(|| {
                                anyhow::anyhow!(
                                    "{key} is {{\"x\", \"y\"}} in window points or null"
                                )
                            })
                    };
                    Some(egui::pos2(coordinate("x")? as f32, coordinate("y")? as f32))
                };
                if click && let Some(pointer) = self.automation_pointer {
                    // A click on the canvas, as the mouse makes one: select what is there.
                    let scale = self.window.scale_factor();
                    self.cursor = winit::dpi::PhysicalPosition::new(
                        f64::from(pointer.x) * scale,
                        f64::from(pointer.y) * scale,
                    );
                    self.select_at_cursor();
                    self.mark_display_dirty("automation click");
                }
                self.window.request_redraw();
                return Ok(());
            }
            // The guide line at the pointer: a preference, saved with the settings.
            AutomationOptionScope::Workspace if key == "cursor_guide" => {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.cursor_guide = value
                    .as_bool()
                    .ok_or_else(|| anyhow::anyhow!("{key} must be true or false"))?;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                self.window.request_redraw();
                return Ok(());
            }
            // The locus box, as typed and entered: coordinates, a name, a mutation, several.
            AutomationOptionScope::Workspace if key == "locus_box" => {
                let typed = value
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("{key} must be text"))?
                    .to_owned();
                self.locus_editor.clone_from(&typed);
                self.submit_locus_box(&typed);
                self.window.request_redraw();
                return Ok(());
            }
            AutomationOptionScope::Workspace if key == "search_flank_bases" => {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.search_flank_bases = value
                    .as_u64()
                    .and_then(|bases| u32::try_from(bases).ok())
                    .ok_or_else(|| anyhow::anyhow!("{key} must be a whole number of bases"))?;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                return Ok(());
            }
            // A gene list file's contents, read as a file of that name is.
            AutomationOptionScope::Workspace if key == "import_gene_list" => {
                let field = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| anyhow::anyhow!("{key} is {{\"file_name\", \"text\"}}"))
                };
                let (file_name, text) = (field("file_name")?.to_owned(), field("text")?.to_owned());
                self.import_gene_list_text(&file_name, &text);
                return Ok(());
            }
            // Opens a page of one of the user's gene lists as panels.
            AutomationOptionScope::Workspace if key == "open_gene_list" => {
                let name = value
                    .get("name")
                    .or(Some(value))
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| anyhow::anyhow!("{key} names a gene list"))?;
                let index = self
                    .session
                    .settings
                    .gene_lists
                    .iter()
                    .position(|list| list.name == name)
                    .ok_or_else(|| anyhow::anyhow!("no gene list is named {name}"))?;
                let number = |field: &str, default: usize| {
                    value
                        .get(field)
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|number| usize::try_from(number).ok())
                        .unwrap_or(default)
                };
                let page_size = number("page_size", ui::gene_lists::DEFAULT_GENE_LIST_PAGE_SIZE)
                    .clamp(1, rgv_core::MAXIMUM_VIEW_PANELS);
                self.open_gene_list_page(index, number("page", 0), page_size);
                return Ok(());
            }
            // Shows or hides the gene lists window, with a list of that name selected.
            // Opens one of the dialogs the menus and shortcuts open, so its contents can be
            // seen and captured.
            // Looks at the splicing comparison on screen magnified `zoom` times, with `along`
            // (0 to 1) of the way through the gene at the middle of the plot.
            AutomationOptionScope::Workspace if key == "splicing_zoom" => {
                let number = |name: &str| value.get(name).and_then(serde_json::Value::as_f64);
                let zoom = number("zoom")
                    .ok_or_else(|| anyhow::anyhow!("{key} needs a zoom of 1 or more"))?;
                anyhow::ensure!(zoom >= 1.0, "{key}: zoom is 1 or more");
                let along = number("along").unwrap_or(0.5).clamp(0.0, 1.0);
                self.egui_context.data_mut(|data| {
                    data.insert_temp(
                        crate::splicing::tab::camera_request_id(),
                        (zoom as f32, along as f32),
                    );
                });
                self.window.request_redraw();
            }
            // Works the Junctions list beside the splicing comparison on screen: `{"step":
            // "next"}` or `"previous"`, `{"start", "end"}` (zero-based, half-open) to choose
            // one, or `{"order": "position" | "length" | "reads" | "difference" |
            // "unannotated"}`.
            AutomationOptionScope::Workspace if key == "splicing_junction" => {
                use crate::splicing::{junctions::JunctionOrder, table::ListRequest};
                anyhow::ensure!(
                    self.session.tabs.current_splicing().is_some(),
                    "{key}: the tab on screen is not a splicing comparison"
                );
                let text = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
                let number = |name: &str| value.get(name).and_then(serde_json::Value::as_u64);
                let request = if let Some(step) = text("step") {
                    ListRequest::Step {
                        forward: match step {
                            "next" => true,
                            "previous" => false,
                            other => anyhow::bail!("{key}: step is next or previous, not {other}"),
                        },
                    }
                } else if let Some(order) = text("order") {
                    ListRequest::Order(match order {
                        "position" => JunctionOrder::Position,
                        "length" => JunctionOrder::Length,
                        "reads" => JunctionOrder::Reads,
                        "difference" => JunctionOrder::Difference,
                        "unannotated" => JunctionOrder::Unannotated,
                        other => anyhow::bail!("{key}: no order is called {other}"),
                    })
                } else if let (Some(start), Some(end)) = (number("start"), number("end")) {
                    ListRequest::Choose { start, end }
                } else {
                    anyhow::bail!("{key} is {{\"step\"}}, {{\"order\"}} or {{\"start\", \"end\"}}");
                };
                self.egui_context.data_mut(|data| {
                    data.insert_temp(crate::splicing::table::list_request_id(), Some(request));
                });
                self.window.request_redraw();
            }
            // Works the Isoforms list beside the splicing comparison on screen: `{"step":
            // "next"}` or `"previous"`, `{"order": "reads" | "length" | "start" | "end" |
            // "exons" | "difference" | "unannotated"}`, `{"tolerance": bases}` or
            // `{"minimum_reads": reads}`.
            AutomationOptionScope::Workspace if key == "splicing_isoform" => {
                use crate::splicing::{isoform_table::IsoformRequest, isoforms::IsoformOrder};
                anyhow::ensure!(
                    self.session.tabs.current_splicing().is_some(),
                    "{key}: the tab on screen is not a splicing comparison"
                );
                let text = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
                let number = |name: &str| value.get(name).and_then(serde_json::Value::as_u64);
                let request = if let Some(step) = text("step") {
                    IsoformRequest::Step {
                        forward: match step {
                            "next" => true,
                            "previous" => false,
                            other => anyhow::bail!("{key}: step is next or previous, not {other}"),
                        },
                    }
                } else if let Some(order) = text("order") {
                    IsoformRequest::Order(match order {
                        "reads" => IsoformOrder::Reads,
                        "length" => IsoformOrder::Length,
                        "start" => IsoformOrder::Start,
                        "end" => IsoformOrder::End,
                        "exons" => IsoformOrder::Exons,
                        "difference" => IsoformOrder::Difference,
                        "unannotated" => IsoformOrder::Unannotated,
                        other => anyhow::bail!("{key}: no order is called {other}"),
                    })
                } else if let Some(tolerance) = number("tolerance") {
                    IsoformRequest::Tolerance(tolerance)
                } else if let Some(minimum) = number("minimum_reads") {
                    IsoformRequest::MinimumReads(u32::try_from(minimum).unwrap_or(u32::MAX))
                } else {
                    anyhow::bail!(
                        "{key} is {{\"step\"}}, {{\"order\"}}, {{\"tolerance\"}} or \
                         {{\"minimum_reads\"}}"
                    );
                };
                self.egui_context.data_mut(|data| {
                    data.insert_temp(
                        crate::splicing::isoform_table::isoform_request_id(),
                        Some(request),
                    );
                });
                self.window.request_redraw();
            }
            // Presses Open in **Connect to server…**: the files listed there are opened once
            // the server is connected.
            AutomationOptionScope::Workspace if key == "server_open" => {
                self.server_browser.borrow_mut().press_open();
                self.window.request_redraw();
            }
            // Which list the right-hand panel shows beside the comparison: "junctions",
            // "isoforms" or "none".
            AutomationOptionScope::Workspace if key == "splicing_list" => {
                use crate::splicing::table::SideList;
                let list = match automation_name(value, key)?.as_str() {
                    "junctions" => Some(SideList::Junctions),
                    "isoforms" => Some(SideList::Isoforms),
                    "none" => None,
                    other => anyhow::bail!("{key} is junctions, isoforms or none, not {other}"),
                };
                self.egui_context.data_mut(|data| {
                    data.insert_temp(crate::splicing::table::side_list_id(), list);
                });
                self.window.request_redraw();
            }
            // Shows and counts this many bases either side of the gene of the splicing
            // comparison on screen; 0 shows the gene alone.
            AutomationOptionScope::Workspace if key == "splicing_flank" => {
                let flank = value
                    .as_u64()
                    .or_else(|| value.get("bases").and_then(serde_json::Value::as_u64))
                    .ok_or_else(|| anyhow::anyhow!("{key} is a number of bases"))?;
                anyhow::ensure!(
                    flank <= rgv_core::SplicingView::MAXIMUM_FLANK,
                    "{key}: at most {} bases",
                    rgv_core::SplicingView::MAXIMUM_FLANK
                );
                anyhow::ensure!(
                    self.session.tabs.current_splicing().is_some(),
                    "{key}: the tab on screen is not a splicing comparison"
                );
                self.apply_splicing_request(crate::splicing::tab::SplicingRequest::Flank(flank));
            }
            // Shows or hides a row of the splicing comparison on screen, gives a sample's row a
            // height, moves it before another row, or opens its display settings.
            AutomationOptionScope::Workspace if key == "splicing_row" => {
                use crate::splicing::tab::SplicingRequest;
                let track = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_u64)
                        .map(rgv_core::TrackId::new)
                };
                let track_id =
                    track("track_id").ok_or_else(|| anyhow::anyhow!("{key} needs a track_id"))?;
                anyhow::ensure!(
                    self.session.tabs.current_splicing().is_some(),
                    "{key}: the tab on screen is not a splicing comparison"
                );
                let candidate = self
                    .splicing_row_candidates()
                    .into_iter()
                    .find(|(id, _, _)| *id == track_id)
                    .ok_or_else(|| anyhow::anyhow!("{key}: track {} has no row", track_id.get()))?;
                if let Some(shown) = value.get("shown").and_then(serde_json::Value::as_bool) {
                    self.apply_splicing_request(SplicingRequest::RowShown(track_id, shown));
                }
                if let Some(height) = value.get("height").and_then(serde_json::Value::as_f64) {
                    self.apply_splicing_request(SplicingRequest::RowHeight(
                        track_id,
                        height as f32,
                    ));
                }
                if let Some(name) = value.get("name").and_then(serde_json::Value::as_str) {
                    self.apply_splicing_request(SplicingRequest::RowRenamed(
                        track_id,
                        name.to_owned(),
                    ));
                }
                if value.get("before").is_some() {
                    self.apply_splicing_request(SplicingRequest::RowMoved {
                        track_id,
                        before: track("before"),
                    });
                }
                if value.get("settings").and_then(serde_json::Value::as_bool) == Some(true) {
                    self.apply_splicing_request(SplicingRequest::RowSettings {
                        track_id,
                        alignment: candidate.2,
                    });
                }
            }
            AutomationOptionScope::Workspace if key == "open_dialog" => {
                use crate::ui::TrackFrameKey;
                let track = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_u64)
                        .map(rgv_core::TrackId::new)
                };
                let name = value
                    .as_str()
                    .or_else(|| value.get("dialog").and_then(serde_json::Value::as_str))
                    .ok_or_else(|| anyhow::anyhow!("{key} names a dialog"))?;
                self.open_panel = Some(match name {
                    "settings" => crate::UiPanel::Settings,
                    "command_palette" => crate::UiPanel::CommandPalette,
                    "regions" => crate::UiPanel::Regions,
                    "review" => crate::UiPanel::Review,
                    "sample_metadata" => crate::UiPanel::Metadata,
                    "open_url" => crate::UiPanel::RemoteSource,
                    "track_settings" => crate::UiPanel::TrackSettings(
                        match (track("alignment_track_id"), track("track_id")) {
                            (Some(id), _) => {
                                // `side` picks the file's summaries or its reads; reads when
                                // not given.
                                let side = match value.get("side").and_then(|side| side.as_str()) {
                                    Some("summaries") => crate::ui::AlignmentDisplaySide::Summaries,
                                    Some("reads") | None => crate::ui::AlignmentDisplaySide::Reads,
                                    Some(other) => anyhow::bail!(
                                        "{key}: side is summaries or reads, not {other}"
                                    ),
                                };
                                self.egui_context.data_mut(|data| {
                                    data.insert_temp(crate::ui::alignment_display_side_id(), side);
                                });
                                TrackFrameKey::Alignment(id)
                            }
                            (None, Some(id)) => TrackFrameKey::Auxiliary(id),
                            (None, None) => anyhow::bail!(
                                "{key}: track_settings needs track_id or alignment_track_id"
                            ),
                        },
                    ),
                    other => anyhow::bail!(
                        "{key} is settings, command_palette, regions, review, \
                         sample_metadata, open_url or track_settings, not {other}"
                    ),
                });
                self.window.request_redraw();
                return Ok(());
            }
            AutomationOptionScope::Workspace if key == "gene_lists_window" => {
                self.gene_lists_ui.open =
                    !value.is_null() && value != &serde_json::Value::Bool(false);
                if let Some(name) = value.as_str() {
                    self.gene_lists_ui.selected = self
                        .session
                        .settings
                        .gene_lists
                        .iter()
                        .position(|list| list.name == name);
                }
                self.window.request_redraw();
                return Ok(());
            }
            AutomationOptionScope::Workspace if key == "remove_gene_list" => {
                let name = automation_name(value, key)?;
                self.session
                    .settings
                    .gene_lists
                    .retain(|list| list.name != name);
                self.persist_settings();
                return Ok(());
            }
            // A region of interest: a locus, optionally named.
            AutomationOptionScope::Workspace if key == "add_region" => {
                let locus = value
                    .get("locus")
                    .or(Some(value))
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        anyhow::anyhow!("{key} is a locus or {{\"locus\", \"name\"}}")
                    })?;
                let parsed = rgv_core::Locus::parse(locus)
                    .map_err(|error| anyhow::anyhow!("{key}: {error}"))?;
                let rgv_core::LocusRange::Interval { start, end } = parsed.range else {
                    anyhow::bail!("{key} needs a range, such as chr1:100-200");
                };
                let name = value
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                self.queue_region(
                    rgv_core::SessionLocus {
                        contig: parsed.contig.clone(),
                        start,
                        end,
                    },
                    name,
                );
                return Ok(());
            }
            // Draws a region as a drag across the tracks does: from one x to another at y,
            // in window points.
            AutomationOptionScope::Workspace if key == "draw_region" => {
                let coordinate = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_f64)
                        .filter(|coordinate| coordinate.is_finite() && *coordinate >= 0.0)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "{key} is {{\"from_x\", \"to_x\", \"y\"}} in window points"
                            )
                        })
                };
                let (from_x, to_x, y) =
                    (coordinate("from_x")?, coordinate("to_x")?, coordinate("y")?);
                let scale = self.window.scale_factor();
                self.begin_region_draw();
                self.cursor = winit::dpi::PhysicalPosition::new(from_x * scale, y * scale);
                anyhow::ensure!(
                    self.region_draw_press(),
                    "{key}: from_x, y is not over the tracks"
                );
                self.cursor = winit::dpi::PhysicalPosition::new(to_x * scale, y * scale);
                // `"hold": true` leaves the drag in progress, so its preview can be seen.
                if !value
                    .get("hold")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false)
                {
                    self.region_draw_release();
                }
                return Ok(());
            }
            // A click on one piece of the selected split read, in the Properties panel's diagram.
            AutomationOptionScope::Workspace if key == "split_read_piece" => {
                let piece = value
                    .as_u64()
                    .filter(|piece| *piece >= 1)
                    .ok_or_else(|| anyhow::anyhow!("{key} is a piece's number, from 1"))?;
                self.navigate_to_chain_segment(usize::try_from(piece - 1)?)?;
                self.window.request_redraw();
            }
            // A click on the tracks at a point of the window: selects what is drawn there, as
            // the mouse does.
            // Writes the rows of the primary read track's reads to a file, for checking the
            // layout against another program's.
            AutomationOptionScope::Workspace if key == "write_read_rows" => {
                let path = value
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("{key} is a file path"))?;
                let table = self.read_rows_table(self.primary_alignment_track_id())?;
                std::fs::write(path, table)
                    .map_err(|error| anyhow::anyhow!("could not write {path}: {error}"))?;
            }
            // Writes how each of the primary read track's reads is classified as one of a pair,
            // for checking the pair colours against another program's.
            AutomationOptionScope::Workspace if key == "write_read_pair_classes" => {
                let path = value
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("{key} is a file path"))?;
                let table = self.read_pair_classes_table(self.primary_alignment_track_id())?;
                std::fs::write(path, table)
                    .map_err(|error| anyhow::anyhow!("could not write {path}: {error}"))?;
            }
            // A click on one of the ways out a "too many reads" notice offers, on the active
            // panel's primary read track.
            // Seeks a read by name in the active panel's primary read track, as going to a mate
            // or finding a read does: the read is selected once it is loaded, and is drawn
            // however deep its place.
            AutomationOptionScope::Workspace if key == "seek_read" => {
                let name = value
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("{key} is a read name"))?;
                let track_id = self.primary_alignment_track_id();
                let panel = self.session.panels.active_mut();
                let panel_id = panel.id;
                panel.pending_read_selection =
                    crate::workspace::panels::PendingReadSelection::by_name(
                        track_id,
                        name.as_bytes().to_vec(),
                    );
                panel.note_sought_read();
                self.request_alignment_scene_camera_update(panel_id, track_id);
                self.window.request_redraw();
            }
            AutomationOptionScope::Workspace if key == "read_notice_action" => {
                use crate::ui::frame::read_notices::{ReadNoticeAction, read_notice_actions};
                let wanted = value.as_str().unwrap_or_default();
                let track_id = self.primary_alignment_track_id();
                let panel = self.session.panels.active();
                let panel_id = panel.id;
                let offered = panel
                    .scroll_display_cache
                    .as_ref()
                    .and_then(|cache| {
                        cache
                            .read_panels
                            .iter()
                            .find(|reads| reads.track_id == track_id)
                    })
                    .and_then(|reads| reads.notice.as_ref())
                    .map(|notice| {
                        read_notice_actions(
                            notice,
                            self.session.settings.cache_budget_mib,
                            self.track_shows_a_sample(track_id),
                            panel.viewport.interval().len(),
                        )
                    })
                    .unwrap_or_default();
                let action = offered
                    .into_iter()
                    .find(|action| {
                        matches!(
                            (wanted, action),
                            ("zoom", ReadNoticeAction::ZoomToFit(_))
                                | ("raise_cache", ReadNoticeAction::RaiseCache(_))
                                | ("sample" | "downsample", ReadNoticeAction::Downsample)
                                | ("retry", ReadNoticeAction::Retry)
                        )
                    })
                    .ok_or_else(|| anyhow::anyhow!("the read panel offers no {wanted:?} now"))?;
                self.apply_read_notice_action(panel_id, track_id, action)?;
                self.window.request_redraw();
            }
            // The toolbar's read height control: the height of a read row, in points.
            AutomationOptionScope::Workspace if key == "read_height" => {
                let points = value
                    .as_f64()
                    .filter(|points| points.is_finite() && *points > 0.0)
                    .ok_or_else(|| anyhow::anyhow!("read_height needs a row height in points"))?;
                self.set_active_panel_read_density(points as f32 / 7.0);
                self.window.request_redraw();
            }
            // A click on the Downsampled strip at a 1-based position: its details in Properties.
            AutomationOptionScope::Workspace if key == "inspect_downsampled" => {
                let position =
                    value
                        .as_u64()
                        .filter(|position| *position > 0)
                        .ok_or_else(|| {
                            anyhow::anyhow!("inspect_downsampled needs a 1-based position")
                        })?
                        - 1;
                let panel = self.session.panels.active();
                let panel_id = panel.id;
                let view = panel.viewport.interval();
                let clicked = panel
                    .scroll_display_cache
                    .as_ref()
                    .and_then(|cache| {
                        cache
                            .read_panels
                            .iter()
                            .find(|reads| reads.track_id == alignment_track)
                    })
                    .and_then(|reads| {
                        crate::ui::frame::sampling_marks::merged_shortfalls(
                            &reads.sampling_shortfalls,
                            view.start(),
                            view.end(),
                        )
                        .into_iter()
                        .find(|shortfall| shortfall.start <= position && position < shortfall.end)
                    })
                    .ok_or_else(|| anyhow::anyhow!("no reads are left out at that position"))?;
                self.sampling_inspection =
                    Some(crate::ui::frame::sampling_marks::SamplingInspection {
                        panel_id,
                        track_id: alignment_track,
                        start: clicked.start,
                        end: clicked.end,
                    });
                self.session.panels.active_mut().clear_selection();
                self.egui_context.data_mut(|data| {
                    data.insert_temp(egui::Id::new("properties-panel-expanded"), true);
                });
                self.mark_display_dirty("downsampled strip details");
                self.window.request_redraw();
            }
            // The track's read display, as the strip's details set it: "complete", "downsampled",
            // or a number of reads to draw in each window.
            AutomationOptionScope::Workspace if key == "read_display" => {
                use crate::ui::frame::read_notices::ReadNoticeAction;
                let action = match (value.as_str(), value.as_u64()) {
                    (Some("complete"), _) => ReadNoticeAction::ShowEveryRead,
                    (Some("downsampled"), _) => ReadNoticeAction::Downsample,
                    (_, Some(reads)) => {
                        ReadNoticeAction::ReadsPerWindow(u32::try_from(reads).unwrap_or(u32::MAX))
                    }
                    _ => anyhow::bail!(
                        "read_display must be \"complete\", \"downsampled\" or a number of reads"
                    ),
                };
                let panel_id = self.session.panels.active().id;
                self.apply_read_notice_action(panel_id, alignment_track, action)?;
                self.window.request_redraw();
            }
            AutomationOptionScope::Workspace if key == "zoom_to_data" => {
                self.session.data_status = self.fit_view_to_data();
                self.window.request_redraw();
            }
            AutomationOptionScope::Workspace if key == "click_tracks" => {
                let coordinate = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_f64)
                        .filter(|coordinate| coordinate.is_finite() && *coordinate >= 0.0)
                        .ok_or_else(|| {
                            anyhow::anyhow!("{key} is {{\"x\", \"y\"}} in window points")
                        })
                };
                let (x, y) = (coordinate("x")?, coordinate("y")?);
                let scale = self.window.scale_factor();
                self.cursor = winit::dpi::PhysicalPosition::new(x * scale, y * scale);
                self.select_at_cursor();
                self.window.request_redraw();
                return Ok(());
            }
            // A press at a point of the window, as a click on a region's bar makes it.
            AutomationOptionScope::Workspace if key == "click_region_bar" => {
                let coordinate = |name: &str| {
                    value
                        .get(name)
                        .and_then(serde_json::Value::as_f64)
                        .filter(|coordinate| coordinate.is_finite() && *coordinate >= 0.0)
                        .ok_or_else(|| {
                            anyhow::anyhow!("{key} is {{\"x\", \"y\"}} in window points")
                        })
                };
                let (x, y) = (coordinate("x")?, coordinate("y")?);
                let scale = self.window.scale_factor();
                self.cursor = winit::dpi::PhysicalPosition::new(x * scale, y * scale);
                anyhow::ensure!(
                    self.region_bar_press(),
                    "{key}: no region's bar is at {x}, {y}"
                );
                return Ok(());
            }
            // A command of the regions window on the region with this name.
            AutomationOptionScope::Workspace
                if key == "copy_region_sequence" || key == "sort_samples_by_region" =>
            {
                let name = value
                    .get("region")
                    .or(Some(value))
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| anyhow::anyhow!("{key} names a region"))?;
                let region = self
                    .session
                    .regions_of_interest
                    .iter()
                    .find(|region| region.name == name)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("no region is named {name}"))?;
                if key == "copy_region_sequence" {
                    self.copy_region_sequence(&region);
                } else {
                    let mode = match value.get("by").and_then(serde_json::Value::as_str) {
                        None | Some("amplification") => rgv_core::CopyNumberSortMode::Amplification,
                        Some("deletion") => rgv_core::CopyNumberSortMode::Deletion,
                        Some("file_order") => rgv_core::CopyNumberSortMode::FileOrder,
                        Some(other) => anyhow::bail!(
                            "{key}: by is amplification, deletion or file_order, not {other}"
                        ),
                    };
                    self.sort_samples_by_region(&region, mode);
                }
                return Ok(());
            }
            // Sorts or groups the tracks by a column of the sample table.
            AutomationOptionScope::Workspace
                if key == "sort_tracks_by_attribute" || key == "group_tracks_by_attribute" =>
            {
                let name = automation_name(value, key)?;
                let column = self
                    .session
                    .sample_metadata
                    .as_ref()
                    .and_then(|table| table.column_index(&name))
                    .ok_or_else(|| anyhow::anyhow!("the sample table has no column {name}"))?;
                self.arrange_tracks_by_attribute(
                    column,
                    if key == "sort_tracks_by_attribute" {
                        ui::frame::sample_strip::TrackArrangement::Sort
                    } else {
                        ui::frame::sample_strip::TrackArrangement::Group
                    },
                );
                return Ok(());
            }
            AutomationOptionScope::Workspace
                if key == "track_names_width" || key == "hide_track_names" =>
            {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                if key == "hide_track_names" {
                    preferences.hide_track_names = value
                        .as_bool()
                        .ok_or_else(|| anyhow::anyhow!("{key} must be true or false"))?;
                } else {
                    preferences.track_names_width = value
                        .as_u64()
                        .and_then(|width| u16::try_from(width).ok())
                        .ok_or_else(|| anyhow::anyhow!("{key} must be a width in points"))?;
                }
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                self.mark_display_dirty("track names column changed");
                self.window.request_redraw();
                return Ok(());
            }
            AutomationOptionScope::Workspace
                if key == "hover_tooltips" || key == "tooltip_delay_ms" =>
            {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                if key == "hover_tooltips" {
                    preferences.hover_tooltips = value
                        .as_bool()
                        .ok_or_else(|| anyhow::anyhow!("{key} must be true or false"))?;
                } else {
                    preferences.tooltip_delay_ms = value
                        .as_u64()
                        .and_then(|delay| u16::try_from(delay).ok())
                        .ok_or_else(|| anyhow::anyhow!("{key} must be milliseconds"))?;
                }
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                return Ok(());
            }
            AutomationOptionScope::Workspace if key == "default_track_height" => {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.default_track_height = value
                    .as_u64()
                    .and_then(|height| u16::try_from(height).ok())
                    .ok_or_else(|| anyhow::anyhow!("{key} must be a height in points"))?;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                return Ok(());
            }
            // Reads every annotation track's file again.
            AutomationOptionScope::Workspace if key == "reload_tracks" => {
                self.reload_tracks_from_disk();
                return Ok(());
            }
            // Shows or hides the notifications list.
            AutomationOptionScope::Workspace if key == "notifications_window" => {
                self.shell.notifications_open = value
                    .as_bool()
                    .ok_or_else(|| anyhow::anyhow!("{key} must be true or false"))?;
                self.window.request_redraw();
                return Ok(());
            }
            // Opens a window of the Help menu.
            AutomationOptionScope::Workspace if key == "help_window" => {
                ui::help::open(
                    &self.egui_context,
                    match automation_name(value, key)?.as_str() {
                        "user_guide" => ui::help::HelpWindow::UserGuide,
                        "about" => ui::help::HelpWindow::About,
                        other => anyhow::bail!("{key} is user_guide or about, not {other}"),
                    },
                );
                self.window.request_redraw();
                return Ok(());
            }
            AutomationOptionScope::Workspace if key == "sample_strip" => {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.sample_strip = value
                    .as_bool()
                    .ok_or_else(|| anyhow::anyhow!("{key} must be true or false"))?;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                self.mark_display_dirty("sample strip toggled");
                return Ok(());
            }
            // A key, as pressed in the tracks.
            AutomationOptionScope::Workspace if key == "press_key" => {
                match automation_name(value, key)?.as_str() {
                    "Delete" => self.keyboard_input(&winit::keyboard::Key::Named(
                        winit::keyboard::NamedKey::Delete,
                    )),
                    // The menu key: the right-click menu of the read under the pointer.
                    "ContextMenu" => {
                        self.open_alignment_context_menu_at_cursor("keyboard");
                    }
                    "Escape" => {
                        self.escape_pressed(false, false);
                    }
                    other => anyhow::bail!("{key} does not know the key {other:?}"),
                }
                return Ok(());
            }
            // The sample table, as tab-separated text; null removes it.
            AutomationOptionScope::Workspace if key == "sample_metadata" => {
                self.session.sample_metadata = if value.is_null() {
                    None
                } else {
                    Some(
                        // Text is a table, sectioned or plain; `{"file_name", "text"}` reads it
                        // as a file of that name (a `.trio` file, say).
                        rgv_core::SampleMetadataTable::from_file_text(
                            value
                                .get("file_name")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or(""),
                            value.get("text").unwrap_or(value).as_str().ok_or_else(|| {
                                anyhow::anyhow!("{key} must be tab-separated text or null")
                            })?,
                        )
                        .map_err(|error| anyhow::anyhow!("{key}: {error}"))?,
                    )
                };
                self.metadata_filter_column = 0;
                self.metadata_filter_value = None;
                self.metadata_selected_tracks.clear();
                self.rebuild_all_panel_displays();
                self.mark_display_dirty("sample table replaced");
                return Ok(());
            }
            // The properties panel's copy-sequence actions for the selected feature.
            AutomationOptionScope::Workspace if key == "copy_feature_sequence" => {
                let name = automation_name(value, key)?;
                let part = match name.as_str() {
                    "genomic" => rgv_layout::FeatureSequencePart::Span,
                    "spliced" => rgv_layout::FeatureSequencePart::Spliced,
                    "coding" => rgv_layout::FeatureSequencePart::Coding,
                    "part" => rgv_layout::FeatureSequencePart::Part(
                        self.selected_feature_part()
                            .ok_or_else(|| anyhow::anyhow!("no part of the feature is selected"))?,
                    ),
                    other => {
                        let number = other
                            .strip_prefix("exon:")
                            .and_then(|number| number.parse::<usize>().ok())
                            .filter(|number| *number > 0)
                            .ok_or_else(|| {
                                anyhow::anyhow!("{key} is genomic, spliced, coding, part or exon:N")
                            })?;
                        // `exon:N` counts along the transcript, as the panel labels exons.
                        let (_, record) = self
                            .selected_feature_record()
                            .ok_or_else(|| anyhow::anyhow!("no feature is selected"))?;
                        let index = (0..record.blocks.len().max(1))
                            .find(|index| rgv_layout::exon_number(&record, *index) == number)
                            .ok_or_else(|| anyhow::anyhow!("the feature has no exon {number}"))?;
                        rgv_layout::FeatureSequencePart::Exon(index)
                    }
                };
                let sequence = self.selected_feature_sequence(part)?;
                self.egui_context.copy_text(sequence);
                return Ok(());
            }
            // A read context-menu action, run as the menu runs it.
            AutomationOptionScope::Workspace if key == "read_menu_action" => {
                let name = value
                    .get("action")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| anyhow::anyhow!("read_menu_action needs an action"))?;
                let position = value
                    .get("position")
                    .and_then(serde_json::Value::as_u64)
                    .map(|position| position.saturating_sub(1));
                let index = value
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|index| u16::try_from(index).ok());
                self.run_read_menu_action(alignment_track, name, position, index)?;
            }
            // Marked reads are view state, not a setting.
            AutomationOptionScope::Workspace if key == "marked_reads" => {
                let names = match value {
                    serde_json::Value::Null => Vec::new(),
                    serde_json::Value::String(names) => {
                        crate::app::marked_reads::parse_read_names(names)
                    }
                    serde_json::Value::Array(names) => names
                        .iter()
                        .map(|name| automation_name(name, key).map(String::into_bytes))
                        .collect::<Result<_>>()?,
                    _ => anyhow::bail!("{key} must be a string, a list of strings or null"),
                };
                self.set_marked_reads(alignment_track, names);
            }
            // The cache budget of Settings, in MiB: what a person changes there, so that what
            // follows a change (a refused view asked for again) can be exercised.
            AutomationOptionScope::Workspace if key == "cache_budget_mib" => {
                let mib = value
                    .as_u64()
                    .and_then(|mib| usize::try_from(mib).ok())
                    .filter(|mib| {
                        (rgv_core::MINIMUM_CACHE_BUDGET_MIB..=rgv_core::MAXIMUM_CACHE_BUDGET_MIB)
                            .contains(mib)
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "cache_budget_mib must be {} to {}",
                            rgv_core::MINIMUM_CACHE_BUDGET_MIB,
                            rgv_core::MAXIMUM_CACHE_BUDGET_MIB
                        )
                    })?;
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.cache_budget_mib = mib;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
            }
            AutomationOptionScope::Workspace if key == "mark_reads_with_base" => {
                let position = value
                    .get("position")
                    .and_then(serde_json::Value::as_u64)
                    .filter(|position| *position > 0)
                    .ok_or_else(|| {
                        anyhow::anyhow!("mark_reads_with_base needs a 1-based position")
                    })?;
                let base = value
                    .get("base")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|base| base.bytes().next())
                    .ok_or_else(|| anyhow::anyhow!("mark_reads_with_base needs a base"))?;
                let panel_id = self.session.panels.active().id;
                self.mark_reads_with_base(panel_id, alignment_track, position - 1, Some(base))?;
            }
            // Presets are not single settings: they replace a track's settings, or are app
            // preferences.
            AutomationOptionScope::Workspace if key == "alignment_preset" => {
                self.apply_alignment_preset(alignment_track, &automation_name(value, key)?)?;
            }
            AutomationOptionScope::Workspace if key == "save_alignment_preset" => {
                self.save_alignment_preset(alignment_track, &automation_name(value, key)?)?;
            }
            AutomationOptionScope::Workspace if key == "hidden_read_tags" => {
                let text = value.as_str().unwrap_or_default().to_owned();
                self.set_hidden_read_tags(&text)?;
            }
            AutomationOptionScope::Workspace if key == "delete_alignment_preset" => {
                self.delete_alignment_preset(&automation_name(value, key)?)?;
            }
            AutomationOptionScope::Workspace if key == "default_alignment_preset" => {
                let name = (!value.is_null())
                    .then(|| automation_name(value, key))
                    .transpose()?;
                self.set_default_alignment_preset(name.as_deref())?;
            }
            AutomationOptionScope::Workspace => {
                // A thin translation: every other workspace key is an alignment settings edit.
                let actions = crate::action::translate::alignment_option_actions(
                    &self.session,
                    workspace_alignment_option(key, value)?,
                    Some(alignment_track),
                )?;
                for action in actions {
                    self.apply_action(action)?;
                }
                self.rebuild_all_panel_displays();
            }
            AutomationOptionScope::Track { track_id } => {
                let source_exists = self
                    .session
                    .alignment_tracks
                    .iter()
                    .any(|track| track.config.id == track_id)
                    || self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .any(|track| track.id == track_id);
                anyhow::ensure!(source_exists, "track {} was not found", track_id.get());
                let presentation_intent = match key {
                    "visible" => Some(TrackIntent::SetNodeVisibility {
                        target: PresentationNodeId::Track {
                            channel: ui::TrackPane::Annotation,
                            track_id,
                        },
                        visible: automation_bool(value, key)?,
                    }),
                    "collapsed" => Some(TrackIntent::SetNodeVisibility {
                        target: PresentationNodeId::Track {
                            channel: ui::TrackPane::Annotation,
                            track_id,
                        },
                        visible: !automation_bool(value, key)?,
                    }),
                    "height" => Some(TrackIntent::ResizeNode {
                        target: PresentationNodeId::Track {
                            channel: ui::TrackPane::Annotation,
                            track_id,
                        },
                        preferred_height: automation_f32(value, key)?,
                    }),
                    _ => None,
                };
                // A variant lane is as tall as its sample rows: a height resizes the rows.
                if key == "height" && self.lane_height_is_its_variant_rows(track_id) {
                    self.fit_variant_rows_to_height(track_id, automation_f32(value, key)?);
                }
                if let Some(intent) = presentation_intent {
                    self.apply_track_intents(&[intent])?;
                    self.rebuild_all_panel_displays();
                    self.mark_display_dirty("explicit display invalidation");
                    return Ok(());
                }
                // A GWAS track's own display settings.
                if key.starts_with("gwas_") {
                    let track = self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .find(|track| track.id == track_id)
                        .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
                    anyhow::ensure!(
                        track.kind == rgv_core::TrackKind::Gwas,
                        "track {} is not a GWAS track",
                        track_id.get()
                    );
                    let mut config = track.clone();
                    match key {
                        "gwas_automatic_maximum" => {
                            config.gwas.automatic_maximum = automation_bool(value, key)?;
                        }
                        "gwas_maximum_score" => {
                            config.gwas.maximum_score = automation_f32(value, key)?;
                            config.gwas.automatic_maximum = false;
                        }
                        "gwas_scale_points_by_value" => {
                            config.gwas.scale_points_by_value = automation_bool(value, key)?;
                        }
                        "gwas_point_size" => config.gwas.point_size = automation_f32(value, key)?,
                        "gwas_maximum_point_size" => {
                            config.gwas.maximum_point_size = automation_f32(value, key)?;
                        }
                        "gwas_show_axis" => config.gwas.show_axis = automation_bool(value, key)?,
                        _ => anyhow::bail!("unknown GWAS-track option {key}"),
                    }
                    anyhow::ensure!(config.gwas.is_valid(), "{key} is out of range");
                    if config != *track {
                        self.apply_action(crate::action::Action::SetTrackConfigs {
                            tracks: vec![config],
                        })?;
                    }
                    self.rebuild_all_panel_displays();
                    return Ok(());
                }
                // A copy-number or mutation track's cohort and display settings.
                if key.starts_with("cohort_")
                    || key.starts_with("copy_number_")
                    || key.starts_with("mutation_")
                {
                    let track = self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .find(|track| track.id == track_id)
                        .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
                    let mut config = track.clone();
                    match track.kind {
                        rgv_core::TrackKind::CopyNumber if !key.starts_with("mutation_") => {
                            set_copy_number_option(&mut config.copy_number, key, value)?;
                            anyhow::ensure!(config.copy_number.is_valid(), "{key} is out of range");
                        }
                        rgv_core::TrackKind::Mutation if !key.starts_with("copy_number_") => {
                            set_mutation_option(&mut config.mutation, key, value)?;
                            anyhow::ensure!(config.mutation.is_valid(), "{key} is out of range");
                        }
                        _ => anyhow::bail!("{key} does not apply to track {}", track_id.get()),
                    }
                    if config != *track {
                        self.apply_action(crate::action::Action::SetTrackConfigs {
                            tracks: vec![config],
                        })?;
                    }
                    self.rebuild_all_panel_displays();
                    return Ok(());
                }
                // An interaction track's own display settings.
                if key.starts_with("interaction_") {
                    let track = self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .find(|track| track.id == track_id)
                        .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
                    anyhow::ensure!(
                        track.kind == rgv_core::TrackKind::Interaction,
                        "track {} is not an interaction track",
                        track_id.get()
                    );
                    let mut config = track.clone();
                    set_interaction_option(&mut config.interaction, key, value)?;
                    anyhow::ensure!(config.interaction.is_valid(), "{key} is out of range");
                    if config != *track {
                        self.apply_action(crate::action::Action::SetTrackConfigs {
                            tracks: vec![config],
                        })?;
                    }
                    self.rebuild_all_panel_displays();
                    return Ok(());
                }
                // A quantitative track's own display settings.
                if key.starts_with("quantitative_") {
                    let track = self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .find(|track| track.id == track_id)
                        .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
                    anyhow::ensure!(
                        track.kind == rgv_core::TrackKind::Quantitative,
                        "track {} is not a quantitative track",
                        track_id.get()
                    );
                    let mut config = track.clone();
                    set_quantitative_option(&mut config.quantitative, key, value)?;
                    if config != *track {
                        self.apply_action(crate::action::Action::SetTrackConfigs {
                            tracks: vec![config],
                        })?;
                    }
                    self.rebuild_all_panel_displays();
                    return Ok(());
                }
                // A feature track's own display settings.
                if key.starts_with("feature_") {
                    let key = key.to_owned();
                    let value = value.clone();
                    let mut failure = None;
                    self.apply_automation_feature_setting(track_id, |settings| {
                        if let Err(error) = set_feature_option(settings, &key, &value) {
                            failure = Some(error);
                        }
                    })?;
                    return failure.map_or(Ok(()), Err);
                }
                // A thin translation: a rename or sample association is a label edit.
                let alignment = self
                    .session
                    .alignment_tracks
                    .iter()
                    .any(|track| track.config.id == track_id);
                let edit = match key {
                    "name" => TrackLabelEdit::Name(automation_name(value, key)?),
                    "sample_key" => {
                        TrackLabelEdit::SampleKey(automation_optional_name(value, key)?)
                    }
                    _ if alignment => anyhow::bail!("unknown alignment-track option {key}"),
                    _ => anyhow::bail!("unknown auxiliary-track option {key}"),
                };
                for action in
                    crate::action::translate::track_label_actions(&self.session, track_id, edit)?
                {
                    self.apply_action(action)?;
                }
                self.rebuild_all_panel_displays();
            }
            AutomationOptionScope::Panel { panel_id } => {
                // The panel-level `vertical_scroll_points` field mirrors the primary track only.
                let mirrors_primary = alignment_track == self.primary_alignment_track_id();
                let primary_track_id = alignment_track;
                if self.session.panels.get(panel_id).is_none() {
                    anyhow::bail!("panel {} was not found", panel_id.get());
                }
                match key {
                    "vertical_scroll_points" => {
                        let scroll = automation_f32(value, key)?;
                        anyhow::ensure!(scroll >= 0.0, "{key} must be non-negative");
                        let panel = self
                            .session
                            .panels
                            .get_mut(panel_id)
                            .expect("panel existence was checked above");
                        let maximum = panel
                            .scroll_display_cache
                            .as_ref()
                            .and_then(|cache| {
                                cache
                                    .read_panels
                                    .iter()
                                    .find(|read_panel| read_panel.track_id == primary_track_id)
                            })
                            .map_or(0.0, |read_panel| {
                                (panel
                                    .read_panel_scroll_state(primary_track_id)
                                    .content_bottom_points
                                    - read_panel.clip_bottom)
                                    .max(0.0)
                            });
                        let scroll = scroll.min(maximum);
                        if mirrors_primary {
                            panel.vertical_scroll_points = scroll;
                        }
                        panel
                            .read_panel_scrolls
                            .entry(primary_track_id)
                            .or_default()
                            .scroll_points = scroll;
                    }
                    "annotation_scroll_points" => {
                        let scroll = automation_f32(value, key)?;
                        anyhow::ensure!(scroll >= 0.0, "{key} must be non-negative");
                        self.session.panels.annotation_scroll_points =
                            scroll.min(crate::workspace::panels::maximum_annotation_scroll_points(
                                &self.session.panels,
                            ));
                    }
                    // The name shown in the panel's header in place of `Panel N`; null clears.
                    "name" => {
                        let name = if value.is_null() {
                            None
                        } else {
                            Some(automation_name(value, key)?)
                                .filter(|name| !name.trim().is_empty())
                        };
                        self.session
                            .panels
                            .get_mut(panel_id)
                            .expect("panel existence was checked above")
                            .name = name;
                        self.bump_workspace_revision();
                    }
                    _ => anyhow::bail!("unknown panel option {key}"),
                }
                self.rebuild_all_panel_displays();
            }
        }
        self.mark_display_dirty("explicit display invalidation");
        Ok(())
    }

    /// Edits the transcript settings of a gene-model track as one track-settings action, as
    /// the track settings window does.
    fn apply_automation_gene_model_setting(
        &mut self,
        track_id: TrackId,
        edit: impl FnOnce(&mut rgv_core::FeatureTrackSettings),
    ) -> Result<()> {
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
        anyhow::ensure!(
            track.kind == rgv_core::TrackKind::GeneModel,
            "track {} is not a gene-model track",
            track_id.get()
        );
        let mut config = track.clone();
        edit(&mut config.feature);
        if config != *track {
            self.apply_action(crate::action::Action::SetTrackConfigs {
                tracks: vec![config],
            })?;
        }
        self.rebuild_all_panel_displays();
        Ok(())
    }

    /// Edits one feature or gene-model track's settings as an undoable action, as the settings
    /// panel does.
    fn apply_automation_feature_setting(
        &mut self,
        track_id: TrackId,
        edit: impl FnOnce(&mut rgv_core::FeatureTrackSettings),
    ) -> Result<()> {
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
        anyhow::ensure!(
            matches!(
                track.kind,
                rgv_core::TrackKind::Feature | rgv_core::TrackKind::GeneModel
            ),
            "track {} is not a feature track",
            track_id.get()
        );
        let mut config = track.clone();
        edit(&mut config.feature);
        if config != *track {
            self.apply_action(crate::action::Action::SetTrackConfigs {
                tracks: vec![config],
            })?;
        }
        self.rebuild_all_panel_displays();
        Ok(())
    }

    /// Edits one variant track's settings as an undoable action, as the settings panel does.
    fn apply_automation_variant_setting(
        &mut self,
        track_id: TrackId,
        edit: impl FnOnce(&mut rgv_core::VariantTrackSettings),
    ) -> Result<()> {
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| anyhow::anyhow!("track {} was not found", track_id.get()))?;
        anyhow::ensure!(
            track.kind == rgv_core::TrackKind::Variant,
            "track {} is not a variant track",
            track_id.get()
        );
        let mut config = track.clone();
        edit(&mut config.variant);
        anyhow::ensure!(
            config.variant.is_valid(),
            "the variant settings for track {} are not valid",
            track_id.get()
        );
        if config != *track {
            self.apply_action(crate::action::Action::SetTrackConfigs {
                tracks: vec![config],
            })?;
        }
        self.rebuild_all_panel_displays();
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_automation_setting(
        &mut self,
        setting: &AutomationSetting,
    ) -> Result<serde_json::Value> {
        let requested = serde_json::to_value(setting)?;
        let before = serde_json::to_value(self.automation_workspace_snapshot())?;
        let mut deferred_shell_change = false;
        match setting {
            AutomationSetting::WindowSize { width, height } => {
                let current = self
                    .window
                    .inner_size()
                    .to_logical::<f64>(self.window.scale_factor());
                deferred_shell_change = (current.width - f64::from(*width)).abs() >= 0.5
                    || (current.height - f64::from(*height)).abs() >= 0.5;
                let _ = self.window.request_inner_size(winit::dpi::LogicalSize::new(
                    f64::from(*width),
                    f64::from(*height),
                ));
                self.window.request_redraw();
            }
            AutomationSetting::InterfaceScalePercent { value } => {
                let scale = f32::from(*value) / 100.0;
                deferred_shell_change = (self.egui_context.zoom_factor() - scale).abs() > 0.001;
                self.egui_context.set_zoom_factor(scale);
                self.egui_context.request_repaint();
                self.window.request_redraw();
            }
            AutomationSetting::ReadBrowsingBufferPercent { .. }
            | AutomationSetting::TotalCacheBudgetMib { .. }
            | AutomationSetting::TrackPipeline { .. } => {
                // A thin translation: a preference setting is one preferences action, applied
                // exactly as the Settings window applies it.
                let action =
                    crate::action::translate::preference_setting_action(&self.session, setting)
                        .expect("every preference setting translates to preferences");
                deferred_shell_change = self.apply_action(action)?.changed;
            }
            AutomationSetting::PropertiesPanelExpanded { value } => {
                let id = egui::Id::new("properties-panel-expanded");
                let current = self
                    .egui_context
                    .data(|data| data.get_temp::<bool>(id))
                    .unwrap_or(true);
                deferred_shell_change = current != *value;
                self.egui_context
                    .data_mut(|data| data.insert_temp(id, *value));
                self.egui_context.request_repaint();
                self.window.request_redraw();
            }
            AutomationSetting::PropertiesPanelWidth { value } => {
                let id = egui::Id::new("properties-panel");
                let current = egui::containers::panel::PanelState::load(&self.egui_context, id)
                    .map_or(340.0, |state| state.outer_rect.width());
                deferred_shell_change = (current - value).abs() >= 0.5;
                let rect = egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(*value, self.workspace_layout.properties.height().max(1.0)),
                );
                self.egui_context.data_mut(|data| {
                    data.insert_persisted(
                        id,
                        egui::containers::panel::PanelState { outer_rect: rect },
                    );
                });
                self.egui_context.request_repaint();
                self.window.request_redraw();
            }
            AutomationSetting::PropertiesPanelResizeActive { value } => {
                deferred_shell_change = self.automation_properties_resize_active != *value;
                self.automation_properties_resize_active = *value;
                if *value {
                    // A held sash may pause long enough for inspection or a
                    // native capture. Gesture lifecycle, not elapsed wall
                    // time, decides when the final resolution query is due.
                    self.pending_resolution_query_refresh = None;
                } else if deferred_shell_change {
                    self.schedule_resolution_query_refresh();
                }
                self.egui_context.request_repaint();
                self.window.request_redraw();
            }
            AutomationSetting::ShowReads { value, track_id } => self.apply_automation_option_for(
                &AutomationOptionScope::Workspace,
                "show_reads",
                &serde_json::json!(value),
                *track_id,
            )?,
            AutomationSetting::ShowReference { .. }
            | AutomationSetting::ShowCoverage { .. }
            | AutomationSetting::ShowJunctions { .. }
            | AutomationSetting::SashimiJunctions { .. }
            | AutomationSetting::ViewAsPairs { .. }
            | AutomationSetting::AlignmentDensity { .. }
            | AutomationSetting::IncludeSecondary { .. }
            | AutomationSetting::IncludeSupplementary { .. }
            | AutomationSetting::CoverageScaleTransform { .. }
            | AutomationSetting::ReadBaseDisplayMode { .. }
            | AutomationSetting::ShadeReadBasesByQuality { .. }
            | AutomationSetting::MappingQualityDisplay { .. }
            | AutomationSetting::ShowModifiedBases { .. }
            | AutomationSetting::OverlappingMatePolicy { .. }
            | AutomationSetting::ModifiedBaseColorMode { .. }
            | AutomationSetting::ShowUnmodifiedModificationCalls { .. }
            | AutomationSetting::ModificationLaneCode { .. }
            | AutomationSetting::AlignmentColorMode { .. }
            | AutomationSetting::AlignmentViewFilter { .. }
            | AutomationSetting::AlignmentHighlightFilter { .. }
            | AutomationSetting::ReadStackingMode { .. }
            | AutomationSetting::CompleteReadLimit { .. } => {
                // A thin translation: the alignment settings are one settings action.
                self.apply_command_translation(&rgv_automation::AutomationCommand::Configure {
                    setting: setting.clone(),
                })?;
                self.rebuild_all_panel_displays();
            }
            AutomationSetting::RebuildStableReadArchitecture {
                panel_id,
                track_ids,
            } => {
                self.ensure_automation_alignment_tracks(track_ids)?;
                anyhow::ensure!(
                    self.session.panels.get(*panel_id).is_some(),
                    "panel {} was not found",
                    panel_id.get()
                );
                for track in self
                    .session
                    .alignment_tracks
                    .iter_mut()
                    .filter(|track| track_ids.contains(&track.config.id))
                {
                    anyhow::ensure!(
                        track.config.filters.read_stacking_mode == ReadStackingMode::Stable,
                        "Rebuild stable architecture requires stable read stacking for track {}",
                        track.config.id.get()
                    );
                    let projection = track.projection_mut(*panel_id);
                    projection.advance_scene_generation();
                }
                self.request_all_alignment_queries();
                self.rebuild_all_panel_displays();
            }
            AutomationSetting::PresentationSectionExpanded { .. }
            | AutomationSetting::PresentationNodeVisible { .. }
            | AutomationSetting::PresentationNodeHeight { .. }
            | AutomationSetting::PresentationGroupExpanded { .. }
            | AutomationSetting::PresentationGroupVisible { .. }
            | AutomationSetting::PresentationCompositeVisible { .. }
            | AutomationSetting::PresentationGroup { .. }
            | AutomationSetting::PresentationUngroup { .. }
            | AutomationSetting::ReadPaneHeight { .. } => {
                // A thin translation: the arrangement settings are track intents.
                let intents = crate::action::translate::setting_track_intents(setting)
                    .expect("every arrangement setting translates to track intents");
                self.apply_action(crate::action::Action::ApplyTrackIntents { intents })?;
                self.rebuild_all_panel_displays();
            }
            AutomationSetting::TrackHeight { track_id, value } => self.apply_automation_option(
                &AutomationOptionScope::Track {
                    track_id: *track_id,
                },
                "height",
                &serde_json::json!(value),
            )?,
            AutomationSetting::TrackCollapsed { track_id, value } => self.apply_automation_option(
                &AutomationOptionScope::Track {
                    track_id: *track_id,
                },
                "collapsed",
                &serde_json::json!(value),
            )?,
            AutomationSetting::TrackVisible { track_id, value } => self.apply_automation_option(
                &AutomationOptionScope::Track {
                    track_id: *track_id,
                },
                "visible",
                &serde_json::json!(value),
            )?,
            AutomationSetting::TrackTranscripts { track_id, value } => {
                self.apply_automation_gene_model_setting(*track_id, |settings| {
                    settings.transcripts = *value;
                })?;
            }
            AutomationSetting::TrackProteinCodingOnly { track_id, value } => {
                self.apply_automation_gene_model_setting(*track_id, |settings| {
                    settings.protein_coding_only = *value;
                })?;
            }
            AutomationSetting::VariantDisplay {
                track_id,
                display_mode,
                show_genotypes,
                show_sample_names,
                genotype_row_height,
                site_band_height,
            } => self.apply_automation_variant_setting(*track_id, |settings| {
                if let Some(value) = display_mode {
                    settings.display_mode = *value;
                }
                if let Some(value) = show_genotypes {
                    settings.show_genotypes = *value;
                }
                if let Some(value) = show_sample_names {
                    settings.show_sample_names = *value;
                }
                if let Some(value) = genotype_row_height {
                    settings.genotype_row_height = *value;
                }
                if let Some(value) = site_band_height {
                    settings.site_band_height = *value;
                }
            })?,
            AutomationSetting::VariantSiteColor {
                track_id,
                mode,
                frequency_scale,
            } => self.apply_automation_variant_setting(*track_id, |settings| {
                settings.color_mode = mode.clone();
                if let Some(scale) = frequency_scale {
                    settings.frequency_color_scale = *scale;
                }
            })?,
            AutomationSetting::VariantGenotypeColor {
                track_id,
                mode,
                methylation_min_base_count,
            } => self.apply_automation_variant_setting(*track_id, |settings| {
                settings.genotype_color_mode = mode.clone();
                if let Some(count) = methylation_min_base_count {
                    settings.methylation_min_base_count = *count;
                }
            })?,
            AutomationSetting::VariantColorRange {
                track_id,
                field,
                range,
            } => self.apply_automation_variant_setting(*track_id, |settings| match range {
                Some(range) => {
                    settings.field_color_ranges.insert(field.clone(), *range);
                }
                None => {
                    settings.field_color_ranges.remove(field);
                }
            })?,
            AutomationSetting::VariantSampleSort {
                track_id,
                mode,
                direction,
                locus,
            } => {
                // Captured now if the anchor is loaded; otherwise the first time it is.
                let anchor = self.variant_sort_anchor(*track_id, locus.as_ref());
                self.apply_automation_variant_setting(*track_id, |settings| {
                    settings.sample_sort = rgv_core::VariantSampleSort {
                        mode: mode.clone(),
                        direction: *direction,
                        locus: locus.clone(),
                        anchor,
                    };
                })?;
            }
            AutomationSetting::VariantSampleGrouping {
                track_id,
                grouping,
                attribute,
            } => self.apply_automation_variant_setting(*track_id, |settings| {
                settings.genotype_grouping = *grouping;
                if attribute.is_some() {
                    settings.sample_group_attribute.clone_from(attribute);
                }
            })?,
            AutomationSetting::VariantSampleFilter {
                track_id,
                clauses,
                match_any,
            } => self.apply_automation_variant_setting(*track_id, |settings| {
                let mut clauses = clauses.iter().cloned();
                settings.sample_attribute_filter = clauses.next();
                settings.sample_attribute_filters = clauses.collect();
                settings.sample_attribute_filter_match_any = *match_any;
            })?,
            AutomationSetting::VerticalScrollPoints {
                panel_id,
                value,
                track_id,
            } => self.apply_automation_option_for(
                &AutomationOptionScope::Panel {
                    panel_id: *panel_id,
                },
                "vertical_scroll_points",
                &serde_json::json!(value),
                *track_id,
            )?,
            AutomationSetting::AnnotationScrollPoints { panel_id, value } => self
                .apply_automation_option(
                    &AutomationOptionScope::Panel {
                        panel_id: *panel_id,
                    },
                    "annotation_scroll_points",
                    &serde_json::json!(value),
                )?,
            AutomationSetting::ReadStackScrollPoints { panel_id, value } => {
                let Some(panel) = self.session.panels.get_mut(*panel_id) else {
                    anyhow::bail!("panel {} was not found", panel_id.get());
                };
                let maximum = (panel.pane_layout.reads.content_bottom
                    - panel.pane_layout.reads.pane_rect.bottom())
                .max(0.0);
                panel.read_stack_scroll_points = value.clamp(0.0, maximum);
                self.rebuild_all_panel_displays();
            }
            AutomationSetting::ReadPanelScrollPoints {
                panel_id,
                track_id,
                value,
            } => {
                self.ensure_automation_alignment_tracks(&[*track_id])?;
                let Some(panel) = self.session.panels.get_mut(*panel_id) else {
                    anyhow::bail!("panel {} was not found", panel_id.get());
                };
                let maximum = panel
                    .scroll_display_cache
                    .as_ref()
                    .and_then(|cache| {
                        cache
                            .read_panels
                            .iter()
                            .find(|read_panel| read_panel.track_id == *track_id)
                    })
                    .map_or(0.0, |read_panel| {
                        (panel
                            .read_panel_scroll_state(*track_id)
                            .content_bottom_points
                            - read_panel.clip_bottom)
                            .max(0.0)
                    });
                panel
                    .read_panel_scrolls
                    .entry(*track_id)
                    .or_default()
                    .scroll_points = value.clamp(0.0, maximum);
                self.rebuild_all_panel_displays();
            }
            AutomationSetting::ReadPanelDensity {
                panel_id,
                track_id,
                value,
            } => {
                self.ensure_automation_alignment_tracks(&[*track_id])?;
                anyhow::ensure!(
                    self.session.panels.get(*panel_id).is_some(),
                    "panel {} was not found",
                    panel_id.get()
                );
                self.set_read_panel_density(*panel_id, *track_id, *value);
                self.invalidate_automation_alignment_layouts(Some(&[*track_id]), false);
                self.rebuild_all_panel_displays();
            }
        }
        self.bump_workspace_revision();
        let workspace = self.automation_workspace_snapshot();
        let after = serde_json::to_value(&workspace)?;
        let effective = match setting {
            AutomationSetting::VerticalScrollPoints {
                panel_id,
                track_id: None,
                ..
            } => workspace
                .panels
                .iter()
                .find(|panel| panel.id == *panel_id)
                .map(|panel| serde_json::json!(panel.vertical_scroll_points)),
            AutomationSetting::VerticalScrollPoints {
                panel_id,
                track_id: Some(track_id),
                ..
            } => self.session.panels.get(*panel_id).map(|panel| {
                serde_json::json!(panel.read_panel_scroll_state(*track_id).scroll_points)
            }),
            AutomationSetting::AnnotationScrollPoints { panel_id, .. } => workspace
                .panels
                .iter()
                .find(|panel| panel.id == *panel_id)
                .map(|panel| serde_json::json!(panel.annotation_scroll_points)),
            AutomationSetting::ReadStackScrollPoints { panel_id, .. } => workspace
                .panels
                .iter()
                .find(|panel| panel.id == *panel_id)
                .map(|panel| serde_json::json!(panel.read_stack_scroll_points)),
            AutomationSetting::ReadPanelScrollPoints {
                panel_id, track_id, ..
            } => workspace
                .panels
                .iter()
                .find(|panel| panel.id == *panel_id)
                .and_then(|panel| {
                    panel
                        .read_panel_states
                        .iter()
                        .find(|state| state.track_id == *track_id)
                })
                .map(|state| serde_json::json!(state.scroll_points)),
            AutomationSetting::ReadPanelDensity {
                panel_id, track_id, ..
            } => workspace
                .panels
                .iter()
                .find(|panel| panel.id == *panel_id)
                .and_then(|panel| {
                    panel
                        .read_panel_states
                        .iter()
                        .find(|state| state.track_id == *track_id)
                })
                .map(|state| serde_json::json!(state.effective_density)),
            AutomationSetting::TrackHeight { track_id, .. } => workspace
                .tracks
                .iter()
                .find(|track| track.id == *track_id)
                .map(|track| serde_json::json!(track.height)),
            AutomationSetting::CompleteReadLimit { track_ids, .. } => workspace
                .tracks
                .iter()
                .find(|track| track_ids.contains(&track.id))
                .and_then(|track| track.alignment.as_ref())
                .map(|alignment| serde_json::json!(alignment.requested_complete_read_limit)),
            _ => Some(
                requested
                    .get("value")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            ),
        }
        .unwrap_or(serde_json::Value::Null);
        let requested_value = requested
            .get("value")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let clamped = requested_value != serde_json::Value::Null && requested_value != effective;
        Ok(serde_json::json!({
            "setting": requested.get("setting").cloned().unwrap_or(serde_json::Value::Null),
            "requested": requested_value,
            "effective": effective,
            "changed": before != after || deferred_shell_change,
            "clamped": clamped,
            "reason": clamped.then_some("requested value was constrained by the rendered layout"),
            "application_instance_id": self.application_instance_id,
            "workspace_revision": self.session.workspace_revision,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_track_settings_address_the_named_alignment_track_and_default_to_the_primary() {
        let (primary, second) = (TrackId::new(1), TrackId::new(4));
        let open = |track_id: TrackId| track_id == primary || track_id == second;
        assert_eq!(
            automation_alignment_target(None, primary, open).unwrap(),
            primary
        );
        assert_eq!(
            automation_alignment_target(Some(second), primary, open).unwrap(),
            second
        );
        let error = automation_alignment_target(Some(TrackId::new(9)), primary, open).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("alignment track 9 was not found")
        );
    }
}
