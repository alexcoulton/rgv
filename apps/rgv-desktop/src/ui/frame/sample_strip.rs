//! The sample attribute strip: a narrow band at the right of the track names where each
//! sample's attributes are drawn as coloured cells, one column to an attribute.
//!
//! A cell stands beside whatever shows a sample: a sample's row in a copy-number, mutation or
//! variant lane, or a whole track that is associated with a sample (by its sample key, by the
//! sample table's own track mapping, or by carrying the sample's name). The band is there
//! only while a sample table is loaded and something on screen has a sample in it, so a
//! workspace without sample attributes looks as it always has.
//!
//! Pointing at a cell says what it is; clicking a cell of a sample row sorts that lane's
//! samples by the attribute, and clicking again reverses the order.

use rgv_core::{SampleMetadataTable, TrackId, TrackKind};

use super::state::ShellFrame;
use crate::Viewer;
use crate::ui::{TrackFrameKey, WorkspacePaneLayout};

/// The width of one attribute's column, with its gap.
pub(crate) const STRIP_CELL_PITCH: f32 = 7.0;
/// Most attribute columns the strip shows: the table's first ones.
pub(crate) const MAX_STRIP_COLUMNS: usize = 6;
/// Space between the track names and the strip, and after it.
const STRIP_PADDING: f32 = 3.0;

/// One sample's attributes beside what shows it. `top` and `bottom` are on screen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StripRow {
    pub(crate) sample: String,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    /// The vertical extent the row may be drawn within (its pane).
    pub(crate) clip: egui::Rangef,
    /// The lane whose samples a click sorts, for a sample's own row.
    pub(crate) cohort_track: Option<TrackId>,
}

/// How wide the strip is for `columns` attribute columns; nothing for none.
pub(crate) fn strip_width(columns: usize) -> f32 {
    if columns == 0 {
        0.0
    } else {
        columns as f32 * STRIP_CELL_PITCH + STRIP_PADDING * 2.0
    }
}

/// The rows of the strip for the lanes of `layout`: `track_sample` gives the sample a whole
/// track is associated with.
pub(crate) fn strip_rows(
    table: &SampleMetadataTable,
    layout: &WorkspacePaneLayout,
    track_sample: impl Fn(TrackFrameKey) -> Option<String>,
) -> Vec<StripRow> {
    let mut rows = Vec::new();
    for item in layout
        .annotation
        .items
        .iter()
        .chain(layout.reads.items.iter())
    {
        let frame = &item.frame;
        if !frame.visible || frame.collapsed {
            continue;
        }
        let offset = item.row_rect.top() - frame.top;
        let clip = item.clip_rect.y_range();
        let cohort_track = match (frame.kind, frame.key) {
            (TrackKind::CopyNumber | TrackKind::Mutation, TrackFrameKey::Auxiliary(track_id)) => {
                Some(track_id)
            }
            _ => None,
        };
        let sample_rows = matches!(
            frame.kind,
            TrackKind::CopyNumber | TrackKind::Mutation | TrackKind::Variant
        );
        let before = rows.len();
        if sample_rows {
            rows.extend(
                frame
                    .subtracks
                    .iter()
                    .filter(|subtrack| table.row(&subtrack.label).is_some())
                    .map(|subtrack| StripRow {
                        sample: subtrack.label.clone(),
                        top: subtrack.top + offset,
                        bottom: subtrack.bottom + offset,
                        clip,
                        cohort_track,
                    }),
            );
        }
        // A lane with no sample rows of its own is one sample's track, when it has one.
        if rows.len() == before
            && let Some(sample) = track_sample(frame.key)
            && table.row(&sample).is_some()
        {
            rows.push(StripRow {
                sample,
                top: item.row_rect.top(),
                bottom: item.row_rect.bottom(),
                clip,
                cohort_track: None,
            });
        }
    }
    rows
}

/// Arranging whole tracks by a sample attribute: put them in the attribute's order, or also
/// gather the tracks that share a value into a group each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackArrangement {
    Sort,
    Group,
}

/// How two attribute values compare: as numbers when both are, else as text without regard
/// to case.
fn compare_values(left: &str, right: &str) -> std::cmp::Ordering {
    match (left.trim().parse::<f64>(), right.trim().parse::<f64>()) {
        (Ok(left), Ok(right)) => left.total_cmp(&right),
        _ => left.to_lowercase().cmp(&right.to_lowercase()),
    }
}

/// `items` with those that have a value put in the value's order among the places they
/// already hold; an item without a value (the reference lane, a track with no sample) stays
/// where it is. Items of one value keep their order.
pub(crate) fn sorted_by_attribute<T: Clone>(items: &[(T, Option<String>)]) -> Vec<T> {
    let mut valued = items
        .iter()
        .filter_map(|(item, value)| value.as_ref().map(|value| (item, value)))
        .collect::<Vec<_>>();
    valued.sort_by(|left, right| compare_values(left.1, right.1));
    let mut valued = valued.into_iter();
    items
        .iter()
        .map(|(item, value)| match value {
            Some(_) => valued.next().map_or(item, |(sorted, _)| sorted).clone(),
            None => item.clone(),
        })
        .collect()
}

/// How long a strip cell's hover ring takes to come and go.
const STRIP_HOVER_FADE_SECONDS: f32 = 0.12;

/// The strip cell under the pointer and the one it just left, as sample and column.
#[derive(Clone, Default)]
struct StripHover {
    current: Option<(String, usize)>,
    leaving: Option<(String, usize)>,
}

impl Viewer {
    /// The sample a whole track shows: its own sample key, else the sample table's mapping
    /// for its name, else its name where that is a sample's.
    pub(crate) fn track_sample(
        &self,
        table: &SampleMetadataTable,
        key: TrackFrameKey,
    ) -> Option<String> {
        let (name, sample_key) = match key {
            TrackFrameKey::Alignment(track_id) => self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == track_id)
                .map(|track| (&track.config.name, &track.config.sample_key))?,
            TrackFrameKey::Auxiliary(track_id) => self
                .session
                .tracks
                .tracks()
                .iter()
                .find(|track| track.id == track_id)
                .map(|track| (&track.name, &track.sample_key))?,
            TrackFrameKey::Reference | TrackFrameKey::Group { .. } => return None,
        };
        sample_key
            .clone()
            .or_else(|| table.sample_of_track(name).map(str::to_owned))
            .or_else(|| table.row(name).map(|row| row.sample_key.clone()))
    }

    /// The strip's rows for this frame, and how many attribute columns it shows. Empty when
    /// the strip is off, no sample table is loaded, or nothing on screen has a sample.
    pub(super) fn sample_strip_rows(&self, st: &ShellFrame) -> (Vec<StripRow>, usize) {
        if !self.session.settings.sample_strip {
            return (Vec::new(), 0);
        }
        let Some(table) = self
            .session
            .sample_metadata
            .as_ref()
            .filter(|table| !table.columns.is_empty())
        else {
            return (Vec::new(), 0);
        };
        let rows = strip_rows(table, &st.layout.pane_layout, |key| {
            self.track_sample(table, key)
        });
        let columns = if rows.is_empty() {
            0
        } else {
            table.columns.len().min(MAX_STRIP_COLUMNS)
        };
        (rows, columns)
    }

    /// Paints the strip in `band` and reports a click on a sample row's cell as the lane and
    /// attribute to sort by.
    pub(super) fn paint_sample_strip(
        &self,
        ui: &egui::Ui,
        band: egui::Rect,
        rows: &[StripRow],
        columns: usize,
        annotation_bottom: f32,
    ) -> Option<(TrackId, String)> {
        let table = self.session.sample_metadata.as_ref()?;
        if columns == 0 || band.width() <= 0.0 {
            return None;
        }
        let painter = ui.painter().with_clip_rect(band);
        // The band continues the track names' own ground: the annotation pane's above, the
        // read pane's below.
        painter.rect_filled(
            band,
            0.0,
            crate::theme::adapt(crate::ui::READ_PANE_GUTTER_COLOR),
        );
        let annotation = egui::Rect::from_min_max(
            band.min,
            egui::pos2(
                band.right(),
                annotation_bottom.clamp(band.top(), band.bottom()),
            ),
        );
        if annotation.height() > 0.0 {
            painter.rect_filled(
                annotation,
                0.0,
                crate::theme::adapt(crate::ui::ANNOTATION_PANE_GUTTER_COLOR),
            );
        }
        painter.line_segment(
            [band.right_top(), band.right_bottom()],
            egui::Stroke::new(1.0, crate::theme::adapt(egui::Color32::from_gray(175))),
        );
        let cell_rect = |row: &StripRow, column: usize| {
            let left = band.left() + STRIP_PADDING + column as f32 * STRIP_CELL_PITCH;
            egui::Rect::from_min_max(
                egui::pos2(left, row.top.max(row.clip.min)),
                egui::pos2(left + STRIP_CELL_PITCH - 1.0, row.bottom.min(row.clip.max)),
            )
        };
        for row in rows {
            let Some(values) = table.row(&row.sample).map(|found| &found.values) else {
                continue;
            };
            for column in 0..columns {
                let rect = cell_rect(row, column);
                if rect.height() <= 0.0 {
                    continue;
                }
                // Rows a point or two apart keep a hairline between them only when tall
                // enough to spare it.
                let rect = if rect.height() > 4.0 {
                    rect.shrink2(egui::vec2(0.0, 0.5))
                } else {
                    rect
                };
                if let Some([red, green, blue]) = values
                    .get(column)
                    .and_then(|value| table.attribute_color(column, value))
                {
                    painter.rect_filled(rect, 1.0, egui::Color32::from_rgb(red, green, blue));
                }
            }
        }
        let response = ui.interact(
            band,
            egui::Id::new("sample-attribute-strip"),
            egui::Sense::click(),
        );
        let hovered = response.hover_pos().and_then(|pointer| {
            rows.iter().find_map(|row| {
                (0..columns)
                    .find(|column| cell_rect(row, *column).expand(0.5).contains(pointer))
                    .map(|column| (row, column))
            })
        });
        // The hovered cell is ringed as a hovered read or variant is: the ring grows in, and
        // the one just left fades out where it was.
        let hover_key = egui::Id::new("sample-attribute-strip-hover");
        let now_hovered = hovered.map(|(row, column)| (row.sample.clone(), column));
        let (current, leaving) = ui.ctx().data_mut(|data| {
            let state = data.get_temp_mut_or_default::<StripHover>(hover_key);
            if state.current != now_hovered {
                state.leaving = state.current.take();
                state.current.clone_from(&now_hovered);
            }
            (state.current.clone(), state.leaving.clone())
        });
        let fade = if self.session.settings.reduced_motion {
            0.0
        } else {
            STRIP_HOVER_FADE_SECONDS
        };
        let color = crate::ui::read_hover::palette_color32(
            crate::theme::active()
                .palette()
                .color(rgv_render::palette::PaletteToken::INTERACTION_HOVERED),
        );
        for (cell, shown) in [(leaving, false), (current, true)] {
            let Some((sample, column)) = cell else {
                continue;
            };
            let alpha = ui.ctx().animate_bool_with_time(
                egui::Id::new(("sample-attribute-strip-cell", &sample, column)),
                shown,
                fade,
            );
            let Some(rect) = rows
                .iter()
                .find(|row| row.sample == sample)
                .map(|row| cell_rect(row, column))
                .filter(|rect| rect.height() > 0.0 && alpha > 0.0)
            else {
                continue;
            };
            let outline = |gap: f64| {
                let rect = rect.expand(gap as f32);
                [
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ]
                .map(|corner| [f64::from(corner.x), f64::from(corner.y)])
                .to_vec()
            };
            for shape in crate::ui::read_hover::highlight_shapes(outline, alpha, band, color) {
                ui.painter()
                    .with_clip_rect(shape.clip_rect)
                    .add(shape.shape);
            }
        }
        let (row, column) = hovered?;
        let name = table.columns.get(column)?;
        let value = table
            .row(&row.sample)
            .and_then(|found| found.values.get(column))
            .map_or("", String::as_str);
        let sortable = row.cohort_track.is_some();
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.strong(format!(
                "{name}: {}",
                if value.is_empty() { "no value" } else { value }
            ));
            ui.label(&row.sample);
            if sortable {
                ui.weak(format!("Click to sort this lane's samples by {name}"));
            }
        });
        if sortable {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() && sortable {
            row.cohort_track.map(|track| (track, name.clone()))
        } else {
            None
        }
    }

    /// Sorts the samples of a copy-number or mutation lane by a sample-table column; the
    /// same column again reverses the order. One undoable edit.
    pub(crate) fn sort_lane_samples_by_attribute(&mut self, track_id: TrackId, column: &str) {
        let Some(track) = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id)
        else {
            return;
        };
        let mut config = track.clone();
        let cohort = match config.kind {
            TrackKind::CopyNumber => &mut config.copy_number.cohort,
            TrackKind::Mutation => &mut config.mutation.cohort,
            _ => return,
        };
        if cohort.sort_columns.len() == 1 && cohort.sort_columns[0].eq_ignore_ascii_case(column) {
            cohort.sort_descending = !cohort.sort_descending;
        } else {
            cohort.sort_columns = vec![column.to_owned()];
            cohort.sort_descending = false;
        }
        let descending = cohort.sort_descending;
        let name = config.name.clone();
        match self.apply_action(crate::action::Action::SetTrackConfigs {
            tracks: vec![config],
        }) {
            Ok(_) => {
                self.session.data_status = format!(
                    "Sorted the samples of {name} by {column}{}",
                    if descending { ", highest first" } else { "" }
                );
                self.rebuild_all_panel_displays();
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }
}

impl Viewer {
    /// Sorts the tracks of each pane by column `column` of the sample table and, for
    /// [`TrackArrangement::Group`], gathers the tracks that share a value into a group. One
    /// undoable edit.
    pub(crate) fn arrange_tracks_by_attribute(&mut self, column: usize, how: TrackArrangement) {
        use rgv_core::{PresentationNodeId, TrackChannel, TrackIntent};
        let Some(table) = self.session.sample_metadata.as_ref() else {
            return;
        };
        let Some(name) = table.columns.get(column).cloned() else {
            return;
        };
        let mut intents = Vec::new();
        for channel in [TrackChannel::Annotation, TrackChannel::Reads] {
            let nodes = self
                .session
                .track_presentation
                .pane_root_nodes(channel)
                .into_iter()
                .map(|node| {
                    let key = match node {
                        PresentationNodeId::Track { track_id, .. } => {
                            let alignment = self
                                .session
                                .alignment_tracks
                                .iter()
                                .any(|track| track.config.id == track_id);
                            Some(if alignment {
                                TrackFrameKey::Alignment(track_id)
                            } else {
                                TrackFrameKey::Auxiliary(track_id)
                            })
                        }
                        PresentationNodeId::Reference | PresentationNodeId::Group { .. } => None,
                    };
                    let value = key
                        .and_then(|key| self.track_sample(table, key))
                        .and_then(|sample| table.row(&sample)?.values.get(column).cloned())
                        .filter(|value| !value.trim().is_empty());
                    (node, value)
                })
                .collect::<Vec<_>>();
            let sorted = sorted_by_attribute(&nodes);
            if sorted != nodes.iter().map(|(node, _)| *node).collect::<Vec<_>>() {
                // From the last place to the first, each node is put before the one after it.
                for index in (0..sorted.len()).rev() {
                    intents.push(TrackIntent::MoveNode {
                        target: sorted[index],
                        before: sorted.get(index + 1).copied(),
                    });
                }
            }
            if how == TrackArrangement::Group {
                let value_of = |node: &PresentationNodeId| {
                    nodes
                        .iter()
                        .find(|(candidate, _)| candidate == node)
                        .and_then(|(_, value)| value.clone())
                };
                let mut run: Vec<rgv_core::TrackId> = Vec::new();
                let mut run_value: Option<String> = None;
                let mut close = |run: &mut Vec<rgv_core::TrackId>| {
                    if run.len() > 1 {
                        intents.push(TrackIntent::GroupNodes {
                            channel,
                            members: std::mem::take(run),
                        });
                    }
                    run.clear();
                };
                for node in &sorted {
                    let value = value_of(node);
                    let track_id = match node {
                        PresentationNodeId::Track { track_id, .. } => Some(*track_id),
                        _ => None,
                    };
                    let continues = value.is_some()
                        && track_id.is_some()
                        && run_value
                            .as_deref()
                            .zip(value.as_deref())
                            .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right));
                    if !continues {
                        close(&mut run);
                        run_value = value.filter(|_| track_id.is_some());
                    }
                    if let (Some(track_id), Some(_)) = (track_id, &run_value) {
                        run.push(track_id);
                    }
                }
                close(&mut run);
            }
        }
        if intents.is_empty() {
            self.session.data_status = format!("The tracks are already in the order of {name}");
            return;
        }
        match self.apply_track_intents(&intents) {
            Ok(_) => {
                self.session.data_status = match how {
                    TrackArrangement::Sort => format!("Sorted the tracks by {name}"),
                    TrackArrangement::Group => format!("Grouped the tracks by {name}"),
                };
                self.rebuild_all_panel_displays();
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_with_a_value_are_sorted_among_the_places_they_hold() {
        let value = |text: &str| Some(text.to_owned());
        // The reference lane and a track with no sample keep their places.
        let items = [
            ("reference", None),
            ("t1", value("Neural")),
            ("t2", value("classical")),
            ("plain", None),
            ("t3", value("Classical")),
        ];
        assert_eq!(
            sorted_by_attribute(&items),
            ["reference", "t2", "t3", "plain", "t1"]
        );
        // Numbers compare as numbers, not as text.
        let ages = [("a", value("100")), ("b", value("9")), ("c", value("25"))];
        assert_eq!(sorted_by_attribute(&ages), ["b", "c", "a"]);
    }

    #[test]
    fn the_strip_is_as_wide_as_its_columns_and_absent_without_any() {
        assert_eq!(strip_width(0), 0.0);
        assert_eq!(strip_width(1), STRIP_CELL_PITCH + STRIP_PADDING * 2.0);
        assert_eq!(strip_width(6), 6.0 * STRIP_CELL_PITCH + STRIP_PADDING * 2.0);
    }
}
