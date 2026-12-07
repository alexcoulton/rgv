//! The Junctions tab of the right-hand panel: the comparison's junctions as a list beside the
//! plot. A junction is chosen there, its reads in every sample are read off, and the list is
//! stepped through with the plot following.
//!
//! What is chosen is shared with the plot through the window's memory: the plot picks the
//! chosen junction out in every row, and moves to it when asked.

use super::{
    counts::CountsState,
    junctions::{JunctionOrder, JunctionRow, KnownEnds, junction_rows, sort_junction_rows, step},
    scene::{grouped, length_text},
    tab::{SplicingFrame, SplicingRequest},
};

/// The lists the right-hand panel offers beside a comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SideList {
    Junctions,
    Isoforms,
}

/// Which list the right-hand panel shows while a comparison is on screen: the junctions until
/// another tab is chosen, and none once Properties is.
pub(crate) fn side_list_id() -> egui::Id {
    egui::Id::new("splicing-side-list")
}

pub(crate) fn side_list(context: &egui::Context) -> Option<SideList> {
    context
        .data(|data| data.get_temp::<Option<SideList>>(side_list_id()))
        .unwrap_or(Some(SideList::Junctions))
}

fn picked_id() -> egui::Id {
    egui::Id::new("splicing-list-picked")
}

/// The junctions the list on show wants picked out in the plot: the one under the pointer
/// there, or else the one chosen; for an isoform, every junction of it.
pub(crate) fn picked_junctions(context: &egui::Context) -> Vec<(u64, u64)> {
    context
        .data(|data| data.get_temp::<Vec<(u64, u64)>>(picked_id()))
        .unwrap_or_default()
}

/// Says which junctions the plot is to pick out, and has it drawn again when they change.
pub(super) fn set_picked_junctions(context: &egui::Context, picked: Vec<(u64, u64)>) {
    if picked_junctions(context) != picked {
        context.request_repaint();
    }
    context.data_mut(|data| {
        if picked.is_empty() {
            data.remove::<Vec<(u64, u64)>>(picked_id());
        } else {
            data.insert_temp(picked_id(), picked);
        }
    });
}

/// The junction chosen in the list, for this gene and span.
fn chosen_id(frame: &SplicingFrame) -> egui::Id {
    egui::Id::new((
        "splicing-chosen-junction",
        frame.view.gene.as_str(),
        frame.view.start,
        frame.view.end,
    ))
}

/// The junction chosen in the list, if one is.
pub(crate) fn chosen_junction(
    context: &egui::Context,
    frame: &SplicingFrame,
) -> Option<(u64, u64)> {
    context.data(|data| data.get_temp::<(u64, u64)>(chosen_id(frame)))
}

/// What a script asks of the list, as a person does with its controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ListRequest {
    /// The next junction in the list, or the one before.
    Step {
        forward: bool,
    },
    /// The junction with these ends, zero-based and half-open.
    Choose {
        start: u64,
        end: u64,
    },
    Order(JunctionOrder),
}

/// Where a script's [`ListRequest`] waits for the list's next frame.
pub(crate) fn list_request_id() -> egui::Id {
    egui::Id::new("splicing-junction-list-request")
}

/// Where the list leaves the junction the plot is to move to; the plot takes it.
pub(crate) fn move_to_junction_id() -> egui::Id {
    egui::Id::new("splicing-move-to-junction")
}

const ROW_HEIGHT: f32 = 22.0;
const MARK_WIDTH: f32 = 14.0;
const NAME_WIDTH: f32 = 104.0;
const LENGTH_WIDTH: f32 = 54.0;
const SAMPLE_WIDTH: f32 = 46.0;

/// The samples whose rows show, as (place among the frame's rows, colour).
pub(super) fn shown_samples(frame: &SplicingFrame) -> Vec<(usize, egui::Color32)> {
    frame
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.hidden)
        .map(|(index, row)| {
            let rgb = super::tab::sample_color(frame, row.track_id, index);
            (index, egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2))
        })
        .collect()
}

/// The junctions of the frame as rows, in `order`.
pub(crate) fn frame_junction_rows(frame: &SplicingFrame, order: JunctionOrder) -> Vec<JunctionRow> {
    let samples = frame
        .rows
        .iter()
        .filter(|row| !row.hidden)
        .map(|row| match &row.state {
            CountsState::Ready(counts) => Some(counts.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let span = (
        frame.shown.0.min(frame.view.start),
        frame.shown.1.max(frame.view.end),
    );
    let mut rows = junction_rows(
        &samples,
        span,
        frame.view.minimum_reads,
        &frame.view.exons,
        frame.view.forward,
    );
    sort_junction_rows(&mut rows, order);
    rows
}

/// A line as wide as the panel: `value` at its right-hand end and `filling` in what is left.
pub(super) fn line(
    ui: &mut egui::Ui,
    value: impl FnOnce(&mut egui::Ui),
    filling: impl FnOnce(&mut egui::Ui),
) {
    let size = egui::vec2(ui.available_width(), 18.0);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            value(ui);
            let rest = egui::vec2(ui.available_width().max(0.0), size.y);
            ui.allocate_ui_with_layout(
                rest,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(rest.x);
                    filling(ui);
                },
            );
        },
    );
}

pub(super) fn percent(share: f32) -> String {
    let percent = share * 100.0;
    if percent > 0.0 && percent < 0.1 {
        "<0.1%".to_owned()
    } else if percent < 10.0 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

/// What is known of the chosen junction, and its reads in every sample.
fn chosen_junction_ui(
    ui: &mut egui::Ui,
    frame: &SplicingFrame,
    samples: &[(usize, egui::Color32)],
    row: &JunctionRow,
    request: &mut Option<SplicingRequest>,
) {
    ui.label(egui::RichText::new(row.name()).strong());
    let place = format!(
        "{}:{}-{}",
        frame.view.contig,
        grouped(row.start + 1),
        grouped(row.end)
    );
    ui.add(egui::Label::new(egui::RichText::new(&place).monospace().weak()).truncate())
        .on_hover_text(&place);
    let motif = frame.reference.as_deref().and_then(|reference| {
        super::tab::splice_motif(
            reference,
            frame.shown.0,
            row.start,
            row.end,
            frame.view.forward,
        )
    });
    let mut facts = vec![format!("{} bp skipped", grouped(row.length()))];
    match motif.as_deref() {
        Some(motif) if super::tab::usual_splice_motif(motif) => facts.push(motif.to_owned()),
        Some(motif) => facts.push(format!("{motif}, not a usual splice motif")),
        None => {}
    }
    if let Some((_, beyond)) = super::scene::reach_beyond(frame.shown, row.start, row.end) {
        facts.push(format!(
            "one end {} past what is shown",
            length_text(beyond)
        ));
    }
    facts.push(row.known.text().to_owned());
    ui.add(egui::Label::new(egui::RichText::new(facts.join(" \u{b7} ")).weak()).wrap());
    ui.add_space(4.0);
    for (place, (index, color)) in samples.iter().enumerate() {
        let sample = &frame.rows[*index];
        let value = match (row.reads.get(place), row.shares.get(place)) {
            (Some(Some(reads)), Some(Some(share))) => {
                format!("{} \u{b7} {}", grouped(u64::from(*reads)), percent(*share))
            }
            _ => match &sample.state {
                CountsState::Failed(_) => "no counts".to_owned(),
                _ => "counting".to_owned(),
            },
        };
        line(
            ui,
            |ui| {
                ui.label(egui::RichText::new(value).monospace());
            },
            |ui| {
                let (swatch, _) =
                    ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, *color);
                ui.add(egui::Label::new(&sample.name).truncate())
                    .on_hover_text(&sample.name);
            },
        );
    }
    ui.weak("Reads, and their share of the sample's junction reads here.");
    ui.add_space(4.0);
    // The reads of the junction in a tab of tracks, for a sample that has some.
    let with_reads = samples
        .iter()
        .enumerate()
        .filter_map(|(place, (index, _))| {
            let reads = row
                .reads
                .get(place)
                .copied()
                .flatten()
                .filter(|reads| *reads > 0)?;
            Some((place, &frame.rows[*index].name, reads))
        })
        .collect::<Vec<_>>();
    ui.add_enabled_ui(!with_reads.is_empty(), |ui| {
        ui.menu_button("Show its reads", |ui| {
            for (place, name, reads) in &with_reads {
                if ui
                    .button(format!(
                        "{name} \u{b7} {} reads",
                        grouped(u64::from(*reads))
                    ))
                    .clicked()
                {
                    *request = Some(SplicingRequest::OpenJunction {
                        start: row.start,
                        end: row.end,
                        row: *place,
                        reads: *reads,
                    });
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Opens a tab of tracks on this junction, with the sample chosen on top.");
    });
}

/// The titles of the list's columns.
fn header_ui(
    ui: &mut egui::Ui,
    frame: &SplicingFrame,
    samples: &[(usize, egui::Color32)],
    width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::hover());
    let weak = ui.visuals().weak_text_color();
    let font = egui::FontId::proportional(12.0);
    let middle = rect.center().y;
    let painter = ui.painter().clone();
    painter.text(
        egui::pos2(rect.left() + MARK_WIDTH, middle),
        egui::Align2::LEFT_CENTER,
        "Junction",
        font.clone(),
        weak,
    );
    painter.text(
        egui::pos2(
            rect.left() + MARK_WIDTH + NAME_WIDTH + LENGTH_WIDTH - 6.0,
            middle,
        ),
        egui::Align2::RIGHT_CENTER,
        "Skipped",
        font.clone(),
        weak,
    );
    let mut left = rect.left() + MARK_WIDTH + NAME_WIDTH + LENGTH_WIDTH;
    for (index, color) in samples {
        let cell = egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(SAMPLE_WIDTH, ROW_HEIGHT),
        );
        // A sample is told by its colour, as in the plot; its name is on hover.
        let name = &frame.rows[*index].name;
        let short = name.chars().take(4).collect::<String>();
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(cell.left() + 2.0, middle - 4.0),
                egui::vec2(8.0, 8.0),
            ),
            2.0,
            *color,
        );
        painter.text(
            egui::pos2(cell.left() + 13.0, middle),
            egui::Align2::LEFT_CENTER,
            short,
            font.clone(),
            weak,
        );
        ui.interact(
            cell,
            ui.id().with(("junction-sample", *index)),
            egui::Sense::hover(),
        )
        .on_hover_text(format!("{name}: reads across the junction"));
        left += SAMPLE_WIDTH;
    }
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

/// One junction of the list. Returns whether it was clicked and whether the pointer is on it.
fn row_ui(ui: &mut egui::Ui, row: &JunctionRow, chosen: bool, width: f32) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
    let visuals = ui.visuals();
    if chosen {
        ui.painter()
            .rect_filled(rect, 3.0, visuals.selection.bg_fill);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let text = if chosen {
        visuals.selection.stroke.color
    } else {
        visuals.text_color()
    };
    let weak = if chosen {
        text
    } else {
        visuals.weak_text_color()
    };
    let middle = rect.center().y;
    let font = egui::FontId::proportional(12.5);
    let mono = egui::FontId::monospace(11.5);
    let painter = ui.painter().clone();
    // A ring marks a junction that does not join two exon edges of the gene model.
    if row.known != KnownEnds::Both {
        painter.circle_stroke(
            egui::pos2(rect.left() + 7.0, middle),
            3.0,
            egui::Stroke::new(1.3, weak),
        );
    }
    painter
        .with_clip_rect(egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.left() + MARK_WIDTH + NAME_WIDTH - 4.0, rect.bottom()),
        ))
        .text(
            egui::pos2(rect.left() + MARK_WIDTH, middle),
            egui::Align2::LEFT_CENTER,
            row.name(),
            font,
            text,
        );
    painter.text(
        egui::pos2(
            rect.left() + MARK_WIDTH + NAME_WIDTH + LENGTH_WIDTH - 6.0,
            middle,
        ),
        egui::Align2::RIGHT_CENTER,
        length_text(row.length()),
        mono.clone(),
        weak,
    );
    let mut right = rect.left() + MARK_WIDTH + NAME_WIDTH + LENGTH_WIDTH + SAMPLE_WIDTH - 4.0;
    for reads in &row.reads {
        let (value, color) = match reads {
            Some(0) => ("0".to_owned(), weak),
            Some(reads) => (grouped(u64::from(*reads)), text),
            None => ("\u{2026}".to_owned(), weak),
        };
        painter.text(
            egui::pos2(right, middle),
            egui::Align2::RIGHT_CENTER,
            value,
            mono.clone(),
            color,
        );
        right += SAMPLE_WIDTH;
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            chosen,
            format!(
                "{}, {} skipped, {} reads in all",
                row.name(),
                length_text(row.length()),
                grouped(row.total())
            ),
        )
    });
    response
}

/// Draws the Junctions tab in the right-hand panel, when that is the tab showing, and returns
/// what it asked for.
pub(crate) fn show_junctions_tab(
    context: &egui::Context,
    frame: &SplicingFrame,
) -> Option<SplicingRequest> {
    if side_list(context) != Some(SideList::Junctions) {
        return None;
    }
    let mut request = None;
    crate::ui::docked::show_side(context, |ui| {
        let order_id = egui::Id::new("splicing-junction-order");
        let follow_id = egui::Id::new("splicing-junction-follow");
        let mut order = ui
            .data(|data| data.get_temp::<JunctionOrder>(order_id))
            .unwrap_or_default();
        let mut follow = ui
            .data(|data| data.get_temp::<bool>(follow_id))
            .unwrap_or(true);
        let asked = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<Option<ListRequest>>(list_request_id()))
            .flatten();
        if let Some(ListRequest::Order(asked)) = asked {
            order = asked;
        }
        ui.horizontal(|ui| {
            ui.label("Order");
            egui::ComboBox::from_id_salt("splicing-junction-order")
                .width((ui.available_width() - 8.0).clamp(80.0, 230.0))
                .selected_text(order.text())
                .show_ui(ui, |ui| {
                    for choice in JunctionOrder::ALL {
                        ui.selectable_value(&mut order, choice, choice.text());
                    }
                });
        });
        ui.checkbox(&mut follow, "Move the plot to the junction chosen");
        ui.data_mut(|data| {
            data.insert_temp(order_id, order);
            data.insert_temp(follow_id, follow);
        });
        let rows = frame_junction_rows(frame, order);
        let samples = shown_samples(frame);
        let previously = chosen_junction(ui.ctx(), frame);
        // A junction no longer listed (the minimum was raised, a row hidden) is let go.
        let mut chosen =
            previously.filter(|chosen| rows.iter().any(|row| (row.start, row.end) == *chosen));
        let counting = frame
            .rows
            .iter()
            .any(|row| !row.hidden && matches!(row.state, CountsState::Loading));
        ui.weak(match (rows.len(), counting) {
            (0, true) => "Counting reads\u{2026}".to_owned(),
            (0, false) => format!(
                "No junction has {} reads in a sample here. Lower Minimum junction reads to \
                 list weaker ones.",
                frame.view.minimum_reads
            ),
            (1, _) => format!(
                "1 junction with at least {} reads in a sample",
                frame.view.minimum_reads
            ),
            (count, _) => format!(
                "{count} junctions with at least {} reads in a sample",
                frame.view.minimum_reads
            ),
        });
        ui.separator();
        // Stepping: the buttons, or the arrow keys while the pointer is over the panel and
        // nothing is being typed into.
        let mut stepped = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Previous"))
                .on_hover_text("The junction before this one in the list (up arrow key)")
                .clicked()
            {
                stepped = Some(false);
            }
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Next"))
                .on_hover_text("The junction after this one in the list (down arrow key)")
                .clicked()
            {
                stepped = Some(true);
            }
            if let Some(chosen) = chosen
                && let Some(at) = rows.iter().position(|row| (row.start, row.end) == chosen)
            {
                ui.weak(format!("{} of {}", at + 1, rows.len()));
            }
        });
        let typing = ui.ctx().memory(|memory| memory.focused().is_some());
        if stepped.is_none() && !typing && ui.rect_contains_pointer(ui.max_rect()) {
            let (down, up) = ui.input(|input| {
                (
                    input.key_pressed(egui::Key::ArrowDown),
                    input.key_pressed(egui::Key::ArrowUp),
                )
            });
            if down {
                stepped = Some(true);
            } else if up {
                stepped = Some(false);
            }
        }
        match asked {
            Some(ListRequest::Step { forward }) => stepped = Some(forward),
            Some(ListRequest::Choose { start, end }) => {
                chosen = rows
                    .iter()
                    .any(|row| (row.start, row.end) == (start, end))
                    .then_some((start, end));
            }
            _ => {}
        }
        if let Some(forward) = stepped {
            chosen = step(&rows, chosen, forward);
        }
        ui.add_space(2.0);
        match chosen.and_then(|chosen| rows.iter().find(|row| (row.start, row.end) == chosen)) {
            Some(row) => chosen_junction_ui(ui, frame, &samples, row, &mut request),
            None if !rows.is_empty() => {
                ui.weak(
                    "Choose a junction to read off its reads in every sample. Next and \
                     Previous, or the up and down arrow keys, step through the list.",
                );
            }
            None => {}
        }
        ui.separator();
        let width =
            (MARK_WIDTH + NAME_WIDTH + LENGTH_WIDTH + SAMPLE_WIDTH * samples.len() as f32 + 6.0)
                .max(ui.available_width());
        let mut hovered = None;
        let mut clicked = None;
        // The list scrolls sideways when there are more samples than the panel has room for.
        egui::ScrollArea::horizontal()
            .id_salt("splicing-junction-list-across")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_min_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                header_ui(ui, frame, &samples, width);
                let mut list = egui::ScrollArea::vertical()
                    .id_salt("splicing-junction-list")
                    .auto_shrink(false);
                // A junction stepped to is brought into view, a few rows from the top.
                if stepped.is_some()
                    && let Some(chosen) = chosen
                    && let Some(at) = rows.iter().position(|row| (row.start, row.end) == chosen)
                {
                    list = list.vertical_scroll_offset((at as f32 - 3.0).max(0.0) * ROW_HEIGHT);
                }
                list.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, shown| {
                    for row in &rows[shown] {
                        let key = (row.start, row.end);
                        let response = row_ui(ui, row, chosen == Some(key), width);
                        if response.hovered() {
                            hovered = Some(key);
                        }
                        if response.clicked() {
                            clicked = Some(key);
                        }
                    }
                });
            });
        // A click chooses a junction; a click on the one chosen lets it go.
        if let Some(key) = clicked {
            chosen = (chosen != Some(key)).then_some(key);
        }
        set_picked_junctions(ui.ctx(), hovered.or(chosen).into_iter().collect());
        ui.data_mut(|data| {
            match chosen {
                Some(key) => {
                    data.insert_temp(chosen_id(frame), key);
                }
                None => {
                    data.remove::<(u64, u64)>(chosen_id(frame));
                }
            }
            if chosen != previously
                && follow
                && let Some(key) = chosen
            {
                data.insert_temp(move_to_junction_id(), key);
            }
        });
    });
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_written_to_a_sensible_number_of_places() {
        assert_eq!(percent(0.0), "0.0%");
        assert_eq!(percent(0.0004), "<0.1%");
        assert_eq!(percent(0.0312), "3.1%");
        assert_eq!(percent(0.25), "25%");
        assert_eq!(percent(1.0), "100%");
    }
}
