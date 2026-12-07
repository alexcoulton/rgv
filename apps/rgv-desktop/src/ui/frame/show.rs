//! The egui pass for one shell frame, in fixed widget order.
//!
//! egui is immediate-mode: the order of the calls below is the order widgets are laid out and
//! receive ids, so it must not be rearranged.

use crate::app::alignment_context::show_alignment_context_menu;
use crate::ui::frame::ShellFrame;
use crate::{Viewer, ui};

impl Viewer {
    /// Runs every shell widget for this frame.
    pub(super) fn show_shell_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        self.show_application_menu(ui, st);
        Self::show_tab_strip(ui, st);
        // Where a page is drawn this frame: the window below the menu and the tab strip.
        {
            let screen = ui.ctx().content_rect();
            let top = ui::MENU_HEIGHT
                + if Self::tab_strip_shown(ui.ctx(), st) {
                    crate::ui::frame::tab_strip::TAB_STRIP_HEIGHT
                } else {
                    0.0
                };
            ui::docked::set_page_rect(
                ui.ctx(),
                egui::Rect::from_min_max(
                    egui::pos2(screen.left(), screen.top() + top),
                    egui::pos2(screen.right(), screen.bottom() - ui::STATUS_HEIGHT),
                ),
            );
        }
        Self::show_status_bar(ui, st);
        self.show_navigation_toolbar(ui, st);
        Self::show_annotation_search_results(ui, st);
        ui.data_mut(|data| {
            data.insert_temp(
                ui::alignment_quick_state_id(),
                std::sync::Arc::new(self.alignment_quick_states()),
            );
        });
        // Display settings, regions, the review queue and the messages are tabs of this panel,
        // so showing any of them opens it.
        if st.tracks.rendered_track_settings_panel.is_some()
            || st.lists.regions_open
            || st.lists.review_open
            || st.commands.shell.notifications_open
        {
            st.properties_expanded = true;
        }
        let displayed_properties_expanded = st.properties_expanded;
        let properties_rect = self.show_properties_panel(ui, st, displayed_properties_expanded);
        ui.data_mut(|data| {
            data.insert_temp(
                crate::splicing::tab::properties_panel_rect_id(),
                properties_rect,
            );
        });
        st.layout.native_properties_resize_active = displayed_properties_expanded
            && ui
                .ctx()
                .read_response(egui::Id::new("properties-panel").with("__resize"))
                .is_some_and(|response| response.dragged());
        self.show_workspace_canvas(ui, st, properties_rect, displayed_properties_expanded);
        if self.awaiting_genome() {
            self.show_open_a_genome(ui, st, properties_rect);
        }
        Self::show_workspace_dialogs(ui, st);
        ui::help::show(ui.ctx());
        // A page is drawn while its tab is on screen; the flag its window was opened with is
        // now only the request to open it.
        st.gene_lists.open = ui::docked::page_requested(
            ui.ctx(),
            ui::docked::AppPage::GeneLists,
            &mut st.gene_lists.open,
        );
        ui::gene_lists::show_gene_lists(
            ui.ctx(),
            &mut st.gene_lists,
            &self.session.settings.gene_lists,
        );
        st.gene_lists.open = false;
        let mut diagnostics_shown = ui::docked::page_requested(
            ui.ctx(),
            ui::docked::AppPage::Diagnostics,
            &mut st.commands.diagnostics_open,
        );
        st.commands.manual_trace_action = ui::show_diagnostics(
            ui.ctx(),
            &mut diagnostics_shown,
            &st.snapshot.diagnostics,
            &st.snapshot.manual_trace,
        );
        self.show_system_dialogs(ui, st);
        super::shell_dialogs::show_shell_dialogs(ui, &mut st.commands.shell);
        show_alignment_context_menu(
            ui,
            &mut st.alignment_context_menu,
            st.alignment_context_menu_view.as_ref(),
            &mut st.alignment_context_action,
        );
        crate::inspection::gene_transcripts::show_feature_context_menu(
            ui,
            &mut st.feature_context_menu,
            &mut st.gene_transcripts_action,
            &mut st.splicing_feature_action,
        );
        crate::inspection::variant_context::show_variant_context_menu(
            ui,
            &mut st.variant_context_menu,
            &mut st.variant_context_action,
        );
    }

    /// Whether the tab strip is on screen: there is more than one tab to choose between, counting
    /// the pages open as tabs.
    pub(super) fn tab_strip_shown(context: &egui::Context, st: &ShellFrame) -> bool {
        st.tab_strip.tabs.len() + ui::docked::AppPages::load(context).open.len() > 1
    }

    /// What the workspace shows before any genome or file is open: what to do first, and the
    /// commands that do it. These are the menu's own commands, so they behave identically.
    fn show_open_a_genome(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        properties_rect: egui::Rect,
    ) {
        let content = ui.ctx().content_rect();
        let rect = egui::Rect::from_min_max(
            egui::pos2(
                content.left(),
                content.top() + ui::MENU_HEIGHT + ui::NAVIGATION_HEIGHT,
            ),
            egui::pos2(
                properties_rect.left().min(content.right()),
                content.bottom() - ui::STATUS_HEIGHT,
            ),
        );
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        egui::Area::new(egui::Id::new("open-a-genome"))
            .order(egui::Order::Background)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                // Covers the empty workspace and takes its pointer input.
                let (_, _) = ui.allocate_exact_size(egui::Vec2::ZERO, egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill);
                ui.interact(rect, egui::Id::new("open-a-genome-ground"), egui::Sense::click_and_drag());
                let card = egui::Rect::from_center_size(
                    rect.center(),
                    egui::vec2(rect.width().min(460.0), rect.height().min(260.0)),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("Open a genome").size(22.0).strong());
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Choose a reference genome to begin, or open an alignment file or a session.",
                            )
                            .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(16.0);
                        ui.spacing_mut().button_padding = egui::vec2(14.0, 6.0);
                        ui.menu_button("Hosted genomes", |ui| self.hosted_genomes_menu_ui(ui, st));
                        ui.add_space(4.0);
                        if ui.button("Open FASTA…").clicked() {
                            st.commands.open_reference_requested = true;
                        }
                        ui.add_space(4.0);
                        if ui.button("Open genome configuration…").clicked() {
                            st.commands.open_genome_config_requested = true;
                        }
                        ui.add_space(14.0);
                        ui.separator();
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let width = ui.available_width();
                            ui.add_space((width - 260.0).max(0.0) / 2.0);
                            if ui.button("Open BAM/CRAM…").clicked() {
                                st.commands.open_alignment_requested = true;
                            }
                            if ui.button("Open session…").clicked() {
                                st.commands.open_session_requested = true;
                            }
                        });
                    });
                });
            });
    }

    /// Round-trips the workspace list state through the metadata, regions and review dialogs.
    #[allow(clippy::too_many_lines)]
    pub(super) fn show_workspace_dialogs(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let mut workspace_dialogs = ui::workspace_dialogs::WorkspaceDialogDraft {
            metadata_open: ui::docked::page_requested(
                ui.ctx(),
                ui::docked::AppPage::SampleMetadata,
                &mut st.lists.metadata_open,
            ),
            regions_open: st.lists.regions_open,
            review_open: st.lists.review_open,
            regions: std::mem::take(&mut st.lists.regions),
            review_items: std::mem::take(&mut st.lists.review_items),
            review_status_filter: st.lists.review_status_filter,
            add_current_region: st.lists.add_current_region,
            add_current_review: st.lists.add_current_review,
            region_import_requested: st.lists.region_import_requested,
            region_export_requested: st.lists.region_export_requested,
            review_import_requested: st.lists.review_import_requested,
            review_export_requested: st.lists.review_export_requested,
            previous_review_requested: st.lists.previous_review_requested,
            next_review_requested: st.lists.next_review_requested,
            managed_locus_requested: st.lists.managed_locus_requested.clone(),
            region_to_delete: st.lists.region_to_delete,
            review_to_delete: st.lists.review_to_delete,
            region_to_relocate: st.lists.region_to_relocate,
            region_command: st.lists.region_command,
            review_to_relocate: st.lists.review_to_relocate,
            sample_metadata: st.lists.sample_metadata.take(),
            metadata_filter_column: st.lists.metadata_filter_column,
            metadata_filter_value: st.lists.metadata_filter_value.clone(),
            metadata_selected_tracks: std::mem::take(&mut st.lists.metadata_selected_tracks),
            metadata_bulk_height: st.lists.metadata_bulk_height,
            metadata_remove_armed: st.lists.metadata_remove_armed,
            metadata_import_requested: st.lists.metadata_import_requested,
            metadata_remove_requested: st.lists.metadata_remove_requested,
            metadata_select_requested: st.lists.metadata_select_requested,
            metadata_bulk_visibility: st.lists.metadata_bulk_visibility,
            metadata_bulk_collapsed: st.lists.metadata_bulk_collapsed,
            metadata_bulk_height_requested: st.lists.metadata_bulk_height_requested,
            metadata_bulk_rename_requested: st.lists.metadata_bulk_rename_requested,
            metadata_arrange_requested: st.lists.metadata_arrange_requested,
            metadata_bulk_alignment_settings_requested: st
                .lists
                .metadata_bulk_alignment_settings_requested,
            metadata_bulk_auxiliary_appearance_requested: st
                .lists
                .metadata_bulk_auxiliary_appearance_requested,
            metadata_bulk_quantitative_autoscale_requested: st
                .lists
                .metadata_bulk_quantitative_autoscale_requested,
            metadata_bulk_quantitative_overlay_requested: st
                .lists
                .metadata_bulk_quantitative_overlay_requested,
            metadata_bulk_quantitative_separate_requested: st
                .lists
                .metadata_bulk_quantitative_separate_requested,
            metadata_bulk_remove_requested: st.lists.metadata_bulk_remove_requested,
            metadata_track_rows: std::mem::take(&mut st.lists.metadata_track_rows),
        };
        ui::workspace_dialogs::show_workspace_dialogs(ui, &mut workspace_dialogs);
        st.lists.regions_open = workspace_dialogs.regions_open;
        st.lists.review_open = workspace_dialogs.review_open;
        st.lists.regions = workspace_dialogs.regions;
        st.lists.review_items = workspace_dialogs.review_items;
        st.lists.review_status_filter = workspace_dialogs.review_status_filter;
        st.lists.add_current_region = workspace_dialogs.add_current_region;
        st.lists.add_current_review = workspace_dialogs.add_current_review;
        st.lists.region_import_requested = workspace_dialogs.region_import_requested;
        st.lists.region_export_requested = workspace_dialogs.region_export_requested;
        st.lists.review_import_requested = workspace_dialogs.review_import_requested;
        st.lists.review_export_requested = workspace_dialogs.review_export_requested;
        st.lists.previous_review_requested = workspace_dialogs.previous_review_requested;
        st.lists.next_review_requested = workspace_dialogs.next_review_requested;
        st.lists.managed_locus_requested = workspace_dialogs.managed_locus_requested;
        st.lists.region_to_delete = workspace_dialogs.region_to_delete;
        st.lists.review_to_delete = workspace_dialogs.review_to_delete;
        st.lists.region_to_relocate = workspace_dialogs.region_to_relocate;
        st.lists.region_command = workspace_dialogs.region_command;
        st.lists.review_to_relocate = workspace_dialogs.review_to_relocate;
        st.lists.sample_metadata = workspace_dialogs.sample_metadata;
        st.lists.metadata_filter_column = workspace_dialogs.metadata_filter_column;
        st.lists.metadata_filter_value = workspace_dialogs.metadata_filter_value;
        st.lists.metadata_selected_tracks = workspace_dialogs.metadata_selected_tracks;
        st.lists.metadata_bulk_height = workspace_dialogs.metadata_bulk_height;
        st.lists.metadata_remove_armed = workspace_dialogs.metadata_remove_armed;
        st.lists.metadata_import_requested = workspace_dialogs.metadata_import_requested;
        st.lists.metadata_remove_requested = workspace_dialogs.metadata_remove_requested;
        st.lists.metadata_select_requested = workspace_dialogs.metadata_select_requested;
        st.lists.metadata_bulk_visibility = workspace_dialogs.metadata_bulk_visibility;
        st.lists.metadata_bulk_collapsed = workspace_dialogs.metadata_bulk_collapsed;
        st.lists.metadata_bulk_height_requested = workspace_dialogs.metadata_bulk_height_requested;
        st.lists.metadata_bulk_rename_requested = workspace_dialogs.metadata_bulk_rename_requested;
        st.lists.metadata_arrange_requested = workspace_dialogs.metadata_arrange_requested;
        st.lists.metadata_bulk_alignment_settings_requested =
            workspace_dialogs.metadata_bulk_alignment_settings_requested;
        st.lists.metadata_bulk_auxiliary_appearance_requested =
            workspace_dialogs.metadata_bulk_auxiliary_appearance_requested;
        st.lists.metadata_bulk_quantitative_autoscale_requested =
            workspace_dialogs.metadata_bulk_quantitative_autoscale_requested;
        st.lists.metadata_bulk_quantitative_overlay_requested =
            workspace_dialogs.metadata_bulk_quantitative_overlay_requested;
        st.lists.metadata_bulk_quantitative_separate_requested =
            workspace_dialogs.metadata_bulk_quantitative_separate_requested;
        st.lists.metadata_bulk_remove_requested = workspace_dialogs.metadata_bulk_remove_requested;
        st.lists.metadata_track_rows = workspace_dialogs.metadata_track_rows;
    }

    /// Draws **Connect to server…** and turns its Open into the same request the Open URL
    /// dialog makes, with `rgv+ssh://` locations (ADR 0010).
    fn show_server_browser(&self, context: &egui::Context, st: &mut ShellFrame) {
        let mut browser = self.server_browser.borrow_mut();
        if std::mem::take(&mut st.commands.server_browser_requested) {
            browser.open_window();
        }
        let recent = self
            .session
            .settings
            .recent_servers
            .iter()
            .map(|server| (server.server.clone(), server.server_command.clone()))
            .collect::<Vec<_>>();
        let Some(request) = browser.show(context, &recent) else {
            return;
        };
        st.commands.server_to_remember = Some((request.server, request.server_command));
        st.commands.server_tracks_to_load = request.tracks;
        // The first reads file is opened with the reference, as one request, so that it is
        // read against that genome; the others follow it into the same workspace.
        let mut alignments = request.alignments.into_iter();
        let first = alignments.next();
        st.commands.server_alignments_to_load = alignments.collect();
        st.commands.remote_source_request = match (first, request.reference) {
            (Some(alignment), reference) => Some(crate::RemoteSourceRequest {
                kind: crate::RemoteSourceKind::Alignment,
                source_url: alignment,
                index_url: None,
                reference_url: reference,
                reference_index_url: None,
                format: None,
            }),
            (None, Some(reference)) => Some(crate::RemoteSourceRequest {
                kind: crate::RemoteSourceKind::Reference,
                source_url: reference,
                index_url: None,
                reference_url: None,
                reference_index_url: None,
                format: None,
            }),
            (None, None) => None,
        };
    }

    /// Draws **Find read…**; what it asks for is carried out when the frame commits.
    fn show_find_read(&self, context: &egui::Context, st: &mut ShellFrame) {
        let find = self.find_read_context();
        let mut window = self.find_read.borrow_mut();
        if std::mem::take(&mut st.commands.find_read_requested) {
            window.open_window(None, find.selected_track);
        }
        if let Some(request) = window.show(context, &find) {
            st.commands.find_read_request = Some(request);
        }
        drop(window);
        if let Some(request) = self.supplementary_diagram.borrow_mut().show(context) {
            st.commands.diagram_request = Some(request);
        }
    }

    /// Round-trips the command and settings state through the system dialogs.
    pub(super) fn show_system_dialogs(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        // The menu and the shortcut ask for Settings with this flag; it opens the Settings tab.
        if st.commands.settings_requested {
            st.commands.settings_open = true;
        }
        let mut system_dialogs = ui::system_dialogs::SystemDialogDraft {
            exit_confirmation_open: st.commands.exit_confirmation_open,
            exit_requested: false,
            command_palette_open: st.commands.command_palette_open,
            command_search: st.commands.command_search.clone(),
            palette_command: st.commands.palette_command,
            remote_source_open: st.commands.remote_source_open,
            remote_source_editor: st.commands.remote_source_editor.clone(),
            remote_source_request: st.commands.remote_source_request.clone(),
            settings_requested: st.commands.settings_requested,
            settings_open: ui::docked::page_requested(
                ui.ctx(),
                ui::docked::AppPage::Settings,
                &mut st.commands.settings_open,
            ),
            cache_budget_mib: st.commands.cache_budget_mib,
            read_browsing_buffer_percent: st.commands.read_browsing_buffer_percent,
            served_read_browsing_buffer_percent: st.commands.served_read_browsing_buffer_percent,
            diagnostics_opt_in: st.commands.diagnostics_opt_in,
            autosave_enabled: st.commands.autosave_enabled,
            autosave_interval_seconds: st.commands.autosave_interval_seconds,
            autosave_retention: st.commands.autosave_retention,
            interface_scale_percent: st.commands.interface_scale_percent,
            high_contrast: st.commands.high_contrast,
            interface_theme: st.commands.interface_theme,
            reduced_motion: st.commands.reduced_motion,
            cursor_guide: st.commands.cursor_guide,
            search_flank_bases: st.commands.search_flank_bases,
            sample_strip: st.commands.sample_strip,
            track_names_width: st.commands.track_names_width,
            hide_track_names: st.commands.hide_track_names,
            hover_tooltips: st.commands.hover_tooltips,
            tooltip_delay_ms: st.commands.tooltip_delay_ms,
            default_track_height: st.commands.default_track_height,
            coverage_cache_enabled: st.commands.coverage_cache_enabled,
            track_pipeline: st.commands.track_pipeline,
            clear_recent_requested: st.commands.clear_recent_requested,
            recent_alignment_requested: st.commands.recent_alignment_requested.clone(),
            recent_session_requested: st.commands.recent_session_requested.clone(),
            recent_locus_requested: st.commands.recent_locus_requested.clone(),
            project_issues_open: st.commands.project_issues_open,
            igv_report_open: st.commands.igv_report_open,
            recovery_open: st.commands.recovery_open,
            recovery_requested: st.commands.recovery_requested.clone(),
            dismiss_recovery: st.commands.dismiss_recovery,
        };
        ui::system_dialogs::show_system_dialogs(self, ui, &mut system_dialogs);
        st.commands.exit_confirmation_open = system_dialogs.exit_confirmation_open;
        st.commands.user_exit_requested |= system_dialogs.exit_requested;
        st.commands.command_palette_open = system_dialogs.command_palette_open;
        st.commands.command_search = system_dialogs.command_search;
        st.commands.palette_command = system_dialogs.palette_command;
        st.commands.remote_source_open = system_dialogs.remote_source_open;
        st.commands.remote_source_editor = system_dialogs.remote_source_editor;
        st.commands.remote_source_request = system_dialogs.remote_source_request;
        st.commands.settings_requested = system_dialogs.settings_requested;
        st.commands.cache_budget_mib = system_dialogs.cache_budget_mib;
        st.commands.read_browsing_buffer_percent = system_dialogs.read_browsing_buffer_percent;
        st.commands.served_read_browsing_buffer_percent =
            system_dialogs.served_read_browsing_buffer_percent;
        st.commands.diagnostics_opt_in = system_dialogs.diagnostics_opt_in;
        st.commands.autosave_enabled = system_dialogs.autosave_enabled;
        st.commands.autosave_interval_seconds = system_dialogs.autosave_interval_seconds;
        st.commands.autosave_retention = system_dialogs.autosave_retention;
        st.commands.interface_scale_percent = system_dialogs.interface_scale_percent;
        st.commands.high_contrast = system_dialogs.high_contrast;
        st.commands.interface_theme = system_dialogs.interface_theme;
        st.commands.reduced_motion = system_dialogs.reduced_motion;
        st.commands.cursor_guide = system_dialogs.cursor_guide;
        st.commands.search_flank_bases = system_dialogs.search_flank_bases;
        st.commands.sample_strip = system_dialogs.sample_strip;
        st.commands.track_names_width = system_dialogs.track_names_width;
        st.commands.hide_track_names = system_dialogs.hide_track_names;
        st.commands.hover_tooltips = system_dialogs.hover_tooltips;
        st.commands.tooltip_delay_ms = system_dialogs.tooltip_delay_ms;
        st.commands.default_track_height = system_dialogs.default_track_height;
        st.commands.coverage_cache_enabled = system_dialogs.coverage_cache_enabled;
        st.commands.track_pipeline = system_dialogs.track_pipeline;
        st.commands.clear_recent_requested = system_dialogs.clear_recent_requested;
        st.commands.recent_alignment_requested = system_dialogs.recent_alignment_requested;
        st.commands.recent_session_requested = system_dialogs.recent_session_requested;
        st.commands.recent_locus_requested = system_dialogs.recent_locus_requested;
        st.commands.project_issues_open = system_dialogs.project_issues_open;
        st.commands.igv_report_open = system_dialogs.igv_report_open;
        st.commands.recovery_open = system_dialogs.recovery_open;
        st.commands.recovery_requested = system_dialogs.recovery_requested;
        st.commands.dismiss_recovery = system_dialogs.dismiss_recovery;
        // After the copy-back above, which would otherwise overwrite the request this makes.
        self.show_server_browser(ui.ctx(), st);
        self.show_find_read(ui.ctx(), st);
        // Last, over the track area: a splicing comparison takes the place of the tracks.
        if let Some(frame) = st.splicing.clone()
            && let Some(request) = crate::splicing::tab::show_splicing_tab(
                ui,
                &frame,
                Self::tab_strip_shown(ui.ctx(), st),
            )
        {
            st.splicing_request = Some(request);
        }
        // The sample strip beside the comparison's sample rows, painted over it by the same
        // code that paints it beside the lanes of a tab of tracks.
        if st.splicing.is_some()
            && let Some((rows, columns)) = ui.data(|data| {
                data.get_temp::<crate::splicing::tab::SampleStripPlacement>(
                    crate::splicing::tab::sample_strip_placement_id(),
                )
            })
        {
            for (index, (band, row)) in rows.iter().enumerate() {
                egui::Area::new(egui::Id::new(("splicing-sample-strip-area", index)))
                    .order(egui::Order::Middle)
                    .fade_in(false)
                    .fixed_pos(band.min)
                    .show(ui.ctx(), |ui| {
                        ui.allocate_exact_size(band.size(), egui::Sense::hover());
                        self.paint_sample_strip(
                            ui,
                            *band,
                            std::slice::from_ref(row),
                            columns,
                            band.bottom(),
                        );
                    });
            }
        }
    }
}
