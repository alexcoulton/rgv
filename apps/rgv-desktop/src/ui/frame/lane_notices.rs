//! What an annotation file holds, said where the question arises.
//!
//! A feature lane with nothing in view looks the same whether the file has nothing nearby,
//! nothing on this contig, or nothing at all. Where the file is held in memory the lane says
//! which, over its own space, and offers the way to its nearest features. The same facts in
//! full are the "About this file" section of the track's Display tab.

use std::collections::BTreeMap;
use std::sync::Arc;

use rgv_core::{PanelId, TrackId, TrackKind};
use rgv_engine::{TrackSnapshotData, TrackSummary};

use super::state::ShellFrame;
use crate::Viewer;
use crate::splicing::scene::{grouped, length_text};
use crate::ui::TrackFrameKey;

/// What is known of one annotation track's file.
#[derive(Clone, Debug)]
pub(crate) struct TrackAbout {
    pub(crate) summary: Arc<TrackSummary>,
    /// Lines that could not be read, and the first of them with its error.
    pub(crate) skipped_lines: usize,
    pub(crate) first_skipped: Option<(usize, String)>,
    /// The file's contigs the genome on screen has no sequence for, under any spelling.
    /// Empty when no genome is known to compare with.
    pub(crate) unknown_contigs: Vec<String>,
}

impl TrackAbout {
    /// The file's contig that `contig` is, under whichever spelling the file uses.
    pub(crate) fn contig(&self, contig: &str) -> Option<&rgv_engine::TrackContigSummary> {
        let spellings = rgv_core::contig_spellings(contig);
        self.summary
            .contigs
            .iter()
            .find(|held| spellings.contains(&held.name))
    }
}

/// Where a click on a contig's row or a "first feature" button goes: the start of what the
/// file holds there, with a little before it.
pub(crate) fn first_feature_locus(contig: &rgv_engine::TrackContigSummary) -> Option<String> {
    let (start, end) = contig.span?;
    let window = (end - start).clamp(200, 20_000);
    Some(crate::workspace::locus_names::flanked_locus(
        &contig.name,
        start,
        start + window,
        window / 10,
    ))
}

/// What the lane of a file that could not be opened says. The engine's message begins with
/// the track's name and the kind of error, which the lane has no need to repeat.
pub(crate) fn failure_notice(track_name: &str, message: &str) -> LaneNotice {
    let reason = message
        .strip_prefix(track_name)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(message);
    let reason = reason
        .strip_prefix("track resource limit: ")
        .unwrap_or(reason);
    LaneNotice {
        failure: true,
        text: format!("This file was not loaded: {reason}."),
        links: Vec::new(),
    }
}

/// Up to three of `names`, then how many more there are.
fn some_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, two, three] => format!("{one}, {two} and {three}"),
        [one, two, rest @ ..] => format!("{one}, {two} and {} others", rest.len()),
    }
}

/// What an empty lane says, and the loci it offers to go to with what each is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaneNotice {
    /// The file could not be opened: said plainly, in the colour of an error.
    pub(crate) failure: bool,
    pub(crate) text: String,
    pub(crate) links: Vec<(String, String)>,
}

/// The notice for a feature lane with nothing in `view` of `contig`: `None` where the file
/// cannot say why (it is read on demand).
pub(crate) fn lane_notice(
    about: &TrackAbout,
    contig: &str,
    view: (u64, u64),
    nearest: Option<rgv_engine::NearestFeatures>,
) -> Option<LaneNotice> {
    if about.summary.records == Some(0) {
        return Some(LaneNotice {
            failure: false,
            text: match about.skipped_lines {
                0 => "No features were read from this file.".to_owned(),
                1 => {
                    "No features were read from this file: its 1 line could not be read.".to_owned()
                }
                skipped => format!(
                    "No features were read from this file: {} lines could not be read.",
                    grouped(skipped as u64)
                ),
            },
            links: Vec::new(),
        });
    }
    let Some(held) = about.contig(contig) else {
        let names = about
            .summary
            .contigs
            .iter()
            .map(|contig| contig.name.as_str())
            .collect::<Vec<_>>();
        // A contig the genome on screen lacks cannot be gone to, and is why nothing shows.
        let known = about
            .summary
            .contigs
            .iter()
            .filter(|contig| !about.unknown_contigs.contains(&contig.name))
            .collect::<Vec<_>>();
        return Some(LaneNotice {
            failure: false,
            text: if known.is_empty() && !names.is_empty() {
                format!(
                    "This file has nothing on {contig}. Its contigs ({}) are not in this genome.",
                    some_names(&names)
                )
            } else {
                format!(
                    "This file has nothing on {contig}. It has {}.",
                    some_names(
                        &known
                            .iter()
                            .map(|contig| contig.name.as_str())
                            .collect::<Vec<_>>()
                    )
                )
            },
            links: known
                .iter()
                .filter_map(|contig| {
                    Some((
                        format!("Go to {}", contig.name),
                        first_feature_locus(contig)?,
                    ))
                })
                .take(1)
                .collect(),
        });
    };
    let nearest = nearest?;
    let link = |feature: (u64, u64), distance: u64, side: &str| {
        (
            format!("{} to the {side}", length_text(distance)),
            crate::workspace::locus_names::flanked_locus(
                &held.name,
                feature.0,
                feature.1,
                ((feature.1 - feature.0) / 2).max(500),
            ),
        )
    };
    let links = [
        nearest
            .before
            .map(|feature| link(feature, view.0.saturating_sub(feature.1), "left")),
        nearest
            .after
            .map(|feature| link(feature, feature.0.saturating_sub(view.1), "right")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    (!links.is_empty()).then(|| LaneNotice {
        failure: false,
        text: "No features in view. Nearest:".to_owned(),
        links,
    })
}

impl Viewer {
    /// What is known of each open annotation track's file, for the kinds that can say.
    pub(crate) fn track_abouts(&self) -> BTreeMap<TrackId, TrackAbout> {
        let Some(engine) = &self.session.track_engine else {
            return BTreeMap::new();
        };
        let diagnostics = engine.source_diagnostics();
        // The genome on screen: the alignments' sequences, or the reference's.
        let dictionary = self
            .primary_alignment_dictionary()
            .or(self.session.reference_dictionary.as_ref());
        engine
            .source_summaries()
            .into_iter()
            .map(|(track_id, summary)| {
                let report = diagnostics
                    .iter()
                    .find(|(id, _)| *id == track_id)
                    .map(|(_, report)| report);
                let unknown_contigs = dictionary.map_or_else(Vec::new, |dictionary| {
                    summary
                        .contigs
                        .iter()
                        .filter(|contig| {
                            rgv_core::contig_spellings(&contig.name)
                                .iter()
                                .all(|spelling| dictionary.id_by_name(spelling).is_none())
                        })
                        .map(|contig| contig.name.clone())
                        .collect()
                });
                (
                    track_id,
                    TrackAbout {
                        skipped_lines: report.map_or(0, |report| report.malformed_lines),
                        first_skipped: report
                            .and_then(|report| report.first_malformed_line.clone()),
                        unknown_contigs,
                        summary,
                    },
                )
            })
            .collect()
    }

    /// Over each feature lane that has nothing in view: why, and the way to its nearest
    /// features.
    pub(super) fn paint_lane_notices(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        genomic: egui::Rect,
    ) {
        if st.tracks.track_abouts.is_empty() && self.track_open_failures.is_empty() {
            return;
        }
        for panel in self.session.panels.iter() {
            // A view still being read has no answer yet, and the whole-genome axis no contig.
            if panel.pending_queries.tracks || self.panel_genome_projection(panel.id).is_some() {
                continue;
            }
            let column = self.panel_rect(panel.id);
            let view = panel.viewport.interval();
            for item in &panel.pane_layout.annotation.items {
                let frame = &item.frame;
                let TrackFrameKey::Auxiliary(track_id) = frame.key else {
                    continue;
                };
                if !frame.visible || frame.collapsed {
                    continue;
                }
                let lane = egui::Rect::from_min_max(
                    egui::pos2(column.left(), item.row_rect.top()),
                    egui::pos2(column.right(), item.row_rect.bottom()),
                )
                .intersect(egui::Rect::from_min_max(
                    egui::pos2(column.left(), item.clip_rect.top()),
                    egui::pos2(column.right(), item.clip_rect.bottom()),
                ))
                .intersect(genomic);
                if lane.width() < 220.0 || lane.height() < 20.0 {
                    continue;
                }
                // A file that could not be opened says so, whatever kind of track it is.
                if let Some(message) = self.track_open_failures.get(&track_id) {
                    show_lane_notice(
                        ui,
                        lane,
                        panel.id,
                        track_id,
                        &failure_notice(&frame.name, message),
                    );
                    continue;
                }
                if !matches!(frame.kind, TrackKind::Feature | TrackKind::GeneModel) {
                    continue;
                }
                let Some(about) = st.tracks.track_abouts.get(&track_id) else {
                    continue;
                };
                let Some(snapshot) = panel
                    .track_snapshots
                    .iter()
                    .find(|snapshot| snapshot.id == track_id)
                else {
                    continue;
                };
                if !matches!(&snapshot.data, TrackSnapshotData::Features(found) if found.is_empty())
                {
                    continue;
                }
                let Some(notice) = lane_notice(
                    about,
                    &panel.contig_name,
                    (view.start(), view.end()),
                    snapshot.nearest,
                ) else {
                    continue;
                };
                if let Some(locus) = show_lane_notice(ui, lane, panel.id, track_id, &notice) {
                    st.lane_goto = Some((panel.id, locus));
                }
            }
        }
    }
}

/// Draws `notice` at the top left of `lane`, in one line cut to the lane's width. Returns the
/// locus of the link clicked, if one was.
fn show_lane_notice(
    ui: &egui::Ui,
    lane: egui::Rect,
    panel_id: PanelId,
    track_id: TrackId,
    notice: &LaneNotice,
) -> Option<String> {
    egui::Area::new(egui::Id::new((
        "lane-notice",
        panel_id.get(),
        track_id.get(),
    )))
    .order(egui::Order::Foreground)
    .fixed_pos(lane.min + egui::vec2(10.0, 2.0))
    .constrain(false)
    .show(ui.ctx(), |ui| {
        ui.set_clip_rect(lane);
        ui.set_max_width(lane.width() - 20.0);
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if notice.failure {
                ui.label(egui::RichText::new(&notice.text).color(ui.visuals().error_fg_color));
            } else {
                ui.label(egui::RichText::new(&notice.text).small().weak());
            }
            for (name, locus) in &notice.links {
                if ui
                    .link(egui::RichText::new(name).small())
                    .on_hover_text(format!("Go to {locus}"))
                    .clicked()
                {
                    go = Some(locus.clone());
                }
            }
        });
        go
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_engine::{NearestFeatures, TrackContigSummary};

    fn about(contigs: &[(&str, usize, (u64, u64))], skipped: usize) -> TrackAbout {
        let contigs = contigs
            .iter()
            .map(|(name, records, span)| TrackContigSummary {
                name: (*name).to_owned(),
                records: Some(*records),
                span: (*records > 0).then_some(*span),
            })
            .collect::<Vec<_>>();
        TrackAbout {
            summary: Arc::new(TrackSummary {
                records: Some(contigs.iter().filter_map(|contig| contig.records).sum()),
                contigs,
            }),
            skipped_lines: skipped,
            first_skipped: None,
            unknown_contigs: Vec::new(),
        }
    }

    #[test]
    fn a_file_that_was_not_loaded_says_why_without_repeating_its_name() {
        let notice = failure_notice(
            "big.bed",
            "big.bed: track resource limit: it has more than 2,000,000 features",
        );
        assert!(notice.failure);
        assert_eq!(
            notice.text,
            "This file was not loaded: it has more than 2,000,000 features."
        );
        // A message of another shape is given whole.
        assert_eq!(
            failure_notice("big.bed", "no such file").text,
            "This file was not loaded: no such file."
        );
    }

    #[test]
    fn an_empty_lane_says_where_the_nearest_features_are() {
        let about = about(&[("chr5", 3, (1_000, 900_000))], 0);
        let notice = lane_notice(
            &about,
            "chr5",
            (500_000, 501_000),
            Some(NearestFeatures {
                before: Some((1_000, 2_000)),
                after: Some((899_000, 900_000)),
            }),
        )
        .unwrap();
        assert_eq!(notice.text, "No features in view. Nearest:");
        assert_eq!(
            notice.links,
            vec![
                (
                    "498.0 kb to the left".to_owned(),
                    "chr5:501-2500".to_owned()
                ),
                (
                    "398.0 kb to the right".to_owned(),
                    "chr5:898501-900500".to_owned()
                ),
            ]
        );
        // With features on the contig but none known either side, it says nothing.
        assert_eq!(lane_notice(&about, "chr5", (0, 10), None), None);
    }

    #[test]
    fn an_empty_lane_says_when_the_file_has_nothing_on_the_contig_or_at_all() {
        // The file spells the contig its own way: `5` is `chr5`.
        let numbered = about(&[("5", 2, (100, 400))], 0);
        assert!(numbered.contig("chr5").is_some());
        let elsewhere = about(
            &[
                ("chr1", 2, (100, 400)),
                ("chr2", 1, (10, 20)),
                ("chr3", 1, (5, 9)),
                ("chrX", 1, (1, 2)),
            ],
            0,
        );
        let notice = lane_notice(&elsewhere, "chr5", (0, 1_000), None).unwrap();
        assert_eq!(
            notice.text,
            "This file has nothing on chr5. It has chr1, chr2 and 2 others."
        );
        assert_eq!(notice.links[0].0, "Go to chr1");
        // Contigs the genome lacks are named as the reason, and are not offered to go to.
        let mut foreign = about(&[("chrZ", 2, (100, 400)), ("chrQ", 1, (10, 20))], 0);
        foreign.unknown_contigs = vec!["chrZ".to_owned(), "chrQ".to_owned()];
        let notice = lane_notice(&foreign, "chr5", (0, 1_000), None).unwrap();
        assert_eq!(
            notice.text,
            "This file has nothing on chr5. Its contigs (chrZ and chrQ) are not in this genome."
        );
        assert!(notice.links.is_empty());
        let empty = about(&[], 14);
        let notice = lane_notice(&empty, "chr5", (0, 1_000), None).unwrap();
        assert_eq!(
            notice.text,
            "No features were read from this file: 14 lines could not be read."
        );
        assert!(notice.links.is_empty());
    }
}
