//! Central workspace canvas: genome context, track chrome, genomic text and scrollbars.

use super::sample_strip;
use crate::ui::frame::{ShellFrame, read_panel_scrollbar_rect, remap_genomic_texts_for_layout};
use crate::{Viewer, ui};

impl Viewer {
    #[allow(clippy::too_many_lines)]
    pub(super) fn show_workspace_canvas(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        properties_rect: egui::Rect,
        displayed_properties_expanded: bool,
    ) {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let panel_inputs = st
                .panel_contexts
                .iter()
                .map(|(id, name, length, viewport, _)| {
                    let cytobands = if self
                        .session
                        .assembly
                        .cytobands_for(viewport.interval().contig())
                        .next()
                        .is_some()
                    {
                        ui::CytobandAvailability::Present
                    } else {
                        ui::CytobandAvailability::Absent
                    };
                    ui::WorkspacePanelLayoutInput {
                        panel_id: *id,
                        contig_name: name.clone(),
                        contig_length: *length,
                        cytobands,
                    }
                })
                .collect::<Vec<_>>();
            let layout_input = ui::WorkspaceLayoutInput::new(
                ui.max_rect(),
                properties_rect,
                displayed_properties_expanded,
                panel_inputs,
                ui::GenomeContextMetrics::measured(ui),
                self.window.scale_factor() as f32,
                self.egui_context.zoom_factor(),
            )
            // The width the user gave the names column this frame (dragging its edge), or
            // none at all when the column is hidden.
            .with_track_names_width(if st.commands.hide_track_names {
                0.0
            } else {
                f32::from(st.commands.track_names_width)
            });
            let candidate_layout = ui::WorkspaceLayoutSnapshot::compute(
                layout_input.clone(),
                st.layout.previous_workspace_layout.revision,
            );
            let workspace_layout = if candidate_layout == st.layout.previous_workspace_layout {
                candidate_layout
            } else {
                ui::WorkspaceLayoutSnapshot::compute(
                    layout_input,
                    st.layout
                        .previous_workspace_layout
                        .revision
                        .saturating_add(1),
                )
            };
            let geometry = workspace_layout.canvas_geometry();
            st.layout.new_canvas_geometry = geometry;
            ui.painter().rect_filled(
                workspace_layout.genome_context,
                0.0,
                crate::theme::adapt(egui::Color32::from_gray(250)),
            );
            ui.painter().line_segment(
                [
                    workspace_layout.context_gutter.right_top(),
                    workspace_layout.context_gutter.right_bottom(),
                ],
                egui::Stroke::new(1.0, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
            );
            for (index, ((id, name, length, viewport, genome_overview), panel_layout)) in st
                .panel_contexts
                .iter()
                .zip(&workspace_layout.panels)
                .enumerate()
            {
                let interaction = ui::paint_named_genome_context(
                    ui,
                    &self.session.assembly,
                    name,
                    *length,
                    *viewport,
                    genome_overview,
                    id.get(),
                    panel_layout,
                    self.session
                        .panels
                        .get(*id)
                        .and_then(|panel| panel.name.as_deref()),
                    self.panel_genome_projection(*id).as_ref(),
                );
                if interaction.pointer_down
                    || interaction.activate_requested
                    || interaction.clicked_position.is_some()
                    || interaction.show_all
                    || interaction.chromosome_requested.is_some()
                    || interaction.ruler_pan_points.is_some()
                    || interaction.ruler_zoom.is_some()
                    || interaction.ruler_drag_started.is_some()
                    || interaction.keyboard_pan_fraction.is_some()
                    || interaction.keyboard_zoom_factor.is_some()
                {
                    st.layout.overview_interaction = interaction;
                    st.layout.overview_panel_id = *id;
                }
                if let Some(caption) = self
                    .session
                    .panels
                    .get(*id)
                    .and_then(|panel| panel.caption.as_deref())
                {
                    // The panel's purpose (chimeric split screen), in place of the contig name
                    // after "Panel N", which it repeats.
                    let painter = ui.painter().with_clip_rect(panel_layout.header);
                    let font = egui::FontId::proportional(12.0);
                    // Backed only behind its own words and only as tall as the name's row, so
                    // it covers the contig name and nothing of the bar or its box below.
                    let words = painter
                        .layout_no_wrap(
                            caption.to_owned(),
                            font.clone(),
                            ui.visuals().strong_text_color(),
                        )
                        .size()
                        .x;
                    let row = egui::Rect::from_min_size(
                        panel_layout.header.left_top() + egui::vec2(44.0, 0.0),
                        egui::vec2(
                            // Room at the right for the panel's close button.
                            (words + 10.0).min((panel_layout.header.width() - 66.0).max(0.0)),
                            font.size + 2.0,
                        ),
                    );
                    painter.rect_filled(
                        row,
                        0.0,
                        crate::theme::adapt(egui::Color32::from_gray(250)),
                    );
                    painter.text(
                        row.left_center() + egui::vec2(4.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        caption,
                        font,
                        ui.visuals().strong_text_color(),
                    );
                }
                if st.nav.panel_controls.len() > 1 {
                    // Close this panel where it is, not only from the Panels list.
                    let size = egui::vec2(18.0, 18.0);
                    let rect = egui::Rect::from_min_size(
                        panel_layout.header.right_top() + egui::vec2(-size.x - 4.0, 0.0),
                        size,
                    );
                    let close = ui
                        .put(
                            rect,
                            ui::icons::IconButton::new(ui::icons::AppIcon::Close, "Close panel")
                                .small(),
                        )
                        .on_hover_text("Close this panel");
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Close panel {}", id.get()),
                        )
                    });
                    if close.clicked() {
                        st.nav.panel_to_close = Some(*id);
                    }
                }
                if index > 0 {
                    ui.painter().line_segment(
                        [
                            panel_layout.header.left_top(),
                            panel_layout.header.left_bottom(),
                        ],
                        egui::Stroke::new(1.0, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
                    );
                }
            }
            st.layout.new_workspace_layout = workspace_layout.clone();
            // The sample attribute strip takes a band at the right of the track names; the
            // names and their controls are laid out in what is left.
            let (strip_rows, strip_columns) = self.sample_strip_rows(st);
            let strip_width =
                sample_strip::strip_width(strip_columns).min(geometry.gutter.width() * 0.4);
            let mut names_geometry = geometry;
            names_geometry.gutter.max.x -= strip_width;
            let gutter = ui::paint_track_viewport_chrome_with_sections(
                ui,
                names_geometry,
                &st.layout.track_frames,
                self.session.panels.annotation_scroll_points,
                0.0,
                // Section chrome belongs to the current pane-layout
                // revision. A scroll display cache can legitimately lag
                // by one frame during a window resize; mixing its old
                // annotation edge with the new read-pane edge stretches
                // the Read data header across the intervening space.
                st.layout.pane_annotation_top,
                st.layout.pane_annotation_bottom,
                st.layout.selected_track,
                &st.layout.selected_annotation_track_ids,
                &self.session.panels.active().selected_read_tracks,
                &st.layout.track_groups,
                ui::TrackSectionChrome {
                    annotation_expanded: self
                        .session
                        .track_presentation
                        .annotation_section_expanded,
                    reads_expanded: self.session.track_presentation.read_section_expanded,
                    annotation_track_count: st.layout.annotation_track_count,
                    read_track_count: st.layout.read_track_count,
                    annotation_content_top: st.layout.pane_layout.annotation.pane_rect.top(),
                    read_content_top: st.layout.pane_layout.reads.pane_rect.top(),
                },
            );
            self.paint_reorder_feedback(
                ui,
                geometry,
                &st.layout.pane_layout,
                gutter.reorder_drag.as_ref(),
            );
            if strip_width > 0.0 {
                let band = egui::Rect::from_min_max(
                    egui::pos2(names_geometry.gutter.right(), geometry.gutter.top()),
                    geometry.gutter.right_bottom(),
                );
                st.sample_strip_sort = self.paint_sample_strip(
                    ui,
                    band,
                    &strip_rows,
                    strip_columns,
                    st.layout.pane_annotation_bottom,
                );
            }
            // The right edge of the names column drags to change its width.
            if geometry.gutter.width() > 0.0 {
                let edge = egui::Rect::from_center_size(
                    egui::pos2(geometry.gutter.right(), geometry.gutter.center().y),
                    egui::vec2(6.0, geometry.gutter.height()),
                );
                let handle = ui
                    .interact(
                        edge,
                        egui::Id::new("track-names-width"),
                        egui::Sense::drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if handle.dragged()
                    && let Some(pointer) = handle.interact_pointer_pos()
                {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    st.commands.track_names_width =
                        (pointer.x - geometry.gutter.left()).round().clamp(
                            f32::from(rgv_core::MINIMUM_TRACK_NAMES_WIDTH),
                            f32::from(rgv_core::MAXIMUM_TRACK_NAMES_WIDTH),
                        ) as u16;
                }
            }
            st.layout.pane_divider_rect = gutter.pane_divider_rect;
            st.tracks.track_ui_actions.extend(gutter.actions);
            let frame_genomic_texts = remap_genomic_texts_for_layout(
                &self.composite_display_list.texts,
                &st.layout.previous_workspace_layout,
                &workspace_layout,
            );
            ui::paint_genomic_text(ui, geometry.genomic, &frame_genomic_texts);
            // Read-level text (base letters, event lengths, junction counts) belongs to the
            // alignment capture the GPU draws, which this frame's commit or second display
            // rebuild may still replace. Reserve its place in the shape order; it is laid out
            // from the drawn capture in `submit_ui_frame`.
            ui.painter()
                .with_clip_rect(geometry.genomic)
                .add(ui::presented_text::presented_text_slot(geometry.genomic));
            self.paint_sashimi_overlays(ui, st, geometry.genomic);
            self.paint_read_hover_tooltip(ui, geometry.genomic);
            self.paint_variant_hover(ui, geometry.genomic);
            self.paint_coverage_hover(ui, geometry.genomic);
            self.paint_annotation_hover(ui, geometry.genomic);
            self.paint_genome_alignment_density(ui, geometry.genomic);
            self.paint_genome_boundaries(ui, geometry.genomic);
            self.paint_cursor_guide(ui, geometry.genomic);
            self.paint_region_draw(ui, geometry.genomic);
            self.paint_modification_legends(ui, geometry.genomic);
            self.paint_sampling_marks(ui, st, geometry.genomic);
            self.paint_read_notice_banners(ui, st, geometry.genomic);
            self.paint_lane_notices(ui, st, geometry.genomic);
            // Labels of lanes drawn by the experimental tile pipeline; none under `Legacy`.
            let tile_label_texts = self.track_tiles.label_texts().cloned().collect::<Vec<_>>();
            if !tile_label_texts.is_empty() {
                ui::paint_genomic_text(ui, geometry.genomic, &tile_label_texts);
            }
            for ((_, panel_id, locus), panel_layout) in
                st.nav.panel_controls.iter().zip(&workspace_layout.panels)
            {
                let canvas_accessibility = ui.interact(
                    panel_layout.canvas,
                    egui::Id::new(("genomic-canvas-accessibility", panel_id)),
                    egui::Sense::focusable_noninteractive(),
                );
                st.layout.genomic_canvas_layer_id = Some(canvas_accessibility.layer_id);
                let canvas_label = if *panel_id == st.snapshot.active_panel_id {
                    st.snapshot.selection_summary.as_ref().map_or_else(
                        || format!("Genome tracks at {locus}; no evidence selected"),
                        |selection| format!("Genome tracks at {locus}; {selection}"),
                    )
                } else {
                    format!("Genome tracks at {locus}; inactive locus panel")
                };
                canvas_accessibility.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Panel, true, &canvas_label)
                });
            }
            if st.nav.panel_controls.len() > 1 {
                for index in 1..st.nav.panel_controls.len() {
                    let x = workspace_layout.panels[index].track_column.left();
                    ui.painter().line_segment(
                        [
                            egui::pos2(x, geometry.viewport.top()),
                            egui::pos2(x, geometry.viewport.bottom()),
                        ],
                        egui::Stroke::new(1.0, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
                    );
                }
                if let Some(active_index) = st
                    .nav
                    .panel_controls
                    .iter()
                    .position(|(_, id, _)| *id == st.snapshot.active_panel_id)
                {
                    ui.painter().rect_stroke(
                        workspace_layout.panels[active_index].track_column,
                        0.0,
                        egui::Stroke::new(
                            1.5,
                            crate::theme::adapt(egui::Color32::from_rgb(45, 92, 175)),
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            Self::paint_workspace_scrollbars(ui, st, &workspace_layout);
        });
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn paint_workspace_scrollbars(
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        workspace_layout: &ui::WorkspaceLayoutSnapshot,
    ) {
        for workspace in &mut st.layout.workspace_scrollbars {
            let full = workspace_layout.panels[workspace.index].scrollbar;
            let split_y = workspace
                .annotation_clip_bottom
                .clamp(full.top(), full.bottom());
            let annotation_top = workspace.annotation_clip_top.clamp(full.top(), split_y);
            let annotation_rect = egui::Rect::from_min_max(
                egui::pos2(full.left(), annotation_top),
                egui::pos2(full.right(), split_y),
            );
            if annotation_rect.height() > 1.0 {
                workspace.annotation_interaction = ui::paint_workspace_annotation_scrollbar(
                    ui,
                    annotation_rect,
                    workspace.panel_id,
                    workspace.annotation_maximum,
                    &mut workspace.annotation_offset,
                    workspace.annotation_overview.as_ref(),
                );
            }
            ui.painter().line_segment(
                [
                    egui::pos2(full.left(), split_y),
                    egui::pos2(full.right(), split_y),
                ],
                egui::Stroke::new(1.0, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
            );
            let read_top = workspace.read_clip_top.clamp(split_y, full.bottom());
            let read_scrollbar_left =
                if workspace.read_stack_maximum > f32::EPSILON && full.bottom() - read_top > 1.0 {
                    let stack_rect = egui::Rect::from_min_max(
                        egui::pos2(full.left(), read_top),
                        egui::pos2(full.center().x, full.bottom()),
                    );
                    workspace.read_stack_interaction = ui::paint_read_stack_scrollbar(
                        ui,
                        stack_rect,
                        workspace.panel_id,
                        workspace.read_stack_maximum,
                        &mut workspace.read_stack_offset,
                    );
                    ui.painter().line_segment(
                        [
                            egui::pos2(full.center().x, read_top),
                            egui::pos2(full.center().x, full.bottom()),
                        ],
                        egui::Stroke::new(0.75, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
                    );
                    full.center().x
                } else {
                    full.left()
                };
            for scrollbar in &mut workspace.read_panels {
                let rect =
                    read_panel_scrollbar_rect(full, read_scrollbar_left, scrollbar.allocation);
                scrollbar.interaction = ui::paint_read_panel_scrollbar(
                    ui,
                    rect,
                    workspace.panel_id,
                    scrollbar.track_id,
                    scrollbar.maximum,
                    &mut scrollbar.offset,
                    scrollbar.density,
                    rect.height().max(1.0),
                    scrollbar.preview_fraction,
                    Some(&scrollbar.overview),
                    scrollbar.provisional,
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.left(), rect.top()),
                        egui::pos2(rect.right(), rect.top()),
                    ],
                    egui::Stroke::new(1.0, crate::theme::adapt(crate::ui::HAIRLINE_COLOR)),
                );
            }
        }
    }
}
