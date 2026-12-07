use crate::inspection::read::bounded_preview;
use crate::workspace::lists::{review_status_label, session_locus_text};
use crate::{MAX_METADATA_FILTER_VALUES, MAX_METADATA_VISIBLE_COLUMNS, MetadataTrackRow};
use rgv_core::{
    MAXIMUM_REGIONS_OF_INTEREST, MAXIMUM_REVIEW_ITEMS, RegionOfInterest, ReviewItem, ReviewStatus,
    SampleMetadataTable, TrackId, TrackKind,
};
use std::collections::BTreeSet;

#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
pub(crate) struct WorkspaceDialogDraft {
    pub(crate) metadata_open: bool,
    pub(crate) regions_open: bool,
    pub(crate) review_open: bool,
    pub(crate) regions: Vec<RegionOfInterest>,
    pub(crate) review_items: Vec<ReviewItem>,
    pub(crate) review_status_filter: Option<ReviewStatus>,
    pub(crate) add_current_region: bool,
    pub(crate) add_current_review: bool,
    pub(crate) region_import_requested: bool,
    pub(crate) region_export_requested: bool,
    pub(crate) review_import_requested: bool,
    pub(crate) review_export_requested: bool,
    pub(crate) previous_review_requested: bool,
    pub(crate) next_review_requested: bool,
    pub(crate) managed_locus_requested: Option<String>,
    pub(crate) region_to_delete: Option<u64>,
    pub(crate) review_to_delete: Option<u64>,
    pub(crate) region_to_relocate: Option<u64>,
    pub(crate) region_command: Option<(u64, crate::workspace::region_tools::RegionCommand)>,
    pub(crate) review_to_relocate: Option<u64>,
    pub(crate) sample_metadata: Option<SampleMetadataTable>,
    pub(crate) metadata_filter_column: usize,
    pub(crate) metadata_filter_value: Option<String>,
    pub(crate) metadata_selected_tracks: BTreeSet<TrackId>,
    pub(crate) metadata_bulk_height: f32,
    pub(crate) metadata_remove_armed: bool,
    pub(crate) metadata_import_requested: bool,
    pub(crate) metadata_remove_requested: bool,
    pub(crate) metadata_select_requested: bool,
    pub(crate) metadata_bulk_visibility: Option<bool>,
    pub(crate) metadata_bulk_collapsed: Option<bool>,
    pub(crate) metadata_bulk_height_requested: bool,
    pub(crate) metadata_bulk_rename_requested: bool,
    /// Sort or group every track by the column the window has chosen.
    pub(crate) metadata_arrange_requested: Option<crate::ui::frame::sample_strip::TrackArrangement>,
    pub(crate) metadata_bulk_alignment_settings_requested: bool,
    pub(crate) metadata_bulk_auxiliary_appearance_requested: bool,
    pub(crate) metadata_bulk_quantitative_autoscale_requested: bool,
    pub(crate) metadata_bulk_quantitative_overlay_requested: bool,
    pub(crate) metadata_bulk_quantitative_separate_requested: bool,
    pub(crate) metadata_bulk_remove_requested: bool,
    pub(crate) metadata_track_rows: Vec<MetadataTrackRow>,
}

#[allow(clippy::too_many_lines)]
pub(crate) fn show_workspace_dialogs(ui: &mut egui::Ui, draft: &mut WorkspaceDialogDraft) {
    if draft.metadata_open {
        crate::ui::docked::show_page(ui.ctx(), crate::ui::docked::AppPage::SampleMetadata, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Import attributes…")
                    .on_hover_text(
                        "A tab-separated table whose first column is the sample, \
                                     an IGV sample-information file (#sampleTable, \
                                     #sampleMapping and #colors sections), or a .trio file.",
                    )
                    .clicked()
                {
                    draft.metadata_import_requested = true;
                }
                if ui
                    .add_enabled(
                        draft.sample_metadata.is_some(),
                        egui::Button::new("Remove metadata"),
                    )
                    .clicked()
                {
                    draft.metadata_remove_requested = true;
                }
                if ui
                    .add_enabled(
                        !draft.metadata_selected_tracks.is_empty(),
                        egui::Button::new("Clear track selection"),
                    )
                    .clicked()
                {
                    draft.metadata_selected_tracks.clear();
                }
            });
            let Some(table) = &draft.sample_metadata else {
                ui.label(
                    "Import a tab-separated table whose first column is the stable sample key.",
                );
                return;
            };
            ui.label(format!(
                "{} samples · {} attributes · key column {}",
                table.rows.len(),
                table.columns.len(),
                table.key_column
            ));
            if !table.columns.is_empty() {
                draft.metadata_filter_column =
                    draft.metadata_filter_column.min(table.columns.len() - 1);
                let values = table.distinct_values(draft.metadata_filter_column);
                if draft
                    .metadata_filter_value
                    .as_deref()
                    .is_none_or(|selected| !values.contains(&selected))
                {
                    draft.metadata_filter_value = values.first().map(|value| (*value).to_owned());
                }
                ui.horizontal_wrapped(|ui| {
                    use crate::ui::frame::sample_strip::TrackArrangement;
                    let column = &table.columns[draft.metadata_filter_column];
                    if ui
                        .button(format!("Sort tracks by {column}"))
                        .on_hover_text(
                            "Puts the tracks that have a sample in this \
                                         attribute's order. Tracks without one stay put.",
                        )
                        .clicked()
                    {
                        draft.metadata_arrange_requested = Some(TrackArrangement::Sort);
                    }
                    if ui
                        .button(format!("Group tracks by {column}"))
                        .on_hover_text(
                            "Sorts the tracks, then gathers those that share a \
                                         value into a group each.",
                        )
                        .clicked()
                    {
                        draft.metadata_arrange_requested = Some(TrackArrangement::Group);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Select tracks where");
                    let column = egui::ComboBox::from_id_salt("metadata-filter-column")
                        .selected_text(&table.columns[draft.metadata_filter_column])
                        .show_ui(ui, |ui| {
                            for (index, column) in table.columns.iter().enumerate() {
                                if ui
                                    .selectable_value(
                                        &mut draft.metadata_filter_column,
                                        index,
                                        column,
                                    )
                                    .changed()
                                {
                                    draft.metadata_filter_value = None;
                                }
                            }
                        });
                    column.response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::ComboBox,
                            true,
                            format!(
                                "Sample attribute column; {}",
                                table.columns[draft.metadata_filter_column]
                            ),
                        )
                    });
                    let values = table.distinct_values(draft.metadata_filter_column);
                    let value = egui::ComboBox::from_id_salt("metadata-filter-value")
                        .selected_text(draft.metadata_filter_value.as_deref().unwrap_or("No value"))
                        .show_ui(ui, |ui| {
                            for value in values.iter().take(MAX_METADATA_FILTER_VALUES) {
                                ui.selectable_value(
                                    &mut draft.metadata_filter_value,
                                    Some((*value).to_owned()),
                                    *value,
                                );
                            }
                        });
                    value.response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::ComboBox,
                            true,
                            format!(
                                "Sample attribute value; {}",
                                draft.metadata_filter_value.as_deref().unwrap_or("No value")
                            ),
                        )
                    });
                    if ui
                        .add_enabled(
                            draft.metadata_filter_value.is_some(),
                            egui::Button::new("Select matching tracks"),
                        )
                        .clicked()
                    {
                        draft.metadata_select_requested = true;
                    }
                });
                if values.len() > MAX_METADATA_FILTER_VALUES {
                    ui.colored_label(
                                    crate::theme::adapt(egui::Color32::from_rgb(150, 88, 20)),
                                    format!(
                                        "Showing the first {MAX_METADATA_FILTER_VALUES} of {} distinct filter values",
                                        values.len()
                                    ),
                                );
                }
            }
            ui.separator();
            ui.strong("Track/sample associations");
            for (id, name, sample_key, _) in &draft.metadata_track_rows {
                ui.horizontal_wrapped(|ui| {
                    let mut selected = draft.metadata_selected_tracks.contains(id);
                    let selection = ui.checkbox(&mut selected, "");
                    selection.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            true,
                            selected,
                            format!("Select {name} track"),
                        )
                    });
                    if selection.changed() {
                        if selected {
                            draft.metadata_selected_tracks.insert(*id);
                        } else {
                            draft.metadata_selected_tracks.remove(id);
                        }
                    }
                    ui.label(name);
                    ui.monospace(sample_key.as_deref().unwrap_or("Unassigned"));
                    if sample_key
                        .as_ref()
                        .is_some_and(|key| table.row(key).is_none())
                    {
                        ui.colored_label(
                            crate::theme::adapt(egui::Color32::DARK_RED),
                            "unresolved sample key",
                        );
                    }
                });
            }
            if !draft.metadata_selected_tracks.is_empty() {
                let selected_alignment_count = draft
                    .metadata_track_rows
                    .iter()
                    .filter(|(id, _, _, kind)| {
                        *kind == TrackKind::Alignment && draft.metadata_selected_tracks.contains(id)
                    })
                    .count();
                let selected_quantitative_count = draft
                    .metadata_track_rows
                    .iter()
                    .filter(|(id, _, _, kind)| {
                        *kind == TrackKind::Quantitative
                            && draft.metadata_selected_tracks.contains(id)
                    })
                    .count();
                let selected_auxiliary_kinds = draft
                    .metadata_track_rows
                    .iter()
                    .filter(|(id, _, _, kind)| {
                        *kind != TrackKind::Alignment && draft.metadata_selected_tracks.contains(id)
                    })
                    .map(|(_, _, _, kind)| *kind)
                    .collect::<Vec<_>>();
                let homogeneous_auxiliary =
                    selected_auxiliary_kinds.first().copied().filter(|kind| {
                        selected_auxiliary_kinds.len() > 1
                            && selected_auxiliary_kinds
                                .iter()
                                .all(|candidate| candidate == kind)
                            && matches!(
                                kind,
                                TrackKind::Variant
                                    | TrackKind::Mutation
                                    | TrackKind::Gwas
                                    | TrackKind::Quantitative
                                    | TrackKind::CopyNumber
                                    | TrackKind::Interaction
                            )
                    });
                ui.separator();
                ui.strong(format!(
                    "Bulk actions · {} selected tracks",
                    draft.metadata_selected_tracks.len()
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Show").clicked() {
                        draft.metadata_bulk_visibility = Some(true);
                    }
                    if ui.button("Hide").clicked() {
                        draft.metadata_bulk_visibility = Some(false);
                    }
                    if ui.button("Expand").clicked() {
                        draft.metadata_bulk_collapsed = Some(false);
                    }
                    if ui.button("Collapse").clicked() {
                        draft.metadata_bulk_collapsed = Some(true);
                    }
                    if ui.button("Rename to sample keys").clicked() {
                        draft.metadata_bulk_rename_requested = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::Slider::new(&mut draft.metadata_bulk_height, 40.0..=1_200.0)
                            .text("Height"),
                    );
                    if ui.button("Apply height").clicked() {
                        draft.metadata_bulk_height_requested = true;
                    }
                });
                if selected_alignment_count > 1
                                && ui
                                    .button("Copy all settings from first selected alignment")
                                    .on_hover_text(
                                        "Explicitly copies grouping, colours, filters, subtracks, and record limits to the other selected alignment tracks.",
                                    )
                                    .clicked()
                            {
                                draft.metadata_bulk_alignment_settings_requested = true;
                            }
                if let Some(kind) = homogeneous_auxiliary
                    && ui
                        .button(format!(
                            "Copy compatible {kind:?} appearance from first selected"
                        ))
                        .clicked()
                {
                    draft.metadata_bulk_auxiliary_appearance_requested = true;
                }
                if selected_quantitative_count > 0 {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Autoscale quantitative tracks").clicked() {
                            draft.metadata_bulk_quantitative_autoscale_requested = true;
                        }
                        if ui
                            .add_enabled(
                                selected_quantitative_count > 1,
                                egui::Button::new("Overlay quantitative tracks"),
                            )
                            .clicked()
                        {
                            draft.metadata_bulk_quantitative_overlay_requested = true;
                        }
                        if ui.button("Separate quantitative tracks").clicked() {
                            draft.metadata_bulk_quantitative_separate_requested = true;
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if draft.metadata_remove_armed {
                        if ui.button("Confirm remove selected tracks").clicked() {
                            draft.metadata_bulk_remove_requested = true;
                            draft.metadata_remove_armed = false;
                        }
                        if ui.button("Cancel").clicked() {
                            draft.metadata_remove_armed = false;
                        }
                    } else if ui
                        .button("Arm removal…")
                        .on_hover_text(
                            "Requires a second explicit confirmation before tracks are removed.",
                        )
                        .clicked()
                    {
                        draft.metadata_remove_armed = true;
                    }
                });
            }
            ui.separator();
            let visible_columns = table.columns.len().min(MAX_METADATA_VISIBLE_COLUMNS);
            ui.horizontal_wrapped(|ui| {
                ui.strong(&table.key_column);
                for column in table.columns.iter().take(visible_columns) {
                    ui.strong(column);
                }
            });
            egui::ScrollArea::vertical().max_height(360.0).show_rows(
                ui,
                20.0,
                table.rows.len(),
                |ui, rows| {
                    for row_index in rows {
                        let row = &table.rows[row_index];
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(&row.sample_key);
                            for value in row.values.iter().take(visible_columns) {
                                ui.label(bounded_preview(value, 80));
                            }
                        });
                    }
                },
            );
            if table.columns.len() > visible_columns {
                ui.label(format!(
                                "{} additional columns are retained in the session but hidden from this bounded preview",
                                table.columns.len() - visible_columns
                            ));
            }
        });
    }
    if draft.regions_open {
        crate::ui::docked::show_side(ui.ctx(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        draft.regions.len() < MAXIMUM_REGIONS_OF_INTEREST,
                        egui::Button::new("Add current view"),
                    )
                    .clicked()
                {
                    draft.add_current_region = true;
                }
                if ui.button("Import BED…").clicked() {
                    draft.region_import_requested = true;
                }
                if ui
                    .add_enabled(!draft.regions.is_empty(), egui::Button::new("Export BED…"))
                    .clicked()
                {
                    draft.region_export_requested = true;
                }
                if !draft.regions.is_empty() {
                    ui.weak(match draft.regions.len() {
                        1 => "1 region".to_owned(),
                        count => format!("{count} regions"),
                    })
                    .on_hover_text(format!(
                        "A project holds up to {MAXIMUM_REGIONS_OF_INTEREST} regions."
                    ));
                }
            });
            if draft.regions.is_empty() {
                ui.add_space(6.0);
                ui.weak(
                    "No regions yet. Add the view you are looking at, draw one with \
                         Regions › Draw a region, or import a BED file.",
                );
            }
            // The list may hold 100,000 regions: only the rows in view are laid out.
            let row_height = region_row_height(ui);
            let mut requests = RowRequests::default();
            let regions = &mut draft.regions;
            egui::ScrollArea::vertical()
                .id_salt("regions-of-interest-list")
                .auto_shrink(false)
                .show_rows(ui, row_height, regions.len(), |ui, rows| {
                    for region in &mut regions[rows] {
                        fixed_height_row(ui, row_height, |ui| {
                            region_row_contents(ui, region, &mut requests);
                        });
                    }
                });
            if requests.go.is_some() {
                draft.managed_locus_requested = requests.go;
            }
            if requests.relocate.is_some() {
                draft.region_to_relocate = requests.relocate;
            }
            if requests.command.is_some() {
                draft.region_command = requests.command;
            }
            if requests.delete.is_some() {
                draft.region_to_delete = requests.delete;
            }
        });
    }
    if draft.review_open {
        crate::ui::docked::show_side(ui.ctx(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        draft.review_items.len() < MAXIMUM_REVIEW_ITEMS,
                        egui::Button::new("Add current locus"),
                    )
                    .clicked()
                {
                    draft.add_current_review = true;
                }
                if ui
                    .add_enabled(
                        !draft.review_items.is_empty(),
                        egui::Button::new("Previous"),
                    )
                    .clicked()
                {
                    draft.previous_review_requested = true;
                }
                if ui
                    .add_enabled(!draft.review_items.is_empty(), egui::Button::new("Next"))
                    .clicked()
                {
                    draft.next_review_requested = true;
                }
                if ui.button("Import TSV…").clicked() {
                    draft.review_import_requested = true;
                }
                if ui
                    .add_enabled(
                        !draft.review_items.is_empty(),
                        egui::Button::new("Export TSV…"),
                    )
                    .clicked()
                {
                    draft.review_export_requested = true;
                }
            });
            if draft.review_items.is_empty() {
                ui.add_space(6.0);
                ui.weak(
                    "Nothing to review yet. Add the locus you are looking at, or import a \
                         TSV of loci. Each item keeps a status and a note as you work through \
                         the list.",
                );
            } else {
                // The filter has a line of its own. A combo box is a row of widgets, which a
                // wrapping row of buttons does not wrap, so there it ran past the panel's edge.
                let count = draft.review_items.len();
                let filter = &mut draft.review_status_filter;
                row_line(
                    ui,
                    |ui| {
                        ui.weak(match count {
                            1 => "1 item".to_owned(),
                            count => format!("{count} items"),
                        })
                        .on_hover_text(format!(
                            "A project holds up to {MAXIMUM_REVIEW_ITEMS} review items."
                        ));
                    },
                    |ui| {
                        let shown = egui::ComboBox::from_id_salt("review-status-filter")
                            .width(140.0_f32.min(ui.available_width()))
                            .selected_text(match *filter {
                                None => "Show: all",
                                Some(ReviewStatus::Pending) => "Show: pending",
                                Some(ReviewStatus::InProgress) => "Show: in progress",
                                Some(ReviewStatus::Complete) => "Show: complete",
                                Some(ReviewStatus::Skipped) => "Show: skipped",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(filter, None, "All");
                                for (status, label) in [
                                    (ReviewStatus::Pending, "Pending"),
                                    (ReviewStatus::InProgress, "In progress"),
                                    (ReviewStatus::Complete, "Complete"),
                                    (ReviewStatus::Skipped, "Skipped"),
                                ] {
                                    ui.selectable_value(filter, Some(status), label);
                                }
                            });
                        shown
                            .response
                            .on_hover_text("Show only the items with this status.")
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::ComboBox,
                                    true,
                                    "Status filter",
                                )
                            });
                    },
                );
            }
            // Up to 100,000 items: only the rows in view are laid out.
            let visible = filtered_review_indices(&draft.review_items, draft.review_status_filter);
            let notes_height = review_notes_height(ui);
            let row_height = review_row_height(ui);
            let mut requests = RowRequests::default();
            let items = &mut draft.review_items;
            egui::ScrollArea::vertical()
                .id_salt("review-queue-list")
                .auto_shrink(false)
                .show_rows(ui, row_height, visible.len(), |ui, rows| {
                    for &index in &visible[rows] {
                        fixed_height_row(ui, row_height, |ui| {
                            review_row_contents(ui, &mut items[index], notes_height, &mut requests);
                        });
                    }
                });
            if requests.go.is_some() {
                draft.managed_locus_requested = requests.go;
            }
            if requests.relocate.is_some() {
                draft.review_to_relocate = requests.relocate;
            }
            if requests.delete.is_some() {
                draft.review_to_delete = requests.delete;
            }
        });
    }
}

/// Height of one line of controls in a list row.
fn row_line_height(ui: &egui::Ui) -> f32 {
    ui.spacing()
        .interact_size
        .y
        .max(ui.text_style_height(&egui::TextStyle::Body) + 6.0)
}

/// Height of a list row of `lines` lines of controls and `extra` points more.
fn row_height(ui: &egui::Ui, lines: u8, extra: f32) -> f32 {
    f32::from(lines) * (row_line_height(ui) + ui.spacing().item_spacing.y) + extra + 6.0
}

fn region_row_height(ui: &egui::Ui) -> f32 {
    row_height(ui, 2, 0.0)
}

/// Height of the box a review item's notes scroll in.
fn review_notes_height(ui: &egui::Ui) -> f32 {
    2.0 * ui.text_style_height(&egui::TextStyle::Body) + 10.0
}

fn review_row_height(ui: &egui::Ui) -> f32 {
    row_height(ui, 3, review_notes_height(ui) + ui.spacing().item_spacing.y)
}

/// What the rows of a list asked for this frame.
#[derive(Default)]
struct RowRequests {
    go: Option<String>,
    relocate: Option<u64>,
    delete: Option<u64>,
    command: Option<(u64, crate::workspace::region_tools::RegionCommand)>,
}

/// One line of a list row, exactly as wide as the list. `trailing` adds the controls at the
/// right-hand end, rightmost first; `filling` then has the width that is left, so a row never
/// depends on how its controls happen to wrap. The lists sit in a panel that can be 300 points
/// wide, where a row of controls laid out in a line does not fit.
fn row_line(
    ui: &mut egui::Ui,
    trailing: impl FnOnce(&mut egui::Ui),
    filling: impl FnOnce(&mut egui::Ui),
) {
    let size = egui::vec2(ui.available_width(), row_line_height(ui));
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            trailing(ui);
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

/// A one-line text box as wide as the space left, named by `name` for a screen reader and by
/// the same words as a hint while it is empty.
fn filling_text_edit(ui: &mut egui::Ui, text: &mut String, name: &'static str) -> egui::Response {
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(ui.available_width())
            .hint_text(name),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
    response
}

/// A place, shortened with an ellipsis when the list is narrow; the whole of it on hover.
fn locus_label(ui: &mut egui::Ui, locus: &str) {
    ui.add(egui::Label::new(egui::RichText::new(locus).monospace()).truncate())
        .on_hover_text(locus);
}

/// One region of interest: its name and colour, then its place and what can be done with it.
fn region_row_contents(
    ui: &mut egui::Ui,
    region: &mut RegionOfInterest,
    requests: &mut RowRequests,
) {
    let locus = format!(
        "{}:{}-{}",
        region.locus.contig,
        region.locus.start.saturating_add(1),
        region.locus.end
    );
    let color_name = format!("Colour for region {}", region.name);
    row_line(
        ui,
        |ui| {
            let mut color = egui::Color32::from_rgba_unmultiplied(
                region.color[0],
                region.color[1],
                region.color[2],
                region.color[3],
            );
            let color_button = ui.color_edit_button_srgba(&mut color);
            color_button.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, color_name.clone())
            });
            if color_button.changed() {
                region.color = color.to_array();
            }
        },
        |ui| {
            filling_text_edit(ui, &mut region.name, "Name");
        },
    );
    row_line(
        ui,
        |ui| {
            ui.menu_button("More", |ui| {
                use crate::workspace::region_tools::RegionCommand;
                use rgv_core::CopyNumberSortMode;
                if ui
                    .button("Use current view")
                    .on_hover_text("Moves this region to the place on screen.")
                    .clicked()
                {
                    requests.relocate = Some(region.id);
                    ui.close();
                }
                if ui
                    .button("Copy sequence")
                    .on_hover_text(
                        "The forward-strand reference bases of the region. Goes to the \
                         region first if its bases are not loaded.",
                    )
                    .clicked()
                {
                    requests.command = Some((region.id, RegionCommand::CopySequence));
                    ui.close();
                }
                ui.separator();
                ui.label("Sort copy-number samples by this region");
                for (label, mode) in [
                    ("Most amplified first", CopyNumberSortMode::Amplification),
                    ("Most deleted first", CopyNumberSortMode::Deletion),
                    ("Back to file order", CopyNumberSortMode::FileOrder),
                ] {
                    if ui.button(label).clicked() {
                        requests.command = Some((region.id, RegionCommand::SortSamples(mode)));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Delete").clicked() {
                    requests.delete = Some(region.id);
                    ui.close();
                }
            });
            if ui.button("Go").clicked() {
                requests.go = Some(locus.clone());
            }
        },
        |ui| locus_label(ui, &locus),
    );
}

/// One review item: its label and status, its place, who it is assigned to, and its notes.
fn review_row_contents(
    ui: &mut egui::Ui,
    item: &mut ReviewItem,
    notes_height: f32,
    requests: &mut RowRequests,
) {
    row_line(
        ui,
        |ui| {
            let status = egui::ComboBox::from_id_salt(("review-status", item.id))
                .width(96.0)
                .selected_text(review_status_label(item.status))
                .show_ui(ui, |ui| {
                    for status in [
                        ReviewStatus::Pending,
                        ReviewStatus::InProgress,
                        ReviewStatus::Complete,
                        ReviewStatus::Skipped,
                    ] {
                        ui.selectable_value(&mut item.status, status, review_status_label(status));
                    }
                });
            status.response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::ComboBox,
                    true,
                    format!("Review status; {}", review_status_label(item.status)),
                )
            });
        },
        |ui| {
            filling_text_edit(ui, &mut item.label, "Label");
        },
    );
    let locus = session_locus_text(&item.locus);
    row_line(
        ui,
        |ui| {
            if ui.button("Go").clicked() {
                requests.go = Some(format!(
                    "{}:{}-{}",
                    item.locus.contig,
                    item.locus.start.saturating_add(1),
                    item.locus.end
                ));
            }
        },
        |ui| locus_label(ui, &locus),
    );
    row_line(
        ui,
        |ui| {
            ui.menu_button("More", |ui| {
                if ui
                    .button("Use current view")
                    .on_hover_text("Moves this item to the place on screen.")
                    .clicked()
                {
                    requests.relocate = Some(item.id);
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    requests.delete = Some(item.id);
                    ui.close();
                }
            });
        },
        |ui| {
            let assignment = item.assignment.get_or_insert_default();
            filling_text_edit(ui, assignment, "Assigned to");
            if assignment.trim().is_empty() {
                item.assignment = None;
            }
        },
    );
    // Notes of any length scroll inside a fixed-height box so every row has the same height.
    egui::ScrollArea::vertical()
        .id_salt(("review-notes", item.id))
        .max_height(notes_height)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut item.notes)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Notes"),
            )
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Notes"));
        });
}

/// Indices of the review items shown under `filter`, in list order.
pub(crate) fn filtered_review_indices(
    items: &[ReviewItem],
    filter: Option<ReviewStatus>,
) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| filter.is_none_or(|status| item.status == status))
        .map(|(index, _)| index)
        .collect()
}

/// Lays `contents` out in exactly `height` points so `ScrollArea::show_rows` can skip rows that
/// are out of view. A rule separates the row from the one above it. Returns the row's rectangle
/// and the space its contents took, which fits inside it when the row is laid out correctly.
fn fixed_height_row(
    ui: &mut egui::Ui,
    height: f32,
    contents: impl FnOnce(&mut egui::Ui),
) -> (egui::Rect, egui::Rect) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(0.0, 3.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    row.set_clip_rect(rect.intersect(ui.clip_rect()));
    contents(&mut row);
    (rect, row.min_rect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::SessionLocus;

    fn region(id: u64) -> RegionOfInterest {
        RegionOfInterest {
            id,
            name: format!("Region {id}"),
            locus: SessionLocus {
                contig: "chr1".to_owned(),
                start: id * 100,
                end: id * 100 + 50,
            },
            color: [45, 92, 175, 48],
        }
    }

    fn review(id: u64, status: ReviewStatus) -> ReviewItem {
        ReviewItem {
            id,
            label: format!("Item {id}"),
            locus: SessionLocus {
                contig: "chr1".to_owned(),
                start: id * 100,
                end: id * 100 + 50,
            },
            status,
            notes: String::new(),
            assignment: None,
        }
    }

    /// Number of widgets laid out when the dialogs are shown for a few frames.
    fn laid_out_nodes(draft: &mut WorkspaceDialogDraft) -> usize {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut nodes = 0;
        for _ in 0..3 {
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..egui::RawInput::default()
                },
                |ui| {
                    // The shell says where a side tab is drawn; without it nothing is.
                    crate::ui::docked::set_side_rect(
                        ui.ctx(),
                        Some(egui::Rect::from_min_size(
                            egui::pos2(920.0, 60.0),
                            egui::vec2(360.0, 700.0),
                        )),
                    );
                    show_workspace_dialogs(ui, draft);
                },
            );
            if let Some(update) = output.platform_output.accesskit_update {
                nodes = nodes.max(update.nodes.len());
            }
        }
        nodes
    }

    #[test]
    fn region_list_lays_out_only_the_rows_in_view() {
        let mut small = WorkspaceDialogDraft {
            regions_open: true,
            regions: (1..=3).map(region).collect(),
            ..WorkspaceDialogDraft::default()
        };
        let small_nodes = laid_out_nodes(&mut small);
        let mut large = WorkspaceDialogDraft {
            regions_open: true,
            regions: (1..=100_000).map(region).collect(),
            ..WorkspaceDialogDraft::default()
        };
        let large_nodes = laid_out_nodes(&mut large);
        assert!(small_nodes > 0);
        assert!(
            large_nodes < small_nodes + 400,
            "100,000 regions laid out {large_nodes} widgets (3 regions: {small_nodes})"
        );
        assert_eq!(
            large.regions.len(),
            100_000,
            "rows out of view are untouched"
        );
    }

    #[test]
    fn review_queue_lays_out_only_the_rows_in_view() {
        let mut large = WorkspaceDialogDraft {
            review_open: true,
            review_items: (1..=100_000)
                .map(|id| review(id, ReviewStatus::Pending))
                .collect(),
            ..WorkspaceDialogDraft::default()
        };
        let nodes = laid_out_nodes(&mut large);
        assert!(nodes > 0);
        assert!(
            nodes < 1_000,
            "100,000 review items laid out {nodes} widgets"
        );
    }

    /// The row's rectangle and the space its contents took, in a list `width` points wide.
    fn row_fit(
        width: f32,
        row_height: impl Fn(&egui::Ui) -> f32,
        mut contents: impl FnMut(&mut egui::Ui),
    ) -> (egui::Rect, egui::Rect) {
        let context = egui::Context::default();
        let mut fit = (egui::Rect::NOTHING, egui::Rect::NOTHING);
        for _ in 0..3 {
            let _ = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..egui::RawInput::default()
                },
                |ui| {
                    let list =
                        egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(width, 600.0));
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(list)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            let height = row_height(ui);
                            fit = fixed_height_row(ui, height, &mut contents);
                        },
                    );
                },
            );
        }
        fit
    }

    fn assert_fits(what: &str, width: f32, (row, used): (egui::Rect, egui::Rect)) {
        assert!(
            used.right() <= row.right() + 0.5 && used.bottom() <= row.bottom() + 0.5,
            "{what} at {width} points wide: contents took {used:?}, the row is {row:?}"
        );
    }

    /// The lists sit in the right-hand panel, which is 300 to 560 points wide.
    const LIST_WIDTHS: [f32; 4] = [262.0, 330.0, 420.0, 540.0];

    /// How far the content of the open side tab runs past a panel `width` points wide.
    fn side_tab_overflow(draft: &mut WorkspaceDialogDraft, width: f32) -> f32 {
        let context = egui::Context::default();
        let side = egui::Rect::from_min_size(egui::pos2(900.0, 60.0), egui::vec2(width, 700.0));
        for _ in 0..3 {
            let _ = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1600.0, 800.0),
                    )),
                    ..egui::RawInput::default()
                },
                |ui| {
                    crate::ui::docked::set_side_rect(ui.ctx(), Some(side));
                    show_workspace_dialogs(ui, draft);
                },
            );
        }
        let used = crate::ui::docked::side_used_rect(&context).expect("the side tab was drawn");
        used.right() - side.right()
    }

    #[test]
    fn the_review_tab_stays_inside_the_panel_at_every_width() {
        for width in [284.0, 344.0, 544.0] {
            for items in [0, 3] {
                let mut draft = WorkspaceDialogDraft {
                    review_open: true,
                    review_items: (1..=items)
                        .map(|id| review(id, ReviewStatus::Pending))
                        .collect(),
                    ..WorkspaceDialogDraft::default()
                };
                let overflow = side_tab_overflow(&mut draft, width);
                assert!(
                    overflow <= 0.5,
                    "with {items} items in a panel {width} points wide, the Review tab runs \
                     {overflow} points past its right edge"
                );
            }
        }
    }

    #[test]
    fn the_regions_tab_stays_inside_the_panel_at_every_width() {
        for width in [284.0, 344.0, 544.0] {
            for regions in [0, 3] {
                let mut draft = WorkspaceDialogDraft {
                    regions_open: true,
                    regions: (1..=regions).map(region).collect(),
                    ..WorkspaceDialogDraft::default()
                };
                let overflow = side_tab_overflow(&mut draft, width);
                assert!(
                    overflow <= 0.5,
                    "with {regions} regions in a panel {width} points wide, the Regions tab \
                     runs {overflow} points past its right edge"
                );
            }
        }
    }

    #[test]
    fn a_review_item_fits_its_row_at_every_panel_width() {
        for width in LIST_WIDTHS {
            let mut item = review(1, ReviewStatus::InProgress);
            item.locus = SessionLocus {
                contig: "chr20".to_owned(),
                start: 58_830_000,
                end: 58_920_000,
            };
            item.label = "A long label for a locus that needs a second look".to_owned();
            item.assignment = Some("Somebody with a long name".to_owned());
            let mut requests = RowRequests::default();
            let fit = row_fit(width, review_row_height, |ui| {
                let notes = review_notes_height(ui);
                review_row_contents(ui, &mut item, notes, &mut requests);
            });
            assert_fits("a review item", width, fit);
        }
    }

    #[test]
    fn a_region_fits_its_row_at_every_panel_width() {
        for width in LIST_WIDTHS {
            let mut item = region(1);
            item.locus = SessionLocus {
                contig: "chr20".to_owned(),
                start: 58_830_000,
                end: 58_920_000,
            };
            let mut requests = RowRequests::default();
            let fit = row_fit(width, region_row_height, |ui| {
                region_row_contents(ui, &mut item, &mut requests)
            });
            assert_fits("a region", width, fit);
        }
    }

    #[test]
    fn review_filter_selects_matching_items_in_order() {
        let items = vec![
            review(1, ReviewStatus::Pending),
            review(2, ReviewStatus::Complete),
            review(3, ReviewStatus::Pending),
        ];
        assert_eq!(filtered_review_indices(&items, None), vec![0, 1, 2]);
        assert_eq!(
            filtered_review_indices(&items, Some(ReviewStatus::Pending)),
            vec![0, 2]
        );
        assert!(filtered_review_indices(&items, Some(ReviewStatus::Skipped)).is_empty());
    }
}
