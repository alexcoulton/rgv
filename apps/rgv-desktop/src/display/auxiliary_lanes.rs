use crate::display::auxiliary::{
    feature_presentation, measured_feature_label_widths, quantitative_display_records,
    quantitative_object_id_span, quantitative_overlay_members, quantitative_overlay_subtracks,
    shared_copy_number_range, shared_quantitative_range, snapshot_data_record_count,
    strip_object_ids, track_options_with_object_ids,
};
use crate::display::genomic_pass::lane_top;
use crate::display::{GenomicDisplayPass, primary_pinned_gene_id};
use crate::ui::gestures::retained_data_overlaps;
use crate::ui::{TrackFrame, TrackFrameKey, TrackSubtrack};
use crate::workspace::context_lanes::{
    ContextLaneDraft, ContextLaneKey, prepared_context_viewport,
};
use crate::{Viewer, ui};
use rgv_core::PanelId;
use rgv_core::{
    CopyNumberTrackSettings, MutationTrackSettings, QuantitativeScaleMode, TrackConfig, TrackId,
    TrackKind, Viewport,
};
use rgv_engine::TrackSnapshotData;
use rgv_layout::{
    DisplayList, ObjectIdAllocator, TrackLayoutOptions, layout_gwas, layout_interactions,
    layout_variant_query_in_view, variant_sample_order, variant_track_height,
};
use std::collections::BTreeSet;

/// Inputs for laying out one visible member of an auxiliary lane.
struct AuxiliaryMemberLane<'a> {
    member: &'a TrackConfig,
    data: &'a TrackSnapshotData,
    source_viewport: Viewport,
    options: TrackLayoutOptions,
    /// Top and bottom of the lane's frame.
    top: f32,
    bottom: f32,
    annotation_clip_bottom: f32,
    effective_auxiliary_configs: &'a [TrackConfig],
    /// Copy-number and mutation settings of the lane's anchor track.
    effective_copy_number_settings: &'a CopyNumberTrackSettings,
    effective_mutation_settings: &'a MutationTrackSettings,
    /// The on-screen genomic range; `source_viewport` spans the whole loaded interval.
    visible_interval: (u64, u64),
}

/// Shortest sample row, in points, that carries its sample's name in the label column.
const MINIMUM_NAMED_ROW_HEIGHT: f32 = 9.0;

/// What the label column says for a cohort lane whose rows are too thin to name one by one:
/// how many samples it holds, all of them drawn.
fn sample_count_note(samples: usize, top: f32, bottom: f32) -> TrackSubtrack {
    TrackSubtrack {
        alignment_subtrack: None,
        label: format!("{samples} samples"),
        detail: Some("make the track taller for names".to_owned()),
        // Under the track's own name.
        top: (top + 22.0).min(bottom),
        bottom,
        collapsed: false,
        composite_member: None,
    }
}

/// Drops the text of `display` that does not lie wholly within its lane, from `top` to
/// `bottom`: a line is placed by its middle and is as tall as its font, and one cut by the
/// lane's edge would hang over the next lane.
pub(crate) fn keep_texts_within_lane(display: &mut DisplayList, top: f32, bottom: f32) {
    display.texts.retain(|text| {
        let half = text.font_size * 0.5;
        text.y - half >= top && text.y + half <= bottom
    });
}

/// What the gutter says beside a genotype matrix whose cells are not all single loaded
/// genotypes, most important first.
pub(crate) fn variant_matrix_note(
    layout: &rgv_layout::VariantLayout,
) -> Option<(&'static str, String)> {
    if layout.genotype_cells_not_loaded > 0 {
        Some((
            "Genotypes not loaded",
            format!(
                "{} cells · zoom in or select fewer samples",
                layout.genotype_cells_not_loaded
            ),
        ))
    } else if layout.genotype_cells_dropped > 0 {
        Some((
            "Matrix too large to draw",
            format!("{} cells left out · zoom in", layout.genotype_cells_dropped),
        ))
    } else if layout.genotype_cells_aggregated > 0 {
        Some((
            "Variants combined",
            "close variants share a column · zoom in to separate".to_owned(),
        ))
    } else {
        None
    }
}

/// What the gutter says beside a track whose file has no contig the view's contig matches
/// under any spelling (`chr1`, `1`, …).
pub(crate) fn contig_absent_note(contig: &str) -> (&'static str, String) {
    (
        "Not in this file",
        format!("the file has no contig matching {contig}"),
    )
}

/// What is settled about an annotation track's lane before it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AuxiliaryLaneShape {
    pub(super) composite_visible: bool,
    pub(super) member_content_visible: bool,
    /// The lane's contents show.
    pub(super) visible: bool,
    pub(super) collapsed: bool,
    pub(super) height: f32,
}

impl Viewer {
    /// Whether the lane of `config` (with the `members` drawn in it) shows its contents, and
    /// how tall it is. Decided from saved settings and, for a genotype matrix, the number of
    /// samples loaded; nothing is drawn.
    pub(super) fn auxiliary_lane_shape(
        &self,
        panel_id: PanelId,
        config: &TrackConfig,
        members: &[&TrackConfig],
        viewport_interval: rgv_core::GenomicInterval,
    ) -> AuxiliaryLaneShape {
        let overlay_group = config.quantitative.overlay_group;
        let composite_visible = overlay_group.is_none_or(|group| {
            self.session
                .track_presentation
                .composite_content_visible(ui::TrackPane::Annotation, group)
        });
        let member_content_visible = members.iter().any(|member| member.visible);
        let visible = composite_visible && member_content_visible;
        let collapsed = !visible
            || members
                .iter()
                .filter(|member| member.visible)
                .all(|member| member.collapsed);
        let height = if collapsed {
            26.0
        } else if config.kind == TrackKind::Variant && config.variant.show_genotypes {
            let sample_count = self
                .session
                .panels
                .panel(panel_id)
                .track_snapshots
                .iter()
                .find(|snapshot| snapshot.id == config.id)
                .and_then(|snapshot| match &snapshot.data {
                    TrackSnapshotData::Variants(query) => Some(
                        variant_sample_order(
                            query,
                            &config.variant,
                            self.session.sample_metadata.as_ref(),
                            self.selected_auxiliary_record(panel_id, config.id),
                            Some((viewport_interval.start(), viewport_interval.end())),
                        )
                        .rows
                        .len(),
                    ),
                    _ => None,
                })
                .unwrap_or(0);
            if sample_count > 0 {
                variant_track_height(sample_count, &config.variant).clamp(40.0, 24_000.0)
            } else {
                config.height.clamp(40.0, 1_200.0)
            }
        } else {
            members
                .iter()
                .filter(|member| member.visible && !member.collapsed)
                .map(|member| member.height.clamp(40.0, 1_200.0))
                .reduce(f32::max)
                .unwrap_or(40.0)
        };
        // Held shorter while the annotation pane is too short for all its lanes.
        let height = self
            .squished_annotation_height(TrackFrameKey::Auxiliary(config.id))
            .map_or(height, |squished| height.min(squished));
        AuxiliaryLaneShape {
            composite_visible,
            member_content_visible,
            visible,
            collapsed,
            height,
        }
    }

    /// Every auxiliary track except the pinned gene model, with quantitative
    /// overlay groups drawn once at their first member.
    #[allow(clippy::too_many_lines)]
    pub(super) fn push_auxiliary_lanes(
        &mut self,
        panel_id: PanelId,
        pass: &mut GenomicDisplayPass,
    ) {
        let annotation_clip_bottom = pass.annotation_clip_bottom;
        let desired_context_interval = pass.desired_context_interval;
        let effective_auxiliary_configs = &pass.effective_auxiliary_configs;
        let pinned_gene_id = primary_pinned_gene_id(effective_auxiliary_configs);
        let viewport_interval = pass.viewport_interval;
        let target_viewport = pass.target_viewport;
        let generation = pass.generation;
        let visible_context_lanes = &mut pass.visible_context_lanes;
        let pending_context_lanes = &mut pass.pending_context_lanes;
        let unavailable_context_lanes = &mut pass.unavailable_context_lanes;
        let context_lane_drafts = &mut pass.context_lane_drafts;
        let object_ids = &mut pass.object_ids;
        // Where the next lane would start if the lanes were stacked in the order made.
        let mut next_top = pass.top;
        let display_configs = effective_auxiliary_configs
            .iter()
            .filter(|track| Some(track.id) != pinned_gene_id)
            .collect::<Vec<_>>();
        let mut rendered_overlay_groups = BTreeSet::new();
        for config in &display_configs {
            let members = if config.kind == TrackKind::Quantitative
                && let Some(group) = config.quantitative.overlay_group
            {
                if !rendered_overlay_groups.insert(group) {
                    continue;
                }
                quantitative_overlay_members(config, &display_configs)
            } else {
                vec![*config]
            };
            // Drawn where the layout puts the lane.
            let top = lane_top(
                &pass.lane_tops,
                TrackFrameKey::Auxiliary(config.id),
                next_top,
            );
            let overlay_group = config.quantitative.overlay_group;
            let AuxiliaryLaneShape {
                composite_visible,
                member_content_visible,
                visible,
                collapsed,
                height,
            } = self.auxiliary_lane_shape(panel_id, config, &members, viewport_interval);
            let effective_copy_number_settings = config.copy_number.clone();
            let effective_mutation_settings = config.mutation.clone();
            let bottom = top + height;
            let mut subtracks = quantitative_overlay_subtracks(&members, top, height);
            if visible && !collapsed {
                for member in members
                    .iter()
                    .filter(|member| member.visible && !member.collapsed)
                {
                    if self.track_tiles.is_routed(member.id) {
                        // Drawn by the tile pipeline; it reports its own readiness below.
                        continue;
                    }
                    let key = ContextLaneKey::Auxiliary(member.id);
                    visible_context_lanes.insert(
                        key,
                        (
                            TrackFrameKey::Auxiliary(config.id),
                            Some(desired_context_interval),
                        ),
                    );
                    if self.session.panels.panel(panel_id).pending_queries.tracks
                        || self.session.panels.panel(panel_id).track_settled_generation
                            != Some(generation)
                    {
                        pending_context_lanes.insert(key);
                    }
                    if self
                        .session
                        .panels
                        .panel(panel_id)
                        .track_query_error_generations
                        .get(&member.id)
                        == Some(&generation)
                    {
                        unavailable_context_lanes.insert(key);
                    }
                }
            }
            if visible && !collapsed {
                for member in members
                    .iter()
                    .filter(|member| member.visible && !member.collapsed)
                {
                    if self.track_tiles.is_routed(member.id) {
                        if let Some(subtrack) =
                            self.track_tile_lane_subtrack(panel_id, member.id, top, bottom)
                        {
                            subtracks.push(subtrack);
                        }
                        continue;
                    }
                    let Some(snapshot) = self
                        .session
                        .panels
                        .panel(panel_id)
                        .track_snapshots
                        .iter()
                        .find(|snapshot| snapshot.id == member.id)
                    else {
                        continue;
                    };
                    let Some(loaded_interval) = self
                        .session
                        .panels
                        .panel(panel_id)
                        .track_snapshot_intervals
                        .get(&member.id)
                        .copied()
                        .filter(|loaded| retained_data_overlaps(*loaded, viewport_interval))
                    else {
                        continue;
                    };
                    let source_viewport =
                        prepared_context_viewport(loaded_interval, target_viewport);
                    let options = TrackLayoutOptions {
                        top,
                        height,
                        selected_record: self.selected_auxiliary_record(panel_id, member.id),
                        ..TrackLayoutOptions::default()
                    }
                    .with_feature_settings(&member.feature, viewport_interval.len());
                    // The genome axis holds a sample of each chromosome's features: enough
                    // for where they are dense, not for the features themselves.
                    let on_genome_axis = self.panel_genome_projection(panel_id).is_some();
                    let options = TrackLayoutOptions {
                        feature_density_view: options.feature_density_view || on_genome_axis,
                        ..options
                    };
                    if options.feature_density_view
                        && matches!(snapshot.data, TrackSnapshotData::Features(_))
                        && (on_genome_axis || member.feature.visibility_window.is_some())
                    {
                        // Said on the track, so the columns are not mistaken for features.
                        subtracks.push(TrackSubtrack {
                            alignment_subtrack: None,
                            label: "Feature density".to_owned(),
                            detail: Some(match member.feature.visibility_window {
                                _ if on_genome_axis => "sampled across the genome".to_owned(),
                                Some(window) => format!("zoom in to {window} bp to see features"),
                                None => String::new(),
                            }),
                            // Under the track's own name.
                            top: (top + 22.0).min(bottom),
                            bottom,
                            collapsed: false,
                            composite_member: None,
                        });
                    }
                    if snapshot.contig_absent {
                        // Said on the track: an empty lane because the file does not cover
                        // this contig is not the same as nothing lying in view.
                        let (label, detail) =
                            contig_absent_note(&self.session.panels.panel(panel_id).contig_name);
                        subtracks.push(TrackSubtrack {
                            alignment_subtrack: None,
                            label: label.to_owned(),
                            detail: Some(detail),
                            top,
                            bottom,
                            collapsed: false,
                            composite_member: None,
                        });
                    }
                    let mut track_display = self.layout_auxiliary_member(
                        panel_id,
                        AuxiliaryMemberLane {
                            member,
                            data: &snapshot.data,
                            source_viewport,
                            options,
                            top,
                            bottom,
                            annotation_clip_bottom,
                            effective_auxiliary_configs,
                            effective_copy_number_settings: &effective_copy_number_settings,
                            effective_mutation_settings: &effective_mutation_settings,
                            visible_interval: (viewport_interval.start(), viewport_interval.end()),
                        },
                        &mut subtracks,
                        object_ids,
                    );
                    // A lane's shapes are cut off at its frame when drawn; its text is not, so
                    // text laid out beyond the frame (the value labels of sample rows that do
                    // not fit a short lane) would be written over the lane below.
                    keep_texts_within_lane(&mut track_display, top, bottom);
                    context_lane_drafts.push(ContextLaneDraft {
                        key: ContextLaneKey::Auxiliary(member.id),
                        generation: self
                            .session
                            .panels
                            .panel(panel_id)
                            .track_snapshot_generations
                            .get(&member.id)
                            .copied()
                            .expect(
                                "every installed contextual snapshot carries its source generation",
                            ),
                        source_viewport,
                        frame_key: TrackFrameKey::Auxiliary(config.id),
                        frame_top: top,
                        display: track_display,
                    });
                }
            }
            self.session
                .panels
                .panel_mut(panel_id)
                .track_frames
                .push(TrackFrame {
                    key: TrackFrameKey::Auxiliary(config.id),
                    channel: ui::TrackPane::Annotation,
                    name: overlay_group.map_or_else(
                        || config.name.clone(),
                        |group| format!("Overlay {group} · {} tracks", members.len()),
                    ),
                    kind: config.kind,
                    source_label: Some(
                        members
                            .iter()
                            .map(|member| member.source.redacted_label())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    top,
                    bottom,
                    visible: overlay_group.map_or(member_content_visible, |_| composite_visible),
                    collapsed,
                    frozen_bottom: None,
                    subtracks,
                });
            next_top += bottom - top;
        }
        pass.top = next_top;
    }

    /// Index of the record selected on `track_id` in the active panel,
    /// whichever kind of auxiliary selection holds it.
    pub(crate) fn selected_auxiliary_record(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
    ) -> Option<usize> {
        self.session
            .panels
            .panel(panel_id)
            .selected_feature
            .filter(|selection| selection.track_id == track_id)
            .map(|selection| selection.record_index)
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_variant
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.record_index)
            })
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_gwas
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.record_index)
            })
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_quantitative
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.record_index)
            })
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_interaction
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.record_index)
            })
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_copy_number
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.segment_index)
            })
            .or_else(|| {
                self.session
                    .panels
                    .panel(panel_id)
                    .selected_mutation
                    .filter(|selection| selection.track_id == track_id)
                    .map(|selection| selection.record_index)
            })
    }

    /// The viewport a lane of the active panel is laid out over: the interval its data was
    /// loaded for, at the scale on screen. The lane is drawn from this layout, moved sideways
    /// to the view; a second layout over the view alone would bin a quantitative lane into
    /// different windows and scale it to a different range.
    fn auxiliary_lane_source_viewport(&self, track_id: TrackId) -> Viewport {
        let panel = self.session.panels.active();
        panel
            .track_snapshot_intervals
            .get(&track_id)
            .copied()
            .filter(|loaded| retained_data_overlaps(*loaded, panel.viewport.interval()))
            .map_or(panel.viewport, |loaded| {
                prepared_context_viewport(loaded, panel.viewport)
            })
    }

    /// The window a quantitative lane plots over `position` in the active panel: its extent
    /// and the value drawn, as the lane's own layout computes it.
    pub(crate) fn quantitative_hover_window(
        &self,
        track_id: TrackId,
        position: u64,
    ) -> Option<(u64, u64, f32)> {
        let panel = self.session.panels.active();
        let tracks = self.effective_auxiliary_presentation_configs();
        let track = tracks.iter().find(|track| track.id == track_id)?;
        let viewport = self.auxiliary_lane_source_viewport(track_id);
        let records = quantitative_display_records(track, &panel.track_snapshots, viewport)?;
        rgv_layout::quantitative_window_at(
            &records,
            viewport,
            track.quantitative.window_function,
            position,
        )
    }

    /// What the lane of track `track_id` draws in the active panel, with the object identity
    /// of its first record, the key of the frame it is drawn in, and the viewport it is laid
    /// out over: the very layout the lane was drawn with. Heights are panel content
    /// coordinates; positions across are pixels of the returned viewport. A hovered record
    /// is ringed from it.
    pub(crate) fn auxiliary_lane_hover_display(
        &self,
        track_id: TrackId,
    ) -> Option<(DisplayList, u32, TrackFrameKey, Viewport)> {
        let panel = self.session.panels.active();
        let panel_id = panel.id;
        let effective_auxiliary_configs = self.effective_auxiliary_presentation_configs();
        let member = effective_auxiliary_configs
            .iter()
            .find(|track| track.id == track_id)?;
        // A quantitative overlay group is drawn in the frame of its first member.
        let anchor = member
            .quantitative
            .overlay_group
            .filter(|_| member.kind == TrackKind::Quantitative)
            .and_then(|group| {
                effective_auxiliary_configs.iter().find(|track| {
                    track.kind == TrackKind::Quantitative
                        && track.quantitative.overlay_group == Some(group)
                        && panel
                            .pane_layout
                            .annotation
                            .items
                            .iter()
                            .any(|item| item.frame.key == TrackFrameKey::Auxiliary(track.id))
                })
            })
            .unwrap_or(member);
        let frame = panel
            .pane_layout
            .annotation
            .items
            .iter()
            .map(|item| &item.frame)
            .find(|frame| frame.key == TrackFrameKey::Auxiliary(anchor.id))?;
        let data = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == track_id)
            .map(|snapshot| &snapshot.data)?;
        let viewport = self.auxiliary_lane_source_viewport(track_id);
        let interval = panel.viewport.interval();
        let annotation_clip_bottom = panel
            .scroll_display_cache
            .as_ref()
            .map_or(self.canvas_geometry().viewport.bottom(), |cache| {
                cache.annotation_clip_bottom
            });
        let options = TrackLayoutOptions {
            top: frame.top,
            height: frame.bottom - frame.top,
            selected_record: self.selected_auxiliary_record(panel_id, track_id),
            ..TrackLayoutOptions::default()
        }
        .with_feature_settings(&member.feature, interval.len());
        let options = TrackLayoutOptions {
            feature_density_view: options.feature_density_view
                || self.panel_genome_projection(panel_id).is_some(),
            ..options
        };
        // The lane takes its identities from a fresh allocator, so they start at its first.
        let base = ObjectIdAllocator::new().allocate(1)?.base();
        let mut object_ids = ObjectIdAllocator::new();
        let mut subtracks = Vec::new();
        let display = self.layout_auxiliary_member(
            panel_id,
            AuxiliaryMemberLane {
                member,
                data,
                source_viewport: viewport,
                options,
                top: frame.top,
                bottom: frame.bottom,
                annotation_clip_bottom,
                effective_auxiliary_configs: &effective_auxiliary_configs,
                effective_copy_number_settings: &anchor.copy_number,
                effective_mutation_settings: &anchor.mutation,
                visible_interval: (interval.start(), interval.end()),
            },
            &mut subtracks,
            &mut object_ids,
        );
        Some((display, base, frame.key, viewport))
    }

    /// Lays out one visible member of an auxiliary lane from its snapshot
    /// and appends any per-row subtracks the layout exposes.
    #[allow(clippy::too_many_lines)]
    #[allow(clippy::needless_pass_by_value)]
    fn layout_auxiliary_member(
        &self,
        panel_id: PanelId,
        lane: AuxiliaryMemberLane<'_>,
        subtracks: &mut Vec<TrackSubtrack>,
        object_ids: &mut ObjectIdAllocator,
    ) -> DisplayList {
        let AuxiliaryMemberLane {
            member,
            data,
            source_viewport,
            options,
            top,
            bottom,
            annotation_clip_bottom,
            effective_auxiliary_configs,
            effective_copy_number_settings,
            effective_mutation_settings,
            visible_interval,
        } = lane;
        let quantitative_records = matches!(data, TrackSnapshotData::Quantitative(_))
            .then(|| {
                quantitative_display_records(
                    member,
                    &self.session.panels.panel(panel_id).track_snapshots,
                    source_viewport,
                )
            })
            .flatten();
        let object_id_span = match data {
            TrackSnapshotData::Quantitative(_) => quantitative_object_id_span(
                quantitative_records.as_deref().map_or(0, <[_]>::len),
                source_viewport,
            ),
            other => snapshot_data_record_count(other),
        };
        let (options, object_id_range) =
            track_options_with_object_ids(object_ids, object_id_span, options);
        let mut display = match data {
            TrackSnapshotData::Features(records) => {
                let presentation = feature_presentation(member, records);
                let label_widths = measured_feature_label_widths(
                    &self.egui_context,
                    records,
                    presentation.as_ref(),
                    options.feature_font_size,
                );
                let coding = self.feature_coding_reference(panel_id);
                rgv_layout::layout_presented_features_with_coding(
                    records,
                    source_viewport,
                    options,
                    Some(&label_widths),
                    presentation.as_ref(),
                    coding.as_ref().map(|(reference, genetic_code)| {
                        rgv_layout::CodingSequenceContext {
                            reference,
                            genetic_code: *genetic_code,
                        }
                    }),
                )
                .0
            }
            TrackSnapshotData::Variants(query) => {
                let selected_sample = self
                    .session
                    .panels
                    .panel(panel_id)
                    .selected_variant
                    .filter(|selection| selection.track_id == member.id)
                    .and_then(|selection| selection.sample_index);
                let layout = layout_variant_query_in_view(
                    query,
                    source_viewport,
                    options,
                    &member.variant,
                    self.session.sample_metadata.as_ref(),
                    selected_sample,
                    self.session.panels.annotation_scroll_points
                        + self.canvas_geometry().viewport.top(),
                    self.session.panels.annotation_scroll_points + annotation_clip_bottom,
                    Some(visible_interval),
                );
                if let Some((label, detail)) = variant_matrix_note(&layout) {
                    // Said on the track itself: a cell that is not a single loaded genotype
                    // must never pass for one.
                    subtracks.push(TrackSubtrack {
                        alignment_subtrack: None,
                        label: label.to_owned(),
                        detail: Some(detail),
                        top,
                        bottom: layout.site_band_bottom.min(bottom),
                        collapsed: false,
                        composite_member: None,
                    });
                }
                if member.variant.show_genotypes
                    && member.variant.show_sample_names
                    && layout.effective_row_height >= 8.0
                {
                    subtracks.extend(layout.visible_rows.iter().filter_map(|row| {
                        query
                            .header
                            .samples
                            .get(row.sample_index)
                            .map(|sample| TrackSubtrack {
                                alignment_subtrack: None,
                                label: sample.clone(),
                                detail: row
                                    .group_index
                                    .and_then(|idx| layout.group_labels.get(idx))
                                    .cloned(),
                                top: row.top,
                                bottom: row.bottom,
                                collapsed: false,
                                composite_member: None,
                            })
                    }));
                }
                layout.display_list
            }
            TrackSnapshotData::Gwas(query) => {
                if query.provenance.records_truncated || query.provenance.source_rows_ignored > 0 {
                    subtracks.push(TrackSubtrack {
                        alignment_subtrack: None,
                        label: if query.provenance.records_truncated {
                            "Sampled points".to_owned()
                        } else {
                            "Missing p-values".to_owned()
                        },
                        detail: Some(if query.provenance.records_truncated {
                            format!(
                                "{} / {}",
                                query.provenance.records_retained,
                                query.provenance.records_examined
                            )
                        } else {
                            format!("{} ignored", query.provenance.source_rows_ignored)
                        }),
                        top: top + 19.0,
                        bottom: (top + 39.0).min(bottom),
                        collapsed: false,
                        composite_member: None,
                    });
                }
                layout_gwas(&query.records, source_viewport, options, &member.gwas).0
            }
            TrackSnapshotData::Quantitative(query) => {
                let shared_range = (member.quantitative.scale_mode
                    == QuantitativeScaleMode::Shared)
                    .then(|| {
                        shared_quantitative_range(
                            effective_auxiliary_configs,
                            &self.session.panels.panel(panel_id).track_snapshots,
                            source_viewport,
                            member.quantitative.scale_transform,
                            member.quantitative.scale_group,
                        )
                    })
                    .flatten();
                let reference = self.feature_coding_reference(panel_id);
                let summary_reduction_bases = query.provenance.summary_reduction_bases;
                quantitative_records.map_or_else(DisplayList::default, |records| {
                    let (display, stats) = rgv_layout::layout_quantitative_with_context(
                        &records,
                        source_viewport,
                        options,
                        &member.quantitative,
                        shared_range,
                        rgv_layout::QuantitativeLayoutContext {
                            reference: reference.as_ref().map(|(slice, _)| slice.as_ref()),
                            summary_reduction_bases,
                        },
                    );
                    if stats.approximate {
                        // Said on the track: a percentile of summary means is not the
                        // percentile of the data.
                        subtracks.push(TrackSubtrack {
                            alignment_subtrack: None,
                            label: "Approximate".to_owned(),
                            detail: Some(format!(
                                "{} of {} bp summaries; zoom in for exact values",
                                member.quantitative.window_function.label().to_lowercase(),
                                summary_reduction_bases.unwrap_or(0)
                            )),
                            top: (top + 22.0).min(bottom),
                            bottom,
                            collapsed: false,
                            composite_member: None,
                        });
                    }
                    display
                })
            }
            TrackSnapshotData::CopyNumber(query) => {
                let shared_range = (member.quantitative.scale_mode
                    == QuantitativeScaleMode::Shared)
                    .then(|| {
                        shared_copy_number_range(
                            member,
                            effective_auxiliary_configs,
                            &self.session.panels.panel(panel_id).track_snapshots,
                        )
                    })
                    .flatten();
                let sample_metadata = self.session.sample_metadata.as_ref();
                // The mutation track overlaid on these rows, when it is loaded here.
                let overlay = effective_copy_number_settings
                    .overlay_mutation_track
                    .and_then(|track_id| {
                        let settings = effective_auxiliary_configs
                            .iter()
                            .find(|track| track.id == track_id)
                            .map(|track| &track.mutation)?;
                        self.session
                            .panels
                            .panel(panel_id)
                            .track_snapshots
                            .iter()
                            .find(|snapshot| snapshot.id == track_id)
                            .and_then(|snapshot| match &snapshot.data {
                                TrackSnapshotData::Mutations(mutations) => {
                                    Some((mutations.as_ref(), settings))
                                }
                                _ => None,
                            })
                    });
                let layout = rgv_layout::layout_copy_number_with_context(
                    query,
                    source_viewport,
                    options,
                    effective_copy_number_settings,
                    &member.quantitative,
                    shared_range,
                    self.session.panels.annotation_scroll_points
                        + self.canvas_geometry().viewport.top(),
                    self.session.panels.annotation_scroll_points + annotation_clip_bottom,
                    rgv_layout::CopyNumberLayoutContext {
                        sample_metadata,
                        mutations: overlay,
                    },
                );
                if effective_copy_number_settings.frequency_summary {
                    subtracks.push(TrackSubtrack {
                        alignment_subtrack: None,
                        label: "Frequency".to_owned(),
                        detail: Some(format!(
                            "amplified up, deleted down, of {} samples",
                            layout.sample_order.len()
                        )),
                        top: top + rgv_layout::COPY_NUMBER_HEADER_HEIGHT,
                        bottom: (top
                            + rgv_layout::copy_number_rows_offset(effective_copy_number_settings))
                        .min(bottom),
                        collapsed: false,
                        composite_member: None,
                    });
                }
                let rows_named = layout
                    .visible_rows
                    .first()
                    .is_some_and(|row| row.bottom - row.top >= MINIMUM_NAMED_ROW_HEIGHT);
                if effective_copy_number_settings.show_sample_names && !rows_named {
                    subtracks.push(sample_count_note(layout.sample_order.len(), top, bottom));
                }
                if effective_copy_number_settings.show_sample_names && rows_named {
                    let groups = rgv_layout::copy_number_rows(
                        query,
                        effective_copy_number_settings,
                        sample_metadata,
                    );
                    let group_of = |sample_index: usize| {
                        layout
                            .sample_order
                            .iter()
                            .position(|sample| *sample == sample_index)
                            .and_then(|row| groups.group_of(row))
                            .filter(|group| !group.is_empty())
                    };
                    subtracks.extend(layout.visible_rows.iter().filter_map(|row| {
                        query
                            .samples
                            .get(row.sample_index)
                            .map(|sample| TrackSubtrack {
                                alignment_subtrack: None,
                                label: sample.clone(),
                                detail: query
                                    .sample_sort_values
                                    .get(row.sample_index)
                                    .copied()
                                    .flatten()
                                    .map(|value| format!("{value:.3}"))
                                    .or_else(|| group_of(row.sample_index).map(str::to_owned)),
                                top: row.top,
                                bottom: row.bottom,
                                collapsed: false,
                                composite_member: None,
                            })
                    }));
                }
                layout.display_list
            }
            TrackSnapshotData::Mutations(query) => {
                let layout = rgv_layout::layout_mutations_with_samples(
                    query,
                    source_viewport,
                    options,
                    effective_mutation_settings,
                    self.session.panels.annotation_scroll_points
                        + self.canvas_geometry().viewport.top(),
                    self.session.panels.annotation_scroll_points + annotation_clip_bottom,
                    self.session.sample_metadata.as_ref(),
                );
                let rows_named = layout
                    .visible_rows
                    .first()
                    .is_some_and(|row| row.bottom - row.top >= MINIMUM_NAMED_ROW_HEIGHT);
                if effective_mutation_settings.show_sample_names && !rows_named {
                    let samples = rgv_layout::mutation_rows(
                        query,
                        effective_mutation_settings,
                        self.session.sample_metadata.as_ref(),
                    )
                    .order
                    .len();
                    subtracks.push(sample_count_note(samples, top, bottom));
                }
                if effective_mutation_settings.show_sample_names && rows_named {
                    subtracks.extend(layout.visible_rows.iter().filter_map(|row| {
                        query
                            .samples
                            .get(row.sample_index)
                            .map(|sample| TrackSubtrack {
                                alignment_subtrack: None,
                                label: sample.clone(),
                                detail: Some("MAF tumour sample".to_owned()),
                                top: row.top,
                                bottom: row.bottom,
                                collapsed: false,
                                composite_member: None,
                            })
                    }));
                }
                layout.display_list
            }
            TrackSnapshotData::Interactions(query) => {
                layout_interactions(
                    &query.records,
                    &self.session.panels.panel(panel_id).contig_name,
                    source_viewport,
                    options,
                    &member.interaction,
                )
                .0
            }
        };
        if object_id_range.is_none() {
            strip_object_ids(&mut display);
        }
        display
    }
}

#[cfg(test)]
mod lane_text_tests {
    use super::*;

    #[test]
    fn text_laid_out_beyond_a_lane_is_not_drawn_over_the_next() {
        let text = |y: f32| rgv_layout::TextPrimitive {
            x: 10.0,
            y,
            text: format!("{y}"),
            font_size: 10.0,
            color: rgv_layout::Rgba::new(0.0, 0.0, 0.0, 1.0),
            proportional: false,
        };
        // Ten-point lines: 105 and 145 just fit; 104 and 146 are cut by an edge.
        let mut display = DisplayList {
            texts: [95.0, 104.0, 105.0, 145.0, 146.0, 170.0]
                .into_iter()
                .map(text)
                .collect(),
            ..DisplayList::default()
        };
        keep_texts_within_lane(&mut display, 100.0, 150.0);
        assert_eq!(
            display.texts.iter().map(|text| text.y).collect::<Vec<_>>(),
            [105.0, 145.0]
        );
    }
}
