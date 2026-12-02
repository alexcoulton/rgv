//! Commits what the gene lists window asked for: importing a file, making, editing and
//! deleting lists (kept in the user's settings), and opening a page of a list as panels.

use rgv_core::{GeneList, MAXIMUM_GENE_LISTS, gene_list_page, merge_gene_lists, parse_gene_lists};

use super::state::ShellFrame;
use crate::Viewer;

/// The largest gene list file read.
const MAXIMUM_GENE_LIST_FILE_BYTES: u64 = 32 * 1024 * 1024;

impl Viewer {
    pub(super) fn apply_gene_list_requests(&mut self, st: &mut ShellFrame) {
        if let Some((track_id, column)) = st.sample_strip_sort.take() {
            self.deferred_sample_sorts.push(
                crate::workspace::region_tools::DeferredSampleSort::Attribute(track_id, column),
            );
        }
        if let Some(how) = st.lists.metadata_arrange_requested.take() {
            self.arrange_tracks_by_attribute(st.lists.metadata_filter_column, how);
        }
        // The rest of an IGV-style command line, opened once the window is up: each file as
        // a drop of it would be, then given its name.
        for (path, name) in std::mem::take(&mut self.launch_files) {
            let before = self
                .session
                .tracks
                .tracks()
                .iter()
                .map(|track| track.id)
                .collect::<std::collections::BTreeSet<_>>();
            self.handle_dropped_file(&path);
            if let Some(name) = name {
                let added = self
                    .session
                    .tracks
                    .tracks()
                    .iter()
                    .map(|track| track.id)
                    .filter(|id| !before.contains(id))
                    .collect::<Vec<_>>();
                for track_id in added {
                    if let Err(error) = self.apply_automation_option(
                        &rgv_automation::AutomationOptionScope::Track { track_id },
                        "name",
                        &serde_json::json!(name),
                    ) {
                        self.report_warning(format!("{}: {error}", path.display()));
                    }
                }
            }
        }
        if std::mem::take(&mut st.commands.igv_batch_requested)
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("IGV batch scripts", &["txt", "bat", "batch", "igv"])
                .add_filter("All files", &["*"])
                .pick_file()
        {
            self.run_igv_batch_script(&path);
        }
        if std::mem::take(&mut st.commands.export_igv_session_requested)
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("rgv-session.igv.json")
                .add_filter("IGV session", &["json"])
                .save_file()
        {
            self.export_igv_session(path);
        }
        if std::mem::take(&mut st.commands.reload_tracks_requested) {
            self.reload_tracks_from_disk();
        }
        let mut state = std::mem::take(&mut st.gene_lists);
        if state.import_requested
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Gene lists", &["gmt", "grp", "bed", "txt"])
                .add_filter("All files", &["*"])
                .pick_file()
        {
            self.import_gene_list_file(&path);
        }
        if state.new_list_requested {
            let name = state.new_name.trim().to_owned();
            if let Some(index) = self.add_gene_list(GeneList::from_text(&name, "")) {
                state.selected = Some(index);
                state.new_name.clear();
            }
        }
        if state.save_editor_requested
            && let Some(list) = state
                .selected
                .and_then(|index| self.session.settings.gene_lists.get_mut(index))
        {
            list.set_entries_from_text(&state.editor);
            state.editor = list.entries_text();
            self.session.data_status =
                format!("Saved {} ({} entries)", list.name, list.entries.len());
            self.persist_settings();
        }
        if let Some(index) = state.delete_requested
            && index < self.session.settings.gene_lists.len()
        {
            let removed = self.session.settings.gene_lists.remove(index);
            self.session.data_status = format!("Deleted the gene list {}", removed.name);
            state.selected = None;
            state.editor_list = None;
            self.persist_settings();
        }
        if state.open_page_requested
            && let Some(index) = state.selected
        {
            self.open_gene_list_page(index, state.page, state.page_size());
        }
        self.gene_lists_ui = state.without_requests();
    }

    /// Reads the tracks' files again and says how it went.
    pub(crate) fn reload_tracks_from_disk(&mut self) {
        match self.reload_auxiliary_tracks() {
            Ok(0) => {
                "No annotation tracks are open to reload".clone_into(&mut self.session.data_status);
            }
            Ok(count) => {
                self.session.data_status = format!(
                    "Reloaded {count} track{} from disk",
                    if count == 1 { "" } else { "s" }
                );
            }
            Err(error) => self.report_error(error.to_string()),
        }
        self.window.request_redraw();
    }

    /// Adds `list` to the user's lists, replacing one of the same name. Returns its place.
    pub(crate) fn add_gene_list(&mut self, list: GeneList) -> Option<usize> {
        if list.name.is_empty() {
            self.report_error("A gene list needs a name");
            return None;
        }
        let lists = &mut self.session.settings.gene_lists;
        let place = lists
            .iter()
            .position(|existing| existing.name == list.name && existing.group == list.group);
        if place.is_none() && lists.len() >= MAXIMUM_GENE_LISTS {
            self.report_error(format!(
                "Cannot add another gene list: the limit of {MAXIMUM_GENE_LISTS} was reached"
            ));
            return None;
        }
        let name = list.name.clone();
        let (merged, _) = merge_gene_lists(lists, vec![list]);
        debug_assert_eq!(merged, 1);
        let index = place.unwrap_or(self.session.settings.gene_lists.len() - 1);
        self.session.data_status = format!("Saved the gene list {name}");
        self.persist_settings();
        Some(index)
    }

    /// Reads the gene lists of a file into the user's lists.
    pub(crate) fn import_gene_list_file(&mut self, path: &std::path::Path) {
        let display = path.display().to_string();
        let text = std::fs::metadata(path)
            .map_err(|error| error.to_string())
            .and_then(|metadata| {
                if metadata.len() > MAXIMUM_GENE_LIST_FILE_BYTES {
                    Err(format!(
                        "it is larger than {} MiB",
                        MAXIMUM_GENE_LIST_FILE_BYTES / (1024 * 1024)
                    ))
                } else {
                    std::fs::read_to_string(path).map_err(|error| error.to_string())
                }
            });
        match text {
            Ok(text) => self.import_gene_list_text(&display, &text),
            Err(error) => self.report_error(format!("Could not read {display}: {error}")),
        }
    }

    /// Reads the gene lists of `text`, as a file named `file_name` holds them.
    pub(crate) fn import_gene_list_text(&mut self, file_name: &str, text: &str) {
        match parse_gene_lists(file_name, text) {
            Ok(lists) => {
                let (merged, omitted) =
                    merge_gene_lists(&mut self.session.settings.gene_lists, lists);
                self.session.data_status = format!(
                    "Imported {merged} gene list{} from {file_name}",
                    if merged == 1 { "" } else { "s" }
                );
                if omitted > 0 {
                    self.report_warning(format!(
                        "{omitted} gene lists were not imported: the limit of \
                         {MAXIMUM_GENE_LISTS} was reached"
                    ));
                }
                self.persist_settings();
            }
            Err(error) => self.report_error(error),
        }
    }

    /// Opens page `page` of the user's list `index` as panels, `page_size` to a page.
    pub(crate) fn open_gene_list_page(&mut self, index: usize, page: usize, page_size: usize) {
        let Some(list) = self.session.settings.gene_lists.get(index) else {
            return;
        };
        let entries = gene_list_page(&list.entries, page, page_size);
        if entries.is_empty() {
            self.session.data_status = format!("{} is empty", list.name);
            return;
        }
        let expression = entries.join(" ");
        self.open_names_as_panels(&expression);
    }
}
