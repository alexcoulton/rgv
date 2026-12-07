//! Deferred navigation, export, settings, file and cache requests.

use crate::Viewer;
use crate::action::{Action, Preferences, TrackLoad, TrackLoadKind};
use crate::app::tasks::SessionLoadKind;
use crate::inspection::rna::{
    junction_bed_export, rna_export_file_name, sashimi_export_display, sashimi_svg_export,
};
use crate::inspection::variant::{
    variant_evidence_export_tsv, variant_export_file_name, variant_genotype_export_tsv,
};
use crate::ui::frame::ShellFrame;
use rgv_automation::{AutomationSnapshotFormat, AutomationSnapshotScope};
use rgv_core::MAXIMUM_VIEW_PANELS;
use rgv_render::ContextSceneGpuFrame;
use std::path::Path;

impl Viewer {
    pub(super) fn apply_locus_search_and_panel_changes(&mut self, st: &mut ShellFrame) {
        // The frame's copy of the position text is taken back only when it was typed in:
        // a view moved during the frame (a click on the ruler or the overview) has already
        // put the new position in the box, which an unedited copy would overwrite.
        if st.nav.locus_search_changed {
            self.locus_editor = std::mem::take(&mut st.nav.locus_editor);
        }
        self.check_pending_mutation();
        // The focused panel's name, as edited in the View menu.
        let edited = std::mem::take(&mut st.nav.panel_name);
        let edited = (!edited.trim().is_empty()).then(|| edited.trim().to_owned());
        if self.session.panels.active().name != edited {
            self.session.panels.active_mut().name = edited;
            self.bump_workspace_revision();
            self.window.request_redraw();
        }
        if st.nav.locus_search_changed
            && !st.nav.navigate_requested
            && self.locus_editor.trim().chars().count() >= 2
        {
            // While a mutation is being typed against a gene, the list shows the gene.
            let query = match rgv_layout::parse_mutation_query(&self.locus_editor) {
                Some(mutation) => {
                    (!matches!(mutation.place, rgv_layout::MutationPlace::Genomic { .. }))
                        .then_some(mutation.name)
                }
                None => (!self.locus_expression_is_coordinates(&self.locus_editor))
                    .then(|| self.locus_editor.clone()),
            };
            if let Some(query) = query {
                self.request_annotation_search(&query, false, false);
            }
        }
        for action in crate::action::translate::panel_strip_requests(
            st.nav.panel_to_move,
            st.nav.panel_to_close,
            st.nav.panel_to_activate,
        ) {
            // A panel that vanished between the frame and its commit is not an error.
            let _ = self.apply_action(action);
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_inspector_exports(&mut self, st: &mut ShellFrame) {
        if st.inspect.variant_genotypes_export_requested
            && let Some(inspector) = &st.snapshot.inspectors.variant_inspector
        {
            let record = &inspector.query.records[inspector.record_index];
            let file_name = variant_export_file_name(record, "variant-genotypes");
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name(file_name)
                .add_filter("Tab-separated values", &["tsv"])
                .save_file()
            {
                self.start_export(path, variant_genotype_export_tsv(inspector));
            }
        }
        if st.inspect.variant_evidence_export_requested
            && let Some(inspector) = &st.snapshot.inspectors.variant_inspector
        {
            let record = &inspector.query.records[inspector.record_index];
            let file_name = variant_export_file_name(record, "alignment-evidence");
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name(file_name)
                .add_filter("Tab-separated values", &["tsv"])
                .save_file()
            {
                self.start_export(
                    path,
                    variant_evidence_export_tsv(
                        inspector,
                        &st.snapshot.inspectors.variant_alignment_evidence,
                    ),
                );
            }
        }
        if st.inspect.junction_bed_export_requested {
            let bundle = self.sashimi_export_bundle();
            let selected_id = self
                .session
                .panels
                .active()
                .selected_alignment_track
                .unwrap_or_else(|| self.primary_alignment_track_id());
            if let Some(track) = bundle
                .tracks
                .iter()
                .find(|track| track.id == selected_id)
                .cloned()
                .or_else(|| bundle.tracks.first().cloned())
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name(rna_export_file_name(&track.name, "junctions", "bed"))
                    .add_filter("BED", &["bed"])
                    .save_file()
            {
                let contig = bundle.contig_name;
                let viewport = bundle.viewport.interval();
                let annotations = bundle.annotations;
                self.start_export_job(path, move |path| {
                    std::fs::write(
                        path,
                        junction_bed_export(&track, &contig, viewport, &annotations),
                    )
                });
            }
        }
        if st.inspect.sashimi_png_export_requested {
            let bundle = self.sashimi_export_bundle();
            if !bundle.tracks.is_empty()
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name("rgv-sashimi.png")
                    .add_filter("PNG image", &["png"])
                    .save_file()
            {
                let scale =
                    crate::automation::export::interactive_export_scale(self.window.scale_factor());
                let gpu = self.export_gpu();
                self.start_export_job(path, move |path| {
                    let (display, width, height) = sashimi_export_display(&bundle);
                    crate::automation::export::write_png_export(
                        gpu.as_ref(),
                        &display,
                        width,
                        height,
                        scale,
                        &path,
                    )
                });
            }
        }
        if st.inspect.sashimi_svg_export_requested {
            let bundle = self.sashimi_export_bundle();
            if !bundle.tracks.is_empty()
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name("rgv-sashimi.svg")
                    .add_filter("SVG image", &["svg"])
                    .save_file()
            {
                self.start_export_job(path, move |path| {
                    let (display, width, height) = sashimi_export_display(&bundle);
                    std::fs::write(path, sashimi_svg_export(&display, width, height, &bundle))
                });
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_navigation_requests(&mut self, st: &mut ShellFrame) {
        if let Some((track_id, position)) = st.inspect.variant_pileup_requested {
            self.select_variant_alignment_evidence(track_id, position, false);
        } else if let Some((track_id, position)) = st.inspect.variant_modification_requested {
            self.select_variant_alignment_evidence(track_id, position, true);
        }
        if let Some((contig, position)) = st
            .inspect
            .variant_partner_requested
            .take()
            .or(st.inspect.variant_endpoint_requested.take())
            .or(st.inspect.interaction_endpoint_requested.take())
        {
            if let Err(error) = self.open_genomic_position_in_new_panel(&contig, position) {
                self.report_error(error.to_string());
            }
        } else if st.inspect.mate_panel_requested {
            if let Err(error) = self.open_selected_mate_in_new_panel() {
                self.report_error(error.to_string());
            }
        } else if st.inspect.chain_all_panels_requested {
            match self.open_all_chain_segments_in_panels() {
                Ok((opened, requested)) if opened < requested => {
                    self.session.data_status = format!(
                        "Opened {opened} of {requested} supplementary segments; the {MAXIMUM_VIEW_PANELS}-panel workspace cap was reached"
                    );
                }
                Ok((opened, _)) => {
                    self.session.data_status =
                        format!("Opened {opened} supplementary segment panels");
                }
                Err(error) => self.report_error(error.to_string()),
            }
        } else if let Some(index) = st.inspect.chain_panel_requested {
            if let Err(error) = self.open_chain_segment_in_new_panel(index) {
                self.report_error(error.to_string());
            }
        } else if let Some(index) = st.inspect.chain_navigation_requested {
            if let Err(error) = self.navigate_to_chain_segment(index) {
                self.report_error(error.to_string());
            }
        } else if let Some(contig) = st.nav.requested_contig {
            self.navigate_to_contig(contig);
        } else if st.nav.navigate_back_requested {
            self.navigate_history_back();
        } else if st.nav.navigate_forward_requested {
            self.navigate_history_forward();
        } else if st.nav.navigate_home_requested {
            self.navigate_home();
        } else if st.nav.fit_data_requested {
            self.session.data_status = self.fit_view_to_data();
        } else if st.nav.toggle_tracks_linked_requested {
            self.set_tracks_linked(!self.session.track_presentation.tracks_linked);
        } else if let Some(density) = st.nav.requested_read_density {
            self.set_active_panel_read_density(density);
        } else if st.nav.zoom_in_requested {
            self.keyboard_zoom(0.8);
        } else if st.nav.zoom_out_requested {
            self.keyboard_zoom(1.25);
        } else if let Some(span) = st.nav.requested_span {
            let factor = span as f64 / self.session.panels.active().viewport.span();
            if let Ok(viewport) = self.session.panels.active_mut().viewport.zoom_at(
                self.session.panels.active_mut().viewport.pixel_width() * 0.5,
                factor,
                self.session.panels.active_mut().contig_length,
            ) {
                // A slider drag reports a new span every frame; it is one history entry.
                self.set_panel_viewport(
                    self.session.panels.active().id,
                    viewport,
                    crate::action::ViewportCommit::Step,
                );
            }
        }
        if let Some(hit) = st.nav.annotation_hit_requested.take() {
            self.navigate_to_annotation_hit(&hit);
        }
        if st.nav.previous_feature_requested {
            self.request_adjacent_feature(false);
        } else if st.nav.next_feature_requested {
            self.request_adjacent_feature(true);
        }
        if st.nav.navigate_requested {
            let locus = self.locus_editor.clone();
            self.submit_locus_box(&locus);
        }
    }

    /// The locus box, submitted: a mutation or several names resolve through the annotation,
    /// coordinates navigate, and anything else is searched for as a name.
    pub(crate) fn submit_locus_box(&mut self, locus: &str) {
        self.pending_locus_names = None;
        if self.locus_entry_needs_names(locus) {
            self.submit_locus_names(locus);
        } else if self.locus_expression_is_coordinates(locus) {
            if let Err(error) = self.navigate_to_loci(locus) {
                self.report_error(error.to_string());
            } else {
                self.persist_settings();
            }
        } else if self
            .annotation_search_results
            .query
            .trim()
            .eq_ignore_ascii_case(locus.trim())
            && self.annotation_search_results.variant_ids_included
        {
            self.submit_annotation_search_results(locus);
        } else {
            self.request_annotation_search(locus, true, true);
        }
    }

    /// Hands the active theme's palette to the alignment renderers. This is two 2 KiB uniform
    /// writes: resident GPU pages carry palette indices and are not re-uploaded, so a theme
    /// change costs no GPU budget and needs no scene replacement.
    pub(crate) fn apply_theme_to_renderers(&mut self) {
        let theme = crate::theme::active();
        self.alignment_gpu_renderer
            .set_palette(&self.queue, theme.palette());
        self.alignment_summary_gpu_renderer
            .set_palette(&self.queue, theme.palette());
        self.alignment_depth_pyramid_gpu_renderer
            .set_palette(&self.queue, theme.palette());
        self.apply_theme_to_track_tiles();
    }

    pub(super) fn apply_settings_changes(&mut self, st: &mut ShellFrame) {
        // A thin translation: the window's preference controls are one preferences action.
        let requested = Preferences {
            cache_budget_mib: st.commands.cache_budget_mib,
            read_browsing_buffer_percent: st.commands.read_browsing_buffer_percent,
            served_read_browsing_buffer_percent: st.commands.served_read_browsing_buffer_percent,
            diagnostics_opt_in: st.commands.diagnostics_opt_in,
            autosave_enabled: st.commands.autosave_enabled,
            autosave_interval_seconds: st.commands.autosave_interval_seconds,
            autosave_retention: st.commands.autosave_retention,
            interface_scale_percent: st.commands.interface_scale_percent,
            high_contrast: st.commands.high_contrast,
            theme: st.commands.interface_theme,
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
        };
        if requested != Preferences::of(&self.session.settings)
            && let Err(error) = self.apply_action(Action::SetPreferences(requested))
        {
            self.report_error(error.to_string());
        }
        if st.commands.clear_recent_requested {
            self.session.settings.clear_recent();
            // The servers remembered, with the files opened on each, are recent items too.
            self.server_browser.borrow_mut().forget_servers();
            self.persist_settings();
        }
        if let Some(source) = st.commands.recent_alignment_requested.take()
            && let Err(error) = self.load_tracks(vec![TrackLoad {
                source,
                kind: TrackLoadKind::Alignment {
                    remote_index_url: None,
                },
                name: None,
            }])
        {
            self.report_error(error.to_string());
        }
        if let Some(path) = st.commands.recent_session_requested.take() {
            self.handle_dropped_file(Path::new(&path));
        }
        if let Some(locus) = st.commands.recent_locus_requested.take()
            && let Err(error) = self.navigate_to_locus(self.session.panels.active().id, &locus)
        {
            self.report_error(error.to_string());
        }
    }

    /// Opens a chosen file through the action path, so the open is undoable.
    fn load_requested_track(&mut self, path: &std::path::Path, kind: TrackLoadKind) {
        if let Err(error) = self.load_track_path(path, kind) {
            self.report_error(error.to_string());
        }
    }

    /// Open/save/export requests that go through native file dialogs, plus genome requests.
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_file_requests(&mut self, st: &mut ShellFrame) {
        // Several files may be chosen at once. Index files selected along with their data are
        // not opened themselves: each data file finds its index beside it.
        if st.commands.open_alignment_requested
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter("Alignment", &["bam", "cram", "sam", "bai", "csi", "crai"])
                .pick_files()
        {
            for path in crate::sources::data_files_to_open(paths) {
                self.load_requested_track(
                    &path,
                    TrackLoadKind::Alignment {
                        remote_index_url: None,
                    },
                );
            }
        }
        if st.commands.open_reference_requested
            && let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "Reference FASTA or 2bit",
                    &["fa", "fasta", "fna", "gz", "2bit"],
                )
                .pick_file()
        {
            self.load_requested_track(
                &path,
                TrackLoadKind::Reference {
                    remote_index_url: None,
                },
            );
        }
        if st.commands.build_index_requested
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter(
                    "BAM, CRAM, bgzipped VCF, BCF or FASTA",
                    &["bam", "cram", "gz", "bgz", "bcf", "fa", "fasta", "fna"],
                )
                .pick_files()
        {
            for path in paths {
                self.start_index_build(path);
            }
        }
        if st.commands.open_genome_config_requested
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("RGV or IGV genome description", &["json", "rgvgenome"])
                .pick_file()
            && let Err(error) = self.open_genome_configuration(&path)
        {
            self.report_error(error.to_string());
        }
        self.hosted_genomes.filter = std::mem::take(&mut st.commands.hosted_genome_filter);
        if st.commands.refresh_hosted_genomes_requested {
            self.start_hosted_genome_list_refresh();
        }
        if let Some(genome) = st.commands.hosted_genome_requested.take() {
            self.start_genome_load(genome);
        }
        if st.commands.restore_default_genes_requested
            && let Err(error) = self.restore_default_genes()
        {
            self.report_error(error.to_string());
        }
        if st.commands.open_landmark_folder_requested
            && let Err(error) = self.open_landmark_resource_folder()
        {
            self.report_error(error.to_string());
        }
        if st.commands.choose_landmark_folder_requested
            && let Some(folder) = rfd::FileDialog::new()
                .set_title("Choose the landmark folder (containing catalog.json)")
                .pick_folder()
        {
            self.start_landmark_catalogue_load(folder);
        }
        if let Some(bundle_id) = st.inspect.show_all_transcripts_requested.take()
            && let Err(error) = self.show_all_transcripts(&bundle_id)
        {
            self.report_error(error.to_string());
        }
        if let Some(bundle_id) = st.inspect.return_to_representative_genes_requested.take()
            && let Err(error) = self.return_to_representative_genes(&bundle_id)
        {
            self.report_error(error.to_string());
        }
        if st.commands.add_track_requested
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter(
                    "Genomic track",
                    &[
                        "bed",
                        "gff",
                        "gff3",
                        "gtf",
                        "vcf",
                        "bcf",
                        "bw",
                        "bigwig",
                        "tdf",
                        "bedgraph",
                        "bdg",
                        "wig",
                        "wiggle",
                        "bedpe",
                        "interact",
                        "bb",
                        "bigbed",
                        "biggenepred",
                        "bignarrowpeak",
                        "seg",
                        "cbs",
                        "maf",
                        "genepred",
                        "gp",
                        "refflat",
                        "narrowpeak",
                        "broadpeak",
                        "psl",
                        "linear",
                        "logistic",
                        "assoc",
                        "qassoc",
                        "gwas",
                        "gz",
                        "tbi",
                        "csi",
                        "bgz",
                        "txt",
                        "tsv",
                    ],
                )
                // A file whose name does not say what it is, is recognised by its content.
                .add_filter("All files", &["*"])
                .pick_files()
        {
            for path in crate::sources::data_files_to_open(paths) {
                self.load_requested_track(&path, TrackLoadKind::Annotation);
            }
        }
        if let Some(path) = st.commands.recovery_requested.take() {
            self.request_session_load(path, SessionLoadKind::Recovery);
        }
        if st.commands.new_session_requested {
            self.request_new_session();
        }
        if st.commands.reload_session_requested {
            if let Some((path, kind)) = self.session_reload_target() {
                self.request_session_load(path, kind);
            } else {
                "No saved session file to reload".clone_into(&mut self.session.data_status);
            }
        }
        if st.commands.open_session_requested
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Genome viewer session", &["json", "xml"])
                .pick_file()
        {
            self.handle_dropped_file(&path);
        }
        if st.commands.save_session_requested {
            if let Some(path) = self.session.current_session_path.clone() {
                self.start_session_save(path);
            } else {
                st.commands.save_session_as_requested = true;
            }
        }
        if st.commands.save_session_as_requested
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("rgv-project.json")
                .add_filter("RGV project", &["json"])
                .save_file()
        {
            self.start_session_save(path);
        }
        if (st.commands.export_png_requested || st.commands.export_svg_requested)
            && self
                .session
                .panels
                .iter()
                .any(|panel| panel.navigation_presentation.is_unsettled())
        {
            "The target viewport is still being checked; export is available after it settles"
                .clone_into(&mut self.session.data_status);
        } else if st.commands.export_png_requested
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name(if st.commands.export_track.is_some() {
                    "rgv-track.png"
                } else {
                    "rgv-view.png"
                })
                .add_filter("PNG image", &["png"])
                .save_file()
        {
            // REND-9: match the display's pixel density instead of one pixel per point.
            let scale =
                crate::automation::export::interactive_export_scale(self.window.scale_factor());
            let gpu = self.export_gpu();
            match self.capture_interactive_export(st.commands.export_track) {
                Ok(capture) => self.start_export_job(path, move |path| {
                    capture.write(
                        path,
                        AutomationSnapshotFormat::Png,
                        "RGV manual export",
                        scale,
                        gpu,
                    )
                }),
                Err(error) => self.report_error(error.to_string()),
            }
        } else if st.commands.export_svg_requested
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name(if st.commands.export_track.is_some() {
                    "rgv-track.svg"
                } else {
                    "rgv-view.svg"
                })
                .add_filter("SVG image", &["svg"])
                .save_file()
        {
            match self.capture_interactive_export(st.commands.export_track) {
                Ok(capture) => self.start_export_job(path, move |path| {
                    capture.write(
                        path,
                        AutomationSnapshotFormat::Svg,
                        "RGV manual export",
                        1.0,
                        None,
                    )
                }),
                Err(error) => self.report_error(error.to_string()),
            }
        }
    }

    /// The capture behind File > Export and the gutter's per-track export: everything on
    /// screen, or one track's row when `track` names it.
    fn capture_interactive_export(
        &self,
        track: Option<crate::ui::TrackFrameKey>,
    ) -> anyhow::Result<crate::automation::export::SemanticExportCapture> {
        let capture = self.capture_semantic_export(AutomationSnapshotScope::VisibleWorkspace)?;
        let Some(key) = track else {
            return Ok(capture);
        };
        let panel = self.session.panels.active();
        let row = panel
            .pane_layout
            .annotation
            .items
            .iter()
            .chain(panel.pane_layout.reads.items.iter())
            .find(|item| item.frame.key == key)
            .map(|item| item.row_rect)
            .ok_or_else(|| anyhow::anyhow!("that track is no longer in the workspace"))?;
        capture.cropped_to_rows(row.top(), row.bottom())
    }

    pub(super) fn apply_cache_clear(&mut self, st: &mut ShellFrame) {
        if st.commands.clear_cache_requested {
            self.alignment_presented_epoch = None;
            self.alignment_gpu_residency_bundle = None;
            self.alignment_gpu_prefetch.clear();
            self.alignment_gpu_publication_retry = None;
            self.alignment_capacity_reclaim = None;
            self.alignment_gpu_renderer.discard_device_resources();
            self.alignment_summary_gpu_renderer
                .discard_device_resources();
            self.context_scene_gpu_renderer.discard_all();
            self.context_scene_gpu_frame = ContextSceneGpuFrame::default();
            self.alignment_gpu_speculation_gate.reset();
            let budget = self
                .session
                .settings
                .cache_budget_mib
                .saturating_mul(1024 * 1024)
                .max(1);
            for track in &mut self.session.alignment_tracks {
                if let Some(engine) = &track.scene_engine {
                    if let Err(error) = engine.try_clear_cache_budget(budget) {
                        crate::app::shell_state::report_error_to(
                            &mut self.session.notifications,
                            &mut self.session.data_status,
                            error.to_string(),
                        );
                    } else {
                        track.scene_budget_retry = None;
                    }
                }
            }
            self.clear_alignment_coverage_caches();
        }
        if st.commands.clear_cache_requested {
            // Dropping the native derivative is not itself a navigation transaction. Reissue
            // every current alignment target with a fresh request token so cache clearing cannot
            // leave a formerly committed projection beside an empty presented epoch. The source
            // actor may reuse the exact still-pinned current scene, but all speculative/cache
            // residency is rebuilt under the post-clear budget policy.
            self.request_all_alignment_queries();
            self.mark_display_dirty("explicit display invalidation");
        }
    }
}
