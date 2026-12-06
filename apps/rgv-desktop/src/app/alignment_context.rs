use crate::inspection::read::format_cigar;
use crate::inspection::rna::selected_supplementary_chain;
use crate::ui::TrackFrameKey;
use crate::workspace::alignments::filter_state_from_session;
use crate::workspace::tracks::replace_panel_track_selection;
use crate::{UiPanel, Viewer, ui};
use rgv_alignment_scene::{AlignmentComponent, AlignmentHit};
use rgv_core::{
    AlignmentPredicateScope, AlignmentViewPredicate, PanelId, ReadBaseDisplayMode,
    ReadStackingMode, SessionFilters, TrackId,
};
use rgv_hts::SequenceData;
use rgv_layout::{
    AlignmentColorMode, AlignmentGroupMode, AlignmentOrderDirection, AlignmentSortMode,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlignmentContextEffect {
    Appearance,
    Arrangement,
    ViewFilter,
    ReadAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AlignmentContextTarget {
    pub(crate) panel_id: PanelId,
    pub(crate) track_id: TrackId,
    pub(crate) committed_target_revision: u64,
    pub(crate) scene_revision: rgv_alignment_scene::SceneRevision,
    pub(crate) genomic_position: u64,
    pub(crate) hit: Option<AlignmentHit>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AlignmentContextMenuState {
    pub(crate) target: AlignmentContextTarget,
    pub(crate) screen_position: egui::Pos2,
}

#[derive(Clone, Debug)]
pub(crate) struct AlignmentContextMenuView {
    pub(crate) filters: SessionFilters,
    pub(crate) contig_name: String,
    pub(crate) read_name: Option<String>,
    pub(crate) mate_available: bool,
    pub(crate) supplementary_segments_available: bool,
    /// Alignments of the read's split chain, the read's own included.
    pub(crate) supplementary_parts: usize,
    /// The chimeric split screen is open, so **Back to previous view** applies.
    pub(crate) split_screen_active: bool,
    /// How many panels fit side by side in the window.
    pub(crate) split_capacity: usize,
    pub(crate) sequence_available: bool,
    pub(crate) eligible_records: Option<usize>,
    pub(crate) matching_records: Option<usize>,
    pub(crate) reference_configured: bool,
    /// The panel's Sashimi lane of this track has a splice-site or transcript filter.
    pub(crate) junction_filter_active: bool,
    /// The selected transcript whose introns the Sashimi lane can be limited to.
    pub(crate) selected_transcript: Option<String>,
    /// Whether colour, display and arrangement choices go to every alignment track; `None`
    /// when there is only one, and nothing to choose.
    pub(crate) apply_to_all_tracks: Option<bool>,
    /// Whether the read under the pointer is marked, and how many read names the track has
    /// marked.
    pub(crate) read_marked: bool,
    pub(crate) marked_reads: usize,
    /// Every preset on offer, built-in ones first, and the one new tracks start with.
    pub(crate) presets: Vec<String>,
    pub(crate) default_preset: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlignmentQuickPredicate {
    Substitution,
    Insertion,
    Deletion,
    Indel,
    SoftClip,
    Splice,
    Duplicate,
    Secondary,
    Supplementary,
    MappingQuality30,
    InsertionAtPosition,
    DeletionAtPosition,
    SubstitutionAtPosition,
}

impl AlignmentQuickPredicate {
    #[must_use]
    pub(crate) const fn requires_reference(self) -> bool {
        matches!(self, Self::Substitution | Self::SubstitutionAtPosition)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AlignmentContextAction {
    InspectRead,
    SelectRead,
    CopyReadName,
    FindReadByName,
    CopyReadDetails,
    CopyReadSequence,
    /// Copy one part of the read's sequence: a soft clip, or the insertion at the click.
    CopyReadSequencePart(ReadSequencePart),
    GoToMate,
    OpenMateInNewPanel,
    OpenSupplementarySegments,
    ViewChimericSplit,
    ShowSupplementaryDiagram,
    LeaveChimericSplit,
    SetColor(AlignmentColorMode),
    SetGroup(AlignmentGroupMode),
    SetSort(AlignmentSortMode),
    ReverseGroupOrder,
    ReverseSortOrder,
    SetStacking(ReadStackingMode),
    TogglePairs,
    ToggleOnePerRow,
    SetLinking(rgv_core::ReadLinking),
    ResetArrangement,
    SetBaseDisplay(ReadBaseDisplayMode),
    ToggleBaseQualityShading,
    ToggleZeroMappingQualityFlag,
    ToggleReadCenterLine,
    ToggleUnmappedMateFlag,
    ToggleSoftClippedBases,
    ToggleQuickConsensus,
    SetMappingQualityShading(rgv_core::MappingQualityShading),
    /// Send colour, display and arrangement choices to every alignment track, or only to the
    /// one clicked.
    ToggleApplyToAllTracks,
    /// Write the reads of the shown region to a SAM or BAM read from the source file: every
    /// record, or only those passing the view's filters.
    ExportReads {
        honour_filters: bool,
    },
    /// Copy the consensus of the shown region: the base string, or the base counts.
    CopyConsensus {
        matrix: bool,
    },
    /// Filter by the read group of the read under the pointer: keep only it, or hide it. Hiding
    /// several groups in turn builds an exclusion list.
    FilterReadGroup {
        only: bool,
    },
    /// Mark or unmark the read under the pointer.
    ToggleMarkedRead,
    /// Mark every read carrying the base this read has at the clicked position.
    MarkReadsWithBaseHere,
    ClearMarkedReads,
    /// Give the track the settings of the preset at this place in the preset list.
    ApplyPreset(u16),
    /// Save the track's settings as a preset named after the track.
    SavePreset,
    /// Choose the preset new alignment tracks start with (by place in the list), or none.
    SetDefaultPreset(Option<u16>),
    AddFilter(AlignmentQuickPredicate),
    RemoveFilter(AlignmentQuickPredicate),
    AddHighlight(AlignmentQuickPredicate),
    RemoveHighlight(AlignmentQuickPredicate),
    ClearFilters,
    ClearHighlights,
    OpenTrackSettings,
    /// Show or hide weak junctions in the Sashimi lane.
    ToggleShowAllJunctions,
    /// Limit the Sashimi lane to the selected transcript's introns.
    ShowTranscriptJunctions,
    /// Clear the Sashimi lane's splice-site and transcript filters.
    ClearJunctionFilters,
}

fn alignment_context_component_kind(component: AlignmentComponent) -> &'static str {
    match component {
        AlignmentComponent::ReadSpan => "read_span",
        AlignmentComponent::AlignedSegment { .. } => "aligned_segment",
        AlignmentComponent::Insertion { .. } => "insertion",
        AlignmentComponent::Deletion { .. } => "deletion",
        AlignmentComponent::ReferenceSkip { .. } => "reference_skip",
        AlignmentComponent::SoftClip { .. } => "soft_clip",
        AlignmentComponent::HardClip { .. } => "hard_clip",
        AlignmentComponent::Padding { .. } => "padding",
        AlignmentComponent::DirectionTerminal => "direction_terminal",
        AlignmentComponent::PairConnector { .. } => "pair_connector",
        AlignmentComponent::Label { .. } => "label",
        AlignmentComponent::ModifiedBase { .. } => "modified_base",
        AlignmentComponent::BisulfiteBase { .. } => "bisulfite_base",
        AlignmentComponent::SmrtKinetics { .. } => "smrt_kinetics",
        AlignmentComponent::MolecularAnnotation { .. } => "molecular_annotation",
        AlignmentComponent::UltimaIndel { .. } => "ultima_indel",
        AlignmentComponent::SbxInsertion { .. } => "sbx_insertion",
        AlignmentComponent::SbxTailBase { .. } => "sbx_tail_base",
        AlignmentComponent::SpecialistUnavailable { .. } => "specialist_unavailable",
        AlignmentComponent::Base { .. } => "base",
        AlignmentComponent::ClipGhostBase { .. } => "clip_ghost_base",
    }
}

/// A part of a read's sequence that is not aligned to the reference and so cannot be read off
/// the reference track.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadSequencePart {
    /// The soft-clipped bases at the read's left (lower-coordinate) end.
    LeftClip,
    /// The soft-clipped bases at its right end.
    RightClip,
    /// The inserted bases at the clicked position.
    Insertion,
}

impl ReadSequencePart {
    const fn menu_label(self) -> &'static str {
        match self {
            Self::LeftClip => "Left soft clip",
            Self::RightClip => "Right soft clip",
            Self::Insertion => "Insertion here",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::LeftClip => "left soft clip",
            Self::RightClip => "right soft clip",
            Self::Insertion => "insertion at this position",
        }
    }
}

/// The bases of `part` of `record`, as stored (the reference-facing orientation), or `None`
/// when the read has no such part or its sequence is not held. `position` is the zero-based
/// reference position clicked; an insertion is found when it lies on either side of that base.
pub(crate) fn read_sequence_part(
    record: &rgv_hts::AlignmentRecord,
    part: ReadSequencePart,
    position: u64,
) -> Option<String> {
    let SequenceData::Present { bases, .. } = &record.sequence else {
        return None;
    };
    let slice = |start: usize, length: u32| {
        bases
            .get(start..start.checked_add(length as usize)?)
            .filter(|bases| !bases.is_empty())
            .map(|bases| String::from_utf8_lossy(bases).into_owned())
    };
    let soft = |operation: Option<&rgv_hts::CigarOp>| {
        operation
            .filter(|operation| operation.kind == rgv_hts::CigarOpKind::SoftClip)
            .map(|operation| operation.len)
    };
    let not_hard = |operation: &&rgv_hts::CigarOp| operation.kind != rgv_hts::CigarOpKind::HardClip;
    match part {
        ReadSequencePart::LeftClip => slice(0, soft(record.cigar.iter().find(not_hard))?),
        ReadSequencePart::RightClip => {
            let length = soft(record.cigar.iter().rev().find(not_hard))?;
            slice(bases.len().checked_sub(length as usize)?, length)
        }
        ReadSequencePart::Insertion => {
            let (mut reference, mut read) = (record.start, 0_usize);
            for operation in &record.cigar {
                use rgv_hts::CigarOpKind as Kind;
                match operation.kind {
                    Kind::Insertion => {
                        // It lies between `reference - 1` and `reference`.
                        if position == reference || position.checked_add(1) == Some(reference) {
                            return slice(read, operation.len);
                        }
                        read += operation.len as usize;
                    }
                    Kind::SoftClip => read += operation.len as usize,
                    Kind::Match | Kind::SequenceMatch | Kind::SequenceMismatch => {
                        reference += u64::from(operation.len);
                        read += operation.len as usize;
                    }
                    Kind::Deletion | Kind::ReferenceSkip => reference += u64::from(operation.len),
                    Kind::HardClip | Kind::Padding => {}
                }
            }
            None
        }
    }
}

/// Gives `to` the value `from` holds for whatever `action` sets, and says whether `to` changed.
/// Only colour, display and arrangement choices are copied; filters and highlights stay with
/// the track they were made on.
pub(crate) fn copy_context_choice(
    action: AlignmentContextAction,
    from: &SessionFilters,
    to: &mut SessionFilters,
) -> bool {
    let before = to.clone();
    match action {
        AlignmentContextAction::SetColor(_) => to.alignment_color_mode = from.alignment_color_mode,
        AlignmentContextAction::SetBaseDisplay(_) => {
            to.read_base_display_mode = from.read_base_display_mode;
        }
        AlignmentContextAction::ToggleBaseQualityShading => {
            to.shade_read_bases_by_quality = from.shade_read_bases_by_quality;
        }
        AlignmentContextAction::ToggleZeroMappingQualityFlag => {
            to.mapping_quality_display.flag_zero = from.mapping_quality_display.flag_zero;
        }
        AlignmentContextAction::SetMappingQualityShading(_) => {
            to.mapping_quality_display.shading = from.mapping_quality_display.shading;
        }
        AlignmentContextAction::ToggleReadCenterLine => {
            to.show_read_center_line = from.show_read_center_line;
        }
        AlignmentContextAction::ToggleUnmappedMateFlag => {
            to.flag_unmapped_mate = from.flag_unmapped_mate;
        }
        AlignmentContextAction::ToggleSoftClippedBases => {
            to.show_soft_clipped_bases = from.show_soft_clipped_bases;
        }
        AlignmentContextAction::ToggleQuickConsensus => {
            to.quick_consensus = from.quick_consensus;
        }
        AlignmentContextAction::SetGroup(_) => {
            to.alignment_group_mode = from.alignment_group_mode;
            to.alignment_sort_anchor = from.alignment_sort_anchor;
        }
        AlignmentContextAction::SetSort(_) => {
            to.alignment_sort_mode = from.alignment_sort_mode;
            to.alignment_sort_anchor = from.alignment_sort_anchor;
        }
        AlignmentContextAction::ReverseGroupOrder => {
            to.alignment_group_order = from.alignment_group_order;
        }
        AlignmentContextAction::ReverseSortOrder => {
            to.alignment_sort_order = from.alignment_sort_order;
        }
        AlignmentContextAction::SetStacking(_) => to.read_stacking_mode = from.read_stacking_mode,
        AlignmentContextAction::TogglePairs => to.view_as_pairs = from.view_as_pairs,
        AlignmentContextAction::ToggleOnePerRow => {
            to.one_alignment_per_row = from.one_alignment_per_row;
        }
        AlignmentContextAction::SetLinking(_) => to.read_linking = from.read_linking,
        AlignmentContextAction::ResetArrangement => {
            to.alignment_group_mode = from.alignment_group_mode;
            to.alignment_group_order = from.alignment_group_order;
            to.alignment_sort_mode = from.alignment_sort_mode;
            to.alignment_sort_order = from.alignment_sort_order;
            to.alignment_sort_anchor = from.alignment_sort_anchor;
            to.view_as_pairs = from.view_as_pairs;
            to.one_alignment_per_row = from.one_alignment_per_row;
            to.read_linking = from.read_linking;
        }
        _ => {}
    }
    *to != before
}

impl AlignmentContextAction {
    #[must_use]
    pub(crate) const fn effect(self) -> AlignmentContextEffect {
        match self {
            Self::SetColor(_)
            | Self::SetBaseDisplay(_)
            | Self::ToggleBaseQualityShading
            | Self::ToggleZeroMappingQualityFlag
            | Self::ToggleReadCenterLine
            | Self::ToggleUnmappedMateFlag
            | Self::ToggleSoftClippedBases
            | Self::ToggleQuickConsensus
            | Self::SetMappingQualityShading(_) => AlignmentContextEffect::Appearance,
            Self::SetGroup(_)
            | Self::SetSort(_)
            | Self::ReverseGroupOrder
            | Self::ReverseSortOrder
            | Self::SetStacking(_)
            | Self::TogglePairs
            | Self::ToggleOnePerRow
            | Self::SetLinking(_)
            | Self::ResetArrangement => AlignmentContextEffect::Arrangement,
            Self::AddFilter(_)
            | Self::FilterReadGroup { .. }
            | Self::RemoveFilter(_)
            | Self::AddHighlight(_)
            | Self::RemoveHighlight(_)
            | Self::ClearFilters
            | Self::ClearHighlights => AlignmentContextEffect::ViewFilter,
            Self::InspectRead
            | Self::SelectRead
            | Self::CopyReadName
            | Self::FindReadByName
            | Self::CopyReadDetails
            | Self::CopyReadSequence
            | Self::CopyReadSequencePart(_)
            | Self::GoToMate
            | Self::OpenMateInNewPanel
            | Self::OpenSupplementarySegments
            | Self::ViewChimericSplit
            | Self::ShowSupplementaryDiagram
            | Self::LeaveChimericSplit
            | Self::OpenTrackSettings
            | Self::ToggleApplyToAllTracks
            | Self::ApplyPreset(_)
            | Self::ExportReads { .. }
            | Self::CopyConsensus { .. }
            | Self::ToggleMarkedRead
            | Self::MarkReadsWithBaseHere
            | Self::ClearMarkedReads
            | Self::SavePreset
            | Self::SetDefaultPreset(_)
            | Self::ToggleShowAllJunctions
            | Self::ShowTranscriptJunctions
            | Self::ClearJunctionFilters => AlignmentContextEffect::ReadAction,
        }
    }
}

impl Viewer {
    fn reject_alignment_context_menu_open(
        &mut self,
        invocation: &'static str,
        reason: &'static str,
    ) -> bool {
        self.diagnostics.event(
            "alignment_context",
            "menu_open_rejected",
            serde_json::json!({
                "invocation": invocation,
                "reason": reason,
                "active_panel_id": self.session.panels.active().id.get(),
                "cursor_x_pixels": self.cursor.x,
                "cursor_y_pixels": self.cursor.y,
            }),
        );
        false
    }

    fn record_alignment_context_action_result(
        &mut self,
        target: AlignmentContextTarget,
        action: AlignmentContextAction,
        outcome: &'static str,
        reason: Option<&'static str>,
    ) {
        let filter_state = self.alignment_filter_diagnostic_state(target.panel_id, target.track_id);
        self.diagnostics.event(
            "alignment_context",
            "action_finished",
            serde_json::json!({
                "panel_id": target.panel_id.get(),
                "track_id": target.track_id.get(),
                "committed_target_revision": target.committed_target_revision,
                "scene_revision": {
                    "high": target.scene_revision.fingerprint().high(),
                    "low": target.scene_revision.fingerprint().low(),
                },
                "genomic_position": target.genomic_position,
                "hit_present": target.hit.is_some(),
                "action": format!("{action:?}"),
                "effect": format!("{:?}", action.effect()),
                "outcome": outcome,
                "reason": reason,
                "filter_state_after": filter_state,
            }),
        );
    }

    pub(crate) fn open_alignment_context_menu_at_cursor(
        &mut self,
        invocation: &'static str,
    ) -> bool {
        if !self.cursor_over_unobstructed_genomic_canvas() {
            return self.reject_alignment_context_menu_open(invocation, "cursor_not_over_canvas");
        }
        let Some(panel_id) = self.panel_at_cursor() else {
            return self.reject_alignment_context_menu_open(invocation, "no_panel_at_cursor");
        };
        self.activate_view_panel(panel_id);
        let scale = self.window.scale_factor().max(f64::EPSILON);
        let point = egui::pos2(
            (self.cursor.x / scale) as f32,
            (self.cursor.y / scale) as f32,
        );
        let track_id = self
            .session
            .panels
            .active()
            .live_read_panel_at_y(point.y)
            .or_else(|| {
                self.visible_track_frame_at_screen_y(point.y, |frame| {
                    frame.channel == ui::TrackPane::Annotation
                        && matches!(frame.key, TrackFrameKey::Alignment(_))
                })
                .and_then(|(frame, _)| match frame.key {
                    TrackFrameKey::Alignment(track_id) => Some(track_id),
                    TrackFrameKey::Reference
                    | TrackFrameKey::Group { .. }
                    | TrackFrameKey::Auxiliary(_) => None,
                })
            });
        let Some(track_id) = track_id else {
            return self.reject_alignment_context_menu_open(invocation, "no_alignment_lane");
        };
        let hit = self
            .alignment_scene_hit_at_cursor(self.session.panels.active().id)
            .filter(|hit| hit.track == track_id);
        let Some(presented) = self.presented_alignment_lane(panel_id, track_id) else {
            return self
                .reject_alignment_context_menu_open(invocation, "no_committed_alignment_lane");
        };
        let Some(snapshot) = presented.lane.snapshot.as_ref() else {
            return self
                .reject_alignment_context_menu_open(invocation, "committed_lane_has_no_snapshot");
        };
        let camera_geometry = presented.lane.read_camera.map_or_else(
            || {
                presented
                    .lane
                    .derived_lanes
                    .iter()
                    .find(|lane| {
                        f64::from(point.y) >= lane.clip.y
                            && f64::from(point.y) < lane.clip.y + lane.clip.height
                    })
                    .or_else(|| presented.lane.derived_lanes.first())
                    .map(|lane| (presented.lane.preparation_camera.viewport(), lane.clip))
            },
            |camera| Some((camera.viewport(), camera.clip())),
        );
        let Some((viewport, clip)) = camera_geometry else {
            return self.reject_alignment_context_menu_open(invocation, "lane_has_no_camera");
        };
        let genomic_position = viewport
            .genomic_at_pixel((f64::from(point.x) - clip.x).clamp(0.0, clip.width))
            .floor() as u64;
        let genomic_position = genomic_position.clamp(
            viewport.interval().start(),
            viewport.interval().end().saturating_sub(1),
        );
        let target = AlignmentContextTarget {
            panel_id,
            track_id,
            committed_target_revision: presented.target_revision,
            scene_revision: snapshot.reads().revision(),
            genomic_position,
            hit,
        };
        self.close_alignment_context_menu("replaced_by_new_invocation");
        self.alignment_context_menu = Some(AlignmentContextMenuState {
            target,
            screen_position: point,
        });
        let filter_state = self.alignment_filter_diagnostic_state(panel_id, track_id);
        self.diagnostics.event(
            "alignment_context",
            "menu_opened",
            serde_json::json!({
                "invocation": invocation,
                "panel_id": panel_id.get(),
                "track_id": track_id.get(),
                "committed_target_revision": target.committed_target_revision,
                "scene_revision": {
                    "high": target.scene_revision.fingerprint().high(),
                    "low": target.scene_revision.fingerprint().low(),
                },
                "genomic_position": genomic_position,
                "hit_present": hit.is_some(),
                "hit_component": hit.map(|hit| alignment_context_component_kind(hit.component)),
                "filter_state": filter_state,
            }),
        );
        self.window.request_redraw();
        true
    }

    pub(crate) fn alignment_context_target_is_current(
        &self,
        target: AlignmentContextTarget,
    ) -> bool {
        let Some(presented) = self.presented_alignment_lane(target.panel_id, target.track_id)
        else {
            return false;
        };
        let Some(scene) = presented
            .lane
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.reads())
        else {
            return false;
        };
        presented.target_revision == target.committed_target_revision
            && scene.revision() == target.scene_revision
            && target.hit.is_none_or(|hit| {
                hit.scene_revision == scene.revision() && scene.contains_handle(hit.handle)
            })
    }

    pub(crate) fn close_alignment_context_menu(&mut self, reason: &'static str) -> bool {
        let Some(menu) = self.alignment_context_menu.take() else {
            return false;
        };
        self.diagnostics.event(
            "alignment_context",
            "menu_closed",
            serde_json::json!({
                "reason": reason,
                "panel_id": menu.target.panel_id.get(),
                "track_id": menu.target.track_id.get(),
                "committed_target_revision": menu.target.committed_target_revision,
                "scene_revision": {
                    "high": menu.target.scene_revision.fingerprint().high(),
                    "low": menu.target.scene_revision.fingerprint().low(),
                },
                "genomic_position": menu.target.genomic_position,
                "target_current": self.alignment_context_target_is_current(menu.target),
            }),
        );
        true
    }

    fn select_alignment_context_read(&mut self, target: AlignmentContextTarget) -> bool {
        let Some(hit) = target.hit else {
            return false;
        };
        let Some(record) = self.alignment_scene_record_for_hit(target.panel_id, hit) else {
            return false;
        };
        self.activate_view_panel(target.panel_id);
        self.clear_promoted_read();
        let chain =
            selected_supplementary_chain(&record, &self.session.panels.active().contig_name);
        let panel = self.session.panels.active_mut();
        panel.selected_alignment_track = Some(target.track_id);
        panel.selected_alignment_hit = Some(hit);
        panel.selected_pileup_position = None;
        panel.selected_modification_position = None;
        panel.selected_junction = None;
        panel.selected_junction_component = None;
        panel.selected_chain = chain;
        replace_panel_track_selection(
            panel,
            TrackFrameKey::Alignment(target.track_id),
            ui::TrackPane::Reads,
        );
        self.retain_active_read_selection_for_query_refresh();
        self.bump_workspace_revision();
        self.synchronize_alignment_scene_interactions(target.panel_id);
        self.prepare_alignment_scene_frame();
        self.mark_display_dirty("explicit display invalidation");
        true
    }

    /// Sorts every alignment track by the base at the centre of the active panel (the `S`
    /// key). This is IGV's repeat-sort: the one sort that depends on where you are looking.
    pub(crate) fn sort_alignments_by_base_at_view_center(&mut self) {
        let viewport = self.session.panels.active().viewport;
        // The base under the centre line, zero-based.
        let center = (viewport.exact_start() + viewport.span() / 2.0)
            .floor()
            .max(0.0) as u64;
        let mut changed = Vec::new();
        for track in &mut self.session.alignment_tracks {
            let filters = &mut track.config.filters;
            if filters.alignment_sort_mode != AlignmentSortMode::Base
                || filters.alignment_sort_anchor != Some(center)
            {
                filters.alignment_sort_mode = AlignmentSortMode::Base;
                filters.alignment_sort_anchor = Some(center);
                changed.push(track.config.id);
            }
        }
        if changed.is_empty() {
            return;
        }
        for track_id in changed {
            self.refresh_alignment_context_track(track_id, "alignment arrangement changed");
        }
        self.session.data_status = format!("Sorted reads by base at {}", center + 1);
        self.window.request_redraw();
    }

    pub(crate) fn refresh_alignment_context_track(
        &mut self,
        track_id: TrackId,
        reason: &'static str,
    ) {
        self.remember_current_locus(self.session.panels.active().id);
        self.bump_workspace_revision();
        self.invalidate_navigation_contract(reason);
        let panel_ids = self
            .session
            .panels
            .iter()
            .map(|panel| panel.id)
            .collect::<Vec<_>>();
        for panel_id in panel_ids {
            if let Some(track) = self
                .session
                .alignment_tracks
                .iter_mut()
                .find(|track| track.config.id == track_id)
            {
                track.projection_mut(panel_id).advance_scene_generation();
            }
            self.request_alignment_scene_camera_update(panel_id, track_id);
        }
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("explicit display invalidation");
    }

    /// Runs a read context-menu action as the menu would, for automation: on the selected read
    /// of `track_id` in the active panel (when one is selected there) and at `position`
    /// (zero-based; the view's centre when absent). The actions are the ones that need no
    /// dialog; `index` picks a preset by its place in the list.
    pub(crate) fn run_read_menu_action(
        &mut self,
        track_id: TrackId,
        name: &str,
        position: Option<u64>,
        index: Option<u16>,
    ) -> anyhow::Result<()> {
        use anyhow::Context as _;
        let action = match name {
            "toggle_marked_read" => AlignmentContextAction::ToggleMarkedRead,
            "mark_reads_with_base_here" => AlignmentContextAction::MarkReadsWithBaseHere,
            "clear_marked_reads" => AlignmentContextAction::ClearMarkedReads,
            "hide_read_group" => AlignmentContextAction::FilterReadGroup { only: false },
            "only_read_group" => AlignmentContextAction::FilterReadGroup { only: true },
            "clear_filters" => AlignmentContextAction::ClearFilters,
            "copy_consensus" => AlignmentContextAction::CopyConsensus { matrix: false },
            "copy_base_counts" => AlignmentContextAction::CopyConsensus { matrix: true },
            "apply_preset" => {
                AlignmentContextAction::ApplyPreset(index.context("apply_preset needs an index")?)
            }
            "save_preset" => AlignmentContextAction::SavePreset,
            "set_default_preset" => AlignmentContextAction::SetDefaultPreset(index),
            _ => anyhow::bail!("unknown read menu action {name}"),
        };
        let panel_id = self.session.panels.active().id;
        let presented = self
            .presented_alignment_lane(panel_id, track_id)
            .context("the reads have not finished loading")?;
        let snapshot = presented
            .lane
            .snapshot
            .as_ref()
            .context("the reads have not finished loading")?;
        let interval = self.session.panels.active().viewport.interval();
        let target = AlignmentContextTarget {
            panel_id,
            track_id,
            committed_target_revision: presented.target_revision,
            scene_revision: snapshot.reads().revision(),
            genomic_position: position
                .unwrap_or_else(|| interval.start() + (interval.end() - interval.start()) / 2)
                .clamp(interval.start(), interval.end().saturating_sub(1)),
            // A selection made against an older scene (the filters changed since) names no
            // read of this one; the menu would have picked afresh.
            hit: self
                .session
                .panels
                .active()
                .selected_alignment_hit
                .filter(|hit| {
                    hit.track == track_id
                        && hit.scene_revision == snapshot.reads().revision()
                        && snapshot.reads().contains_handle(hit.handle)
                }),
        };
        anyhow::ensure!(
            target.hit.is_some()
                || !matches!(
                    action,
                    AlignmentContextAction::ToggleMarkedRead
                        | AlignmentContextAction::MarkReadsWithBaseHere
                        | AlignmentContextAction::FilterReadGroup { .. }
                ),
            "{name} needs a read selected in the current view"
        );
        anyhow::ensure!(
            self.alignment_context_target_is_current(target),
            "the view changed while the action was being prepared"
        );
        self.apply_alignment_context_action(target, action);
        Ok(())
    }

    pub(crate) fn apply_alignment_context_action(
        &mut self,
        target: AlignmentContextTarget,
        action: AlignmentContextAction,
    ) {
        let filter_state_before =
            self.alignment_filter_diagnostic_state(target.panel_id, target.track_id);
        self.diagnostics.event(
            "alignment_context",
            "action_requested",
            serde_json::json!({
                "panel_id": target.panel_id.get(),
                "track_id": target.track_id.get(),
                "committed_target_revision": target.committed_target_revision,
                "scene_revision": {
                    "high": target.scene_revision.fingerprint().high(),
                    "low": target.scene_revision.fingerprint().low(),
                },
                "genomic_position": target.genomic_position,
                "hit_present": target.hit.is_some(),
                "action": format!("{action:?}"),
                "effect": format!("{:?}", action.effect()),
                "target_current": self.alignment_context_target_is_current(target),
                "filter_state_before": filter_state_before,
            }),
        );
        if !self.alignment_context_target_is_current(target) {
            "That alignment menu referred to an older view; no action was applied"
                .clone_into(&mut self.session.data_status);
            self.record_alignment_context_action_result(
                target,
                action,
                "rejected",
                Some("stale_committed_target"),
            );
            return;
        }
        let compatible_reference_available = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == target.track_id)
            .and_then(|track| track.dictionary.as_ref())
            .and_then(|dictionary| self.compatible_alignment_reference_revision(dictionary))
            .is_some();
        if matches!(
            action,
            AlignmentContextAction::AddFilter(predicate)
                | AlignmentContextAction::AddHighlight(predicate)
                if predicate.requires_reference() && !compatible_reference_available
        ) {
            "Substitution predicates require a matching reference FASTA"
                .clone_into(&mut self.session.data_status);
            self.record_alignment_context_action_result(
                target,
                action,
                "rejected",
                Some("reference_unavailable"),
            );
            return;
        }
        let mut action_outcome = "applied";
        let mut action_reason = None;
        match action {
            AlignmentContextAction::InspectRead | AlignmentContextAction::SelectRead => {
                if !self.select_alignment_context_read(target) {
                    "No read was selected at that position"
                        .clone_into(&mut self.session.data_status);
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::CopyReadName => {
                let Some(hit) = target.hit else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("no_read_at_target"),
                    );
                    return;
                };
                let Some(record) = self.alignment_scene_record_for_hit(target.panel_id, hit) else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("read_not_retained"),
                    );
                    return;
                };
                self.egui_context
                    .copy_text(String::from_utf8_lossy(&record.read_name).into_owned());
            }
            AlignmentContextAction::FindReadByName => {
                let name = target
                    .hit
                    .and_then(|hit| self.alignment_scene_record_for_hit(target.panel_id, hit))
                    .map(|record| String::from_utf8_lossy(&record.read_name).into_owned());
                self.find_read
                    .borrow_mut()
                    .open_window(name.as_deref(), Some(target.track_id));
            }
            AlignmentContextAction::CopyReadDetails => {
                let Some(hit) = target.hit else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("no_read_at_target"),
                    );
                    return;
                };
                let Some(record) = self.alignment_scene_record_for_hit(target.panel_id, hit) else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("read_not_retained"),
                    );
                    return;
                };
                self.egui_context.copy_text(format!(
                    "{}\t{}:{}-{}\tflags=0x{:04x}\tmapq={}\tcigar={}",
                    String::from_utf8_lossy(&record.read_name),
                    self.session
                        .panels
                        .get(target.panel_id)
                        .map_or("?", |panel| panel.contig_name.as_str()),
                    record.start.saturating_add(1),
                    record.end,
                    record.flags.bits(),
                    record
                        .mapping_quality
                        .map_or(".".to_owned(), |value| value.to_string()),
                    format_cigar(&record.cigar),
                ));
            }
            AlignmentContextAction::CopyReadSequence => {
                let Some(hit) = target.hit else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("no_read_at_target"),
                    );
                    return;
                };
                let Some(record) = self.alignment_scene_record_for_hit(target.panel_id, hit) else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("read_not_retained"),
                    );
                    return;
                };
                if let SequenceData::Present { bases, .. } = record.sequence {
                    self.egui_context
                        .copy_text(String::from_utf8_lossy(&bases).into_owned());
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("sequence_unavailable");
                }
            }
            AlignmentContextAction::CopyReadSequencePart(part) => {
                let copied = target
                    .hit
                    .and_then(|hit| self.alignment_scene_record_for_hit(target.panel_id, hit))
                    .and_then(|record| read_sequence_part(&record, part, target.genomic_position));
                if let Some(sequence) = copied {
                    self.session.data_status =
                        format!("Copied {} ({} bases)", part.description(), sequence.len());
                    self.egui_context.copy_text(sequence);
                } else {
                    self.session.data_status =
                        format!("This read has no {} to copy", part.description());
                    action_outcome = "no_op";
                    action_reason = Some("sequence_part_unavailable");
                }
            }
            AlignmentContextAction::GoToMate => {
                if self.select_alignment_context_read(target) {
                    if let Err(error) = self.go_to_selected_mate_in_current_panel() {
                        self.report_error(error.to_string());
                        action_outcome = "failed";
                        action_reason = Some("mate_navigation_failed");
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::OpenMateInNewPanel => {
                if self.select_alignment_context_read(target) {
                    if let Err(error) = self.open_selected_mate_in_new_panel() {
                        self.report_error(error.to_string());
                        action_outcome = "failed";
                        action_reason = Some("mate_panel_open_failed");
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::OpenSupplementarySegments => {
                if self.select_alignment_context_read(target) {
                    match self.open_all_chain_segments_in_panels() {
                        Ok((opened, requested)) => {
                            self.session.data_status = format!(
                                "Opened {opened} of {requested} supplementary segment panels"
                            );
                        }
                        Err(error) => {
                            self.report_error(error.to_string());
                            action_outcome = "failed";
                            action_reason = Some("supplementary_panel_open_failed");
                        }
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::ViewChimericSplit => {
                if self.select_alignment_context_read(target) {
                    match self
                        .view_chimeric_split(crate::inspection::chimeric_split::SplitOrder::Read)
                    {
                        Ok((opened, total)) => {
                            self.session.data_status = if opened < total {
                                format!(
                                    "Split screen: the first {opened} of {total} parts, in read order"
                                )
                            } else {
                                format!("Split screen: {total} parts, in read order")
                            };
                        }
                        Err(error) => {
                            self.report_error(error.to_string());
                            action_outcome = "failed";
                            action_reason = Some("split_screen_failed");
                        }
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::ShowSupplementaryDiagram => {
                if self.select_alignment_context_read(target) {
                    if let Some(chain) = self.session.panels.active().selected_chain.clone() {
                        self.supplementary_diagram
                            .borrow_mut()
                            .open(target.track_id, chain);
                    } else {
                        action_outcome = "no_op";
                        action_reason = Some("no_supplementary_chain");
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_read_at_target");
                }
            }
            AlignmentContextAction::ToggleApplyToAllTracks => {
                self.alignment_actions_apply_to_all = !self.alignment_actions_apply_to_all;
            }
            AlignmentContextAction::ExportReads { honour_filters } => {
                let name = format!(
                    "{}.bam",
                    self.alignment_track_name_for_id(target.track_id)
                        .trim_end_matches(".bam")
                        .trim_end_matches(".cram")
                        .trim_end_matches(".sam")
                );
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(format!("region-{name}"))
                    .add_filter("BAM", &["bam"])
                    .add_filter("SAM", &["sam"])
                    .save_file()
                {
                    match self.alignment_region_export_job(
                        target.panel_id,
                        target.track_id,
                        &path,
                        honour_filters,
                    ) {
                        Ok(job) => self.start_export_job(path, job),
                        Err(error) => {
                            self.report_error(format!("Could not export the reads: {error}"));
                            action_outcome = "failed";
                            action_reason = Some("export_refused");
                        }
                    }
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("cancelled");
                }
            }
            AlignmentContextAction::CopyConsensus { matrix } => {
                let text = if matrix {
                    self.consensus_matrix(target.panel_id, target.track_id)
                } else {
                    self.consensus_sequence(target.panel_id, target.track_id)
                };
                match text {
                    Ok(text) => {
                        self.session.data_status = if matrix {
                            format!(
                                "Copied base counts of {} positions",
                                text.lines().count() - 1
                            )
                        } else {
                            format!("Copied a consensus of {} bases", text.len())
                        };
                        self.egui_context.copy_text(text);
                    }
                    Err(error) => {
                        self.session.data_status = format!("No consensus copied: {error}");
                        action_outcome = "no_op";
                        action_reason = Some("consensus_unavailable");
                    }
                }
            }
            AlignmentContextAction::ClearMarkedReads => {
                self.set_marked_reads(target.track_id, Vec::new());
            }
            AlignmentContextAction::ToggleMarkedRead
            | AlignmentContextAction::MarkReadsWithBaseHere => {
                let record = target
                    .hit
                    .and_then(|hit| self.alignment_scene_record_for_hit(target.panel_id, hit));
                match (action, record) {
                    (AlignmentContextAction::ToggleMarkedRead, Some(record)) => {
                        self.toggle_marked_read(target.track_id, &record.read_name);
                    }
                    (_, Some(record)) => {
                        let base = crate::app::marked_reads::read_base_at(
                            &record,
                            target.genomic_position,
                        );
                        if let Err(error) = self.mark_reads_with_base(
                            target.panel_id,
                            target.track_id,
                            target.genomic_position,
                            base,
                        ) {
                            self.session.data_status = format!("No reads marked: {error}");
                            action_outcome = "no_op";
                            action_reason = Some("no_base_at_target");
                        }
                    }
                    (_, None) => {
                        action_outcome = "no_op";
                        action_reason = Some("no_read_at_target");
                    }
                }
            }
            AlignmentContextAction::ApplyPreset(_)
            | AlignmentContextAction::SavePreset
            | AlignmentContextAction::SetDefaultPreset(_) => {
                let names = self.alignment_preset_names();
                let named = |index: u16| names.get(usize::from(index)).cloned();
                let result = match action {
                    AlignmentContextAction::ApplyPreset(index) => named(index)
                        .map_or(Ok(()), |name| {
                            self.apply_alignment_preset(target.track_id, &name)
                        }),
                    AlignmentContextAction::SavePreset => {
                        let name = self.alignment_track_name_for_id(target.track_id);
                        self.save_alignment_preset(target.track_id, &name)
                    }
                    AlignmentContextAction::SetDefaultPreset(index) => {
                        let name = index.and_then(named);
                        self.set_default_alignment_preset(name.as_deref())
                    }
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    self.report_error(error.to_string());
                    action_outcome = "failed";
                    action_reason = Some("preset_rejected");
                }
            }
            AlignmentContextAction::LeaveChimericSplit => {
                if let Err(error) = self.leave_chimeric_split() {
                    self.report_error(error.to_string());
                    action_outcome = "failed";
                    action_reason = Some("split_screen_not_open");
                }
            }
            AlignmentContextAction::OpenTrackSettings => {
                // Asked for from a read, so it is the reads' settings that open.
                self.egui_context.data_mut(|data| {
                    data.insert_temp(
                        crate::ui::alignment_display_side_id(),
                        crate::ui::AlignmentDisplaySide::Reads,
                    );
                });
                self.open_panel = Some(UiPanel::TrackSettings(TrackFrameKey::Alignment(
                    target.track_id,
                )));
            }
            AlignmentContextAction::ToggleShowAllJunctions => {
                if let Some(mut settings) = self.session.alignment_settings(target.track_id) {
                    settings.filters.show_all_junctions = !settings.filters.show_all_junctions;
                    if let Err(error) =
                        self.set_alignment_settings(vec![(target.track_id, settings)])
                    {
                        self.report_error(error.to_string());
                        action_outcome = "failed";
                        action_reason = Some("settings_rejected");
                    }
                }
            }
            AlignmentContextAction::ShowTranscriptJunctions => {
                if let Some((label, introns)) = self.selected_transcript_introns(target.panel_id) {
                    self.set_sashimi_intron_filter(
                        target.panel_id,
                        Some(crate::workspace::alignment_management::sashimi_presentation::SashimiIntronFilter {
                            track_id: target.track_id,
                            introns: std::sync::Arc::new(introns),
                            label,
                        }),
                    );
                } else {
                    action_outcome = "no_op";
                    action_reason = Some("no_selected_transcript");
                }
            }
            AlignmentContextAction::ClearJunctionFilters => {
                if self.session.panels.active().id == target.panel_id {
                    self.clear_active_sashimi_filters();
                }
            }
            action => {
                let highlight_action = matches!(
                    action,
                    AlignmentContextAction::AddHighlight(_)
                        | AlignmentContextAction::RemoveHighlight(_)
                        | AlignmentContextAction::ClearHighlights
                );
                let target_contig = self
                    .session
                    .panels
                    .get(target.panel_id)
                    .map(|panel| panel.contig_name.clone())
                    .unwrap_or_default();
                let clicked_read_group =
                    matches!(action, AlignmentContextAction::FilterReadGroup { .. })
                        .then(|| {
                            let record =
                                self.alignment_scene_record_for_hit(target.panel_id, target.hit?)?;
                            record.auxiliary_fields.iter().find_map(|field| {
                                match (&field.tag, &field.value) {
                                    (b"RG", rgv_hts::AuxValue::String(group)) => {
                                        Some(group.clone())
                                    }
                                    _ => None,
                                }
                            })
                        })
                        .flatten();
                if matches!(action, AlignmentContextAction::FilterReadGroup { .. })
                    && clicked_read_group.is_none()
                {
                    "That read has no read group (RG) loaded"
                        .clone_into(&mut self.session.data_status);
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("no_read_group"),
                    );
                    return;
                }
                let Some(track) = self
                    .session
                    .alignment_tracks
                    .iter_mut()
                    .find(|track| track.config.id == target.track_id)
                else {
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "no_op",
                        Some("track_no_longer_exists"),
                    );
                    return;
                };
                let filters = &mut track.config.filters;
                let highlight_reference_before = filters
                    .alignment_highlight_filter
                    .all
                    .iter()
                    .any(AlignmentViewPredicate::requires_reference);
                match action {
                    AlignmentContextAction::SetColor(mode) => filters.alignment_color_mode = mode,
                    AlignmentContextAction::SetGroup(mode) => {
                        filters.alignment_group_mode = mode;
                        if mode.uses_position() {
                            filters.alignment_sort_anchor = Some(target.genomic_position);
                        }
                    }
                    AlignmentContextAction::SetSort(mode) => {
                        filters.alignment_sort_mode = mode;
                        if mode.uses_position() {
                            filters.alignment_sort_anchor = Some(target.genomic_position);
                        } else if !filters.alignment_group_mode.uses_position() {
                            filters.alignment_sort_anchor = None;
                        }
                    }
                    AlignmentContextAction::ReverseGroupOrder => {
                        filters.alignment_group_order =
                            reverse_order(filters.alignment_group_order);
                    }
                    AlignmentContextAction::ReverseSortOrder => {
                        filters.alignment_sort_order = reverse_order(filters.alignment_sort_order);
                    }
                    AlignmentContextAction::SetStacking(mode) => filters.read_stacking_mode = mode,
                    AlignmentContextAction::TogglePairs => {
                        filters.view_as_pairs = !filters.view_as_pairs
                    }
                    AlignmentContextAction::ToggleOnePerRow => {
                        filters.one_alignment_per_row = !filters.one_alignment_per_row;
                    }
                    AlignmentContextAction::SetLinking(linking) => filters.read_linking = linking,
                    AlignmentContextAction::ResetArrangement => {
                        filters.alignment_group_mode = AlignmentGroupMode::None;
                        filters.alignment_group_order = AlignmentOrderDirection::Natural;
                        filters.alignment_sort_mode = AlignmentSortMode::Start;
                        filters.alignment_sort_order = AlignmentOrderDirection::Natural;
                        filters.alignment_sort_anchor = None;
                        filters.view_as_pairs = false;
                        filters.one_alignment_per_row = false;
                        filters.read_linking = rgv_core::ReadLinking::None;
                    }
                    AlignmentContextAction::SetBaseDisplay(mode) => {
                        filters.read_base_display_mode = mode;
                    }
                    AlignmentContextAction::ToggleBaseQualityShading => {
                        filters.shade_read_bases_by_quality = !filters.shade_read_bases_by_quality;
                    }
                    AlignmentContextAction::ToggleZeroMappingQualityFlag => {
                        filters.mapping_quality_display.flag_zero =
                            !filters.mapping_quality_display.flag_zero;
                    }
                    AlignmentContextAction::SetMappingQualityShading(shading) => {
                        filters.mapping_quality_display.shading = shading;
                    }
                    AlignmentContextAction::ToggleReadCenterLine => {
                        filters.show_read_center_line = !filters.show_read_center_line;
                    }
                    AlignmentContextAction::ToggleUnmappedMateFlag => {
                        filters.flag_unmapped_mate = !filters.flag_unmapped_mate;
                    }
                    AlignmentContextAction::ToggleSoftClippedBases => {
                        filters.show_soft_clipped_bases = !filters.show_soft_clipped_bases;
                    }
                    AlignmentContextAction::ToggleQuickConsensus => {
                        filters.quick_consensus = !filters.quick_consensus;
                    }
                    AlignmentContextAction::FilterReadGroup { only } => {
                        if let Some(group) = &clicked_read_group {
                            let predicate = read_group_predicate(group, only);
                            if !filters.alignment_view_filter.all.contains(&predicate) {
                                filters.alignment_view_filter.all.push(predicate);
                            }
                        }
                    }
                    AlignmentContextAction::AddFilter(predicate) => {
                        add_quick_alignment_filter(
                            filters,
                            predicate,
                            &target_contig,
                            target.genomic_position,
                        );
                    }
                    AlignmentContextAction::RemoveFilter(predicate) => {
                        remove_quick_alignment_filter(
                            filters,
                            predicate,
                            &target_contig,
                            target.genomic_position,
                        );
                    }
                    AlignmentContextAction::AddHighlight(predicate) => {
                        let predicate = quick_alignment_predicate(
                            predicate,
                            &target_contig,
                            target.genomic_position,
                        );
                        if !filters.alignment_highlight_filter.all.contains(&predicate) {
                            filters.alignment_highlight_filter.all.push(predicate);
                        }
                    }
                    AlignmentContextAction::RemoveHighlight(predicate) => {
                        let predicate = quick_alignment_predicate(
                            predicate,
                            &target_contig,
                            target.genomic_position,
                        );
                        filters
                            .alignment_highlight_filter
                            .all
                            .retain(|existing| existing != &predicate);
                    }
                    AlignmentContextAction::ClearFilters => {
                        filters.alignment_view_filter.all.clear();
                        filters.minimum_mapping_quality = None;
                        filters.include_secondary = true;
                        filters.include_supplementary = true;
                        filters.auxiliary_predicates.clear();
                    }
                    AlignmentContextAction::ClearHighlights => {
                        filters.alignment_highlight_filter.all.clear();
                    }
                    AlignmentContextAction::InspectRead
                    | AlignmentContextAction::SelectRead
                    | AlignmentContextAction::CopyReadName
                    | AlignmentContextAction::FindReadByName
                    | AlignmentContextAction::CopyReadDetails
                    | AlignmentContextAction::CopyReadSequence
                    | AlignmentContextAction::CopyReadSequencePart(_)
                    | AlignmentContextAction::GoToMate
                    | AlignmentContextAction::OpenMateInNewPanel
                    | AlignmentContextAction::OpenSupplementarySegments
                    | AlignmentContextAction::ViewChimericSplit
                    | AlignmentContextAction::ShowSupplementaryDiagram
                    | AlignmentContextAction::LeaveChimericSplit
                    | AlignmentContextAction::OpenTrackSettings
                    | AlignmentContextAction::ApplyPreset(_)
                    | AlignmentContextAction::ExportReads { .. }
                    | AlignmentContextAction::CopyConsensus { .. }
                    | AlignmentContextAction::ToggleMarkedRead
                    | AlignmentContextAction::MarkReadsWithBaseHere
                    | AlignmentContextAction::ClearMarkedReads
                    | AlignmentContextAction::SavePreset
                    | AlignmentContextAction::SetDefaultPreset(_)
                    | AlignmentContextAction::ToggleApplyToAllTracks
                    | AlignmentContextAction::ToggleShowAllJunctions
                    | AlignmentContextAction::ShowTranscriptJunctions
                    | AlignmentContextAction::ClearJunctionFilters => unreachable!(),
                }
                if matches!(
                    action,
                    AlignmentContextAction::AddFilter(_)
                        | AlignmentContextAction::FilterReadGroup { .. }
                        | AlignmentContextAction::RemoveFilter(_)
                        | AlignmentContextAction::ClearFilters
                ) && let Ok((editor, active)) = filter_state_from_session(filters)
                {
                    track.filter_editor = editor;
                    track.active_filters = active;
                }
                let highlight_reference_after = filters
                    .alignment_highlight_filter
                    .all
                    .iter()
                    .any(AlignmentViewPredicate::requires_reference);
                let interaction_only_highlight = matches!(
                    action,
                    AlignmentContextAction::AddHighlight(_)
                        | AlignmentContextAction::RemoveHighlight(_)
                        | AlignmentContextAction::ClearHighlights
                ) && !highlight_reference_before
                    && !highlight_reference_after;
                if highlight_action {
                    self.refresh_alignment_highlight_interactions(&[target.track_id]);
                }
                if interaction_only_highlight {
                    self.remember_current_locus(self.session.panels.active().id);
                    self.bump_workspace_revision();
                    let panel_ids = self
                        .session
                        .panels
                        .iter()
                        .map(|panel| panel.id)
                        .collect::<Vec<_>>();
                    for panel_id in panel_ids {
                        self.synchronize_alignment_scene_interactions(panel_id);
                    }
                    self.rebuild_all_panel_displays();
                    self.mark_display_dirty("explicit display invalidation");
                    self.window.request_redraw();
                    self.record_alignment_context_action_result(
                        target,
                        action,
                        "applied",
                        Some("interaction_overlay_only"),
                    );
                    return;
                }
                let reason = match action.effect() {
                    AlignmentContextEffect::Appearance => "alignment appearance changed",
                    AlignmentContextEffect::Arrangement => "alignment arrangement changed",
                    AlignmentContextEffect::ViewFilter => "alignment view filter changed",
                    AlignmentContextEffect::ReadAction => "alignment read action",
                };
                // The same choice for every other alignment track when asked for: each takes
                // the value the clicked track ended with, so a toggle cannot leave them apart.
                let mut changed = vec![target.track_id];
                if (self.alignment_actions_apply_to_all
                    || self.session.track_presentation.tracks_linked)
                    && matches!(
                        action.effect(),
                        AlignmentContextEffect::Appearance | AlignmentContextEffect::Arrangement
                    )
                    && let Some(source) = self
                        .session
                        .alignment_tracks
                        .iter()
                        .find(|track| track.config.id == target.track_id)
                        .map(|track| track.config.filters.clone())
                {
                    for track in &mut self.session.alignment_tracks {
                        if track.config.id != target.track_id
                            && copy_context_choice(action, &source, &mut track.config.filters)
                        {
                            changed.push(track.config.id);
                        }
                    }
                }
                for track_id in changed {
                    self.refresh_alignment_context_track(track_id, reason);
                }
            }
        }
        self.record_alignment_context_action_result(target, action, action_outcome, action_reason);
        self.window.request_redraw();
    }
}

fn add_quick_alignment_filter(
    filters: &mut SessionFilters,
    predicate: AlignmentQuickPredicate,
    contig: &str,
    position: u64,
) {
    // The retained source is deliberately broader than these legacy visibility switches. A quick
    // positive flag predicate must therefore retire the corresponding implicit negative
    // predicate, rather than constructing an impossible `false AND true` expression.
    match predicate {
        AlignmentQuickPredicate::Secondary => {
            filters.include_secondary = true;
            filters.alignment_view_filter.all.retain(|existing| {
                !matches!(
                    existing,
                    AlignmentViewPredicate::Flag {
                        flag: rgv_core::AlignmentFlagPredicate::Secondary,
                        expected: false,
                    }
                )
            });
        }
        AlignmentQuickPredicate::Supplementary => {
            filters.include_supplementary = true;
            filters.alignment_view_filter.all.retain(|existing| {
                !matches!(
                    existing,
                    AlignmentViewPredicate::Flag {
                        flag: rgv_core::AlignmentFlagPredicate::Supplementary,
                        expected: false,
                    }
                )
            });
        }
        AlignmentQuickPredicate::Substitution
        | AlignmentQuickPredicate::Insertion
        | AlignmentQuickPredicate::Deletion
        | AlignmentQuickPredicate::Indel
        | AlignmentQuickPredicate::SoftClip
        | AlignmentQuickPredicate::Splice
        | AlignmentQuickPredicate::Duplicate
        | AlignmentQuickPredicate::MappingQuality30
        | AlignmentQuickPredicate::InsertionAtPosition
        | AlignmentQuickPredicate::DeletionAtPosition
        | AlignmentQuickPredicate::SubstitutionAtPosition => {}
    }
    let predicate = quick_alignment_predicate(predicate, contig, position);
    if !filters.alignment_view_filter.all.contains(&predicate) {
        filters.alignment_view_filter.all.push(predicate);
    }
}

/// The view predicate that keeps only the read group `group`, or hides it.
pub(crate) fn read_group_predicate(group: &str, only: bool) -> AlignmentViewPredicate {
    AlignmentViewPredicate::Auxiliary {
        tag: *b"RG",
        comparison: if only {
            rgv_core::AlignmentAuxComparison::Equal
        } else {
            rgv_core::AlignmentAuxComparison::NotEqual
        },
        value: Some(rgv_core::AlignmentAuxFilterValue::String(group.to_owned())),
    }
}

fn remove_quick_alignment_filter(
    filters: &mut SessionFilters,
    predicate: AlignmentQuickPredicate,
    contig: &str,
    position: u64,
) {
    let predicate = quick_alignment_predicate(predicate, contig, position);
    filters
        .alignment_view_filter
        .all
        .retain(|existing| existing != &predicate);
}

fn quick_alignment_predicate_is_active(
    filters: &SessionFilters,
    predicate: AlignmentQuickPredicate,
    highlight: bool,
    contig: &str,
    position: u64,
) -> bool {
    let predicate = quick_alignment_predicate(predicate, contig, position);
    let expression = if highlight {
        &filters.alignment_highlight_filter
    } else {
        &filters.alignment_view_filter
    };
    expression.all.contains(&predicate)
}

fn alignment_active_filter_labels(filters: &SessionFilters) -> Vec<String> {
    let mut labels = Vec::new();
    if let Some(minimum) = filters.minimum_mapping_quality {
        labels.push(format!("MAPQ ≥ {minimum}"));
    }
    if !filters.include_secondary {
        labels.push("Not secondary".to_owned());
    }
    if !filters.include_supplementary {
        labels.push("Not supplementary".to_owned());
    }
    labels.extend(
        filters
            .auxiliary_predicates
            .iter()
            .map(|predicate| format!("SAM tag: {predicate}")),
    );
    labels.extend(
        filters
            .alignment_view_filter
            .all
            .iter()
            .map(alignment_predicate_label),
    );
    labels
}

pub(crate) fn quick_alignment_predicate(
    predicate: AlignmentQuickPredicate,
    contig: &str,
    position: u64,
) -> AlignmentViewPredicate {
    let anywhere = AlignmentPredicateScope::Anywhere;
    let anchored = AlignmentPredicateScope::Position {
        contig: contig.to_owned(),
        position,
    };
    match predicate {
        AlignmentQuickPredicate::Substitution => AlignmentViewPredicate::Substitution {
            scope: anywhere,
            observed_base: None,
            minimum_count: Some(1),
            maximum_count: None,
        },
        AlignmentQuickPredicate::SubstitutionAtPosition => AlignmentViewPredicate::Substitution {
            scope: anchored,
            observed_base: None,
            minimum_count: Some(1),
            maximum_count: None,
        },
        AlignmentQuickPredicate::Insertion
        | AlignmentQuickPredicate::Deletion
        | AlignmentQuickPredicate::Indel
        | AlignmentQuickPredicate::SoftClip
        | AlignmentQuickPredicate::Splice
        | AlignmentQuickPredicate::InsertionAtPosition
        | AlignmentQuickPredicate::DeletionAtPosition => AlignmentViewPredicate::CigarEvent {
            event: match predicate {
                AlignmentQuickPredicate::Insertion
                | AlignmentQuickPredicate::InsertionAtPosition => {
                    rgv_core::AlignmentCigarEventPredicate::Insertion
                }
                AlignmentQuickPredicate::Deletion | AlignmentQuickPredicate::DeletionAtPosition => {
                    rgv_core::AlignmentCigarEventPredicate::Deletion
                }
                AlignmentQuickPredicate::Indel => rgv_core::AlignmentCigarEventPredicate::Indel,
                AlignmentQuickPredicate::SoftClip => {
                    rgv_core::AlignmentCigarEventPredicate::SoftClip
                }
                AlignmentQuickPredicate::Splice => {
                    rgv_core::AlignmentCigarEventPredicate::ReferenceSkip
                }
                AlignmentQuickPredicate::Substitution
                | AlignmentQuickPredicate::SubstitutionAtPosition
                | AlignmentQuickPredicate::Duplicate
                | AlignmentQuickPredicate::Secondary
                | AlignmentQuickPredicate::Supplementary
                | AlignmentQuickPredicate::MappingQuality30 => unreachable!(),
            },
            scope: if matches!(
                predicate,
                AlignmentQuickPredicate::InsertionAtPosition
                    | AlignmentQuickPredicate::DeletionAtPosition
            ) {
                anchored
            } else {
                anywhere
            },
            minimum_length: None,
            maximum_length: None,
        },
        AlignmentQuickPredicate::Duplicate
        | AlignmentQuickPredicate::Secondary
        | AlignmentQuickPredicate::Supplementary => AlignmentViewPredicate::Flag {
            flag: match predicate {
                AlignmentQuickPredicate::Duplicate => rgv_core::AlignmentFlagPredicate::Duplicate,
                AlignmentQuickPredicate::Secondary => rgv_core::AlignmentFlagPredicate::Secondary,
                AlignmentQuickPredicate::Supplementary => {
                    rgv_core::AlignmentFlagPredicate::Supplementary
                }
                _ => unreachable!(),
            },
            expected: true,
        },
        AlignmentQuickPredicate::MappingQuality30 => AlignmentViewPredicate::MappingQuality {
            minimum: Some(30),
            maximum: None,
        },
    }
}

pub(crate) fn alignment_predicate_label(predicate: &AlignmentViewPredicate) -> String {
    match predicate {
        AlignmentViewPredicate::MappingQuality { minimum, maximum } => {
            format!(
                "MAPQ {}–{}",
                minimum.map_or("any".to_owned(), |v| v.to_string()),
                maximum.map_or("any".to_owned(), |v| v.to_string())
            )
        }
        AlignmentViewPredicate::Flag { flag, expected } => {
            format!("{} {flag:?}", if *expected { "Is" } else { "Not" })
        }
        AlignmentViewPredicate::TemplateLength { minimum, maximum } => format!(
            "Template length {}–{}",
            minimum.map_or("any".to_owned(), |value| value.to_string()),
            maximum.map_or("any".to_owned(), |value| value.to_string())
        ),
        AlignmentViewPredicate::MateContig { contig } => format!("Mate on {contig}"),
        AlignmentViewPredicate::Auxiliary {
            tag, comparison, ..
        } => format!("SAM tag {} {comparison:?}", String::from_utf8_lossy(tag)),
        AlignmentViewPredicate::CigarEvent {
            event,
            scope,
            minimum_length,
            maximum_length,
        } => format!(
            "{event:?}{}{}",
            alignment_scope_suffix(scope),
            length_suffix(*minimum_length, *maximum_length)
        ),
        AlignmentViewPredicate::AlignedLength { minimum, maximum } => format!(
            "Aligned length {}–{}",
            minimum.map_or("any".to_owned(), |value| value.to_string()),
            maximum.map_or("any".to_owned(), |value| value.to_string())
        ),
        AlignmentViewPredicate::Substitution {
            scope,
            observed_base,
            minimum_count,
            maximum_count,
        } => format!(
            "Substitution{}{}{}",
            observed_base.map_or(String::new(), |base| format!(" {}", char::from(base))),
            alignment_scope_suffix(scope),
            length_suffix(*minimum_count, *maximum_count)
        ),
    }
}

fn alignment_scope_suffix(scope: &AlignmentPredicateScope) -> String {
    match scope {
        AlignmentPredicateScope::Anywhere => String::new(),
        AlignmentPredicateScope::Position { contig, position } => {
            format!(" at {contig}:{}", position.saturating_add(1))
        }
        AlignmentPredicateScope::Interval { contig, start, end } => {
            format!(" in {contig}:{}-{end}", start.saturating_add(1))
        }
    }
}

fn length_suffix<T: std::fmt::Display>(minimum: Option<T>, maximum: Option<T>) -> String {
    match (minimum, maximum) {
        (None, None) => String::new(),
        (Some(minimum), None) => format!(" ≥ {minimum}"),
        (None, Some(maximum)) => format!(" ≤ {maximum}"),
        (Some(minimum), Some(maximum)) => format!(" {minimum}–{maximum}"),
    }
}

const fn reverse_order(order: AlignmentOrderDirection) -> AlignmentOrderDirection {
    match order {
        AlignmentOrderDirection::Natural => AlignmentOrderDirection::Reverse,
        AlignmentOrderDirection::Reverse => AlignmentOrderDirection::Natural,
    }
}

pub(crate) fn show_alignment_context_menu(
    parent_ui: &egui::Ui,
    state: &mut Option<AlignmentContextMenuState>,
    view: Option<&AlignmentContextMenuView>,
    action: &mut Option<(AlignmentContextTarget, AlignmentContextAction)>,
) {
    let Some(menu) = state.clone() else {
        return;
    };
    let Some(view) = view else {
        *state = None;
        return;
    };
    let context = parent_ui.ctx();
    let popup_id = egui::Id::new("alignment-canvas-context-menu");
    let mut open = true;
    let shown = egui::Popup::new(
        popup_id,
        context.clone(),
        menu.screen_position,
        parent_ui.layer_id(),
    )
    .kind(egui::PopupKind::Menu)
    .layout(egui::Layout::top_down_justified(egui::Align::LEFT))
    .style(crate::theme::menu_rows)
    .open_bool(&mut open)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .width(238.0)
    .show(|ui| {
        ui.set_min_width(238.0);
        if let Some(name) = view.read_name.as_deref() {
            ui.label(egui::RichText::new(name).strong().monospace());
            if context_button(
                ui,
                "Inspect read",
                AlignmentContextAction::InspectRead,
                action,
                menu.target,
            ) {
                return;
            }
            if context_button(
                ui,
                if view.read_marked {
                    "Unmark this read"
                } else {
                    "Mark this read"
                },
                AlignmentContextAction::ToggleMarkedRead,
                action,
                menu.target,
            ) {
                return;
            }
            if view.sequence_available
                && context_button(
                    ui,
                    "Mark reads with this base here",
                    AlignmentContextAction::MarkReadsWithBaseHere,
                    action,
                    menu.target,
                )
            {
                return;
            }
            if context_button(
                ui,
                "Copy read details",
                AlignmentContextAction::CopyReadDetails,
                action,
                menu.target,
            ) {
                return;
            }
            if ui
                .add_enabled(view.sequence_available, egui::Button::new("Copy sequence"))
                .on_disabled_hover_text("Sequence payload is unavailable for this read")
                .clicked()
            {
                *action = Some((menu.target, AlignmentContextAction::CopyReadSequence));
                return;
            }
            if view.sequence_available {
                ui.menu_button("Copy part of sequence", |ui| {
                    for part in [
                        ReadSequencePart::LeftClip,
                        ReadSequencePart::RightClip,
                        ReadSequencePart::Insertion,
                    ] {
                        context_button(
                            ui,
                            part.menu_label(),
                            AlignmentContextAction::CopyReadSequencePart(part),
                            action,
                            menu.target,
                        );
                    }
                });
            }
            if context_button(
                ui,
                "Select read",
                AlignmentContextAction::SelectRead,
                action,
                menu.target,
            ) {
                return;
            }
            if context_button(
                ui,
                "Copy read name",
                AlignmentContextAction::CopyReadName,
                action,
                menu.target,
            ) {
                return;
            }
            if context_button(
                ui,
                "Find this read's other alignments…",
                AlignmentContextAction::FindReadByName,
                action,
                menu.target,
            ) {
                return;
            }
            if ui
                .add_enabled(view.mate_available, egui::Button::new("Go to mate"))
                .on_disabled_hover_text("This read does not have a mapped mate")
                .clicked()
            {
                *action = Some((menu.target, AlignmentContextAction::GoToMate));
                return;
            }
            if ui
                .add_enabled(
                    view.mate_available,
                    egui::Button::new("Open mate in new panel"),
                )
                .on_disabled_hover_text("This read does not have a mapped mate")
                .clicked()
            {
                *action = Some((menu.target, AlignmentContextAction::OpenMateInNewPanel));
                return;
            }
            if ui
                .add_enabled(
                    view.supplementary_segments_available,
                    egui::Button::new("Open supplementary segments"),
                )
                .clicked()
            {
                *action = Some((
                    menu.target,
                    AlignmentContextAction::OpenSupplementarySegments,
                ));
                return;
            }
            if ui
                .add_enabled(
                    view.supplementary_segments_available,
                    egui::Button::new(crate::Viewer::chimeric_split_label(
                        view.supplementary_parts,
                        view.split_capacity,
                    )),
                )
                .on_disabled_hover_text("This read is not split across several alignments")
                .clicked()
            {
                *action = Some((menu.target, AlignmentContextAction::ViewChimericSplit));
                return;
            }
            if ui
                .add_enabled(
                    view.supplementary_segments_available,
                    egui::Button::new("Show supplementary alignments diagram…"),
                )
                .on_disabled_hover_text("This read is not split across several alignments")
                .clicked()
            {
                *action = Some((
                    menu.target,
                    AlignmentContextAction::ShowSupplementaryDiagram,
                ));
                return;
            }
            if view.split_screen_active
                && ui
                    .button("Back to previous view (leave split screen)")
                    .clicked()
            {
                *action = Some((menu.target, AlignmentContextAction::LeaveChimericSplit));
                return;
            }
            ui.separator();
        }

        if let Some(all) = view.apply_to_all_tracks {
            context_check(
                ui,
                "Apply to all alignment tracks",
                all,
                AlignmentContextAction::ToggleApplyToAllTracks,
                action,
                menu.target,
            );
        }
        if view.marked_reads > 0 {
            context_button(
                ui,
                &format!("Clear marked reads ({})", view.marked_reads),
                AlignmentContextAction::ClearMarkedReads,
                action,
                menu.target,
            );
        }
        ui.menu_button("Export region", |ui| {
            context_button(
                ui,
                "Every read of the file, as BAM or SAM",
                AlignmentContextAction::ExportReads {
                    honour_filters: false,
                },
                action,
                menu.target,
            );
            context_button(
                ui,
                "Reads passing the filters, as BAM or SAM",
                AlignmentContextAction::ExportReads {
                    honour_filters: true,
                },
                action,
                menu.target,
            );
            ui.separator();
            context_button(
                ui,
                "Copy consensus sequence",
                AlignmentContextAction::CopyConsensus { matrix: false },
                action,
                menu.target,
            );
            context_button(
                ui,
                "Copy base counts",
                AlignmentContextAction::CopyConsensus { matrix: true },
                action,
                menu.target,
            );
        });
        ui.menu_button("Presets", |ui| {
            for (index, name) in view.presets.iter().enumerate() {
                context_button(
                    ui,
                    name,
                    AlignmentContextAction::ApplyPreset(index as u16),
                    action,
                    menu.target,
                );
            }
            ui.separator();
            context_button(
                ui,
                "Save this track's settings as a preset",
                AlignmentContextAction::SavePreset,
                action,
                menu.target,
            );
            ui.menu_button("New tracks start with", |ui| {
                context_radio(
                    ui,
                    "Standard settings",
                    view.default_preset.is_none(),
                    AlignmentContextAction::SetDefaultPreset(None),
                    action,
                    menu.target,
                );
                for (index, name) in view.presets.iter().enumerate() {
                    context_radio(
                        ui,
                        name,
                        view.default_preset.as_deref() == Some(name.as_str()),
                        AlignmentContextAction::SetDefaultPreset(Some(index as u16)),
                        action,
                        menu.target,
                    );
                }
            });
        });
        ui.menu_button("Arrange reads", |ui| {
            ui.menu_button("Sort by", |ui| {
                for (label, mode) in [
                    ("Start position", AlignmentSortMode::Start),
                    ("Strand", AlignmentSortMode::Strand),
                    ("First-of-pair strand", AlignmentSortMode::FirstOfPairStrand),
                    ("Mapping quality", AlignmentSortMode::MappingQuality),
                    ("Read name", AlignmentSortMode::ReadName),
                    ("Read group", AlignmentSortMode::ReadGroup),
                    ("Haplotype", AlignmentSortMode::Haplotype),
                    ("Aligned length", AlignmentSortMode::AlignedLength),
                    ("Left clip", AlignmentSortMode::LeftClip),
                    ("Right clip", AlignmentSortMode::RightClip),
                    ("Insert size", AlignmentSortMode::TemplateLength),
                    ("Pair orientation", AlignmentSortMode::PairOrientation),
                    ("Mate contig", AlignmentSortMode::MateContig),
                    ("Pair status", AlignmentSortMode::PairStatus),
                    ("Read order", AlignmentSortMode::ReadOrder),
                    ("Base at clicked position", AlignmentSortMode::Base),
                    (
                        "Fiber-seq annotation at clicked position",
                        AlignmentSortMode::MolecularAnnotation,
                    ),
                ]
                .into_iter()
                .chain(crate::ui::alignment_settings::NEW_READ_SORT_MODES)
                {
                    context_radio(
                        ui,
                        label,
                        view.filters.alignment_sort_mode == mode,
                        AlignmentContextAction::SetSort(mode),
                        action,
                        menu.target,
                    );
                }
            });
            context_button(
                ui,
                if view.filters.alignment_sort_order == AlignmentOrderDirection::Natural {
                    "Reverse sort order"
                } else {
                    "Use natural sort order"
                },
                AlignmentContextAction::ReverseSortOrder,
                action,
                menu.target,
            );
            ui.menu_button("Group by", |ui| {
                for (label, mode) in [
                    ("None", AlignmentGroupMode::None),
                    ("Strand", AlignmentGroupMode::Strand),
                    ("Read group", AlignmentGroupMode::ReadGroup),
                    ("Haplotype", AlignmentGroupMode::Haplotype),
                    ("Chimeric", AlignmentGroupMode::Chimeric),
                    ("Supplementary", AlignmentGroupMode::Supplementary),
                    ("Left clip", AlignmentGroupMode::LeftClip),
                    ("Right clip", AlignmentGroupMode::RightClip),
                    ("Pair orientation", AlignmentGroupMode::PairOrientation),
                    ("Unexpected pair", AlignmentGroupMode::UnexpectedPair),
                    ("Mate contig", AlignmentGroupMode::MateContig),
                    ("Read order", AlignmentGroupMode::ReadOrder),
                    (
                        "First-of-pair strand",
                        AlignmentGroupMode::FirstOfPairStrand,
                    ),
                    ("Base at clicked position", AlignmentGroupMode::Base),
                    (
                        "Insertion at clicked position",
                        AlignmentGroupMode::Insertion,
                    ),
                    (
                        "Fiber-seq annotation at clicked position",
                        AlignmentGroupMode::MolecularAnnotation,
                    ),
                ]
                .into_iter()
                .chain(crate::ui::alignment_settings::NEW_READ_GROUP_MODES)
                {
                    context_radio(
                        ui,
                        label,
                        view.filters.alignment_group_mode == mode,
                        AlignmentContextAction::SetGroup(mode),
                        action,
                        menu.target,
                    );
                }
            });
            context_button(
                ui,
                if view.filters.alignment_group_order == AlignmentOrderDirection::Natural {
                    "Reverse group order"
                } else {
                    "Use natural group order"
                },
                AlignmentContextAction::ReverseGroupOrder,
                action,
                menu.target,
            );
            ui.separator();
            context_radio(
                ui,
                "Stable stacking",
                view.filters.read_stacking_mode == ReadStackingMode::Stable,
                AlignmentContextAction::SetStacking(ReadStackingMode::Stable),
                action,
                menu.target,
            );
            context_radio(
                ui,
                "Compact stacking",
                view.filters.read_stacking_mode == ReadStackingMode::Compact,
                AlignmentContextAction::SetStacking(ReadStackingMode::Compact),
                action,
                menu.target,
            );
            context_radio(
                ui,
                "Stacking as IGV packs",
                view.filters.read_stacking_mode == ReadStackingMode::Igv,
                AlignmentContextAction::SetStacking(ReadStackingMode::Igv),
                action,
                menu.target,
            );
            context_check(
                ui,
                "View as pairs",
                view.filters.view_as_pairs,
                AlignmentContextAction::TogglePairs,
                action,
                menu.target,
            );
            ui.menu_button("Link reads", |ui| {
                for (label, linking) in [
                    ("Not linked", rgv_core::ReadLinking::None),
                    (
                        "By read name (split reads)",
                        rgv_core::ReadLinking::ReadName,
                    ),
                    ("By barcode (BX tag)", rgv_core::ReadLinking::Tag(*b"BX")),
                    ("By molecule (MI tag)", rgv_core::ReadLinking::Tag(*b"MI")),
                ] {
                    context_radio(
                        ui,
                        label,
                        view.filters.read_linking == linking,
                        AlignmentContextAction::SetLinking(linking),
                        action,
                        menu.target,
                    );
                }
            });
            context_check(
                ui,
                "One alignment per row",
                view.filters.one_alignment_per_row,
                AlignmentContextAction::ToggleOnePerRow,
                action,
                menu.target,
            );
            ui.separator();
            context_button(
                ui,
                "Reset arrangement / re-pack",
                AlignmentContextAction::ResetArrangement,
                action,
                menu.target,
            );
        });

        ui.menu_button("Colour reads", |ui| {
            // Named as the track settings name them, so a mode has one name.
            for mode in [
                AlignmentColorMode::None,
                AlignmentColorMode::Strand,
                AlignmentColorMode::MappingQuality,
                AlignmentColorMode::ReadGroup,
                AlignmentColorMode::Haplotype,
                AlignmentColorMode::TemplateLength,
                AlignmentColorMode::PairOrientation,
                AlignmentColorMode::UnexpectedPair,
                AlignmentColorMode::MateContig,
                AlignmentColorMode::FirstOfPairStrand,
            ] {
                context_radio(
                    ui,
                    &crate::ui::alignment_settings::alignment_color_mode_label(mode),
                    view.filters.alignment_color_mode == mode,
                    AlignmentContextAction::SetColor(mode),
                    action,
                    menu.target,
                );
            }
            for mode in crate::ui::alignment_settings::NEW_READ_COLOR_MODES {
                context_radio(
                    ui,
                    &crate::ui::alignment_settings::alignment_color_mode_label(mode),
                    view.filters.alignment_color_mode == mode,
                    AlignmentContextAction::SetColor(mode),
                    action,
                    menu.target,
                );
            }
            if matches!(
                view.filters.alignment_color_mode,
                AlignmentColorMode::Tag(_)
            ) {
                ui.label("✓ SAM tag (chosen in Display settings)");
            }
        });

        ui.menu_button("Display", |ui| {
            for (label, mode) in [
                ("Mismatches only", ReadBaseDisplayMode::Mismatches),
                ("All bases", ReadBaseDisplayMode::All),
                ("Hide bases", ReadBaseDisplayMode::Hidden),
            ] {
                context_radio(
                    ui,
                    label,
                    view.filters.read_base_display_mode == mode,
                    AlignmentContextAction::SetBaseDisplay(mode),
                    action,
                    menu.target,
                );
            }
            context_check(
                ui,
                "Shade bases by quality",
                view.filters.shade_read_bases_by_quality,
                AlignmentContextAction::ToggleBaseQualityShading,
                action,
                menu.target,
            );
            context_check(
                ui,
                "Quick consensus",
                view.filters.quick_consensus,
                AlignmentContextAction::ToggleQuickConsensus,
                action,
                menu.target,
            );
            context_check(
                ui,
                "Show soft-clipped bases",
                view.filters.show_soft_clipped_bases,
                AlignmentContextAction::ToggleSoftClippedBases,
                action,
                menu.target,
            );
            context_check(
                ui,
                "Outline reads with an unmapped mate",
                view.filters.flag_unmapped_mate,
                AlignmentContextAction::ToggleUnmappedMateFlag,
                action,
                menu.target,
            );
            context_check(
                ui,
                "Centre line",
                view.filters.show_read_center_line,
                AlignmentContextAction::ToggleReadCenterLine,
                action,
                menu.target,
            );
        });
        ui.menu_button("Mapping quality", |ui| {
            context_check(
                ui,
                "Fade reads with mapping quality 0",
                view.filters.mapping_quality_display.flag_zero,
                AlignmentContextAction::ToggleZeroMappingQualityFlag,
                action,
                menu.target,
            );
            ui.separator();
            for (label, shading) in [
                ("No shading", rgv_core::MappingQualityShading::None),
                ("Fade low quality", rgv_core::MappingQualityShading::High),
                ("Fade high quality", rgv_core::MappingQualityShading::Low),
            ] {
                context_radio(
                    ui,
                    label,
                    view.filters.mapping_quality_display.shading == shading,
                    AlignmentContextAction::SetMappingQualityShading(shading),
                    action,
                    menu.target,
                );
            }
        });
        let active_filter_labels = alignment_active_filter_labels(&view.filters);
        let filter_menu_label = if active_filter_labels.is_empty() {
            "Filter reads".to_owned()
        } else {
            format!("Filter reads ({})", active_filter_labels.len())
        };
        ui.menu_button(filter_menu_label, |ui| {
            if active_filter_labels.is_empty() {
                ui.label(egui::RichText::new("No active read filters").weak());
            } else {
                ui.label(egui::RichText::new("Active filters").strong());
                ui.label(
                    egui::RichText::new("All conditions below must match (AND)")
                        .small()
                        .weak(),
                );
                for label in &active_filter_labels {
                    ui.label(format!("✓ {label}"));
                }
            }
            ui.separator();
            for (label, predicate) in quick_predicate_menu_entries() {
                context_predicate_button(ui, label, predicate, false, view, action, menu.target);
            }
            if view.read_name.is_some() {
                context_button(
                    ui,
                    "Hide this read's read group",
                    AlignmentContextAction::FilterReadGroup { only: false },
                    action,
                    menu.target,
                );
                context_button(
                    ui,
                    "Only this read's read group",
                    AlignmentContextAction::FilterReadGroup { only: true },
                    action,
                    menu.target,
                );
            }
            ui.separator();
            for (label, predicate) in [
                (
                    "Insertion at clicked position",
                    AlignmentQuickPredicate::InsertionAtPosition,
                ),
                (
                    "Deletion at clicked position",
                    AlignmentQuickPredicate::DeletionAtPosition,
                ),
                (
                    "Substitution at clicked position",
                    AlignmentQuickPredicate::SubstitutionAtPosition,
                ),
            ] {
                context_predicate_button(ui, label, predicate, false, view, action, menu.target);
            }
            ui.separator();
            if !view.filters.alignment_view_filter.all.is_empty()
                || view.filters.minimum_mapping_quality.is_some()
                || !view.filters.include_secondary
                || !view.filters.include_supplementary
                || !view.filters.auxiliary_predicates.is_empty()
            {
                context_button(
                    ui,
                    "Clear all filters",
                    AlignmentContextAction::ClearFilters,
                    action,
                    menu.target,
                );
            }
            if let (Some(matching), Some(eligible)) = (view.matching_records, view.eligible_records)
            {
                ui.label(
                    egui::RichText::new(format!("{matching} of {eligible} eligible"))
                        .small()
                        .weak(),
                );
            }
        });
        ui.menu_button("Highlight reads", |ui| {
            for (label, predicate) in quick_predicate_menu_entries() {
                context_predicate_button(ui, label, predicate, true, view, action, menu.target);
            }
            if !view.filters.alignment_highlight_filter.all.is_empty() {
                ui.separator();
                context_button(
                    ui,
                    "Clear highlights",
                    AlignmentContextAction::ClearHighlights,
                    action,
                    menu.target,
                );
            }
        });
        ui.menu_button("Splice junctions", |ui| {
            context_check(
                ui,
                "Show all junctions",
                view.filters.show_all_junctions,
                AlignmentContextAction::ToggleShowAllJunctions,
                action,
                menu.target,
            );
            if let Some(transcript) = view.selected_transcript.as_deref() {
                context_button(
                    ui,
                    &format!("Show only junctions of {transcript}"),
                    AlignmentContextAction::ShowTranscriptJunctions,
                    action,
                    menu.target,
                );
            }
            if view.junction_filter_active {
                context_button(
                    ui,
                    "Clear junction filter",
                    AlignmentContextAction::ClearJunctionFilters,
                    action,
                    menu.target,
                );
            }
        });
        ui.separator();
        context_button(
            ui,
            "Display settings…",
            AlignmentContextAction::OpenTrackSettings,
            action,
            menu.target,
        );
        ui.label(
            egui::RichText::new(format!(
                "Position {}",
                menu.target.genomic_position.saturating_add(1)
            ))
            .small()
            .weak(),
        );
    });

    if action.is_some() || !open || shown.is_none() {
        *state = None;
        context.request_repaint();
    }
}

fn quick_predicate_menu_entries() -> [(&'static str, AlignmentQuickPredicate); 10] {
    [
        (
            "Contains substitution",
            AlignmentQuickPredicate::Substitution,
        ),
        ("Contains insertion", AlignmentQuickPredicate::Insertion),
        ("Contains deletion", AlignmentQuickPredicate::Deletion),
        ("Contains any indel", AlignmentQuickPredicate::Indel),
        ("Contains soft clipping", AlignmentQuickPredicate::SoftClip),
        ("Contains splice", AlignmentQuickPredicate::Splice),
        ("Duplicate", AlignmentQuickPredicate::Duplicate),
        ("Secondary", AlignmentQuickPredicate::Secondary),
        ("Supplementary", AlignmentQuickPredicate::Supplementary),
        (
            "MAPQ at least 30",
            AlignmentQuickPredicate::MappingQuality30,
        ),
    ]
}

fn context_button(
    ui: &mut egui::Ui,
    label: &str,
    value: AlignmentContextAction,
    action: &mut Option<(AlignmentContextTarget, AlignmentContextAction)>,
    target: AlignmentContextTarget,
) -> bool {
    if ui.button(label).clicked() {
        *action = Some((target, value));
        ui.close();
        true
    } else {
        false
    }
}

fn context_predicate_button(
    ui: &mut egui::Ui,
    label: &str,
    predicate: AlignmentQuickPredicate,
    highlight: bool,
    view: &AlignmentContextMenuView,
    action: &mut Option<(AlignmentContextTarget, AlignmentContextAction)>,
    target: AlignmentContextTarget,
) {
    let enabled = !predicate.requires_reference() || view.reference_configured;
    let selected = quick_alignment_predicate_is_active(
        &view.filters,
        predicate,
        highlight,
        &view.contig_name,
        target.genomic_position,
    );
    let mut checked = selected;
    let response = ui.add_enabled(enabled, egui::Checkbox::new(&mut checked, label));
    let response = if enabled {
        response
    } else {
        response.on_disabled_hover_text("Requires a matching reference FASTA")
    };
    if response.clicked() {
        *action = Some((
            target,
            match (highlight, checked) {
                (true, true) => AlignmentContextAction::AddHighlight(predicate),
                (true, false) => AlignmentContextAction::RemoveHighlight(predicate),
                (false, true) => AlignmentContextAction::AddFilter(predicate),
                (false, false) => AlignmentContextAction::RemoveFilter(predicate),
            },
        ));
        ui.close();
    }
}

fn context_radio(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    value: AlignmentContextAction,
    action: &mut Option<(AlignmentContextTarget, AlignmentContextAction)>,
    target: AlignmentContextTarget,
) {
    if ui.radio(selected, label).clicked() {
        *action = Some((target, value));
        ui.close();
    }
}

fn context_check(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    value: AlignmentContextAction,
    action: &mut Option<(AlignmentContextTarget, AlignmentContextAction)>,
    target: AlignmentContextTarget,
) {
    let mut checked = selected;
    if ui.checkbox(&mut checked, label).clicked() {
        *action = Some((target, value));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::alignments::{
        active_filters_from_session, alignment_view_filter_contract,
    };
    use rgv_alignment_scene::AlignmentFilterPredicate;
    use rgv_core::ReferenceDictionary;

    #[test]
    fn every_context_action_declares_one_effect_class() {
        assert_eq!(
            AlignmentContextAction::SetColor(AlignmentColorMode::None).effect(),
            AlignmentContextEffect::Appearance
        );
        assert_eq!(
            AlignmentContextAction::SetSort(AlignmentSortMode::Start).effect(),
            AlignmentContextEffect::Arrangement
        );
        assert_eq!(
            AlignmentContextAction::InspectRead.effect(),
            AlignmentContextEffect::ReadAction
        );
        assert_eq!(
            AlignmentContextAction::GoToMate.effect(),
            AlignmentContextEffect::ReadAction
        );
        assert_eq!(
            AlignmentContextAction::AddFilter(AlignmentQuickPredicate::Insertion).effect(),
            AlignmentContextEffect::ViewFilter
        );
        assert_eq!(
            AlignmentContextAction::RemoveFilter(AlignmentQuickPredicate::Insertion).effect(),
            AlignmentContextEffect::ViewFilter
        );
        assert_eq!(
            AlignmentContextAction::SetBaseDisplay(ReadBaseDisplayMode::All).effect(),
            AlignmentContextEffect::Appearance
        );
    }

    #[test]
    fn positive_flag_quick_filters_replace_implicit_legacy_exclusions() {
        let dictionary = ReferenceDictionary::from_contigs([("chr7".to_owned(), 100_000)]);
        for (quick, flag) in [
            (
                AlignmentQuickPredicate::Secondary,
                rgv_core::AlignmentFlagPredicate::Secondary,
            ),
            (
                AlignmentQuickPredicate::Supplementary,
                rgv_core::AlignmentFlagPredicate::Supplementary,
            ),
        ] {
            let mut filters = SessionFilters {
                include_secondary: false,
                include_supplementary: false,
                ..SessionFilters::legacy()
            };
            add_quick_alignment_filter(&mut filters, quick, "chr7", 100);
            let active = active_filters_from_session(&filters).unwrap();
            let contract = alignment_view_filter_contract(&filters, &active, &dictionary);

            assert_eq!(contract.predicates().len(), 2);
            assert!(contract.predicates().iter().any(|predicate| matches!(
                predicate,
                AlignmentFilterPredicate::Flag {
                    flag: candidate,
                    expected: true,
                } if *candidate == flag
            )));
            assert!(!contract.predicates().iter().any(|predicate| matches!(
                predicate,
                AlignmentFilterPredicate::Flag {
                    flag: candidate,
                    expected: false,
                } if *candidate == flag
            )));
        }
    }

    #[test]
    fn quick_filter_state_is_visible_and_individually_removable() {
        let mut filters = SessionFilters {
            include_secondary: true,
            include_supplementary: true,
            ..SessionFilters::legacy()
        };
        add_quick_alignment_filter(
            &mut filters,
            AlignmentQuickPredicate::Substitution,
            "chr7",
            100,
        );
        add_quick_alignment_filter(&mut filters, AlignmentQuickPredicate::Indel, "chr7", 100);

        assert!(quick_alignment_predicate_is_active(
            &filters,
            AlignmentQuickPredicate::Substitution,
            false,
            "chr7",
            100,
        ));
        assert!(quick_alignment_predicate_is_active(
            &filters,
            AlignmentQuickPredicate::Indel,
            false,
            "chr7",
            100,
        ));
        let labels = alignment_active_filter_labels(&filters);
        assert_eq!(labels.len(), 2);
        assert!(labels.iter().any(|label| label.starts_with("Substitution")));
        assert!(labels.iter().any(|label| label.starts_with("Indel")));

        remove_quick_alignment_filter(&mut filters, AlignmentQuickPredicate::Indel, "chr7", 100);
        assert!(!quick_alignment_predicate_is_active(
            &filters,
            AlignmentQuickPredicate::Indel,
            false,
            "chr7",
            100,
        ));
        assert!(quick_alignment_predicate_is_active(
            &filters,
            AlignmentQuickPredicate::Substitution,
            false,
            "chr7",
            100,
        ));
    }

    #[test]
    fn a_choice_copied_to_another_track_carries_only_what_the_action_set() {
        let clicked = SessionFilters {
            alignment_color_mode: AlignmentColorMode::Strand,
            alignment_sort_mode: AlignmentSortMode::Base,
            alignment_sort_anchor: Some(1_234),
            view_as_pairs: true,
            minimum_mapping_quality: Some(30),
            ..SessionFilters::default()
        };

        let mut other = SessionFilters {
            alignment_group_mode: AlignmentGroupMode::Strand,
            ..SessionFilters::default()
        };
        // A sort brings its anchor with it and leaves colour, grouping and filters alone.
        assert!(copy_context_choice(
            AlignmentContextAction::SetSort(AlignmentSortMode::Base),
            &clicked,
            &mut other
        ));
        assert_eq!(other.alignment_sort_mode, AlignmentSortMode::Base);
        assert_eq!(other.alignment_sort_anchor, Some(1_234));
        assert_eq!(other.alignment_group_mode, AlignmentGroupMode::Strand);
        assert_eq!(
            other.alignment_color_mode,
            SessionFilters::default().alignment_color_mode
        );
        assert!(!other.view_as_pairs);
        assert_eq!(other.minimum_mapping_quality, None);
        // Copying again changes nothing.
        assert!(!copy_context_choice(
            AlignmentContextAction::SetSort(AlignmentSortMode::Base),
            &clicked,
            &mut other
        ));
        // A toggle takes the clicked track's resulting value, not the other track's opposite.
        other.view_as_pairs = true;
        assert!(!copy_context_choice(
            AlignmentContextAction::TogglePairs,
            &clicked,
            &mut other
        ));
        assert!(other.view_as_pairs);
        assert!(copy_context_choice(
            AlignmentContextAction::SetColor(AlignmentColorMode::Strand),
            &clicked,
            &mut other
        ));
        // Filters, highlights and read actions are never copied.
        for action in [
            AlignmentContextAction::ClearFilters,
            AlignmentContextAction::ClearHighlights,
            AlignmentContextAction::InspectRead,
            AlignmentContextAction::ToggleApplyToAllTracks,
        ] {
            let before = other.clone();
            assert!(!copy_context_choice(action, &clicked, &mut other));
            assert_eq!(other, before);
        }
    }

    #[test]
    fn parts_of_a_read_sequence_are_found_from_its_cigar() {
        use rgv_hts::{CigarOp, CigarOpKind as Kind};
        let op = |kind, len| CigarOp { kind, len };
        // 2H 3S 4M 2I 5M 1D 2M 4S: clips TTT and GGGG, insertion CC after reference 103.
        let read = |cigar: Vec<CigarOp>, sequence: SequenceData| rgv_hts::AlignmentRecord {
            contig: rgv_core::ContigId::new(0),
            start: 100,
            end: 112,
            flags: rgv_hts::AlignmentFlags::from_bits(0),
            mapping_quality: Some(60),
            mate_contig: None,
            mate_start: None,
            template_length: 0,
            read_name: b"read".to_vec(),
            cigar,
            sequence,
            auxiliary_fields: Vec::new(),
        };
        let record = read(
            vec![
                op(Kind::HardClip, 2),
                op(Kind::SoftClip, 3),
                op(Kind::Match, 4),
                op(Kind::Insertion, 2),
                op(Kind::Match, 5),
                op(Kind::Deletion, 1),
                op(Kind::Match, 2),
                op(Kind::SoftClip, 4),
            ],
            SequenceData::Present {
                bases: b"TTTAAAACCAAAAAAAGGGG".to_vec(),
                qualities: None,
            },
        );
        let part = |part, position| read_sequence_part(&record, part, position);
        assert_eq!(part(ReadSequencePart::LeftClip, 0).as_deref(), Some("TTT"));
        assert_eq!(
            part(ReadSequencePart::RightClip, 0).as_deref(),
            Some("GGGG")
        );
        // The insertion sits between 103 and 104: either neighbour finds it, nothing else does.
        assert_eq!(
            part(ReadSequencePart::Insertion, 103).as_deref(),
            Some("CC")
        );
        assert_eq!(
            part(ReadSequencePart::Insertion, 104).as_deref(),
            Some("CC")
        );
        assert_eq!(part(ReadSequencePart::Insertion, 102), None);
        assert_eq!(part(ReadSequencePart::Insertion, 106), None);

        // A read with no clips or sequence has nothing to copy.
        let plain = read(
            vec![op(Kind::Match, 4)],
            SequenceData::Present {
                bases: b"ACGT".to_vec(),
                qualities: None,
            },
        );
        assert_eq!(
            read_sequence_part(&plain, ReadSequencePart::LeftClip, 0),
            None
        );
        assert_eq!(
            read_sequence_part(&plain, ReadSequencePart::RightClip, 0),
            None
        );
        let missing = rgv_hts::AlignmentRecord {
            sequence: SequenceData::Missing,
            ..record.clone()
        };
        assert_eq!(
            read_sequence_part(&missing, ReadSequencePart::LeftClip, 0),
            None
        );
    }
}
