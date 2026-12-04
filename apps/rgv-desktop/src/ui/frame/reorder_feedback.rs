//! What a lane shows while it is dragged by its label to another place in its pane.
//!
//! The drop itself is decided in `app::actions` when the pointer is released
//! ([`crate::app::actions::presentation_drop_target`]). While the pointer is still down, the
//! same decision is drawn: the lane being moved is dimmed in place, as if lifted out; a chip
//! with its name follows the pointer; and a line marks the boundary the lane would land on,
//! gliding from one boundary to the next as the pointer crosses lanes. When letting go would
//! leave the order as it is, no line is drawn.
//!
//! The feedback fades in over [`LIFT_TIME`] and the line glides over [`GLIDE_TIME`]; with
//! reduced motion both are immediate. Nothing here is part of an export.

use egui::{Color32, Rect, Stroke, pos2, vec2};
use rgv_core::PresentationNodeId;

use crate::Viewer;
use crate::ui::{self, PaneLayoutSnapshot};

/// A lane being dragged by its label: which, its name, and where the pointer is.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackReorderDrag {
    pub target: PresentationNodeId,
    pub name: String,
    pub pointer: egui::Pos2,
}

/// How long the lifted look takes to appear.
const LIFT_TIME: f32 = 0.12;
/// How long the landing line takes to reach a new boundary.
const GLIDE_TIME: f32 = 0.10;

/// Where a dragged lane would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Landing {
    /// The order would not change.
    Stays,
    /// On the boundary at this screen height.
    At(f32),
}

/// Where `moving` would land for a pointer at `pointer_y`, given the lanes of its pane in
/// order (`roots`) and where they are drawn (`layout`): the top of the lane it would be put
/// before, or the bottom of the last lane when it would go to the end.
pub(crate) fn landing(
    roots: &[PresentationNodeId],
    layout: &PaneLayoutSnapshot,
    moving: PresentationNodeId,
    before: Option<PresentationNodeId>,
) -> Landing {
    let Some(current) = roots.iter().position(|node| *node == moving) else {
        return Landing::Stays;
    };
    // Put before the lane that already follows it, or at the end when it is last: no move.
    if before == roots.get(current + 1).copied() {
        return Landing::Stays;
    }
    let row = |node: PresentationNodeId| {
        layout
            .items
            .iter()
            .find(|item| item.id == node)
            .map(|item| item.row_rect)
    };
    let boundary = match before {
        Some(node) => row(node).map(|rect| rect.top()),
        None => roots
            .iter()
            .rev()
            .copied()
            .filter(|node| *node != moving)
            .find_map(row)
            .map(|rect| rect.bottom()),
    };
    boundary.map_or(Landing::Stays, Landing::At)
}

impl Viewer {
    /// Draws the feedback of `drag`, or lets it lapse when no lane is being dragged. Called
    /// every frame so the fade starts afresh with each drag.
    pub(super) fn paint_reorder_feedback(
        &self,
        ui: &egui::Ui,
        geometry: ui::CanvasGeometry,
        pane_layout: &ui::WorkspacePaneLayout,
        drag: Option<&TrackReorderDrag>,
    ) {
        let ctx = ui.ctx();
        let reduced_motion = self.session.settings.reduced_motion;
        let lift_time = if reduced_motion { 0.0 } else { LIFT_TIME };
        let lift = ctx.animate_bool_with_time(
            egui::Id::new("lane-reorder-lift"),
            drag.is_some(),
            lift_time,
        );
        let Some(drag) = drag else {
            return;
        };
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let layout = pane_layout.for_channel(drag.target.channel());
        let roots = self
            .session
            .track_presentation
            .pane_root_nodes(drag.target.channel());
        let before = crate::app::actions::presentation_drop_target(
            &self.session.track_presentation,
            layout,
            drag.target,
            drag.pointer.y,
        );
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("lane-reorder-feedback"),
        ));
        let visuals = ctx.global_style().visuals.clone();
        let accent = crate::theme::adapt(Color32::from_rgb(45, 92, 175));
        let (left, right) = (geometry.gutter.left(), geometry.genomic.right());
        let pane = Rect::from_min_max(
            pos2(left, layout.pane_rect.top()),
            pos2(right, layout.pane_rect.bottom()),
        );

        // The lane being moved, dimmed where it still lies.
        if let Some(item) = layout.items.iter().find(|item| item.id == drag.target) {
            let row = Rect::from_min_max(
                pos2(left, item.row_rect.top()),
                pos2(right, item.row_rect.bottom()),
            )
            .intersect(pane);
            if row.is_positive() {
                painter.rect_filled(row, 0.0, visuals.panel_fill.gamma_multiply(0.55 * lift));
                painter.rect_stroke(
                    row.shrink(0.5),
                    0.0,
                    Stroke::new(1.0, accent.gamma_multiply(0.55 * lift)),
                    egui::StrokeKind::Inside,
                );
            }
        }

        // The boundary it would land on.
        if let Landing::At(boundary) = landing(&roots, layout, drag.target, before) {
            // The first frame of a drag places the line; after that it glides.
            let glide = if reduced_motion || lift < 0.05 {
                0.0
            } else {
                GLIDE_TIME
            };
            let y = ctx
                .animate_value_with_time(egui::Id::new("lane-reorder-line"), boundary, glide)
                .clamp(pane.top(), pane.bottom());
            let color = accent.gamma_multiply(lift);
            painter.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(2.0, color));
            painter.circle_filled(pos2(left + 4.0, y), 4.0, color);
        }

        // The lane's name, carried by the pointer.
        let font = egui::FontId::proportional(13.0);
        let name = painter.layout_no_wrap(drag.name.clone(), font, visuals.text_color());
        let size = name.size() + vec2(20.0, 10.0);
        let chip = Rect::from_min_size(drag.pointer + vec2(14.0, -size.y * 0.5), size)
            // Settles from a little below as it appears.
            .translate(vec2(0.0, 4.0 * (1.0 - lift)));
        painter.rect_filled(
            chip.translate(vec2(0.0, 2.0)).expand(1.0),
            6.0,
            Color32::from_black_alpha((60.0 * lift) as u8),
        );
        painter.rect_filled(chip, 6.0, visuals.window_fill.gamma_multiply(lift));
        painter.rect_stroke(
            chip,
            6.0,
            Stroke::new(1.0, accent.gamma_multiply(lift)),
            egui::StrokeKind::Inside,
        );
        painter.galley_with_override_text_color(
            chip.min + vec2(10.0, 5.0),
            name,
            visuals.text_color().gamma_multiply(lift),
        );
        // The drag is drawn from the pointer, which moves without other events.
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{PaneItemLayout, TrackFrame, TrackFrameKey, TrackPane};
    use rgv_core::{TrackId, TrackKind};

    fn node(id: u64) -> PresentationNodeId {
        PresentationNodeId::Track {
            channel: TrackPane::Annotation,
            track_id: TrackId::new(id),
        }
    }

    #[test]
    fn a_row_is_met_by_height_wherever_its_panel_is() {
        // The second lane, 100 to 200 points down, in a layout 500 points wide.
        let layout = layout();
        let lane = &layout.items[1];
        // A feature in a second panel, well to the right of the row's own rectangle.
        let feature = Rect::from_min_max(pos2(900.0, 120.0), pos2(1_100.0, 140.0));
        assert!(!feature.intersects(lane.row_rect));
        assert!(lane.spans_height_of(feature));
        assert!(!lane.spans_height_of(feature.translate(egui::vec2(0.0, 100.0))));
        assert!(PaneItemLayout::at_height(lane.row_rect, 150.0));
        assert!(!PaneItemLayout::at_height(lane.row_rect, 200.0));
    }

    /// Three lanes of 100 points each from the top of the pane.
    fn layout() -> PaneLayoutSnapshot {
        let mut layout = PaneLayoutSnapshot::empty(TrackPane::Annotation);
        layout.pane_rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 300.0));
        for index in 0..3_u64 {
            let top = index as f32 * 100.0;
            let row_rect = Rect::from_min_max(pos2(0.0, top), pos2(500.0, top + 100.0));
            layout.items.push(PaneItemLayout {
                id: node(index + 1),
                frame: TrackFrame {
                    key: TrackFrameKey::Auxiliary(TrackId::new(index + 1)),
                    channel: TrackPane::Annotation,
                    name: format!("lane {index}"),
                    kind: TrackKind::Feature,
                    source_label: None,
                    top,
                    bottom: top + 100.0,
                    visible: true,
                    collapsed: false,
                    frozen_bottom: None,
                    subtracks: Vec::new(),
                },
                row_rect,
                header_rect: row_rect,
                content_rect: Some(row_rect),
                clip_rect: row_rect,
                desired_content_visible: true,
                effective_content_visible: true,
            });
        }
        layout
    }

    #[test]
    fn the_landing_line_is_the_boundary_the_lane_would_move_to() {
        let roots = [node(1), node(2), node(3)];
        let layout = layout();
        // The first lane put before the third lands on the boundary above the third.
        assert_eq!(
            landing(&roots, &layout, node(1), Some(node(3))),
            Landing::At(200.0)
        );
        // Put at the end, it lands under the last lane.
        assert_eq!(landing(&roots, &layout, node(1), None), Landing::At(300.0));
        // The last lane put before the first lands at the top.
        assert_eq!(
            landing(&roots, &layout, node(3), Some(node(1))),
            Landing::At(0.0)
        );
        // Before the lane that already follows it, or the last lane to the end: no move.
        assert_eq!(
            landing(&roots, &layout, node(1), Some(node(2))),
            Landing::Stays
        );
        assert_eq!(landing(&roots, &layout, node(3), None), Landing::Stays);
        // The last lane dragged below everything else would land under the second.
        assert_eq!(landing(&roots, &layout, node(2), None), Landing::At(300.0));
    }
}
