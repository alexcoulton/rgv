//! Where each annotation lane goes, worked out without drawing anything.
//!
//! A lane's height comes from what is saved and settled about it (its dragged or default
//! height, whether it is folded, which of a file's lanes are shown) and, for a genotype
//! matrix, the number of samples loaded. [`Viewer::annotation_lane_frames`] looks those heights
//! up and stacks the lanes in presentation order. The display pass makes the same frames as it
//! draws; in debug builds it checks its own against these, so the two cannot drift apart.

use super::auxiliary::{quantitative_overlay_members, quantitative_overlay_subtracks};
use super::auxiliary_lanes::AuxiliaryLaneShape;
use super::genomic_pass::annotation_frame_order;
use super::{GenomicDisplayPass, primary_pinned_gene_id};
use crate::ui::{TrackFrame, TrackFrameKey, TrackSubtrack};
use crate::{Viewer, ui};
use rgv_core::{PanelId, TrackKind};
use rgv_layout::DisplayList;
use std::collections::BTreeSet;

/// A lane frame that carries position and state and nothing of what is drawn in it.
fn bare_frame(
    key: TrackFrameKey,
    kind: TrackKind,
    top: f32,
    bottom: f32,
    visible: bool,
    collapsed: bool,
    subtracks: Vec<TrackSubtrack>,
) -> TrackFrame {
    TrackFrame {
        key,
        channel: ui::TrackPane::Annotation,
        name: String::new(),
        kind,
        source_label: None,
        top,
        bottom,
        visible,
        collapsed,
        frozen_bottom: None,
        subtracks,
    }
}

impl Viewer {
    /// The annotation lanes of `panel_id`, top to bottom, each with its position: what the
    /// display pass arrives at, without drawing. The frames carry no names and only the
    /// sub-rows that decide which track a row belongs to.
    pub(super) fn annotation_lane_frames(
        &self,
        panel_id: PanelId,
        pass: &GenomicDisplayPass,
        alignment_track_groups: &[ui::TrackGroupChrome],
    ) -> Vec<TrackFrame> {
        if !pass.annotation_section_expanded {
            return Vec::new();
        }
        let mut frames = Vec::new();
        let mut top = pass.annotation_clip_top;
        if self.session.reference_engine.is_some() {
            let bottom = top + self.reference_lane_height();
            frames.push(bare_frame(
                TrackFrameKey::Reference,
                TrackKind::Reference,
                top,
                bottom,
                true,
                !self.session.track_presentation.reference_content_visible,
                Vec::new(),
            ));
            top = bottom;
        }
        let configs = &pass.effective_auxiliary_configs;
        let pinned_gene_id = primary_pinned_gene_id(configs);
        for config in configs
            .iter()
            .filter(|track| Some(track.id) == pinned_gene_id)
        {
            let bottom = top + self.pinned_gene_lane_height(config);
            frames.push(bare_frame(
                TrackFrameKey::Auxiliary(config.id),
                config.kind,
                top,
                bottom,
                true,
                config.collapsed,
                Vec::new(),
            ));
            top = bottom;
        }
        let (primary, next) =
            self.primary_alignment_annotation_frames(panel_id, pass, top, String::new(), None);
        frames.extend(primary);
        let (secondary, next) = self.secondary_alignment_annotation_frames(panel_id, pass, next);
        frames.extend(secondary);
        top = next;
        let display_configs = configs
            .iter()
            .filter(|track| Some(track.id) != pinned_gene_id)
            .collect::<Vec<_>>();
        let mut seen_overlay_groups = BTreeSet::new();
        for config in &display_configs {
            // The tracks of an overlay group share one lane, made at its first member.
            let members = if config.kind == TrackKind::Quantitative
                && let Some(group) = config.quantitative.overlay_group
            {
                if !seen_overlay_groups.insert(group) {
                    continue;
                }
                quantitative_overlay_members(config, &display_configs)
            } else {
                vec![*config]
            };
            let AuxiliaryLaneShape {
                composite_visible,
                member_content_visible,
                collapsed,
                height,
                ..
            } = self.auxiliary_lane_shape(panel_id, config, &members, pass.viewport_interval);
            let bottom = top + height;
            frames.push(bare_frame(
                TrackFrameKey::Auxiliary(config.id),
                config.kind,
                top,
                bottom,
                config
                    .quantitative
                    .overlay_group
                    .map_or(member_content_visible, |_| composite_visible),
                collapsed,
                quantitative_overlay_subtracks(&members, top, height),
            ));
            top = bottom;
        }
        self.settle_annotation_frame_list(
            &mut frames,
            &mut DisplayList::default(),
            top,
            pass.annotation_clip_top,
            alignment_track_groups,
        );
        frames.retain(|frame| frame.channel == ui::TrackPane::Annotation);
        frames.sort_by(annotation_frame_order);
        frames
    }

    /// Checks the frames the display pass has just made for `panel_id` against
    /// [`Self::annotation_lane_frames`]: the same lanes, in the same places, in the same state.
    #[cfg(debug_assertions)]
    pub(super) fn check_annotation_lane_layout(
        &self,
        panel_id: PanelId,
        pass: &GenomicDisplayPass,
        alignment_track_groups: &[ui::TrackGroupChrome],
    ) {
        let shape = |frame: &TrackFrame| {
            (
                frame.key,
                (frame.top * 16.0).round() as i64,
                (frame.bottom * 16.0).round() as i64,
                frame.visible,
                frame.collapsed,
            )
        };
        let mut drawn = self
            .session
            .panels
            .panel(panel_id)
            .track_frames
            .iter()
            .filter(|frame| frame.channel == ui::TrackPane::Annotation)
            .cloned()
            .collect::<Vec<_>>();
        drawn.sort_by(annotation_frame_order);
        let drawn = drawn.iter().map(shape).collect::<Vec<_>>();
        let laid_out = self
            .annotation_lane_frames(panel_id, pass, alignment_track_groups)
            .iter()
            .map(shape)
            .collect::<Vec<_>>();
        debug_assert_eq!(
            drawn, laid_out,
            "the annotation lanes laid out without drawing differ from the ones drawn"
        );
    }
}
