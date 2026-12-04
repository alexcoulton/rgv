//! The cursor guide: a vertical line through every lane of the panel under the pointer, with
//! the position it stands on, so what lines up across tracks can be read off. Off unless
//! **View > Guide line at the pointer** is ticked. It is drawn only; it takes no input, so
//! nothing about moving around the view changes.

use crate::Viewer;

/// Where the guide stands: across, in points, and the one-based position under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CursorGuide {
    pub(crate) x: f32,
    pub(crate) position: u64,
}

/// The guide for a pointer at `pointer_x` in a panel whose column is `left..right` and whose
/// view is `viewport`; `None` when the pointer is outside the column.
pub(crate) fn cursor_guide_at(
    pointer_x: f32,
    left: f32,
    right: f32,
    viewport: &rgv_core::Viewport,
) -> Option<CursorGuide> {
    if pointer_x < left || pointer_x >= right {
        return None;
    }
    let base = viewport
        .genomic_at_pixel(f64::from(pointer_x - left))
        .floor()
        .max(0.0) as u64;
    Some(CursorGuide {
        x: pointer_x,
        position: base.saturating_add(1),
    })
}

impl Viewer {
    /// The ruler's own hover line, carried on down through every lane of its panel, so a
    /// position picked on the ruler can be read against the reads. It needs no setting: it
    /// shows only while the pointer is on the ruler.
    fn paint_ruler_hover_line(&self, ui: &egui::Ui, genomic: egui::Rect) -> bool {
        let Some(x) = crate::ui::navigation::ruler_hover_x(ui.ctx()) else {
            return false;
        };
        let in_a_column = (0..self.session.panels.iter().count())
            .map(|index| self.panel_column_rect_at(index))
            .any(|column| x >= column.left() && x < column.right());
        if !in_a_column {
            return false;
        }
        let accent = crate::theme::adapt(egui::Color32::from_rgb(47, 95, 208));
        ui.painter().with_clip_rect(genomic).vline(
            x.round() + 0.5,
            genomic.top()..=genomic.bottom(),
            egui::Stroke::new(1.0, accent.gamma_multiply(0.85)),
        );
        true
    }

    pub(super) fn paint_cursor_guide(&self, ui: &egui::Ui, genomic: egui::Rect) {
        if self.dragging || self.paint_ruler_hover_line(ui, genomic) {
            return;
        }
        if !self.session.settings.cursor_guide {
            return;
        }
        let Some(pointer) = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|pointer| genomic.contains(*pointer))
        else {
            return;
        };
        let Some((panel, column)) = self
            .session
            .panels
            .iter()
            .enumerate()
            .map(|(index, panel)| (panel, self.panel_column_rect_at(index)))
            .find(|(_, column)| pointer.x >= column.left() && pointer.x < column.right())
        else {
            return;
        };
        let Some(guide) =
            cursor_guide_at(pointer.x, column.left(), column.right(), &panel.viewport)
        else {
            return;
        };
        let palette = ui.visuals();
        let color = palette.text_color().gamma_multiply(0.45);
        let painter = ui.painter().with_clip_rect(genomic);
        painter.vline(
            guide.x.round() + 0.5,
            genomic.top()..=genomic.bottom(),
            egui::Stroke::new(1.0, color),
        );
        // The position, at the top of the line, kept inside the panel's column.
        // On the genome axis the place is read as the chromosome position it stands for.
        let (contig_name, position) = self
            .panel_genome_projection(panel.id)
            .and_then(|projection| {
                projection
                    .locate(guide.position.saturating_sub(1))
                    .map(|(contig, within)| (contig.name.clone(), within.saturating_add(1)))
            })
            .unwrap_or_else(|| (panel.contig_name.clone(), guide.position));
        let text = format!(
            "{contig_name}:{}",
            crate::workspace::alignment_management::sashimi_presentation::grouped_position(
                position
            )
        );
        let galley = painter.layout_no_wrap(
            text,
            egui::FontId::monospace(11.0),
            palette.strong_text_color(),
        );
        let size = galley.size() + egui::vec2(8.0, 4.0);
        let left = if guide.x + 6.0 + size.x <= column.right() {
            guide.x + 6.0
        } else {
            guide.x - 6.0 - size.x
        };
        let label = egui::Rect::from_min_size(egui::pos2(left, genomic.top() + 2.0), size);
        painter.rect_filled(label, 3.0, palette.window_fill().gamma_multiply(0.92));
        painter.galley(
            label.min + egui::vec2(4.0, 2.0),
            galley,
            palette.text_color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_reads_the_one_based_position_under_the_pointer() {
        let interval = rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 1_000, 2_000)
            .expect("interval");
        let viewport = rgv_core::Viewport::new(interval, 1_000.0).expect("viewport");
        // A panel from x 200 to 1200, one base to the point: 250 is base 1050, shown as 1,051.
        assert_eq!(
            cursor_guide_at(250.0, 200.0, 1_200.0, &viewport),
            Some(CursorGuide {
                x: 250.0,
                position: 1_051
            })
        );
        // Outside the panel's column there is no guide.
        assert_eq!(cursor_guide_at(199.0, 200.0, 1_200.0, &viewport), None);
        assert_eq!(cursor_guide_at(1_200.0, 200.0, 1_200.0, &viewport), None);
    }
}
