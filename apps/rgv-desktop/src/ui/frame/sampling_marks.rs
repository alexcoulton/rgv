//! Where a downsampled view left reads out: a thin strip just above the read rows, in the
//! band under the panel's header, marked over every sampling window in which fewer reads are
//! drawn than were there. It sits above the rows, never on them: the first row is data. Hovering a
//! mark says how many. Coverage above is always counted from every read; this says where the
//! reads below are a sample of it.

use rgv_alignment_scene::SamplingShortfall;

use super::{read_hover_overlay::paint_tooltip_card, state::ShellFrame};
use crate::{
    Viewer,
    inspection::document::{
        InspectorAction, InspectorActionId, InspectorDocument, InspectorField, InspectorNotice,
        InspectorSection, InspectorStat, InspectorTone, InspectorValue,
    },
    ui::read_hover::{TooltipCard, TooltipLine},
};
use rgv_core::{PanelId, TrackId};

/// A stretch of a Downsampled strip clicked for its details.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SamplingInspection {
    pub(crate) panel_id: PanelId,
    pub(crate) track_id: TrackId,
    /// The stretch clicked, as `start..end` on the panel's contig.
    pub(crate) start: u64,
    pub(crate) end: u64,
}

/// Height the strip grows to under the pointer.
const HOVERED_STRIP_HEIGHT: f32 = 6.0;
/// How long the strip takes to grow and shrink.
const HOVER_SECONDS: f32 = 0.12;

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
        line("Click for details".to_owned()),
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
                    let reach = egui::Rect::from_min_max(
                        egui::pos2(mark.left(), mark.top() - HOVER_REACH),
                        egui::pos2(mark.right(), rows_top),
                    );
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
                    let hovered = response.hovered() && !self.dragging;
                    let inspected = self.sampling_inspection.is_some_and(|inspection| {
                        inspection.panel_id == panel.id
                            && inspection.track_id == read_panel.track_id
                            && inspection.start < shortfall.end
                            && inspection.end > shortfall.start
                    });
                    // Under the pointer the strip grows upward and brightens, as other things
                    // that can be clicked do. The one whose details are shown stays grown.
                    let grown = ui.ctx().animate_bool_with_time(
                        response.id.with("hover"),
                        hovered || inspected,
                        if self.session.settings.reduced_motion {
                            0.0
                        } else {
                            HOVER_SECONDS
                        },
                    );
                    let height = egui::lerp(STRIP_HEIGHT..=HOVERED_STRIP_HEIGHT, grown);
                    let drawn = egui::Rect::from_min_max(
                        egui::pos2(mark.left(), mark.bottom() - height),
                        mark.max,
                    );
                    painter.rect_filled(drawn, 0.0, color.gamma_multiply(0.75 + 0.25 * grown));
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if response.clicked() {
                        st.sampling_inspect = Some(Some(SamplingInspection {
                            panel_id: panel.id,
                            track_id: read_panel.track_id,
                            start: shortfall.start,
                            end: shortfall.end,
                        }));
                        // Properties shows these details while nothing else is selected.
                        st.inspect.clear_selection = true;
                        st.properties_expanded = true;
                    }
                    if let Some(pointer) = pointer.filter(|_| hovered)
                        && let Some(card) = TooltipCard::new(&shortfall_lines(&shortfall))
                    {
                        paint_tooltip_card(ui.ctx(), pointer, &card, color);
                    }
                }
            }
        }
    }
}

/// What Properties shows for a clicked stretch of the strip: how many reads are drawn there
/// of how many, the rule that chose them, and the ways to change it.
///
/// `shortfalls` are the panel's current ones, so the numbers follow a change of rule.
pub(crate) fn sampling_inspector_document(
    inspection: SamplingInspection,
    track_name: &str,
    shortfalls: &[SamplingShortfall],
    sampling: rgv_core::AlignmentReadSampling,
    loaded_reads: Option<usize>,
    complete_read_limit: usize,
) -> InspectorDocument {
    let text = |id: &str, label: &str, value: String| {
        InspectorField::new(id, label, InspectorValue::Text(value))
    };
    let mut document = InspectorDocument::new(
        format!(
            "downsampled:{}:{}:{}",
            inspection.track_id.get(),
            inspection.start,
            inspection.end
        ),
        "Downsampled reads",
    );
    document.header.kind = Some("Read display".to_owned());
    document.header.subtitle = Some(track_name.to_owned());
    let (drawn, eligible) = merged_shortfalls(shortfalls, inspection.start, inspection.end)
        .iter()
        .fold((0_u64, 0_u64), |(drawn, eligible), shortfall| {
            (
                drawn + u64::from(shortfall.drawn),
                eligible + u64::from(shortfall.eligible),
            )
        });
    let mut fields = Vec::new();
    if eligible > 0 {
        document.stats = vec![
            InspectorStat::new("Drawn", grouped(drawn)),
            InspectorStat::new("Of", grouped(eligible)).with_unit("reads"),
        ];
        fields.push(text(
            "drawn",
            "Reads drawn",
            format!("{} of {}", grouped(drawn), grouped(eligible)),
        ));
    } else {
        fields.push(text(
            "drawn",
            "Reads drawn",
            "every read here, under the current rule".to_owned(),
        ));
    }
    fields.push(text(
        "where",
        "Reads starting at",
        format!(
            "{}-{}",
            grouped(inspection.start + 1),
            grouped(inspection.end)
        ),
    ));
    let rgv_core::AlignmentReadSampling::Downsampled {
        window_bases,
        maximum_reads,
    } = sampling
    else {
        fields.push(text(
            "rule",
            "Read display",
            "Complete: every read".to_owned(),
        ));
        document.sections = vec![InspectorSection::new("sampling", "Here", 0).with_fields(fields)];
        document.actions = vec![InspectorAction::new(
            InspectorActionId::OpenReadDisplaySettings,
            "Read display settings",
        )];
        return document;
    };
    fields.push(text(
        "rule",
        "Read display",
        format!(
            "Downsampled: up to {} reads per {window_bases} bp",
            grouped(u64::from(maximum_reads))
        ),
    ));
    fields.push(text("coverage", "Coverage", "counts every read".to_owned()));
    document.sections = vec![InspectorSection::new("sampling", "Here", 0).with_fields(fields)];
    document.actions = READS_PER_WINDOW_CHOICES
        .into_iter()
        .filter(|reads| *reads != maximum_reads)
        .map(|reads| {
            InspectorAction::new(
                InspectorActionId::SetReadsPerWindow(reads),
                format!("{} per {window_bases} bp", grouped(u64::from(reads))),
            )
            .with_hover_text(
                "Keeps the track Downsampled, drawing up to this many reads in each window.",
            )
        })
        .collect();
    let complete = InspectorAction::new(InspectorActionId::SetReadDisplayComplete, "Complete")
        .with_hover_text("Sets this track's read display to Complete: every read.");
    document
        .actions
        .push(match complete_choice(loaded_reads, complete_read_limit) {
            Ok(()) => complete,
            Err(reason) => {
                document.notices.push(InspectorNotice {
                    id: "complete-unavailable".to_owned(),
                    tone: InspectorTone::Informative,
                    message: format!("Complete is not offered here. {reason}"),
                });
                complete.disabled(reason)
            }
        });
    document.actions.push(InspectorAction::new(
        InspectorActionId::OpenReadDisplaySettings,
        "Read display settings",
    ));
    document
}

impl Viewer {
    /// The Properties document for the clicked stretch of a Downsampled strip, from the panel's
    /// current counts and the track's current read display.
    pub(crate) fn sampling_inspector_document(&self) -> Option<InspectorDocument> {
        let inspection = self.sampling_inspection?;
        let track = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == inspection.track_id)?;
        let read_panel = self
            .session
            .panels
            .get(inspection.panel_id)?
            .scroll_display_cache
            .as_ref()?
            .read_panels
            .iter()
            .find(|read_panel| read_panel.track_id == inspection.track_id)?;
        Some(sampling_inspector_document(
            inspection,
            &track.config.name,
            &read_panel.sampling_shortfalls,
            track.config.filters.read_sampling,
            read_panel.sampled_from_reads,
            track.config.maximum_alignments.max(1),
        ))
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
    fn properties_give_the_counts_the_rule_and_the_ways_to_change_it() {
        let inspection = SamplingInspection {
            panel_id: PanelId::new(1),
            track_id: TrackId::new(1),
            start: 100,
            end: 200,
        };
        let sampling = rgv_core::AlignmentReadSampling::Downsampled {
            window_bases: 50,
            maximum_reads: 100,
        };
        let shortfalls = [shortfall(100, 100, 300), shortfall(150, 100, 250)];
        let document = sampling_inspector_document(
            inspection,
            "sample.bam",
            &shortfalls,
            sampling,
            Some(995_176),
            50_000,
        );
        assert_eq!(document.stats[0].value, "200");
        assert_eq!(document.stats[1].value, "550");
        // Every other density, then Complete (not possible here, and saying why), then the
        // way to the settings.
        let labels = document
            .actions
            .iter()
            .map(|action| (action.label.as_str(), action.enabled))
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                ("50 per 50 bp", true),
                ("200 per 50 bp", true),
                ("500 per 50 bp", true),
                ("1,000 per 50 bp", true),
                ("Complete", false),
                ("Read display settings", true),
            ]
        );
        assert!(
            document.notices[0]
                .message
                .contains("995,176 reads are loaded here")
        );
        // Within the limit, Complete is offered and nothing is said against it.
        let small = sampling_inspector_document(
            inspection,
            "sample.bam",
            &shortfalls,
            sampling,
            Some(4_000),
            50_000,
        );
        assert!(small.actions.iter().all(|action| action.enabled));
        assert!(small.notices.is_empty());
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
