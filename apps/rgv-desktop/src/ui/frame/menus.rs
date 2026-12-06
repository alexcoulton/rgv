//! Application menu bar.

use crate::ui::frame::{ShellFrame, alignment_subtrack_menu};
use crate::ui::{MENU_HEIGHT, TrackFrameKey};
use crate::{Viewer, ui};

impl Viewer {
    pub(super) fn show_application_menu(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        egui::Panel::top("application-menu")
            .exact_size(MENU_HEIGHT)
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("File", |ui| Self::file_menu_ui(ui, st));
                    ui.menu_button("Edit", |ui| Self::edit_menu_ui(ui, st));
                    ui.menu_button("Genomes", |ui| self.genomes_menu_ui(ui, st));
                    ui.menu_button("View", |ui| Self::view_menu_ui(ui, st));
                    ui.menu_button("Tracks", |ui| self.tracks_menu_ui(ui, st));
                    ui.menu_button("Regions", |ui| Self::regions_menu_ui(ui, st));
                    ui.menu_button("Tools", |ui| Self::tools_menu_ui(ui, st));
                    ui.menu_button("Help", Self::help_menu_ui);
                });
            });
    }

    pub(super) fn view_menu_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let command_key = st.commands.command_key;
        if ui
            .add(egui::Button::new("New Tab").shortcut_text(format!("{command_key}+T")))
            .clicked()
        {
            st.tab_strip.request = Some(crate::ui::frame::tab_strip::TabRequest::New);
            ui.close();
        }
        if ui
            .add_enabled(
                st.tab_strip.tabs.len() > 1,
                egui::Button::new("Close Tab").shortcut_text(format!("{command_key}+W")),
            )
            .clicked()
        {
            if let Some(index) = st.tab_strip.tabs.iter().position(|tab| tab.current) {
                st.tab_strip.request = Some(crate::ui::frame::tab_strip::TabRequest::Close(index));
            }
            ui.close();
        }
        if ui
            .add_enabled(
                st.tab_strip.can_reopen,
                egui::Button::new("Reopen Closed Tab")
                    .shortcut_text(format!("Shift+{command_key}+T")),
            )
            .clicked()
        {
            st.tab_strip.request = Some(crate::ui::frame::tab_strip::TabRequest::Reopen);
            ui.close();
        }
        if ui
            .button("Compare Splicing in New Tab")
            .on_hover_text(
                "Every RNA-seq track over the selected gene, or the gene at the middle of the \
                 view: coverage and junction counts side by side, with introns squeezed",
            )
            .clicked()
        {
            st.tab_strip.request = Some(crate::ui::frame::tab_strip::TabRequest::Splicing);
            ui.close();
        }
        ui.separator();
        if ui.button("Sample metadata").clicked() {
            st.lists.metadata_open = true;
            ui.close();
        }
        if ui.button("Diagnostics").clicked() {
            st.commands.diagnostics_open = true;
            ui.close();
        }
        ui.checkbox(&mut st.properties_expanded, "Side panel");
        ui.checkbox(&mut st.commands.cursor_guide, "Guide line at the pointer");
        ui.checkbox(&mut st.commands.sample_strip, "Sample attribute strip");
        let mut track_names = !st.commands.hide_track_names;
        if ui
            .checkbox(&mut track_names, "Track names")
            .on_hover_text(
                "The column of track names and their controls. Drag its right edge to \
                 change its width.",
            )
            .changed()
        {
            st.commands.hide_track_names = !track_names;
        }
        ui.menu_button("Name the focused panel", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.nav.panel_name)
                    .hint_text("Panel name (empty for Panel N)")
                    .desired_width(180.0)
                    .char_limit(64),
            );
        });
        if st.commands.split_screen_active
            && ui
                .button("Back to previous view (leave split screen)")
                .clicked()
        {
            st.commands.leave_split_requested = true;
            ui.close();
        }
    }

    pub(super) fn tools_menu_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let command_key = st.commands.command_key;
        if ui
            .add(egui::Button::new("Command search…").shortcut_text(format!("{command_key}+K")))
            .clicked()
        {
            st.commands.command_palette_open = true;
            ui.close();
        }
        if ui
            .button("Run IGV batch script…")
            .on_hover_text(
                "Runs an IGV batch script (load, goto, snapshot, …) in this window. A line \
                 RGV cannot run stops the script before anything runs.",
            )
            .clicked()
        {
            st.commands.igv_batch_requested = true;
            ui.close();
        }
        if ui.button("Clear caches").clicked() {
            st.commands.clear_cache_requested = true;
            ui.close();
        }
    }

    pub(super) fn help_menu_ui(ui: &mut egui::Ui) {
        if ui.button("User guide…").clicked() {
            crate::ui::help::open(ui.ctx(), crate::ui::help::HelpWindow::UserGuide);
            ui.close();
        }
        if ui.button("About RGV…").clicked() {
            crate::ui::help::open(ui.ctx(), crate::ui::help::HelpWindow::About);
            ui.close();
        }
        ui.separator();
        ui.label("Drag to pan; wheel/trackpad to zoom");
        ui.label("Shift+wheel or Page Up/Down scrolls tracks");
        ui.label("Chromosome overview: drag horizontally to pan and vertically to zoom");
        ui.label("Right overview: drag vertically to scroll and horizontally for density");
        ui.label("N/P selects the next/previous visible read");
        ui.label("]/[ selects the next/previous loaded item in the selected track");
        ui.label("Enter opens settings for the selected track");
        ui.label("V/C toggles a focused track's visibility/collapse");
        ui.label("Alt+Up/Down reorders a focused track; Shift+Delete removes it");
        ui.label("Delete removes the tracks selected on their names; Undo brings them back");
        ui.label("Ctrl+R adds the view as a region; Ctrl+Shift+R its centre base");
        ui.label("Locus box: coordinates, a gene, GENE:V600E, or several to open as panels");
    }

    /// Undo and redo of edits made through the action path (panels and tracks). Navigation is
    /// not here: each panel has Back and Forward for that.
    pub(super) fn edit_menu_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let command_key = st.commands.command_key;
        let undo = st
            .commands
            .undo_label
            .map_or_else(|| "Undo".to_owned(), |label| format!("Undo {label}"));
        if ui
            .add_enabled(
                st.commands.undo_label.is_some(),
                egui::Button::new(undo).shortcut_text(format!("{command_key}+Z")),
            )
            .clicked()
        {
            st.commands.undo_requested = true;
            ui.close();
        }
        let redo = st
            .commands
            .redo_label
            .map_or_else(|| "Redo".to_owned(), |label| format!("Redo {label}"));
        if ui
            .add_enabled(
                st.commands.redo_label.is_some(),
                egui::Button::new(redo).shortcut_text(format!("Shift+{command_key}+Z")),
            )
            .clicked()
        {
            st.commands.redo_requested = true;
            ui.close();
        }
        ui.separator();
        if ui.button("Find read by name…").clicked() {
            st.commands.find_read_requested = true;
            ui.close();
        }
    }

    pub(super) fn file_menu_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let command_key = st.commands.command_key;
        if ui
            .add(egui::Button::new("Open BAM/CRAM…").shortcut_text(format!("{command_key}+O")))
            .clicked()
        {
            st.commands.open_alignment_requested = true;
            ui.close();
        }
        if ui.button("Open URL…").clicked() {
            st.commands.remote_source_open = true;
            ui.close();
        }
        if ui
            .button("Build index for a file…")
            .on_hover_text(
                "Write the missing .bai, .crai, .tbi, .csi or .fai beside a local BAM, CRAM, bgzipped VCF, BCF or FASTA file. Runs in the background.",
            )
            .clicked()
        {
            st.commands.build_index_requested = true;
            ui.close();
        }
        if ui.button("Connect to server…").clicked() {
            st.commands.server_browser_requested = true;
            ui.close();
        }
        ui.separator();
        if ui.button("New session").clicked() {
            st.commands.new_session_requested = true;
            ui.close();
        }
        if ui.button("Open session…").clicked() {
            st.commands.open_session_requested = true;
            ui.close();
        }
        ui.menu_button("Recent sessions", |ui| {
            if st.commands.recent_sessions.is_empty() {
                ui.weak("No recent sessions");
            }
            for path in &st.commands.recent_sessions {
                let name = std::path::Path::new(path)
                    .file_name()
                    .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
                if ui.button(name).on_hover_text(path).clicked() {
                    st.commands.recent_session_requested = Some(path.clone());
                    ui.close();
                }
            }
        });
        if ui.button("Open session from URL…").clicked() {
            st.commands.open_session_url_requested = true;
            ui.close();
        }
        if ui
            .add_enabled(
                st.commands.session_reloadable,
                egui::Button::new("Reload session"),
            )
            .clicked()
        {
            st.commands.reload_session_requested = true;
            ui.close();
        }
        let save_label = if st.commands.current_session_path.is_some() {
            "Save project"
        } else {
            "Save project as…"
        };
        if ui
            .add(egui::Button::new(save_label).shortcut_text(format!("{command_key}+S")))
            .clicked()
        {
            st.commands.save_session_requested = true;
            ui.close();
        }
        if st.commands.current_session_path.is_some() && ui.button("Save project as…").clicked() {
            st.commands.save_session_as_requested = true;
            ui.close();
        }
        if !st.commands.unresolved_session_sources.is_empty()
            || !st.commands.session_migration_notices.is_empty()
        {
            ui.separator();
            if ui
                .button(format!(
                    "Project issues ({})…",
                    st.commands
                        .unresolved_session_sources
                        .len()
                        .saturating_add(st.commands.session_migration_notices.len())
                ))
                .clicked()
            {
                st.commands.project_issues_open = true;
                ui.close();
            }
        }
        if st.commands.igv_import_report.is_some() && ui.button("Last IGV import report…").clicked()
        {
            st.commands.igv_report_open = true;
            ui.close();
        }
        ui.separator();
        if ui
            .add(egui::Button::new("Export PNG…").shortcut_text(format!("{command_key}+E")))
            .clicked()
        {
            st.commands.export_png_requested = true;
            ui.close();
        }
        if ui.button("Export SVG…").clicked() {
            st.commands.export_svg_requested = true;
            ui.close();
        }
        if ui
            .button("Export IGV session…")
            .on_hover_text(
                "Writes this workspace as an IGV session for someone who uses IGV, with a \
                 list of what IGV has no place for.",
            )
            .clicked()
        {
            st.commands.export_igv_session_requested = true;
            ui.close();
        }
        ui.separator();
        if ui
            .add(egui::Button::new("Settings…").shortcut_text(format!("{command_key}+,")))
            .clicked()
        {
            st.commands.settings_requested = true;
            ui.close();
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn genomes_menu_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.label(&st.nav.assembly_label);
        if let Some(identity) = &self.session.assembly.identity {
            ui.small(format!(
                "{} · {} · {}",
                identity.display_name,
                identity.confidence.label(),
                identity.stable_id
            ));
        } else if let Some(suggestion) = &self.session.suggested_assembly_identity {
            ui.colored_label(
                crate::theme::adapt(egui::Color32::from_rgb(150, 92, 20)),
                format!(
                    "Suggested: {} ({} fingerprint matches); load a genome configuration to confirm",
                    suggestion.display_name, suggestion.matched_fingerprints
                ),
            );
        } else {
            ui.small("Assembly unidentified");
        }
        ui.small(format!(
            "Reference: {} contigs · cytobands: {} · default annotations: {}",
            self.session.assembly.reference_contig_count,
            if self.session.assembly.has_cytobands() {
                "loaded"
            } else {
                "missing"
            },
            self.session.assembly.default_annotation_count,
        ));
        if !self.session.assembly.has_cytobands()
            || self.session.assembly.default_annotation_count == 0
        {
            ui.colored_label(
                crate::theme::adapt(egui::Color32::from_rgb(150, 92, 20)),
                "Genome context incomplete — open a genome configuration",
            );
        }
        if let Some(resolution) = &self.landmark_resolution {
            ui.small(format!(
                "Landmarks: {:?} · {:?} · {}",
                resolution.status, resolution.evidence, resolution.reason
            ));
        }
        if let Some(error) = &self.landmark_catalogue_error {
            ui.colored_label(
                crate::theme::adapt(egui::Color32::from_rgb(170, 45, 38)),
                error,
            );
        } else if self.landmark_resource_root.is_none() {
            ui.small(
                "Gene landmarks: not configured — choose a landmark folder or set RGV_LANDMARK_RESOURCE_ROOT",
            );
        }
        if ui.button("Open FASTA…").clicked() {
            st.commands.open_reference_requested = true;
            ui.close();
        }
        if ui.button("Open genome configuration…").clicked() {
            st.commands.open_genome_config_requested = true;
            ui.close();
        }
        ui.menu_button("Hosted genomes", |ui| self.hosted_genomes_menu_ui(ui, st));
        if self
            .landmark_resolution
            .as_ref()
            .and_then(|resolution| resolution.bundle_id.as_ref())
            .is_some_and(|bundle_id| {
                self.session
                    .suppressed_builtin_gene_bundles
                    .contains(bundle_id)
            })
            && ui.button("Restore default genes").clicked()
        {
            st.commands.restore_default_genes_requested = true;
            ui.close();
        }
        if self.landmark_resource_root.is_some()
            && ui.button("Open landmark resource folder").clicked()
        {
            st.commands.open_landmark_folder_requested = true;
            ui.close();
        }
        if ui.button("Choose landmark folder…").clicked() {
            st.commands.choose_landmark_folder_requested = true;
            ui.close();
        }
        ui.separator();
        // Assemblies with alternate and unplaced sequences have hundreds
        // of contigs; keep the menu a usable height.
        egui::ScrollArea::vertical()
            .id_salt("genome-contig-list")
            .max_height(420.0)
            .show(ui, |ui| {
                for contig in self.session.assembly.ordered_contigs() {
                    if ui.button(contig.name()).clicked() {
                        st.nav.requested_contig = Some(contig.id());
                        ui.close();
                    }
                }
            });
    }

    pub(super) fn hosted_genomes_menu_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        use crate::workspace::genomes::{HostedGenomeListStatus, HostedGenomes};
        match &self.hosted_genomes.status {
            HostedGenomeListStatus::NotLoaded => {
                st.commands.refresh_hosted_genomes_requested = true;
                ui.small("Loading the genome list…");
            }
            HostedGenomeListStatus::Loading => {
                ui.small("Loading the genome list…");
            }
            HostedGenomeListStatus::Failed(error) => {
                ui.colored_label(
                    crate::theme::adapt(egui::Color32::from_rgb(170, 45, 38)),
                    format!("The genome list could not be read: {error}"),
                );
                if ui.button("Try again").clicked() {
                    st.commands.refresh_hosted_genomes_requested = true;
                }
            }
            HostedGenomeListStatus::Loaded { from_cache } => {
                if *from_cache {
                    ui.small("Offline: showing the last saved list");
                }
                ui.add(
                    egui::TextEdit::singleline(&mut st.commands.hosted_genome_filter)
                        .hint_text("Filter by name or id")
                        .desired_width(280.0),
                );
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for entry in HostedGenomes::matching(
                            &self.hosted_genomes.entries,
                            &st.commands.hosted_genome_filter,
                        ) {
                            if ui
                                .button(format!("{} ({})", entry.name, entry.id))
                                .clicked()
                            {
                                st.commands.hosted_genome_requested = Some(entry.id.clone());
                                ui.close();
                            }
                        }
                    });
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn tracks_menu_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        if ui.button("Add track…").clicked() {
            st.commands.add_track_requested = true;
            ui.close();
        }
        if ui
            .button("Reload tracks from disk")
            .on_hover_text(
                "Reads every annotation track's file again, as it now is. Settings, order \
                 and heights are kept.",
            )
            .clicked()
        {
            st.commands.reload_tracks_requested = true;
            ui.close();
        }
        if ui.button("Import sample attributes…").clicked() {
            st.lists.metadata_import_requested = true;
            st.lists.metadata_open = true;
            ui.close();
        }
        ui.separator();
        if self.session.alignment_tracks.is_empty()
            && self.session.synthetic
            && self.synthetic_workload
        {
            let id = self.primary_alignment_track_id();
            let filters = self.live_session_filters();
            ui.menu_button(self.alignment_track_name(), |ui| {
                if ui
                    .checkbox(&mut st.align.alignment_visible, "Show this track")
                    .changed()
                {
                    st.align.alignment_collapsed = !st.align.alignment_visible;
                }
                ui.separator();
                alignment_subtrack_menu(
                    ui,
                    id,
                    &filters,
                    st.align.show_reads,
                    true,
                    &mut st.tracks.track_ui_actions,
                );
                ui.separator();
                if ui.button("Display settings…").clicked() {
                    st.tracks.track_settings_panel = Some(TrackFrameKey::Alignment(id));
                    ui.close();
                }
            });
        }
        for control in &mut st.tracks.alignment_track_controls {
            let filters = st
                .tracks
                .alignment_subtrack_controls
                .iter()
                .find(|(candidate, _)| *candidate == control.id)
                .map(|(_, filters)| filters)
                .cloned()
                .unwrap_or_default();
            ui.menu_button(control.name.as_str(), |ui| {
                if ui
                    .checkbox(&mut control.visible, "Show this track")
                    .changed()
                {
                    control.collapsed = !control.visible;
                }
                ui.separator();
                alignment_subtrack_menu(
                    ui,
                    control.id,
                    &filters,
                    self.session
                        .track_presentation
                        .pane_track_state(ui::TrackPane::Reads, control.id)
                        .is_none_or(|node| node.content_visible),
                    control.id == st.align.primary_alignment_id,
                    &mut st.tracks.track_ui_actions,
                );
                ui.separator();
                if ui.button("Display settings…").clicked() {
                    st.tracks.track_settings_panel = Some(TrackFrameKey::Alignment(control.id));
                    ui.close();
                }
            });
        }
        for control in &mut st.tracks.track_controls {
            if ui
                .checkbox(&mut control.visible, control.name.as_str())
                .changed()
            {
                control.collapsed = !control.visible;
            }
        }
    }

    pub(super) fn regions_menu_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if ui
            .button(format!(
                "Add current view as region  {}+R",
                st.commands.command_key
            ))
            .clicked()
        {
            st.lists.add_current_region = true;
            ui.close();
        }
        if ui
            .button("Draw a region…")
            .on_hover_text("The next drag across the tracks marks a region. Esc cancels.")
            .clicked()
        {
            st.lists.draw_region_requested = true;
            ui.close();
        }
        if ui.button("Add current view to review list").clicked() {
            st.lists.add_current_review = true;
            ui.close();
        }
        if ui.button("Gene lists…").clicked() {
            st.gene_lists.open = true;
            ui.close();
        }
        if ui.button("Manage regions…").clicked() {
            st.lists.regions_open = true;
            ui.close();
        }
        if ui.button("Review queue…").clicked() {
            st.lists.review_open = true;
            ui.close();
        }
        ui.separator();
        if ui.button("Previous annotation feature").clicked() {
            st.nav.previous_feature_requested = true;
            ui.close();
        }
        if ui.button("Next annotation feature").clicked() {
            st.nav.next_feature_requested = true;
            ui.close();
        }
        ui.separator();
        for locus in &st.commands.recent_loci {
            if ui.button(locus).clicked() {
                st.commands.recent_locus_requested = Some(locus.clone());
                ui.close();
            }
        }
        if st.commands.recent_loci.is_empty() {
            ui.label("No recent loci");
        }
    }
}
