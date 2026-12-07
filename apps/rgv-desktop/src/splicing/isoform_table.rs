//! The Isoforms tab of the right-hand panel: the isoforms the long reads of a comparison show,
//! one under another on a small axis, with their reads in every sample.
//!
//! An isoform chosen here has every junction of it picked out in the plot.

use super::{
    counts::CountsState,
    isoforms::{
        Chain, IsoformOrder, IsoformRow, LONG_READ_BASES, MAXIMUM_GROUPED_READS, ReadChains,
        SmallAxis, isoform_rows, sort_isoform_rows, step_isoform,
    },
    scene::grouped,
    tab::SplicingFrame,
    table::{line, move_to_junction_id, percent, set_picked_junctions, shown_samples},
};

/// What a script asks of the list, as a person does with its controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum IsoformRequest {
    Step {
        forward: bool,
    },
    Order(IsoformOrder),
    /// Count splice sites within this many bases of a better supported one as that one.
    Tolerance(u64),
    /// Leave out isoforms with fewer reads than this in every sample.
    MinimumReads(u32),
}

/// Where a script's [`IsoformRequest`] waits for the list's next frame.
pub(crate) fn isoform_request_id() -> egui::Id {
    egui::Id::new("splicing-isoform-list-request")
}

fn chosen_id(frame: &SplicingFrame) -> egui::Id {
    egui::Id::new((
        "splicing-chosen-isoform",
        frame.view.gene.as_str(),
        frame.view.start,
        frame.view.end,
    ))
}

const ROW_HEIGHT: f32 = 22.0;
const MARK_WIDTH: f32 = 14.0;
const GLYPH_WIDTH: f32 = 168.0;
const SAMPLE_WIDTH: f32 = 46.0;
/// The most tolerance offered: past this, sites that are surely different are counted as one.
const MAXIMUM_TOLERANCE: u64 = 10;

/// Why a sample's reads are not grouped into isoforms, when they are not.
fn not_grouped(state: &CountsState) -> Option<String> {
    match state {
        CountsState::Loading => Some("still counting".to_owned()),
        CountsState::Failed(_) => Some("no counts".to_owned()),
        CountsState::Ready(counts) => {
            let chains = &counts.chains;
            if !chains.grouped {
                Some(format!(
                    "{} reads here, more than the {} that are grouped",
                    grouped(counts.reads),
                    grouped(MAXIMUM_GROUPED_READS as u64)
                ))
            } else if !chains.long_reads() && counts.reads > 0 {
                Some(format!(
                    "short reads (about {} bases, under {LONG_READ_BASES}): each crosses a \
                     junction or two, which does not say which junctions go together",
                    chains.read_length
                ))
            } else {
                None
            }
        }
    }
}

/// A sample's chains, when its reads are long and were grouped.
fn usable(state: &CountsState) -> Option<&ReadChains> {
    match state {
        // A sample with no reads here is a sample with none of any isoform, not one that
        // cannot be grouped.
        CountsState::Ready(counts) if counts.chains.long_reads() || counts.reads == 0 => {
            Some(&counts.chains)
        }
        _ => None,
    }
}

/// An isoform drawn on the small axis in `rect`: a line from its first base to its last, and
/// a box for each exon.
fn paint_isoform(
    painter: &egui::Painter,
    rect: egui::Rect,
    axis: &SmallAxis,
    exons: &[(u64, u64)],
    color: egui::Color32,
) {
    let (Some(first), Some(last)) = (exons.first(), exons.last()) else {
        return;
    };
    let middle = rect.center().y;
    let x = |position: u64| rect.left() + axis.x(position);
    painter.hline(
        x(first.0)..=x(last.1),
        middle,
        egui::Stroke::new(1.0, color.gamma_multiply(0.7)),
    );
    for &(start, end) in exons {
        let left = x(start);
        // An exon too short to see at this scale is still a mark.
        let right = x(end).max(left + 1.5);
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(left, middle - 4.0),
                egui::pos2(right, middle + 4.0),
            ),
            1.0,
            color,
        );
    }
}

/// What can be said of an isoform in a line.
fn facts(row: &IsoformRow) -> String {
    let mut facts = vec![format!(
        "{} bases of transcript in {} exons",
        grouped(row.length()),
        row.introns.len() + 1
    )];
    facts.push(
        if row.known {
            "every junction joins exon edges of the gene model"
        } else {
            "has a junction that does not join two exon edges of the gene model"
        }
        .to_owned(),
    );
    if row.within_longer {
        facts.push(
            "its junctions are a run of a longer isoform's, so it may be that isoform from \
             reads missing one end"
                .to_owned(),
        );
    }
    facts.join(" \u{b7} ")
}

/// Draws the Isoforms tab in the right-hand panel.
#[allow(clippy::too_many_lines)]
pub(crate) fn show_isoforms_tab(context: &egui::Context, frame: &SplicingFrame) {
    crate::ui::docked::show_side(context, |ui| {
        let order_id = egui::Id::new("splicing-isoform-order");
        let tolerance_id = egui::Id::new("splicing-isoform-tolerance");
        let minimum_id = egui::Id::new("splicing-isoform-minimum");
        let mut order = ui
            .data(|data| data.get_temp::<IsoformOrder>(order_id))
            .unwrap_or_default();
        let mut tolerance = ui
            .data(|data| data.get_temp::<u64>(tolerance_id))
            .unwrap_or(0);
        let mut minimum = ui
            .data(|data| data.get_temp::<u32>(minimum_id))
            .unwrap_or(2);
        let asked = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<Option<IsoformRequest>>(isoform_request_id()))
            .flatten();
        match asked {
            Some(IsoformRequest::Order(asked)) => order = asked,
            Some(IsoformRequest::Tolerance(asked)) => tolerance = asked.min(MAXIMUM_TOLERANCE),
            Some(IsoformRequest::MinimumReads(asked)) => minimum = asked.max(1),
            _ => {}
        }
        ui.horizontal(|ui| {
            ui.label("Order");
            egui::ComboBox::from_id_salt("splicing-isoform-order")
                .width((ui.available_width() - 8.0).clamp(80.0, 230.0))
                .selected_text(order.text())
                .show_ui(ui, |ui| {
                    for choice in IsoformOrder::ALL {
                        ui.selectable_value(&mut order, choice, choice.text());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("At least");
            ui.add(
                egui::DragValue::new(&mut minimum)
                    .range(1..=1_000_000)
                    .speed(0.2),
            );
            ui.label("reads in a sample");
        })
        .response
        .on_hover_text("Isoforms with fewer reads than this in every sample are left out.");
        ui.horizontal(|ui| {
            ui.label("Splice sites within");
            ui.add(
                egui::DragValue::new(&mut tolerance)
                    .range(0..=MAXIMUM_TOLERANCE)
                    .speed(0.05),
            );
            ui.label("bases are one");
        })
        .response
        .on_hover_text(
            "0 takes every splice site exactly as the read is aligned. Above 0, a site within \
             that many bases of a better supported one is counted as it, which gathers reads \
             whose junctions were aligned a base or two off. Real sites can be three bases \
             apart, so keep this as low as the reads allow.",
        );
        ui.data_mut(|data| {
            data.insert_temp(order_id, order);
            data.insert_temp(tolerance_id, tolerance);
            data.insert_temp(minimum_id, minimum);
        });
        let samples = shown_samples(frame);
        let chains = samples
            .iter()
            .map(|(index, _)| usable(&frame.rows[*index].state))
            .collect::<Vec<_>>();
        let span = (
            frame.shown.0.min(frame.view.start),
            frame.shown.1.max(frame.view.end),
        );
        let mut rows = isoform_rows(
            &chains,
            tolerance,
            minimum,
            span,
            &frame.view.exons,
            frame.view.forward,
        );
        sort_isoform_rows(&mut rows, order);
        // Samples that are not grouped say why, so an empty column is not taken for no reads.
        for (index, _) in &samples {
            let sample = &frame.rows[*index];
            if let Some(reason) = not_grouped(&sample.state) {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{} is not grouped: {reason}.", sample.name))
                            .weak(),
                    )
                    .wrap(),
                );
            }
        }
        let grouped_samples = chains.iter().flatten().count();
        ui.weak(match (rows.len(), grouped_samples) {
            (_, 0) => {
                "Isoforms are told from long reads, and no sample here has them grouped.".to_owned()
            }
            (0, _) => format!("No isoform has {minimum} reads in a sample here."),
            (1, _) => format!("1 isoform with at least {minimum} reads in a sample"),
            (count, _) => {
                format!("{count} isoforms with at least {minimum} reads in a sample")
            }
        });
        ui.separator();
        let chosen_id = chosen_id(frame);
        let previously = ui.data(|data| data.get_temp::<Chain>(chosen_id));
        // An isoform no longer listed (the tolerance changed, a row hidden) is let go.
        let mut chosen = previously
            .clone()
            .filter(|chosen| rows.iter().any(|row| &row.introns == chosen));
        let mut stepped = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Previous"))
                .on_hover_text("The isoform before this one in the list (up arrow key)")
                .clicked()
            {
                stepped = Some(false);
            }
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Next"))
                .on_hover_text("The isoform after this one in the list (down arrow key)")
                .clicked()
            {
                stepped = Some(true);
            }
            if let Some(chosen) = &chosen
                && let Some(at) = rows.iter().position(|row| &row.introns == chosen)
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
        if let Some(IsoformRequest::Step { forward }) = asked {
            stepped = Some(forward);
        }
        if let Some(forward) = stepped {
            chosen = step_isoform(&rows, chosen.as_ref(), forward);
        }
        ui.add_space(2.0);
        let chosen_row = chosen
            .as_ref()
            .and_then(|chosen| rows.iter().find(|row| &row.introns == chosen));
        match chosen_row {
            Some(row) => {
                ui.label(egui::RichText::new(row.name()).strong());
                let place = format!(
                    "{}:{}-{}",
                    frame.view.contig,
                    grouped(row.start + 1),
                    grouped(row.end)
                );
                ui.add(egui::Label::new(egui::RichText::new(&place).monospace().weak()).truncate())
                    .on_hover_text(format!(
                        "{place}: where its reads start and end, in the sample with most of them"
                    ));
                ui.add(egui::Label::new(egui::RichText::new(facts(row)).weak()).wrap());
                ui.add_space(4.0);
                for (place, (index, color)) in samples.iter().enumerate() {
                    let sample = &frame.rows[*index];
                    let value = match (row.reads.get(place), row.shares.get(place)) {
                        (Some(Some(reads)), Some(Some(share))) => {
                            format!("{} \u{b7} {}", grouped(u64::from(*reads)), percent(*share))
                        }
                        _ => "not grouped".to_owned(),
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
                ui.weak("Reads, and their share of the sample's reads that cross a junction.");
            }
            None if !rows.is_empty() => {
                ui.weak(
                    "Choose an isoform to pick its junctions out in the plot and read off its \
                     reads in every sample. Next and Previous, or the up and down arrow keys, \
                     step through the list.",
                );
            }
            None => {}
        }
        ui.separator();
        let width = (MARK_WIDTH + GLYPH_WIDTH + 8.0 + SAMPLE_WIDTH * samples.len() as f32 + 6.0)
            .max(ui.available_width());
        let axis = SmallAxis::new(span, &frame.view.exons, GLYPH_WIDTH);
        let merged = super::axis::merged_exons(span, &frame.view.exons);
        let mut hovered = None;
        let mut clicked = None;
        egui::ScrollArea::horizontal()
            .id_salt("splicing-isoform-list-across")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_min_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                // The header: the gene model on the axis the isoforms are drawn on, and a
                // colour for each sample.
                let (header, _) =
                    ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::hover());
                let weak = ui.visuals().weak_text_color();
                let glyph = |rect: egui::Rect| {
                    egui::Rect::from_min_size(
                        egui::pos2(rect.left() + MARK_WIDTH, rect.top()),
                        egui::vec2(GLYPH_WIDTH, ROW_HEIGHT),
                    )
                };
                paint_isoform(ui.painter(), glyph(header), &axis, &merged, weak);
                ui.interact(
                    glyph(header),
                    ui.id().with("isoform-model"),
                    egui::Sense::hover(),
                )
                .on_hover_text(
                    "The gene model: its exons to one scale, with the ground between them drawn \
                     short. Each isoform below is drawn on the same axis.",
                );
                let mut left = header.left() + MARK_WIDTH + GLYPH_WIDTH + 8.0;
                for (index, color) in &samples {
                    let cell = egui::Rect::from_min_size(
                        egui::pos2(left, header.top()),
                        egui::vec2(SAMPLE_WIDTH, ROW_HEIGHT),
                    );
                    let name = &frame.rows[*index].name;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(cell.left() + 2.0, cell.center().y - 4.0),
                            egui::vec2(8.0, 8.0),
                        ),
                        2.0,
                        *color,
                    );
                    ui.painter().text(
                        egui::pos2(cell.left() + 13.0, cell.center().y),
                        egui::Align2::LEFT_CENTER,
                        name.chars().take(4).collect::<String>(),
                        egui::FontId::proportional(12.0),
                        weak,
                    );
                    ui.interact(
                        cell,
                        ui.id().with(("isoform-sample", *index)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(format!("{name}: reads of the isoform"));
                    left += SAMPLE_WIDTH;
                }
                ui.painter().hline(
                    header.x_range(),
                    header.bottom(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                let mut list = egui::ScrollArea::vertical()
                    .id_salt("splicing-isoform-list")
                    .auto_shrink(false);
                if stepped.is_some()
                    && let Some(chosen) = &chosen
                    && let Some(at) = rows.iter().position(|row| &row.introns == chosen)
                {
                    list = list.vertical_scroll_offset((at as f32 - 3.0).max(0.0) * ROW_HEIGHT);
                }
                list.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, shown| {
                    for row in &rows[shown] {
                        let is_chosen = chosen.as_ref() == Some(&row.introns);
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(width, ROW_HEIGHT),
                            egui::Sense::click(),
                        );
                        let visuals = ui.visuals();
                        if is_chosen {
                            ui.painter()
                                .rect_filled(rect, 3.0, visuals.selection.bg_fill);
                        } else if response.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                3.0,
                                visuals.widgets.hovered.weak_bg_fill,
                            );
                        }
                        let text = if is_chosen {
                            visuals.selection.stroke.color
                        } else {
                            visuals.text_color()
                        };
                        let faint = if is_chosen {
                            text
                        } else {
                            visuals.weak_text_color()
                        };
                        // A ring marks an isoform with a junction off the gene model.
                        if !row.known {
                            ui.painter().circle_stroke(
                                egui::pos2(rect.left() + 7.0, rect.center().y),
                                3.0,
                                egui::Stroke::new(1.3, faint),
                            );
                        }
                        // One that may be a longer isoform missing an end is drawn fainter.
                        paint_isoform(
                            ui.painter(),
                            glyph(rect),
                            &axis,
                            &row.exons(),
                            if row.within_longer {
                                text.gamma_multiply(0.5)
                            } else {
                                text
                            },
                        );
                        let mut right =
                            rect.left() + MARK_WIDTH + GLYPH_WIDTH + 8.0 + SAMPLE_WIDTH - 4.0;
                        for reads in &row.reads {
                            let (value, color) = match reads {
                                Some(0) => ("0".to_owned(), faint),
                                Some(reads) => (grouped(u64::from(*reads)), text),
                                None => ("\u{2013}".to_owned(), faint),
                            };
                            ui.painter().text(
                                egui::pos2(right, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                value,
                                egui::FontId::monospace(11.5),
                                color,
                            );
                            right += SAMPLE_WIDTH;
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                is_chosen,
                                format!("{}, {} reads in all", row.name(), grouped(row.total())),
                            )
                        });
                        let response =
                            response.on_hover_text(format!("{}\n{}", row.name(), facts(row)));
                        if response.hovered() {
                            hovered = Some(row.introns.clone());
                        }
                        if response.clicked() {
                            clicked = Some(row.introns.clone());
                        }
                    }
                });
            });
        // A click chooses an isoform; a click on the one chosen lets it go.
        if let Some(key) = clicked {
            chosen = (chosen.as_ref() != Some(&key)).then_some(key);
        }
        set_picked_junctions(
            ui.ctx(),
            hovered.or_else(|| chosen.clone()).unwrap_or_default(),
        );
        ui.data_mut(|data| {
            match &chosen {
                Some(key) => {
                    data.insert_temp(chosen_id, key.clone());
                }
                None => {
                    data.remove::<Chain>(chosen_id);
                }
            }
            // The plot is moved to an isoform stepped to: from its first junction to its last.
            if stepped.is_some()
                && chosen != previously
                && let Some(key) = &chosen
                && let (Some(first), Some(last)) = (key.first(), key.last())
            {
                data.insert_temp(move_to_junction_id(), (first.0, last.1));
            }
        });
        if chosen != previously {
            ui.ctx().request_repaint();
        }
    });
}
