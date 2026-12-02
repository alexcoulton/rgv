//! The gene lists window: the user's lists of gene names and loci, and opening one as panels a
//! page at a time.

use rgv_core::{GeneList, MAXIMUM_VIEW_PANELS, gene_list_page, gene_list_page_count};

/// Panels a page opens until the user chooses otherwise.
pub(crate) const DEFAULT_GENE_LIST_PAGE_SIZE: usize = 4;

/// The window's state, and what it asked for this frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GeneListsUi {
    pub(crate) open: bool,
    pub(crate) selected: Option<usize>,
    /// The page of the selected list that was last opened, from 0.
    pub(crate) page: usize,
    /// Panels to a page; 0 until first shown.
    pub(crate) page_size: usize,
    /// The selected list's entries as edited, one to a line.
    pub(crate) editor: String,
    /// The list `editor` holds the entries of.
    pub(crate) editor_list: Option<usize>,
    pub(crate) new_name: String,
    pub(crate) filter: String,
    // Requests, taken when the frame commits.
    pub(crate) import_requested: bool,
    pub(crate) open_page_requested: bool,
    pub(crate) delete_requested: Option<usize>,
    pub(crate) save_editor_requested: bool,
    pub(crate) new_list_requested: bool,
}

impl GeneListsUi {
    pub(crate) fn page_size(&self) -> usize {
        match self.page_size {
            0 => DEFAULT_GENE_LIST_PAGE_SIZE,
            size => size.clamp(1, MAXIMUM_VIEW_PANELS),
        }
    }

    /// Forgets the requests of the frame that has been committed.
    pub(crate) fn without_requests(mut self) -> Self {
        self.import_requested = false;
        self.open_page_requested = false;
        self.delete_requested = None;
        self.save_editor_requested = false;
        self.new_list_requested = false;
        self
    }
}

/// `Page 2 of 6 · BRAF, TP53, KRAS, EGFR`: what a page of a list holds.
pub(crate) fn page_summary(entries: &[String], page: usize, page_size: usize) -> String {
    let pages = gene_list_page_count(entries.len(), page_size);
    let page = page.min(pages - 1);
    format!(
        "Page {} of {pages} · {}",
        page + 1,
        gene_list_page(entries, page, page_size).join(", ")
    )
}

pub(crate) fn show_gene_lists(
    context: &egui::Context,
    state: &mut GeneListsUi,
    lists: &[GeneList],
) {
    if !state.open {
        return;
    }
    if state.selected.is_some_and(|index| index >= lists.len()) {
        state.selected = None;
    }
    if state.editor_list != state.selected {
        state.editor = state
            .selected
            .and_then(|index| lists.get(index))
            .map(GeneList::entries_text)
            .unwrap_or_default();
        state.editor_list = state.selected;
        state.page = 0;
    }
    let mut open = state.open;
    egui::Window::new("Gene lists")
        .open(&mut open)
        .default_width(640.0)
        .default_height(420.0)
        .show(context, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("Import…")
                    .on_hover_text(
                        "A .gmt file (one list to a line), a .grp file (one gene to a line), \
                         a BED file of loci, or any text of names and loci.",
                    )
                    .clicked()
                {
                    state.import_requested = true;
                }
                ui.separator();
                let name = ui.add(
                    egui::TextEdit::singleline(&mut state.new_name)
                        .hint_text("New list name")
                        .desired_width(160.0),
                );
                let entered =
                    name.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if (ui
                    .add_enabled(
                        !state.new_name.trim().is_empty(),
                        egui::Button::new("New list"),
                    )
                    .clicked()
                    || entered)
                    && !state.new_name.trim().is_empty()
                {
                    state.new_list_requested = true;
                }
            });
            ui.separator();
            ui.columns(2, |columns| {
                let ui = &mut columns[0];
                ui.add(
                    egui::TextEdit::singleline(&mut state.filter)
                        .hint_text("Filter lists")
                        .desired_width(f32::INFINITY),
                );
                let filter = state.filter.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("gene-lists")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if lists.is_empty() {
                            ui.weak("No gene lists yet. Import a file or make a new list.");
                        }
                        for (index, list) in lists.iter().enumerate() {
                            if !filter.is_empty()
                                && !list.name.to_lowercase().contains(&filter)
                                && !list.group.to_lowercase().contains(&filter)
                            {
                                continue;
                            }
                            let label = if list.group.is_empty() {
                                format!("{} · {}", list.name, list.entries.len())
                            } else {
                                format!("{} · {} · {}", list.name, list.entries.len(), list.group)
                            };
                            if ui
                                .selectable_label(state.selected == Some(index), label)
                                .on_hover_text(&list.description)
                                .clicked()
                            {
                                state.selected = Some(index);
                            }
                        }
                    });
                let ui = &mut columns[1];
                let Some((index, list)) = state
                    .selected
                    .and_then(|index| lists.get(index).map(|list| (index, list)))
                else {
                    ui.weak("Choose a list to open or edit it.");
                    return;
                };
                ui.strong(&list.name);
                if !list.description.is_empty() {
                    ui.label(&list.description);
                }
                let page_size = state.page_size();
                let pages = gene_list_page_count(list.entries.len(), page_size);
                state.page = state.page.min(pages - 1);
                ui.horizontal(|ui| {
                    ui.label("Panels to a page");
                    let mut size = page_size;
                    if ui
                        .add(egui::DragValue::new(&mut size).range(1..=MAXIMUM_VIEW_PANELS))
                        .changed()
                    {
                        state.page_size = size;
                        state.page = 0;
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            state.page > 0,
                            crate::ui::icons::IconButton::new(
                                crate::ui::icons::AppIcon::Previous,
                                "Open the previous page",
                            ),
                        )
                        .on_hover_text("Open the previous page")
                        .clicked()
                    {
                        state.page -= 1;
                        state.open_page_requested = true;
                    }
                    if ui
                        .add_enabled(
                            !list.entries.is_empty(),
                            egui::Button::new("Open as panels"),
                        )
                        .clicked()
                    {
                        state.open_page_requested = true;
                    }
                    if ui
                        .add_enabled(
                            state.page + 1 < pages,
                            crate::ui::icons::IconButton::new(
                                crate::ui::icons::AppIcon::Next,
                                "Open the next page",
                            ),
                        )
                        .on_hover_text("Open the next page")
                        .clicked()
                    {
                        state.page += 1;
                        state.open_page_requested = true;
                    }
                });
                ui.label(page_summary(&list.entries, state.page, state.page_size()));
                ui.separator();
                ui.label("Gene names and loci, one to a line");
                egui::ScrollArea::vertical()
                    .id_salt("gene-list-entries")
                    .max_height((ui.available_height() - 36.0).max(60.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.editor)
                                .desired_width(f32::INFINITY)
                                .desired_rows(8),
                        );
                    });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            state.editor != list.entries_text(),
                            egui::Button::new("Save changes"),
                        )
                        .clicked()
                    {
                        state.save_editor_requested = true;
                    }
                    if ui.button("Delete list").clicked() {
                        state.delete_requested = Some(index);
                    }
                });
            });
        });
    state.open = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_where_it_is_and_what_it_holds() {
        let entries = ["A", "B", "C", "D", "E"].map(str::to_owned).to_vec();
        assert_eq!(page_summary(&entries, 0, 2), "Page 1 of 3 · A, B");
        assert_eq!(page_summary(&entries, 2, 2), "Page 3 of 3 · E");
        assert_eq!(page_summary(&entries, 7, 2), "Page 3 of 3 · E");
    }

    #[test]
    fn the_page_size_starts_at_the_default_and_stays_within_the_panel_limit() {
        let mut state = GeneListsUi::default();
        assert_eq!(state.page_size(), DEFAULT_GENE_LIST_PAGE_SIZE);
        state.page_size = 500;
        assert_eq!(state.page_size(), MAXIMUM_VIEW_PANELS);
    }
}
