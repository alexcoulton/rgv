//! Read-panel notices painted above the GPU reads: when reads could not be loaded (or cannot be
//! shown) the panel gets an opaque banner with a short message elided to fit, the full
//! explanation on hover and, for a failure, Retry. Stale reads under a failure are dimmed rather
//! than printed over.

use crate::Viewer;
use crate::ui::frame::ShellFrame;
use crate::workspace::panels::{ReadPanelNotice, ReadPanelNoticeKind};

/// Widest a banner grows; a wider panel centres it.
const BANNER_MAX_WIDTH: f32 = 900.0;
const BANNER_HEIGHT: f32 = 30.0;
/// Space kept between the banner and the edges of the panel's rows.
const BANNER_MARGIN: f32 = 8.0;
/// Narrowest banner worth drawing: the icon, a few letters and Retry.
const BANNER_MIN_WIDTH: f32 = 96.0;

/// Where the banner of a read panel goes in `rows`, the visible part of the panel below its
/// header: centred, inset by a margin, at most [`BANNER_MAX_WIDTH`] wide, at the top. `None`
/// when the panel is too small to hold one.
pub(crate) fn read_notice_banner_rect(rows: egui::Rect) -> Option<egui::Rect> {
    let width = (rows.width() - 2.0 * BANNER_MARGIN).min(BANNER_MAX_WIDTH);
    if width < BANNER_MIN_WIDTH || rows.height() < BANNER_HEIGHT + BANNER_MARGIN {
        return None;
    }
    Some(egui::Rect::from_min_size(
        egui::pos2(rows.center().x - width / 2.0, rows.top() + BANNER_MARGIN),
        egui::vec2(width, BANNER_HEIGHT),
    ))
}

/// The banner's hover text: the summary, the full explanation, and where else it is kept.
pub(crate) fn read_notice_tooltip(notice: &ReadPanelNotice) -> String {
    let mut text = notice.summary.clone();
    if let Some(detail) = notice
        .detail
        .as_deref()
        .filter(|detail| *detail != notice.summary)
    {
        text.push_str("\n\n");
        text.push_str(detail);
    }
    if matches!(notice.kind, ReadPanelNoticeKind::Failure { .. }) {
        text.push_str(
            "\n\nThe error is also in the error log (the error count in the status bar).",
        );
    }
    text
}

/// Fill, border and text colours of a banner. The fill is opaque: nothing drawn below shows
/// through the text.
fn banner_colors(kind: ReadPanelNoticeKind) -> (egui::Color32, egui::Color32, egui::Color32) {
    let adapt = crate::theme::adapt;
    match kind {
        ReadPanelNoticeKind::Failure { .. } => (
            adapt(egui::Color32::from_rgb(253, 236, 234)),
            adapt(egui::Color32::from_rgb(214, 130, 120)),
            adapt(egui::Color32::from_rgb(120, 28, 20)),
        ),
        ReadPanelNoticeKind::Unavailable | ReadPanelNoticeKind::Status => (
            adapt(egui::Color32::from_rgb(241, 243, 247)),
            adapt(egui::Color32::from_rgb(160, 168, 182)),
            adapt(egui::Color32::from_rgb(60, 66, 78)),
        ),
    }
}

/// A way out of a notice, offered as a button on its banner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ReadNoticeAction {
    /// Ask for the view's reads again.
    Retry,
    /// Raise the cache budget to this many MiB, which the refused reads fit in.
    RaiseCache(usize),
    /// Narrow the view about its centre to this share of its width, which should fit.
    ZoomToFit(f64),
    /// Set the track to Downsampled: a sample of the reads instead of every one.
    Downsample,
    /// Set the track to Complete: every read.
    ShowEveryRead,
    /// Stay Downsampled, drawing up to this many reads in each window.
    ReadsPerWindow(u32),
}

impl ReadNoticeAction {
    fn label(self) -> String {
        match self {
            Self::Retry => "Retry".to_owned(),
            Self::RaiseCache(mib) => format!("Raise cache to {mib} MiB"),
            Self::ZoomToFit(_) => "Zoom in".to_owned(),
            Self::Downsample => "Downsample".to_owned(),
            Self::ShowEveryRead => "Complete".to_owned(),
            Self::ReadsPerWindow(reads) => format!("{reads} reads per window"),
        }
    }

    fn hover(self) -> &'static str {
        match self {
            Self::Retry => "Load the reads of this view again",
            Self::RaiseCache(_) => {
                "Lets RGV hold more reads in memory, here and everywhere. The setting is the \
                 cache budget in Settings."
            }
            Self::ZoomToFit(_) => {
                "Narrows the view about its centre, to at most half its width, so it holds \
                 fewer reads. If there are still too many, the button is offered again."
            }
            Self::Downsample => {
                "Sets this track's read display to Downsampled: a stable subset of reads in \
                 deep places, with coverage still counting every read."
            }
            Self::ShowEveryRead => "Sets this track's read display to Complete: every read.",
            Self::ReadsPerWindow(_) => {
                "Keeps the track Downsampled, drawing up to this many reads in each window."
            }
        }
    }
}

/// The ways out a notice offers, most direct first. `sampled`: whether the track already
/// shows a sample of its reads; showing one is offered only where it does not. `view_bases`:
/// the width of the view; zooming in is offered only where it would load fewer reads.
pub(crate) fn read_notice_actions(
    notice: &ReadPanelNotice,
    cache_budget_mib: usize,
    sampled: bool,
    view_bases: u64,
) -> Vec<ReadNoticeAction> {
    let mut actions = Vec::new();
    if matches!(notice.kind, ReadPanelNoticeKind::Failure { retry: true }) {
        actions.push(ReadNoticeAction::Retry);
    }
    if let Some(refusal) = notice.refusal {
        // What a refusal says the reads need is only where the build gave up, so each way
        // out goes at least a fixed step: half the width, or twice the budget.
        //
        // More reads than the track shows in full are counted over the view, so a narrower
        // view has fewer. Reads that do not fit the cache are those of the loaded stretch,
        // which is whole tiles: inside one tile, zooming in loads the same reads and would
        // be refused again.
        let zoom_helps = match refusal {
            crate::workspace::panels::ReadsRefusal::Count { .. } => true,
            crate::workspace::panels::ReadsRefusal::Memory { .. } => {
                view_bases > rgv_session::alignment::track::DESKTOP_ALIGNMENT_SCENE_TILE_BASES
            }
        };
        if zoom_helps {
            actions.push(ReadNoticeAction::ZoomToFit(
                refusal.fitting_fraction().min(0.5),
            ));
        }
        match refusal {
            crate::workspace::panels::ReadsRefusal::Memory { .. } => {
                let doubled = cache_budget_mib.saturating_mul(2);
                if let Some(budget) = refusal
                    .fitting_budget_mib()
                    .map(|budget| budget.max(doubled).min(rgv_core::MAXIMUM_CACHE_BUDGET_MIB))
                    .filter(|budget| *budget > cache_budget_mib)
                {
                    actions.push(ReadNoticeAction::RaiseCache(budget));
                }
                // With every read shown, the reads held in full are what will not fit: a
                // sample holds far less. A view already sampled has nothing more to give
                // that way.
                if !sampled {
                    actions.push(ReadNoticeAction::Downsample);
                }
            }
            crate::workspace::panels::ReadsRefusal::Count { .. } => {
                actions.push(ReadNoticeAction::Downsample);
            }
        }
    }
    actions
}

/// Lays out one banner filling `ui`'s width: an icon, the summary elided to the room left, and
/// Retry when the notice offers it. Returns whether Retry was clicked.
#[cfg(test)]
pub(crate) fn show_read_notice_banner(ui: &mut egui::Ui, notice: &ReadPanelNotice) -> bool {
    let actions = read_notice_actions(notice, usize::MAX, true, u64::MAX);
    show_read_notice_banner_with(ui, notice, &actions) == Some(ReadNoticeAction::Retry)
}

/// The banner with `actions` as buttons at its right. Returns the one clicked.
pub(crate) fn show_read_notice_banner_with(
    ui: &mut egui::Ui,
    notice: &ReadPanelNotice,
    actions: &[ReadNoticeAction],
) -> Option<ReadNoticeAction> {
    let (fill, border, text) = banner_colors(notice.kind);
    let tooltip = read_notice_tooltip(notice);
    let mut clicked = None;
    let width = ui.available_width();
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width((width - 18.0).max(0.0));
            ui.horizontal_centered(|ui| {
                let icon = if matches!(notice.kind, ReadPanelNoticeKind::Failure { .. }) {
                    "⚠"
                } else {
                    "ℹ"
                };
                ui.label(egui::RichText::new(icon).color(text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Laid out from the right, so the first offered ends up leftmost.
                    for action in actions.iter().rev() {
                        if ui
                            .small_button(action.label())
                            .on_hover_text(action.hover())
                            .clicked()
                        {
                            clicked = Some(*action);
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&notice.summary).color(text))
                                .truncate()
                                .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(&tooltip);
                    });
                });
            });
        })
        .response
        .on_hover_text(&tooltip);
    clicked
}

impl Viewer {
    /// Whether `track_id` is set to show a sample of its reads.
    pub(crate) fn track_shows_a_sample(&self, track_id: rgv_core::TrackId) -> bool {
        self.session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == track_id)
            .is_some_and(|track| {
                matches!(
                    track.config.filters.read_sampling,
                    rgv_core::AlignmentReadSampling::Downsampled { .. }
                )
            })
    }

    /// Paints the banner of every read panel whose notice is one, dimming the stale reads under
    /// a failure. A click on Retry asks for that panel's view again (applied after the frame).
    pub(super) fn paint_read_notice_banners(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        genomic: egui::Rect,
    ) {
        for panel in self.session.panels.iter() {
            let Some(cache) = panel.scroll_display_cache.as_ref() else {
                continue;
            };
            let column = self.panel_rect(panel.id);
            // On the whole-genome axis there are no reads to draw: in their place is a
            // button into the chromosome at the middle of the view, at the same place.
            let into_chromosome = self
                .panel_genome_projection(panel.id)
                .and_then(|projection| {
                    let view = panel.viewport.interval();
                    crate::workspace::whole_genome::chromosome_view_of(
                        &projection,
                        view.start(),
                        view.end(),
                    )
                });
            for read_panel in &cache.read_panels {
                if let Some((contig, start, end)) = &into_chromosome {
                    let rows = egui::Rect::from_min_max(
                        egui::pos2(
                            column.left(),
                            read_panel.content_top.max(read_panel.clip_top),
                        ),
                        egui::pos2(column.right(), read_panel.clip_bottom),
                    )
                    .intersect(genomic);
                    let Some(banner) = read_notice_banner_rect(rows) else {
                        continue;
                    };
                    let clicked = egui::Area::new(egui::Id::new((
                        "genome-axis-into-chromosome",
                        panel.id.get(),
                        read_panel.track_id.get(),
                    )))
                    .order(egui::Order::Foreground)
                    .fixed_pos(banner.min)
                    .constrain(false)
                    .show(ui.ctx(), |ui| {
                        ui.set_max_width(banner.width());
                        ui.horizontal(|ui| {
                            ui.label("Reads are shown inside a chromosome.");
                            ui.button(format!("Go into {contig} here"))
                                .on_hover_text(format!(
                                    "Opens {contig}:{}-{} with its reads and coverage. Choose \
                                     All in the chromosome list to come back.",
                                    start + 1,
                                    end
                                ))
                                .clicked()
                        })
                        .inner
                    })
                    .inner;
                    if clicked {
                        st.genome_enter_chromosome = Some(panel.id);
                    }
                    continue;
                }
                if let Some((stage, fraction)) = read_panel.load_progress {
                    paint_load_progress(
                        ui,
                        egui::Rect::from_min_max(
                            egui::pos2(
                                column.left(),
                                read_panel.content_top.max(read_panel.clip_top),
                            ),
                            egui::pos2(column.right(), read_panel.clip_bottom),
                        )
                        .intersect(genomic),
                        stage,
                        fraction,
                    );
                }
                let Some(notice) = read_panel
                    .notice
                    .as_ref()
                    .filter(|notice| notice.is_banner())
                else {
                    continue;
                };
                let rows = egui::Rect::from_min_max(
                    egui::pos2(
                        column.left(),
                        read_panel.content_top.max(read_panel.clip_top),
                    ),
                    egui::pos2(column.right(), read_panel.clip_bottom),
                )
                .intersect(genomic);
                if !rows.is_positive() {
                    continue;
                }
                // Reads drawn before the failure are not this view's: dim them.
                if read_panel.density_camera
                    && matches!(notice.kind, ReadPanelNoticeKind::Failure { .. })
                {
                    ui.painter().with_clip_rect(rows).rect_filled(
                        rows,
                        0.0,
                        crate::theme::adapt(egui::Color32::from_rgba_unmultiplied(
                            255, 255, 255, 190,
                        )),
                    );
                }
                let Some(banner) = read_notice_banner_rect(rows) else {
                    continue;
                };
                let actions = read_notice_actions(
                    notice,
                    self.session.settings.cache_budget_mib,
                    self.track_shows_a_sample(read_panel.track_id),
                    panel.viewport.interval().len(),
                );
                let clicked = egui::Area::new(egui::Id::new((
                    "read-notice-banner",
                    panel.id.get(),
                    read_panel.track_id.get(),
                )))
                .order(egui::Order::Foreground)
                .fixed_pos(banner.min)
                .constrain(false)
                .show(ui.ctx(), |ui| {
                    ui.set_width(banner.width());
                    ui.set_max_width(banner.width());
                    show_read_notice_banner_with(ui, notice, &actions)
                })
                .inner;
                match clicked {
                    Some(ReadNoticeAction::Retry) => {
                        st.read_notice_retry = Some((panel.id, read_panel.track_id));
                    }
                    Some(action) => {
                        st.read_notice_action = Some((panel.id, read_panel.track_id, action));
                    }
                    None => {}
                }
            }
        }
    }
}

/// How tall the progress bar across the top of a read panel is.
const LOAD_PROGRESS_HEIGHT: f32 = 3.0;

/// Where the progress bar of a read panel sits and how much of it is filled: a strip across
/// the top of the panel's rows, filled from the left. `None` when the panel has no room.
pub(crate) fn load_progress_rects(
    rows: egui::Rect,
    fraction: f32,
) -> Option<(egui::Rect, egui::Rect)> {
    if !rows.is_positive() || rows.height() < LOAD_PROGRESS_HEIGHT * 2.0 {
        return None;
    }
    let track = egui::Rect::from_min_size(rows.min, egui::vec2(rows.width(), LOAD_PROGRESS_HEIGHT));
    let filled = egui::Rect::from_min_size(
        rows.min,
        egui::vec2(
            rows.width() * fraction.clamp(0.0, 1.0),
            LOAD_PROGRESS_HEIGHT,
        ),
    );
    Some((track, filled))
}

/// Paints a file's load progress across the top of its read panel, with the stage and the
/// percentage beside it. It says how much is done, not how long is left.
fn paint_load_progress(ui: &egui::Ui, rows: egui::Rect, stage: &str, fraction: f32) {
    let Some((track, filled)) = load_progress_rects(rows, fraction) else {
        return;
    };
    let painter = ui.painter().with_clip_rect(rows);
    let visuals = ui.visuals();
    painter.rect_filled(track, 0.0, visuals.widgets.noninteractive.bg_stroke.color);
    painter.rect_filled(filled, 0.0, visuals.hyperlink_color);
    let text = format!(
        "{stage} {}%",
        (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
    );
    let font = egui::FontId::proportional(11.0);
    let galley = painter.layout_no_wrap(text, font, visuals.weak_text_color());
    let position = egui::pos2(track.right() - galley.size().x - 6.0, track.bottom() + 2.0);
    if position.y + galley.size().y <= rows.bottom() {
        painter.rect_filled(
            egui::Rect::from_min_size(position, galley.size()).expand(2.0),
            2.0,
            visuals.extreme_bg_color.gamma_multiply(0.85),
        );
        painter.galley(position, galley, visuals.weak_text_color());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_load_progress_bar_fills_from_the_left_and_needs_room() {
        let rows = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(400.0, 80.0));
        let (track, filled) = super::load_progress_rects(rows, 0.25).unwrap();
        assert_eq!(track.min, rows.min);
        assert_eq!(track.width(), 400.0);
        assert_eq!(filled.min, rows.min);
        assert_eq!(filled.width(), 100.0);
        assert_eq!(filled.height(), track.height());
        // Out-of-range fractions cannot overrun or underrun the track.
        assert_eq!(
            super::load_progress_rects(rows, 1.7).unwrap().1.width(),
            400.0
        );
        assert_eq!(
            super::load_progress_rects(rows, -0.3).unwrap().1.width(),
            0.0
        );
        // A panel squeezed almost shut shows no bar.
        let squeezed = egui::Rect::from_min_size(rows.min, egui::vec2(400.0, 4.0));
        assert!(super::load_progress_rects(squeezed, 0.5).is_none());
    }

    use super::*;

    fn failure() -> ReadPanelNotice {
        ReadPanelNotice {
            kind: ReadPanelNoticeKind::Failure { retry: true },
            summary: "Couldn't load reads here".to_owned(),
            detail: Some(
                "alignment source work failed: alignment source backend failed: record 1 \
                 repeats an existing physical source position"
                    .to_owned(),
            ),
            refusal: None,
        }
    }

    #[test]
    fn a_banner_is_centred_inset_and_bounded_by_its_panel() {
        let wide = egui::Rect::from_min_size(egui::pos2(100.0, 200.0), egui::vec2(1_600.0, 400.0));
        let close = |left: f32, right: f32| (left - right).abs() < 1e-3;
        let banner = read_notice_banner_rect(wide).unwrap();
        assert!(close(banner.width(), BANNER_MAX_WIDTH));
        assert!(close(banner.center().x, wide.center().x));
        assert!(close(banner.top(), wide.top() + BANNER_MARGIN));
        assert!(wide.contains_rect(banner));

        // A narrow panel keeps the margins: the banner never runs past its edges.
        let narrow = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(300.0, 60.0));
        let banner = read_notice_banner_rect(narrow).unwrap();
        assert!(close(banner.left(), BANNER_MARGIN));
        assert!(close(banner.right(), 300.0 - BANNER_MARGIN));
        assert!(narrow.contains_rect(banner));

        // Too small to hold a banner at all.
        assert!(
            read_notice_banner_rect(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(100.0, 400.0)
            ))
            .is_none()
        );
        assert!(
            read_notice_banner_rect(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 20.0)
            ))
            .is_none()
        );
    }

    #[test]
    fn a_failure_banner_is_short_and_keeps_the_error_chain_on_hover() {
        let notice = failure();
        let tooltip = read_notice_tooltip(&notice);
        assert!(tooltip.starts_with("Couldn't load reads here\n\n"));
        assert!(tooltip.contains("record 1 repeats an existing physical source position"));
        assert!(tooltip.contains("error log"));

        // Unavailable notices say why directly and do not repeat it.
        let unavailable = ReadPanelNotice {
            kind: ReadPanelNoticeKind::Unavailable,
            summary: "chrM is not available in this alignment".to_owned(),
            detail: Some("chrM is not available in this alignment".to_owned()),
            refusal: None,
        };
        assert_eq!(
            read_notice_tooltip(&unavailable),
            "chrM is not available in this alignment"
        );
    }

    #[test]
    fn a_failure_banner_is_opaque_elided_and_offers_retry() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut banner_width = 0.0;
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(egui::vec2(220.0, BANNER_HEIGHT), |ui| {
                ui.set_max_width(220.0);
                let mut notice = failure();
                // Longer than the banner: the text is elided, not drawn past its edge.
                notice.summary = notice.detail.clone().unwrap();
                let response = ui.scope(|ui| show_read_notice_banner(ui, &notice));
                banner_width = response.response.rect.width();
                assert!(!response.inner);
            });
        });
        assert!(banner_width <= 220.0 + 0.5, "{banner_width}");
        let (fill, _, _) = banner_colors(ReadPanelNoticeKind::Failure { retry: true });
        assert_eq!(fill.a(), 255, "the banner background must be opaque");

        let update = output.platform_output.accesskit_update.unwrap();
        assert!(update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Button && node.label() == Some("Retry")
        }));
        // The full chain is never laid out unelided inside the banner.
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!texts.is_empty());
        for galley in texts {
            assert!(
                galley.size().x <= 220.0,
                "text overflows: {}",
                galley.text()
            );
        }
    }

    /// Reads that will not fit the cache offer every way out that can help: zoom in, raise the
    /// cache, and, where every read is being shown, show a sample instead.
    #[test]
    fn reads_that_do_not_fit_the_cache_offer_zoom_cache_and_a_sample() {
        let notice = ReadPanelNotice {
            kind: ReadPanelNoticeKind::Unavailable,
            summary: String::new(),
            detail: None,
            refusal: Some(crate::workspace::panels::ReadsRefusal::Memory {
                needed_mib: 410,
                limit_mib: 410,
            }),
        };
        // A view wider than one loaded tile: zooming in loads fewer reads.
        let every_read = read_notice_actions(&notice, 512, false, 100_000);
        assert!(matches!(
            every_read.as_slice(),
            [
                ReadNoticeAction::ZoomToFit(_),
                ReadNoticeAction::RaiseCache(1024),
                ReadNoticeAction::Downsample
            ]
        ));
        // A view already showing a sample has nothing more to give that way.
        let sampled = read_notice_actions(&notice, 512, true, 100_000);
        assert!(matches!(
            sampled.as_slice(),
            [
                ReadNoticeAction::ZoomToFit(_),
                ReadNoticeAction::RaiseCache(1024)
            ]
        ));
        // Inside one tile the same reads load however narrow the view, so zooming in is not
        // offered: it would only be refused again.
        let narrow = read_notice_actions(&notice, 512, false, 5_000);
        assert!(matches!(
            narrow.as_slice(),
            [
                ReadNoticeAction::RaiseCache(1024),
                ReadNoticeAction::Downsample
            ]
        ));
        // More reads than the track shows in full: counted over the view, so zoom helps.
        let counted = ReadPanelNotice {
            refusal: Some(crate::workspace::panels::ReadsRefusal::Count {
                eligible: 998_590,
                limit: 50_000,
            }),
            ..notice
        };
        assert!(matches!(
            read_notice_actions(&counted, 512, false, 5_000).as_slice(),
            [ReadNoticeAction::ZoomToFit(_), ReadNoticeAction::Downsample]
        ));
    }
}
