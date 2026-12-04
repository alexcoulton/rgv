//! Where a downsampled view left reads out: a thin strip just above the read rows, in the
//! band under the panel's header, marked over every sampling window in which fewer reads are
//! drawn than were there. It sits above the rows, never on them: the first row is data. Hovering a
//! mark says how many. Coverage above is always counted from every read; this says where the
//! reads below are a sample of it.

use rgv_alignment_scene::SamplingShortfall;

use super::read_hover_overlay::paint_tooltip_card;
use crate::{
    Viewer,
    ui::read_hover::{TooltipCard, TooltipLine},
};

/// Height of the strip, in points.
const STRIP_HEIGHT: f32 = 3.0;
/// The gap between the strip and the first read row.
const GAP_ABOVE_ROWS: f32 = 2.0;
/// How far above the strip the pointer still counts as on it. It does not reach down into
/// the rows, where the pointer is over a read and the read's own card is shown.
const HOVER_REACH: f32 = 6.0;

/// The shortfalls a view of `start..end` shows, merged where they touch: neighbouring windows
/// are drawn as one mark, and described together.
pub(crate) fn merged_shortfalls(
    shortfalls: &[SamplingShortfall],
    start: u64,
    end: u64,
) -> Vec<SamplingShortfall> {
    let mut merged = Vec::<SamplingShortfall>::new();
    for shortfall in shortfalls
        .iter()
        .filter(|shortfall| shortfall.start < end && shortfall.end > start)
    {
        match merged.last_mut() {
            Some(last) if last.end == shortfall.start => {
                last.end = shortfall.end;
                last.drawn = last.drawn.saturating_add(shortfall.drawn);
                last.eligible = last.eligible.saturating_add(shortfall.eligible);
            }
            _ => merged.push(*shortfall),
        }
    }
    merged
}

/// What a mark says when pointed at.
pub(crate) fn shortfall_lines(shortfall: &SamplingShortfall) -> Vec<TooltipLine> {
    let line = |text: String| TooltipLine {
        text,
        monospace: false,
    };
    vec![
        line(format!(
            "Downsampled \u{b7} {} of {} reads drawn",
            grouped(u64::from(shortfall.drawn)),
            grouped(u64::from(shortfall.eligible))
        )),
        line(format!(
            "Reads starting at {}-{}",
            grouped(shortfall.start + 1),
            grouped(shortfall.end)
        )),
        line("Coverage counts every read.".to_owned()),
    ]
}

fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

impl Viewer {
    /// Paints the strip of every read panel, and the card of the mark under the pointer.
    pub(super) fn paint_sampling_marks(&self, ui: &egui::Ui, genomic: egui::Rect) {
        let pointer = ui
            .ctx()
            .input(|input| input.pointer.hover_pos())
            .filter(|pointer| genomic.contains(*pointer) && !self.dragging);
        let color = crate::theme::adapt(egui::Color32::from_rgb(214, 132, 36));
        for panel in self.session.panels.iter() {
            let Some(cache) = panel.scroll_display_cache.as_ref() else {
                continue;
            };
            let column = self.panel_rect(panel.id);
            let view = panel.viewport.interval();
            for read_panel in &cache.read_panels {
                // The rows are drawn from here down, wherever they are scrolled to.
                let rows_top = read_panel.content_top.max(read_panel.clip_top);
                let top = rows_top - GAP_ABOVE_ROWS - STRIP_HEIGHT;
                if rows_top > read_panel.clip_bottom {
                    continue;
                }
                let painter = ui.painter().with_clip_rect(column.intersect(genomic));
                for shortfall in
                    merged_shortfalls(&read_panel.sampling_shortfalls, view.start(), view.end())
                {
                    let left =
                        column.left() + panel.viewport.pixel_at_genomic(shortfall.start) as f32;
                    let right =
                        column.left() + panel.viewport.pixel_at_genomic(shortfall.end) as f32;
                    let mark = egui::Rect::from_min_max(
                        egui::pos2(left.max(column.left()), top),
                        egui::pos2(
                            right.max(left + 1.0).min(column.right()),
                            top + STRIP_HEIGHT,
                        ),
                    );
                    if !mark.is_positive() {
                        continue;
                    }
                    painter.rect_filled(mark, 0.0, color);
                    let reach = egui::Rect::from_min_max(
                        egui::pos2(mark.left(), mark.top() - HOVER_REACH),
                        egui::pos2(mark.right(), rows_top),
                    );
                    if let Some(pointer) = pointer.filter(|pointer| reach.contains(*pointer))
                        && let Some(card) = TooltipCard::new(&shortfall_lines(&shortfall))
                    {
                        paint_tooltip_card(ui.ctx(), pointer, &card, color);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortfall(start: u64, drawn: u32, eligible: u32) -> SamplingShortfall {
        SamplingShortfall {
            start,
            end: start + 50,
            drawn,
            eligible,
        }
    }

    #[test]
    fn neighbouring_windows_are_one_mark_and_their_counts_add() {
        let merged = merged_shortfalls(
            &[
                shortfall(100, 100, 300),
                shortfall(150, 100, 250),
                shortfall(400, 100, 101),
                shortfall(900, 100, 500),
            ],
            120,
            800,
        );
        assert_eq!(
            merged,
            [
                SamplingShortfall {
                    start: 100,
                    end: 200,
                    drawn: 200,
                    eligible: 550
                },
                shortfall(400, 100, 101),
            ]
        );
    }

    #[test]
    fn a_mark_says_how_many_reads_were_drawn_of_how_many() {
        let lines = shortfall_lines(&shortfall(6_537_600, 100, 30_412));
        assert_eq!(
            lines[0].text,
            "Downsampled \u{b7} 100 of 30,412 reads drawn"
        );
        assert_eq!(lines[1].text, "Reads starting at 6,537,601-6,537,650");
    }
}
