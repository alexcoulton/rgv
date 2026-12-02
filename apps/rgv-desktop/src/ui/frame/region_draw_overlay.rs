//! What is shown while a region is being drawn across the tracks: the span the drag covers so
//! far, with its extent, and before the drag begins a line saying what the mode expects.

use crate::Viewer;
use crate::workspace::alignment_management::sashimi_presentation::grouped_position;

impl Viewer {
    pub(super) fn paint_region_draw(&self, ui: &egui::Ui, genomic: egui::Rect) {
        if self.region_draw.is_none() {
            return;
        }
        let visuals = ui.visuals();
        let painter = ui.painter().with_clip_rect(genomic);
        if ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|pointer| genomic.contains(pointer))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let label = |text: String, anchor: egui::Pos2| {
            let galley = painter.layout_no_wrap(
                text,
                egui::FontId::proportional(12.0),
                visuals.strong_text_color(),
            );
            let size = galley.size() + egui::vec2(12.0, 6.0);
            let left = anchor.x.clamp(
                genomic.left() + 4.0,
                (genomic.right() - size.x - 4.0).max(genomic.left() + 4.0),
            );
            let rect = egui::Rect::from_min_size(egui::pos2(left, anchor.y), size);
            painter.rect_filled(rect, 4.0, visuals.window_fill().gamma_multiply(0.94));
            painter.galley(
                rect.min + egui::vec2(6.0, 3.0),
                galley,
                visuals.text_color(),
            );
        };
        let Some((panel_id, start, end)) = self.region_draw_span() else {
            label(
                "Drag across the tracks to draw a region · Esc cancels".to_owned(),
                egui::pos2(genomic.left() + 8.0, genomic.top() + 6.0),
            );
            return;
        };
        let (Some(panel), Some(column)) = (
            self.session.panels.get(panel_id),
            self.panel_column_rect(panel_id),
        ) else {
            return;
        };
        let left = column.left() + panel.viewport.pixel_at_genomic(start) as f32;
        let right = column.left() + panel.viewport.pixel_at_genomic(end) as f32;
        let span = egui::Rect::from_min_max(
            egui::pos2(left.max(column.left()), genomic.top()),
            egui::pos2(right.min(column.right()).max(left + 1.0), genomic.bottom()),
        );
        let [red, green, blue, _] = crate::workspace::region_tools::NEW_REGION_COLOR;
        let color = egui::Color32::from_rgb(red, green, blue);
        painter.rect_filled(span, 0.0, color.gamma_multiply(0.18));
        for x in [span.left(), span.right()] {
            painter.vline(x, span.y_range(), egui::Stroke::new(1.0, color));
        }
        label(
            format!(
                "{}:{}-{} · {} bp",
                panel.contig_name,
                grouped_position(start.saturating_add(1)),
                grouped_position(end),
                grouped_position(end - start)
            ),
            egui::pos2(span.left() + 4.0, genomic.top() + 6.0),
        );
    }
}
