//! Status bar, navigation toolbar, annotation search popup and the Properties side panel.

use crate::app::status_activity::StatusActivity;
use crate::ui::frame::ShellFrame;
use crate::ui::{NAVIGATION_HEIGHT, STATUS_HEIGHT};
use crate::workspace::navigation::{
    annotation_search_hit_primary_label, annotation_search_hit_secondary_identity,
};
use crate::{LOCUS_EDITOR_ID, Viewer, ui};

/// The process's connections to servers, newest last, for the status bar.
fn server_chips() -> Vec<ui::status::ServerChip> {
    let Some(client) = crate::served_client() else {
        return Vec::new();
    };
    let mut chips = client
        .connections()
        .iter()
        .map(|connection| {
            let stats = connection.stats();
            let detail = connection.welcome().map_or_else(String::new, |welcome| {
                format!(
                    "{} · rgv-serve {} · {} requests · {:.1} MB received",
                    welcome.hostname,
                    welcome.rgv_version,
                    stats.requests,
                    stats.received_bytes as f64 / 1e6
                )
            });
            ui::status::ServerChip {
                server: connection.target().to_string(),
                connected: connection.is_alive(),
                detail,
            }
        })
        .collect::<Vec<_>>();
    chips.sort_by(|left, right| left.server.cmp(&right.server));
    chips
}

impl Viewer {
    pub(super) fn show_status_bar(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let data_status = &st.snapshot.data_status;
        egui::Panel::bottom("application-status")
            .exact_size(STATUS_HEIGHT)
            .show(ui, |ui| {
                let badge = super::shell_dialogs::notification_badge_label(
                    st.commands.shell.error_count,
                    st.commands.shell.unseen_error_count,
                );
                let chips = server_chips();
                // Server connections on the right; the status fills the rest, from the left.
                let (status_response, badge_clicked) = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui::status::server_chips(ui, &chips);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui::status_bar_with_badge(
                                ui,
                                st.layout.track_frames.len(),
                                &st.snapshot.status_locus,
                                &st.snapshot.data_status,
                                st.snapshot.selection_summary.as_deref(),
                                badge.as_deref(),
                            )
                        })
                        .inner
                    })
                    .inner;
                if badge_clicked {
                    st.commands.shell.notifications_open = !st.commands.shell.notifications_open;
                }
                if st.snapshot.announce_status {
                    status_response.output_event(egui::output::OutputEvent::ValueChanged(
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Label,
                            true,
                            format!("Application status: {data_status}"),
                        ),
                    ));
                }
            });
    }

    pub(super) fn show_navigation_toolbar(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        egui::Panel::top("navigation-toolbar")
            .exact_size(NAVIGATION_HEIGHT)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // The selector says what it selects: "BAM header" alone reads as a setting.
                    let mut assembly_text = egui::text::LayoutJob::default();
                    assembly_text.append(
                        "Genome  ",
                        0.0,
                        egui::TextFormat::simple(
                            egui::FontId::proportional(12.0),
                            ui.visuals().weak_text_color(),
                        ),
                    );
                    assembly_text.append(
                        &st.nav.assembly_label,
                        0.0,
                        egui::TextFormat::simple(
                            egui::FontId::proportional(13.0),
                            ui.visuals().text_color(),
                        ),
                    );
                    let assembly_response = egui::ComboBox::from_id_salt("assembly-selector")
                        .icon(ui::icons::combo_chevron)
                        .selected_text(assembly_text)
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            let _ = ui.selectable_label(true, &st.nav.assembly_label);
                        });
                    assembly_response.response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::ComboBox,
                            true,
                            format!("Genome assembly; {}", st.nav.assembly_label),
                        )
                    });
                    // Until a genome is open there is nowhere to go: the rest of the bar waits.
                    if self.awaiting_genome() {
                        ui.disable();
                    }
                    // Where the view is: the chromosome and the position share one field, as
                    // they are one answer.
                    let field = egui::Frame::new()
                        .fill(ui.visuals().extreme_bg_color)
                        .stroke(egui::Stroke::new(
                            1.0,
                            crate::theme::adapt(egui::Color32::from_rgb(213, 217, 223)),
                        ))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(2, 0));
                    let locus_response = field
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            // As tall as the controls beside it, not as the toolbar.
                            ui.set_height(ui.spacing().interact_size.y);
                            // The selector sits in the field, without a ground of its own.
                            ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                egui::Color32::TRANSPARENT;
                            // Nor an edge of its own: the field's edge is the only one.
                            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                            let contig_response = egui::ComboBox::from_id_salt("contig-selector")
                                .icon(ui::icons::combo_chevron)
                                .selected_text(&st.snapshot.contig_name)
                                .width(90.0)
                                .show_ui(ui, |ui| {
                                    // The whole genome, when it has chromosomes to lay end to end.
                                    if self.genome_projection().is_some()
                                        && ui
                                            .selectable_label(
                                                rgv_core::is_whole_genome_contig(
                                                    &st.snapshot.contig_name,
                                                ),
                                                rgv_core::WHOLE_GENOME_CONTIG,
                                            )
                                            .on_hover_text(
                                                "The whole genome: the main chromosomes end to end",
                                            )
                                            .clicked()
                                    {
                                        st.commands.recent_locus_requested =
                                            Some(rgv_core::WHOLE_GENOME_CONTIG.to_owned());
                                    }
                                    for contig in self.session.assembly.ordered_contigs() {
                                        if ui
                                            .selectable_label(
                                                contig.name() == st.snapshot.contig_name,
                                                contig.name(),
                                            )
                                            .clicked()
                                        {
                                            st.nav.requested_contig = Some(contig.id());
                                        }
                                    }
                                });
                            contig_response.response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::ComboBox,
                                    true,
                                    format!("Chromosome or contig; {}", st.snapshot.contig_name),
                                )
                            });

                            let (rule, _) =
                                ui.allocate_exact_size(egui::vec2(1.0, 18.0), egui::Sense::hover());
                            ui.painter().rect_filled(
                                rule,
                                0.0,
                                crate::theme::adapt(crate::ui::HAIRLINE_COLOR),
                            );
                            let locus_response = ui.add(
                                egui::TextEdit::singleline(&mut st.nav.locus_editor)
                                    .id(egui::Id::new(LOCUS_EDITOR_ID))
                                    .desired_width(200.0)
                                    .frame(egui::Frame::NONE)
                                    .hint_text("Position or gene"),
                            );
                            locus_response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Locus")
                            });
                            locus_response
                        })
                        .inner;
                    st.nav.locus_search_changed = locus_response.changed();
                    st.nav.search_popup_position = Some(locus_response.rect.left_bottom());
                    // The results popup, when open, takes the place under the box.
                    if let Some(note) = &st.nav.locus_search_note
                        && st.nav.annotation_search_results.hits.is_empty()
                    {
                        Self::show_locus_search_note(
                            ui.ctx(),
                            locus_response.rect.left_bottom(),
                            note,
                        );
                    }
                    if st.commands.focus_locus_requested {
                        locus_response.request_focus();
                    }
                    if locus_response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        st.nav.navigate_requested = true;
                    }
                    if ui.button("Go").clicked() {
                        st.nav.navigate_requested = true;
                    }
                    Self::panel_selector_ui(ui, st);
                    // With one tab there is no strip to carry the +, so it lives here.
                    if !Self::tab_strip_shown(ui.ctx(), st) {
                        let new_tab = ui
                            .add(egui::Button::new("+ Tab").frame_when_inactive(false))
                            .on_hover_text("New tab: another view of the same tracks");
                        new_tab.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "New tab")
                        });
                        if new_tab.clicked() {
                            st.tab_strip.request =
                                Some(crate::ui::frame::tab_strip::TabRequest::New);
                        }
                    }
                    self.locus_history_and_zoom_ui(ui, st);
                    ui.separator();
                    ui.label(
                        egui::RichText::new(bases_per_pixel_label(st.snapshot.bases_per_pixel))
                            .small()
                            .weak(),
                    )
                    .on_hover_text(format!(
                        "{:.3} bases per pixel · drawing {:?}",
                        st.snapshot.bases_per_pixel, st.snapshot.detail
                    ));
                    // A load long enough to have a progress bar shows how far it has got; any
                    // other background work keeps the spinner, which can only say "busy".
                    if let Some(fraction) = st.snapshot.load_progress {
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(90.0)
                                .desired_height(8.0),
                        )
                        .on_hover_text(format!(
                            "Loading reads: {}% done across the files still loading. This is \
                             how much is done, not how long is left.",
                            (fraction * 100.0).round() as u32
                        ));
                    } else {
                        ui.allocate_ui_with_layout(
                            egui::vec2(18.0, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if !st.commands.reduced_motion
                                    && st.snapshot.status_activity == StatusActivity::Busy
                                {
                                    ui.spinner();
                                }
                            },
                        );
                    }
                });
            });
    }

    /// Why the name last searched from the locus box went nowhere, just under the box. It is
    /// shown while the box still holds that name.
    fn show_locus_search_note(
        context: &egui::Context,
        position: egui::Pos2,
        note: &crate::workspace::navigation_controller::LocusSearchNote,
    ) {
        egui::Area::new(egui::Id::new("locus-search-note"))
            .fixed_pos(position + egui::vec2(0.0, 2.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(context, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.set_max_width(380.0);
                        let color = if note.failure {
                            ui.visuals().error_fg_color
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        let label = ui.label(egui::RichText::new(&note.text).small().color(color));
                        label.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Label,
                                true,
                                format!("Locus search: {}", note.text),
                            )
                        });
                    });
            });
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn panel_selector_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let panel_response = egui::ComboBox::from_id_salt("view-panel-selector")
            .icon(ui::icons::combo_chevron)
            .selected_text(match st.nav.panel_controls.len() {
                1 => "1 panel".to_owned(),
                count => format!("{count} panels"),
            })
            .width(110.0)
            .show_ui(ui, |ui| {
                for (index, id, label) in &st.nav.panel_controls {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(*id == st.snapshot.active_panel_id, label)
                            .clicked()
                        {
                            st.nav.panel_to_activate = Some(*id);
                        }
                        let move_left = ui
                            .add_enabled(
                                *index > 0,
                                ui::icons::IconButton::new(
                                    ui::icons::AppIcon::MoveLeft,
                                    "Move panel left",
                                )
                                .small(),
                            )
                            .on_hover_text("Move panel left");
                        move_left.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                *index > 0,
                                format!("Move panel {} left", id.get()),
                            )
                        });
                        if move_left.clicked() {
                            st.nav.panel_to_move = Some((*id, index - 1));
                        }
                        let move_right = ui
                            .add_enabled(
                                index + 1 < st.nav.panel_controls.len(),
                                ui::icons::IconButton::new(
                                    ui::icons::AppIcon::MoveRight,
                                    "Move panel right",
                                )
                                .small(),
                            )
                            .on_hover_text("Move panel right");
                        move_right.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                index + 1 < st.nav.panel_controls.len(),
                                format!("Move panel {} right", id.get()),
                            )
                        });
                        if move_right.clicked() {
                            st.nav.panel_to_move = Some((*id, index + 1));
                        }
                        let close = ui
                            .add_enabled(
                                st.nav.panel_controls.len() > 1,
                                ui::icons::IconButton::new(
                                    ui::icons::AppIcon::Close,
                                    "Close panel",
                                )
                                .small(),
                            )
                            .on_hover_text("Close panel");
                        close.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                st.nav.panel_controls.len() > 1,
                                format!("Close panel {}", id.get()),
                            )
                        });
                        if close.clicked() {
                            st.nav.panel_to_close = Some(*id);
                        }
                    });
                }
            });
        panel_response.response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::ComboBox,
                true,
                format!("View panels; {} open", st.nav.panel_controls.len()),
            )
        });
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn locus_history_and_zoom_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        let previous_locus = ui
            .add_enabled(
                self.session
                    .panels
                    .active()
                    .navigation_history
                    .can_go_back(),
                ui::icons::IconButton::new(ui::icons::AppIcon::Previous, "Previous locus"),
            )
            .on_hover_text("Previous locus");
        previous_locus.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                self.session
                    .panels
                    .active()
                    .navigation_history
                    .can_go_back(),
                "Previous locus",
            )
        });
        if previous_locus.clicked() {
            st.nav.navigate_back_requested = true;
        }
        let next_locus = ui
            .add_enabled(
                self.session
                    .panels
                    .active()
                    .navigation_history
                    .can_go_forward(),
                ui::icons::IconButton::new(ui::icons::AppIcon::Next, "Next locus"),
            )
            .on_hover_text("Next locus");
        next_locus.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                self.session
                    .panels
                    .active()
                    .navigation_history
                    .can_go_forward(),
                "Next locus",
            )
        });
        if next_locus.clicked() {
            st.nav.navigate_forward_requested = true;
        }
        let home_locus = ui
            .add(ui::icons::IconButton::new(
                ui::icons::AppIcon::Home,
                "Home locus",
            ))
            .on_hover_text("Home locus");
        home_locus.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Home locus")
        });
        if home_locus.clicked() {
            st.nav.navigate_home_requested = true;
        }
        let fit_data = ui
            .add(ui::icons::IconButton::new(
                ui::icons::AppIcon::FitData,
                "Zoom to data",
            ))
            .on_hover_text("Zoom to the data in view");
        fit_data.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Zoom to data")
        });
        if fit_data.clicked() {
            st.nav.fit_data_requested = true;
        }
        ui::icons::axis_mark(
            ui,
            ui::icons::AppIcon::AxisHorizontal,
            "Genome zoom: how much of the genome is in view",
        );
        let zoom_out = ui
            .add(ui::icons::IconButton::new(
                ui::icons::AppIcon::ZoomOut,
                "Zoom out",
            ))
            .on_hover_text("Zoom out");
        zoom_out
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Zoom out"));
        if zoom_out.clicked() {
            st.nav.zoom_out_requested = true;
        }
        let contig_length = self.session.panels.active().contig_length;
        let maximum_zoom = zoom_slider_maximum(contig_length);
        let mut zoom_level = (contig_length as f64 / st.snapshot.interval.len() as f64)
            .log10()
            .min(maximum_zoom);
        // A slim rail with a small handle: the control's height would give it a large one.
        let zoom_response = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 16.0;
                ui.spacing_mut().slider_rail_height = 4.0;
                ui.spacing_mut().slider_width = 96.0;
                ui.add(egui::Slider::new(&mut zoom_level, 0.0..=maximum_zoom).show_value(false))
            })
            .inner
            .on_hover_text("Genome zoom");
        zoom_response
            .widget_info(|| egui::WidgetInfo::slider(true, zoom_level, "Genome zoom level"));
        if zoom_response.changed() {
            st.nav.requested_span = Some(zoom_slider_span(contig_length, zoom_level));
        }
        // At the zoom limit the button is disabled rather than silently doing nothing.
        let can_zoom_in = !self
            .session
            .panels
            .active()
            .viewport
            .is_at_minimum_span(contig_length);
        let zoom_in = ui
            .add_enabled(
                can_zoom_in,
                ui::icons::IconButton::new(ui::icons::AppIcon::ZoomIn, "Zoom in"),
            )
            .on_hover_text("Zoom in")
            .on_disabled_hover_text(format!(
                "Zoom in (at the {}-base zoom limit)",
                rgv_core::MIN_VISIBLE_BASES
            ));
        zoom_in.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, can_zoom_in, "Zoom in")
        });
        if zoom_in.clicked() {
            st.nav.zoom_in_requested = true;
        }
        self.read_height_ui(ui, st);
        self.linked_tracks_ui(ui, st);
    }

    /// The Linked toggle, shown once there are two files to compare: the alignment tracks then
    /// share a row height, an equal share of the read pane, their scrolling and their display
    /// settings.
    fn linked_tracks_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        if self.session.alignment_tracks.len() < 2 {
            return;
        }
        let linked = self.session.track_presentation.tracks_linked;
        let button = ui
            .add(egui::Button::selectable(linked, "Linked"))
            .on_hover_text(if linked {
                "The alignment tracks move together: one row height, equal panels, shared \
                 scrolling and display settings. Press to unlink them."
            } else {
                "Link the alignment tracks: one row height, equal panels, shared scrolling and \
                 display settings."
            });
        button.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, linked, "Linked tracks")
        });
        if button.clicked() {
            st.nav.toggle_tracks_linked_requested = true;
        }
    }

    /// The same three controls for the other axis: how tall each read is drawn.
    fn read_height_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        let panel = self.session.panels.active();
        // Shown only where there are reads to size; the first read track speaks for the panel.
        let Some((track_id, _)) = panel.live_read_panel_allocations().next() else {
            return;
        };
        let density = self.alignment_density_for_panel_track(panel.id, track_id);
        ui::icons::axis_mark(
            ui,
            ui::icons::AppIcon::AxisVertical,
            "Read height: how tall each read is drawn",
        );
        let can_shrink = density > crate::MIN_VERTICAL_DENSITY + 1.0e-3;
        let shorter = ui
            .add_enabled(
                can_shrink,
                ui::icons::IconButton::new(ui::icons::AppIcon::ZoomOut, "Shorter reads"),
            )
            .on_hover_text("Shorter reads: more rows in view")
            .on_disabled_hover_text("Reads are at their shortest");
        if shorter.clicked() {
            st.nav.requested_read_density = Some(density / READ_HEIGHT_STEP);
        }
        let (minimum, maximum) = (
            crate::MIN_VERTICAL_DENSITY.ln(),
            crate::MAX_VERTICAL_DENSITY.ln(),
        );
        let mut level = density.ln().clamp(minimum, maximum);
        let height_response = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 16.0;
                ui.spacing_mut().slider_rail_height = 4.0;
                ui.spacing_mut().slider_width = 64.0;
                ui.add(egui::Slider::new(&mut level, minimum..=maximum).show_value(false))
            })
            .inner
            .on_hover_text("Read height");
        height_response
            .widget_info(|| egui::WidgetInfo::slider(true, f64::from(level), "Read height level"));
        if height_response.changed() {
            st.nav.requested_read_density = Some(level.exp());
        }
        let can_grow = density < crate::MAX_VERTICAL_DENSITY - 1.0e-3;
        let taller = ui
            .add_enabled(
                can_grow,
                ui::icons::IconButton::new(ui::icons::AppIcon::ZoomIn, "Taller reads"),
            )
            .on_hover_text("Taller reads: fewer rows in view")
            .on_disabled_hover_text("Reads are at their tallest");
        if taller.clicked() {
            st.nav.requested_read_density = Some(density * READ_HEIGHT_STEP);
        }
    }

    pub(super) fn show_annotation_search_results(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if crate::app::shell_controller::search_popup_visible(
            &st.nav.locus_editor,
            &st.nav.annotation_search_results.query,
            !st.nav.annotation_search_results.hits.is_empty(),
        ) && let Some(position) = st.nav.search_popup_position
        {
            egui::Window::new("Annotation search results")
                .id(egui::Id::new("annotation-search-results"))
                .fixed_pos(position)
                .fixed_size(egui::vec2(460.0, 260.0))
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .show(ui.ctx(), |ui| {
                    if let Some(note) = &st.nav.locus_search_note {
                        ui.label(
                            egui::RichText::new(&note.text)
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    for hit in st.nav.annotation_search_results.hits.iter().take(12) {
                        let name = annotation_search_hit_primary_label(hit);
                        let identifiers = annotation_search_hit_secondary_identity(hit);
                        let detail = format!(
                            "{}{}:{}-{} · {}",
                            if identifiers.is_empty() {
                                String::new()
                            } else {
                                format!("{identifiers} · ")
                            },
                            hit.record.contig,
                            hit.record.start.saturating_add(1),
                            hit.record.end,
                            hit.track_name
                        );
                        let mut label = egui::text::LayoutJob::default();
                        label.append(
                            name,
                            0.0,
                            egui::TextFormat::simple(
                                egui::FontId::proportional(12.0),
                                crate::theme::adapt(egui::Color32::from_gray(30)),
                            ),
                        );
                        label.append(
                            &format!("  ·  {detail}"),
                            0.0,
                            egui::TextFormat::simple(
                                egui::FontId::proportional(10.5),
                                crate::theme::adapt(egui::Color32::from_gray(105)),
                            ),
                        );
                        if ui
                            .add_sized(
                                [ui.available_width(), 26.0],
                                egui::Button::new(egui::WidgetText::from(label)),
                            )
                            .clicked()
                        {
                            st.nav.annotation_hit_requested = Some(hit.clone());
                        }
                    }
                    if st.nav.annotation_search_results.hits.len() > 12 {
                        ui.label(format!(
                            "{} more matches; continue typing to narrow the list",
                            st.nav.annotation_search_results.hits.len() - 12
                        ));
                    }
                    if st.nav.annotation_search_results.index_truncated
                        || st.nav.annotation_search_results.scan_truncated
                    {
                        ui.label(
                            "Search was bounded; a more specific prefix may find omitted matches",
                        );
                    }
                });
        }
    }

    /// Shows the expanded or collapsed Properties panel and returns its rectangle.
    #[allow(clippy::too_many_lines)]
    pub(super) fn show_properties_panel(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        displayed_properties_expanded: bool,
    ) -> egui::Rect {
        // The panel has two tabs. Properties describes what is selected in the data; Display
        // holds the settings of one track. The track whose settings are open is the Display
        // tab's subject, and the last one is remembered so the tab can be returned to.
        let display_key = st.tracks.rendered_track_settings_panel;
        let last_display_key_id = egui::Id::new("display-tab-last-track");
        if let Some(key) = display_key {
            ui.data_mut(|data| data.insert_temp(last_display_key_id, key));
        }
        let default_display_key = ui
            .data(|data| data.get_temp::<ui::TrackFrameKey>(last_display_key_id))
            .filter(|key| match key {
                ui::TrackFrameKey::Alignment(id) => self
                    .session
                    .alignment_tracks
                    .iter()
                    .any(|track| track.config.id == *id),
                ui::TrackFrameKey::Auxiliary(id) => {
                    st.tracks.track_controls.iter().any(|track| track.id == *id)
                }
                ui::TrackFrameKey::Reference => true,
                ui::TrackFrameKey::Group { .. } => false,
            })
            .or_else(|| {
                self.session
                    .alignment_tracks
                    .first()
                    .map(|track| ui::TrackFrameKey::Alignment(track.config.id))
            })
            .unwrap_or(ui::TrackFrameKey::Reference);
        // The panel's other tabs are lists used while looking at the data. Each was a floating
        // window; its own flag still says it is open, and exactly one tab is.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum SideTab {
            Properties,
            Display,
            Regions,
            Review,
            Messages,
            /// The junctions of the splicing comparison on screen.
            Junctions,
            /// The isoforms its long reads show.
            Isoforms,
        }
        // Beside a splicing comparison the panel lists its junctions; the lists of places
        // belong to a tab of tracks and keep their tabs for there.
        let comparing = st.splicing.is_some();
        let mut side = if display_key.is_some() {
            SideTab::Display
        } else if st.lists.regions_open {
            SideTab::Regions
        } else if st.lists.review_open {
            SideTab::Review
        } else if st.commands.shell.notifications_open {
            SideTab::Messages
        } else if let Some(list) = crate::splicing::table::side_list(ui.ctx()).filter(|_| comparing)
        {
            match list {
                crate::splicing::table::SideList::Junctions => SideTab::Junctions,
                crate::splicing::table::SideList::Isoforms => SideTab::Isoforms,
            }
        } else {
            SideTab::Properties
        };
        let shown = side;
        // Selecting something in the data is a request to read about it.
        if st.properties_evidence_changed {
            side = SideTab::Properties;
        }
        ui::docked::set_side_rect(ui.ctx(), None);
        let panel_rect = if displayed_properties_expanded {
            egui::Panel::right("properties-panel")
                .default_size(360.0)
                .size_range(300.0..=560.0)
                .resizable(true)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (tab, name, hint) in [
                            (
                                SideTab::Properties,
                                "Properties",
                                "Details of the read, variant or feature you select",
                            ),
                            (SideTab::Display, "Display", "How a track is drawn"),
                            (
                                SideTab::Junctions,
                                "Junctions",
                                "The comparison's junctions as a list, to order and step through",
                            ),
                            (
                                SideTab::Isoforms,
                                "Isoforms",
                                "The isoforms the long reads show, to order and step through",
                            ),
                            (
                                SideTab::Regions,
                                "Regions",
                                "Regions of interest: places you have marked",
                            ),
                            (
                                SideTab::Review,
                                "Review",
                                "The review queue: loci to work through, with a status each",
                            ),
                        ] {
                            // A comparison has Junctions where a tab of tracks has the lists
                            // of places; one of those opened from a menu still shows its tab.
                            let offered = match tab {
                                SideTab::Junctions | SideTab::Isoforms => comparing,
                                SideTab::Regions | SideTab::Review => !comparing || shown == tab,
                                _ => true,
                            };
                            if !offered {
                                continue;
                            }
                            if ui
                                .selectable_label(shown == tab, name)
                                .on_hover_text(hint)
                                .clicked()
                            {
                                side = tab;
                            }
                        }
                        // Errors and warnings take a tab only while they are being read.
                        if shown == SideTab::Messages {
                            let _ = ui.selectable_label(true, "Messages");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(ui::icons::IconButton::new(
                                    ui::icons::AppIcon::ChevronRight,
                                    "Collapse this panel",
                                ))
                                .on_hover_text("Collapse this panel")
                                .clicked()
                            {
                                st.properties_expanded = false;
                                side = SideTab::Properties;
                            }
                        });
                    });
                    ui.separator();
                    if matches!(
                        shown,
                        SideTab::Regions
                            | SideTab::Review
                            | SideTab::Messages
                            | SideTab::Junctions
                            | SideTab::Isoforms
                    ) {
                        // Its content is drawn over this space by the list itself.
                        let rest = ui.available_rect_before_wrap();
                        ui::docked::set_side_rect(ui.ctx(), Some(rest));
                        ui.allocate_rect(rest, egui::Sense::hover());
                        return;
                    }
                    if let Some(key) = display_key {
                        egui::ScrollArea::vertical()
                            .id_salt("display-panel-scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                self.show_track_display_settings(ui, st, key);
                            });
                        return;
                    }
                    if let Some(panel_id) = ui::inspectors::show_inspected_item_switcher(self, ui) {
                        st.nav.panel_to_activate = Some(panel_id);
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("properties-panel-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let inspector_actions = ui::inspectors::show_properties(
                                self,
                                ui,
                                &st.snapshot.inspectors,
                                st.inspect.variant_sample_search.clone(),
                            );
                            st.inspect.clear_selection |= inspector_actions.clear_selection;
                            st.inspect.selected_to_top_requested |=
                                inspector_actions.selected_to_top_requested;
                            st.inspect.chain_navigation_requested =
                                inspector_actions.chain_navigation_requested;
                            st.inspect.mate_panel_requested |=
                                inspector_actions.mate_panel_requested;
                            st.inspect.chain_panel_requested =
                                inspector_actions.chain_panel_requested;
                            st.inspect.chain_all_panels_requested |=
                                inspector_actions.chain_all_panels_requested;
                            st.inspect.variant_partner_requested =
                                inspector_actions.variant_partner_requested;
                            st.inspect.variant_endpoint_requested =
                                inspector_actions.variant_endpoint_requested;
                            st.inspect.interaction_endpoint_requested =
                                inspector_actions.interaction_endpoint_requested;
                            st.inspect.variant_pileup_requested =
                                inspector_actions.variant_pileup_requested;
                            st.inspect.variant_modification_requested =
                                inspector_actions.variant_modification_requested;
                            st.inspect.variant_genotypes_export_requested |=
                                inspector_actions.variant_genotypes_export_requested;
                            st.inspect.variant_evidence_export_requested |=
                                inspector_actions.variant_evidence_export_requested;
                            st.inspect.junction_bed_export_requested |=
                                inspector_actions.junction_bed_export_requested;
                            st.inspect.sashimi_png_export_requested |=
                                inspector_actions.sashimi_png_export_requested;
                            st.inspect.sashimi_svg_export_requested |=
                                inspector_actions.sashimi_svg_export_requested;
                            st.lists.add_selected_feature_to_review |=
                                inspector_actions.add_selected_feature_to_review;
                            if inspector_actions.copy_feature_sequence.is_some() {
                                st.feature_sequence_action =
                                    inspector_actions.copy_feature_sequence;
                            }
                            if inspector_actions.gene_transcripts_toggled.is_some() {
                                st.gene_transcripts_action =
                                    inspector_actions.gene_transcripts_toggled;
                            }
                            if inspector_actions.show_all_transcripts_requested.is_some() {
                                st.inspect.show_all_transcripts_requested =
                                    inspector_actions.show_all_transcripts_requested;
                            }
                            st.lists.review_open |= inspector_actions.review_open;
                            if inspector_actions.sampling_closed {
                                st.sampling_inspect = Some(None);
                            }
                            if let (Some(action), Some(inspection)) =
                                (inspector_actions.sampling_action, self.sampling_inspection)
                            {
                                use crate::inspection::document::InspectorActionId;
                                use crate::ui::frame::read_notices::ReadNoticeAction;
                                let change = match action {
                                    InspectorActionId::SetReadsPerWindow(reads) => {
                                        Some(ReadNoticeAction::ReadsPerWindow(reads))
                                    }
                                    InspectorActionId::SetReadDisplayComplete => {
                                        Some(ReadNoticeAction::ShowEveryRead)
                                    }
                                    _ => None,
                                };
                                match change {
                                    Some(change) => {
                                        st.read_notice_action = Some((
                                            inspection.panel_id,
                                            inspection.track_id,
                                            change,
                                        ));
                                    }
                                    None => {
                                        st.tracks.track_settings_panel =
                                            Some(crate::ui::tracks::TrackFrameKey::Alignment(
                                                inspection.track_id,
                                            ));
                                    }
                                }
                            }
                            st.inspect.variant_sample_search =
                                inspector_actions.variant_sample_search;
                        });
                })
                .response
                .rect
        } else {
            egui::Panel::right("properties-panel-collapsed")
                .exact_size(30.0)
                .resizable(false)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        if ui
                            .add(ui::icons::IconButton::new(
                                ui::icons::AppIcon::ChevronLeft,
                                "Expand Properties panel",
                            ))
                            .on_hover_text("Expand Properties panel")
                            .clicked()
                        {
                            st.properties_expanded = true;
                        }
                        // Each tab says what it opens, set down its length.
                        let vertical_tab = |ui: &mut egui::Ui, name: &str, hint: &str| {
                            let colour = crate::theme::adapt(egui::Color32::from_rgb(92, 99, 112));
                            let galley = ui.painter().layout_no_wrap(
                                name.to_owned(),
                                egui::FontId::proportional(12.0),
                                colour,
                            );
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(galley.size().y, galley.size().x + 8.0),
                                egui::Sense::click(),
                            );
                            ui.painter().add(
                                egui::epaint::TextShape::new(
                                    egui::pos2(rect.right(), rect.top() + 4.0),
                                    galley,
                                    colour,
                                )
                                .with_angle(std::f32::consts::FRAC_PI_2),
                            );
                            response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(hint)
                                .clicked()
                        };
                        if vertical_tab(ui, "Properties", "Details of what you select") {
                            st.properties_expanded = true;
                        }
                        ui.add_space(10.0);
                        if vertical_tab(ui, "Display", "How a track is drawn") {
                            st.properties_expanded = true;
                            side = SideTab::Display;
                        }
                        ui.add_space(10.0);
                        if comparing {
                            if vertical_tab(ui, "Junctions", "The comparison's junctions") {
                                st.properties_expanded = true;
                                side = SideTab::Junctions;
                            }
                            ui.add_space(10.0);
                            if vertical_tab(ui, "Isoforms", "The isoforms the long reads show") {
                                st.properties_expanded = true;
                                side = SideTab::Isoforms;
                            }
                        } else {
                            if vertical_tab(ui, "Regions", "Regions of interest") {
                                st.properties_expanded = true;
                                side = SideTab::Regions;
                            }
                            ui.add_space(10.0);
                            if vertical_tab(ui, "Review", "The review queue") {
                                st.properties_expanded = true;
                                side = SideTab::Review;
                            }
                        }
                    });
                })
                .response
                .rect
        };
        // The tab chosen this frame, applied once: each tab's own flag says whether it is open.
        if side != shown {
            st.tracks.track_settings_panel =
                (side == SideTab::Display).then_some(default_display_key);
            st.lists.regions_open = side == SideTab::Regions;
            st.lists.review_open = side == SideTab::Review;
            st.commands.shell.notifications_open = side == SideTab::Messages;
            // A list is where the panel rests beside a comparison: choosing Properties
            // leaves it, and closing any other tab returns to it.
            if comparing {
                use crate::splicing::table::SideList;
                let list = match side {
                    SideTab::Junctions => Some(Some(SideList::Junctions)),
                    SideTab::Isoforms => Some(Some(SideList::Isoforms)),
                    SideTab::Properties => Some(None),
                    _ => None,
                };
                if let Some(list) = list {
                    ui.data_mut(|data| {
                        data.insert_temp(crate::splicing::table::side_list_id(), list);
                    });
                }
            }
        }
        panel_rect
    }
}

/// The scale beside the toolbar, to as many digits as mean something: `5.6 bp per pixel`,
/// `0.04 bp per pixel`, `1,200 bp per pixel`.
pub(crate) fn bases_per_pixel_label(bases_per_pixel: f64) -> String {
    let value = if bases_per_pixel >= 100.0 {
        crate::inspection::inspector_controller::grouped_position(bases_per_pixel.round() as u64)
    } else if bases_per_pixel >= 10.0 {
        format!("{bases_per_pixel:.0}")
    } else if bases_per_pixel >= 1.0 {
        format!("{bases_per_pixel:.1}")
    } else {
        format!("{bases_per_pixel:.2}")
    };
    format!("{value} bp per pixel")
}

/// How far one press of a read height button goes.
const READ_HEIGHT_STEP: f32 = 1.25;

/// The genome zoom slider's top end: `log10(contig / narrowest span)`, so its maximum lands
/// exactly on [`rgv_core::MIN_VISIBLE_BASES`] across the panel. A contig no longer than the
/// minimum gets a token range, since it cannot zoom at all.
pub(crate) fn zoom_slider_maximum(contig_length: u64) -> f64 {
    let contig = contig_length.max(1) as f64;
    (contig / rgv_core::minimum_visible_span(contig_length) as f64)
        .log10()
        .max(1.0e-3)
}

/// The span, in bases, a slider position asks for, never narrower than the zoom limit.
pub(crate) fn zoom_slider_span(contig_length: u64, zoom_level: f64) -> u64 {
    let contig = contig_length.max(1) as f64;
    (contig / 10_f64.powf(zoom_level))
        .round()
        .clamp(rgv_core::minimum_visible_span(contig_length) as f64, contig) as u64
}

#[cfg(test)]
mod zoom_slider_tests {
    use super::{zoom_slider_maximum, zoom_slider_span};
    use rgv_core::MIN_VISIBLE_BASES;

    #[test]
    fn slider_maximum_is_the_zoom_limit() {
        let contig = 198_295_559_u64;
        let maximum = zoom_slider_maximum(contig);
        assert_eq!(zoom_slider_span(contig, maximum), MIN_VISIBLE_BASES);
        // Past the end (a stale level) still clamps to the limit.
        assert_eq!(zoom_slider_span(contig, maximum + 2.0), MIN_VISIBLE_BASES);
        assert_eq!(zoom_slider_span(contig, 0.0), contig);
        assert_eq!(zoom_slider_span(contig, 3.0), 198_296);
    }

    #[test]
    fn small_contigs_cannot_zoom_past_their_length() {
        let small = MIN_VISIBLE_BASES - 2;
        assert_eq!(zoom_slider_span(small, zoom_slider_maximum(small)), small);
        assert_eq!(zoom_slider_span(small, 1.0), small);
        assert!(zoom_slider_maximum(small) > 0.0);
        assert_eq!(
            zoom_slider_span(400, zoom_slider_maximum(400)),
            MIN_VISIBLE_BASES
        );
    }
}
