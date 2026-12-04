//! Where a downsampled view left reads out: a thin strip just above the read rows, in the
//! band under the panel's header, marked over every sampling window in which fewer reads are
//! drawn than were there. It sits above the rows, never on them: the first row is data. Hovering a
//! mark says how many. Coverage above is always counted from every read; this says where the
//! reads below are a sample of it.

use rgv_alignment_scene::SamplingShortfall;

use super::{
    read_hover_overlay::paint_tooltip_card, read_notices::ReadNoticeAction, state::ShellFrame,
};
use crate::{
    Viewer,
    ui::read_hover::{TooltipCard, TooltipLine},
};

/// The denser and sparser samples the strip's menu offers, in reads per window.
const READS_PER_WINDOW_CHOICES: [u32; 5] = [50, 100, 200, 500, 1_000];

/// What the strip's menu says about setting the track to Complete: `Ok` when the loaded
/// stretch has few enough reads for the track to show every one, and otherwise why not.
pub(crate) fn complete_choice(loaded_reads: Option<usize>, limit: usize) -> Result<(), String> {
    match loaded_reads {
        Some(reads) if reads > limit => Err(format!(
            "{} reads are loaded here. Complete shows every read up to {} (the track's \
             complete-read limit, in its settings).",
            grouped(reads as u64),
            grouped(limit as u64)
        )),
        _ => Ok(()),
    }
}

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
        line("Click for options.".to_owned()),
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
    pub(super) fn paint_sampling_marks(
        &self,
        ui: &egui::Ui,
        st: &mut ShellFrame,
        genomic: egui::Rect,
    ) {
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
                    // A click on the mark opens what can be done about it.
                    let response = ui.interact(
                        reach.intersect(genomic),
                        egui::Id::new((
                            "sampling-mark",
                            panel.id.get(),
                            read_panel.track_id.get(),
                            shortfall.start,
                        )),
                        egui::Sense::click(),
                    );
                    let menu_open = egui::Popup::is_id_open(
                        ui.ctx(),
                        egui::Popup::default_response_id(&response),
                    );
                    egui::Popup::menu(&response).show(|ui| {
                        if let Some(action) = self.sampling_menu(
                            ui,
                            st,
                            read_panel.track_id,
                            read_panel.sampled_from_reads,
                        ) {
                            st.read_notice_action = Some((panel.id, read_panel.track_id, action));
                            ui.close();
                        }
                    });
                    if !menu_open
                        && let Some(pointer) = pointer.filter(|pointer| reach.contains(*pointer))
                        && let Some(card) = TooltipCard::new(&shortfall_lines(&shortfall))
                    {
                        paint_tooltip_card(ui.ctx(), pointer, &card, color);
                    }
                }
            }
        }
    }
}

impl Viewer {
    /// The strip's menu: how many reads each window draws, every read where that is possible,
    /// and the way to the track's settings. Returns the choice made.
    fn sampling_menu(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        track_id: rgv_core::TrackId,
        loaded_reads: Option<usize>,
    ) -> Option<ReadNoticeAction> {
        let track = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == track_id)?;
        let (window_bases, maximum_reads) = match track.config.filters.read_sampling {
            rgv_core::AlignmentReadSampling::Downsampled {
                window_bases,
                maximum_reads,
            } => (window_bases, maximum_reads),
            rgv_core::AlignmentReadSampling::Complete => return None,
        };
        let mut chosen = None;
        ui.label(egui::RichText::new("Downsampled").strong());
        ui.small(format!("Reads drawn per {window_bases} bp"));
        for reads in READS_PER_WINDOW_CHOICES {
            if ui
                .radio(reads == maximum_reads, grouped(u64::from(reads)))
                .clicked()
                && reads != maximum_reads
            {
                chosen = Some(ReadNoticeAction::ReadsPerWindow(reads));
            }
        }
        if !READS_PER_WINDOW_CHOICES.contains(&maximum_reads) {
            // A number set in the settings, which is none of the choices above.
            let _ = ui.radio(true, grouped(u64::from(maximum_reads)));
        }
        ui.separator();
        match complete_choice(loaded_reads, track.config.maximum_alignments.max(1)) {
            Ok(()) => {
                if ui
                    .button("Complete: show every read")
                    .on_hover_text("Sets this track's read display to Complete.")
                    .clicked()
                {
                    chosen = Some(ReadNoticeAction::ShowEveryRead);
                }
            }
            Err(reason) => {
                ui.add_enabled(false, egui::Button::new("Complete: show every read"))
                    .on_disabled_hover_text(&reason);
                ui.small(reason);
            }
        }
        ui.separator();
        if ui.button("Read display settings").clicked() {
            st.tracks.track_settings_panel =
                Some(crate::ui::tracks::TrackFrameKey::Alignment(track_id));
            ui.close();
        }
        chosen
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
    fn complete_is_offered_only_where_the_loaded_reads_are_within_the_limit() {
        assert_eq!(complete_choice(Some(40_000), 50_000), Ok(()));
        assert_eq!(complete_choice(None, 50_000), Ok(()));
        let reason = complete_choice(Some(995_176), 50_000).unwrap_err();
        assert!(reason.starts_with("995,176 reads are loaded here."));
        assert!(reason.contains("up to 50,000"));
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
