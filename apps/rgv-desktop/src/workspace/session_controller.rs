use crate::Viewer;
use crate::action::{TrackLoad, TrackLoadKind};
use crate::app::tasks::SessionLoadKind;
use crate::automation::AutomationAuxiliaryOpenState;
use crate::display::alignment::persisted_style_tag;
use crate::launch::LaunchOptions;
use crate::sources::{
    DroppedFileKind, DroppedJsonKind, classify_dropped_file, classify_dropped_json,
    primary_alignment_track, reference_open_options_with_soft_masking, session_track_specs,
    source_display_name, source_path, spawn_track_engine_without_aliases, track_source,
};
use crate::workspace::alignments::filter_state_from_session;
use crate::workspace::navigation::ImportedLocusRequest;
use crate::workspace::panels::PanelWorkspace;
use anyhow::Result;
use rgv_core::{
    SessionAlignmentTrack, SessionDocument, SessionFilters, TrackConfig, TrackFormat, TrackId,
    TrackKind, TrackSource, WorkspacePresentation,
};
use rgv_engine::TrackSpecKind;
use rgv_layout::DisplayList;
pub(crate) use rgv_session::panels::session_panel_documents;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Pure desktop preparation: no live state or worker ownership changes until
/// every capability, filter and panel construction check has succeeded.
fn prepare_session_geometry(
    session: &SessionDocument,
    width: f32,
    top: f32,
) -> Result<(PanelWorkspace, Option<PathBuf>)> {
    session.to_json()?; // Includes core presentation, source and filter validation.
    let cytobands = match &session.cytobands {
        Some(TrackSource::Local { path }) => Some(PathBuf::from(path)),
        Some(TrackSource::Remote { .. }) => {
            anyhow::bail!("remote session cytoband files are not yet supported")
        }
        None => None,
    };
    for track in &session.alignment_tracks {
        filter_state_from_session(&track.filters)?;
    }
    Ok((
        PanelWorkspace::from_session(session, width, top)?,
        cytobands,
    ))
}

/// A dropped file that is a source, as the load that opens it: an alignment track, the
/// reference, or an annotation or signal track. `None` for sessions and genome descriptions.
pub(crate) fn dropped_track_load(path: &Path, kind: DroppedFileKind) -> Option<TrackLoad> {
    let kind = match kind {
        DroppedFileKind::Alignment => TrackLoadKind::Alignment {
            remote_index_url: None,
        },
        DroppedFileKind::Reference => TrackLoadKind::Reference {
            remote_index_url: None,
        },
        DroppedFileKind::Track => TrackLoadKind::Annotation,
        DroppedFileKind::GenomeConfiguration
        | DroppedFileKind::Json
        | DroppedFileKind::IgvSession => return None,
    };
    Some(TrackLoad {
        source: track_source(path),
        kind,
        name: None,
    })
}

/// Where the account of an exported IGV session is written: beside it, as
/// `<session>.report.txt`.
pub(crate) fn igv_export_report_path(session: &Path) -> std::path::PathBuf {
    let mut name = session
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(".report.txt");
    session.with_file_name(name)
}

impl Viewer {
    /// Replaces an imported IGV session's placeholder locus (see
    /// [`ImportedLocusRequest`]); `None` for every other project.
    pub(crate) fn adopt_imported_locus(
        &mut self,
        request: Option<ImportedLocusRequest>,
    ) -> Result<()> {
        if let Some(request) = &request {
            self.session.panels.adopt_imported_locus(request)?;
            self.locus_editor = request.requested_locus().unwrap_or_default();
        }
        self.session.imported_locus = request;
        self.session.imported_feature_search = None;
        Ok(())
    }

    /// Called once panels have been placed on a newly opened dictionary:
    /// searches the annotations for an imported feature name, or says why
    /// the default locus is showing.
    pub(crate) fn finish_imported_locus(&mut self, feature_search: Option<String>) {
        if self.session.imported_locus.take().is_none() {
            return;
        }
        let Some(name) = feature_search else {
            // The imported name was placed as it stands (a contig, or the whole genome):
            // the locus box says where that is.
            let panel = self.session.panels.active();
            let interval = panel.viewport.interval();
            self.locus_editor = format!(
                "{}:{}-{}",
                panel.contig_name,
                interval.start().saturating_add(1),
                interval.end()
            );
            return;
        };
        for panel in self.session.panels.iter_mut() {
            if panel.requested_locus.as_deref() == Some(name.as_str()) {
                panel.requested_locus = None;
            }
        }
        self.locus_editor.clone_from(&name);
        if self.session.track_engine.is_none() {
            self.report_warning(format!(
                "IGV session locus {name} is not a contig; showing the default locus until an \
                 annotation track is open to search for it"
            ));
        }
        self.session.imported_feature_search = Some(name);
        self.retry_imported_feature_search();
    }

    /// Runs the deferred search for an imported feature name as soon as an
    /// annotation engine exists (the built-in Genes track may be installed
    /// after the dictionary that placed the panels).
    pub(crate) fn retry_imported_feature_search(&mut self) {
        if self.session.track_engine.is_some()
            && let Some(name) = self.session.imported_feature_search.take()
        {
            self.request_annotation_search(&name, true, true);
        }
    }

    pub(crate) fn persist_settings(&mut self) {
        self.remember_current_locus(self.session.panels.active().id);
        // Serialising, fsyncing and renaming happen on the settings worker;
        // rapid saves collapse into one write of the newest snapshot.
        self.session.submit_settings();
    }

    /// Surfaces a settings save that failed on the worker.
    pub(crate) fn poll_settings_writer(&mut self) {
        if self.session.poll_settings_writer() {
            self.window.request_redraw();
        }
    }

    /// Blocks until every queued save is on disk; call last at exit.
    pub(crate) fn finish_settings_writer(&mut self) {
        self.session.settings_writer.finish();
    }

    /// Writes the workspace as an IGV JSON session at `path`, with the account of what IGV
    /// could not be given beside it, and says so.
    pub(crate) fn export_igv_session(&mut self, path: std::path::PathBuf) {
        let export = self.session_document().export_igv_json();
        let report_path = igv_export_report_path(&path);
        let omitted = export.report.omitted.len();
        let approximated = export.report.approximated.len();
        let report = export.report.to_text();
        let json = export.json;
        self.start_export_job(path, move |path| {
            std::fs::write(path, json)?;
            std::fs::write(&report_path, report)
        });
        self.report_warning(format!(
            "Exported an IGV session: {approximated} thing{} approximated and {omitted} left \
             out; the list is in the .report.txt beside it",
            if approximated == 1 { "" } else { "s" }
        ));
    }

    pub(crate) fn handle_dropped_file(&mut self, path: &Path) {
        let kind = classify_dropped_file(path);
        match kind {
            // Sources open through the action path, so a drop is undoable like a menu open.
            DroppedFileKind::Alignment | DroppedFileKind::Reference | DroppedFileKind::Track => {
                if let Some(load) = dropped_track_load(path, kind)
                    && let Err(error) = self.load_tracks(vec![load])
                {
                    self.report_error(error.to_string());
                }
            }
            DroppedFileKind::GenomeConfiguration => {
                if let Err(error) = self.open_genome_configuration(path) {
                    self.report_error(error.to_string());
                }
            }
            DroppedFileKind::Json => {
                // One read and one parse decide what the document is; it is then opened once.
                match std::fs::read_to_string(path).map(|text| classify_dropped_json(&text)) {
                    Ok(DroppedJsonKind::IgvGenome) => {
                        self.start_genome_load(path.to_string_lossy().into_owned());
                    }
                    Ok(DroppedJsonKind::GenomeConfiguration) => {
                        if let Err(error) = self.open_genome_configuration(path) {
                            self.report_error(error.to_string());
                        }
                    }
                    Ok(DroppedJsonKind::IgvSession) => {
                        self.request_session_load(path.to_path_buf(), SessionLoadKind::IgvImport);
                    }
                    Ok(DroppedJsonKind::Session) => {
                        self.request_session_load(path.to_path_buf(), SessionLoadKind::Native);
                    }
                    Err(error) => {
                        self.report_error(format!("Could not open {}: {error}", path.display()));
                    }
                }
            }
            DroppedFileKind::IgvSession => {
                self.request_session_load(path.to_path_buf(), SessionLoadKind::IgvImport);
            }
        }
    }

    pub(crate) fn add_track_source(&mut self, path: &Path) -> Result<()> {
        self.add_track_source_with_index(path, None, None)
    }

    /// As [`Self::add_track_source`], for a remote indexed track whose index is at
    /// `remote_index_url` instead of beside the data. The URL is kept with the track, so a
    /// saved project reopens it the same way.
    pub(crate) fn add_track_source_with_index(
        &mut self,
        path: &Path,
        remote_index_url: Option<String>,
        format_hint: Option<rgv_core::GenomicSourceFormat>,
    ) -> Result<()> {
        let (kind, track_kind, sniffed) =
            crate::sources::inferred_desktop_track(path, format_hint)?;
        let source = track_source(path);
        let name = source_display_name(Some(&source), "Genomic track");
        // A format recognised from the file's content is kept with the track: its name cannot
        // say it again when the project is reopened.
        let format = match kind {
            _ if sniffed.is_some() => sniffed.map(|format| TrackFormat::Source { format }),
            TrackSpecKind::BigGenePred => Some(TrackFormat::BigGenePred),
            TrackSpecKind::BigNarrowPeak => Some(TrackFormat::BigNarrowPeak),
            TrackSpecKind::TdfChannel { index } => Some(TrackFormat::TdfChannel { index }),
            _ => None,
        };
        self.add_configured_track_source(path, kind, track_kind, name, format, remote_index_url)
            .map(|_| ())
    }

    pub(crate) fn add_configured_track_source(
        &mut self,
        path: &Path,
        kind: TrackSpecKind,
        track_kind: TrackKind,
        name: String,
        format: Option<TrackFormat>,
        remote_index_url: Option<String>,
    ) -> Result<TrackId> {
        let id = self.allocate_track_id();
        let mut config = TrackConfig::new(id, name, track_kind, track_source(path));
        // The user's opening height, for the kinds that open at the general one (gene and
        // GWAS tracks have their own).
        if (config.height - f32::from(rgv_core::DEFAULT_NEW_TRACK_HEIGHT)).abs() < f32::EPSILON {
            config.height = f32::from(self.session.settings.default_track_height);
        }
        config.format = format;
        config.remote_index_url = remote_index_url;
        // A UCSC `track` line in a local text file sets the new track's name, colours and
        // scale, as its author described them. Read from a bounded prefix of the file.
        if !path.to_string_lossy().contains("://") {
            rgv_hts::apply_track_header_hints(&mut config, &rgv_hts::read_track_header_hints(path));
        }
        self.add_preconfigured_track_source(path, kind, config)
    }

    pub(crate) fn add_preconfigured_track_source(
        &mut self,
        path: &Path,
        kind: TrackSpecKind,
        config: TrackConfig,
    ) -> Result<TrackId> {
        self.add_preconfigured_track_source_with_query_contig_aliases(
            path,
            kind,
            config,
            BTreeMap::new(),
        )
    }

    pub(crate) fn add_preconfigured_track_source_with_query_contig_aliases(
        &mut self,
        path: &Path,
        kind: TrackSpecKind,
        config: TrackConfig,
        query_contig_aliases: BTreeMap<String, String>,
    ) -> Result<TrackId> {
        let id = self
            .session
            .add_track_source(path, kind, config, query_contig_aliases)?;
        self.reconcile_presentation_interaction_state();
        Ok(id)
    }

    pub(crate) fn expand_tdf_channels(
        &mut self,
        parent_id: TrackId,
        track_names: &[String],
        selected_index: usize,
    ) -> Result<()> {
        if self
            .session
            .expand_tdf_channels(parent_id, track_names, selected_index)?
        {
            self.reconcile_presentation_interaction_state();
        }
        Ok(())
    }

    pub(crate) fn apply_primary_alignment_config(
        &mut self,
        alignment: Option<&SessionAlignmentTrack>,
        workspace_limit: usize,
    ) -> Result<()> {
        let filters = alignment.map_or_else(SessionFilters::default, |track| track.filters.clone());
        let (filter_editor, active_filters) = filter_state_from_session(&filters)?;
        self.style_tag_editor = persisted_style_tag(
            filters.alignment_color_mode,
            filters.alignment_group_mode,
            filters.alignment_sort_mode,
        );
        self.session.workspace_alignment_limit = workspace_limit.max(1);
        let maximum_alignments = alignment
            .map_or(self.session.workspace_alignment_limit, |track| {
                track.maximum_alignments
            })
            .min(self.session.workspace_alignment_limit)
            .max(1);
        if let Some(track) = self.session.alignment_tracks.first_mut()
            && alignment.is_some_and(|alignment| alignment.id == track.config.id)
        {
            track.config.filters = filters;
            track.config.maximum_alignments = maximum_alignments;
            track.filter_editor = filter_editor;
            track.active_filters = active_filters;
        } else {
            self.session.empty_alignment.filters = filters;
            self.session.empty_alignment.filter_editor = filter_editor;
            self.session.empty_alignment.active_filters = active_filters;
            self.session.empty_alignment.name =
                alignment.map_or_else(|| "Alignments".to_owned(), |track| track.name.clone());
            self.session.empty_alignment.visible = alignment.is_none_or(|track| track.visible);
            self.session.empty_alignment.collapsed = alignment.is_some_and(|track| track.collapsed);
            self.session.empty_alignment.maximum_alignments = maximum_alignments;
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_session(&mut self, session: &SessionDocument) -> Result<()> {
        let mut rebound_session = session.clone();
        let landmark_error = LaunchOptions::rebind_builtin_session_tracks(
            &mut rebound_session,
            self.landmark_resource_root.as_deref(),
            self.landmark_catalogue.as_ref(),
        );
        let session = &rebound_session;
        let panel_count = session.panels.len().max(1);
        let panel_canvas_width = self.workspace_layout.projected_canvas_width(panel_count);
        let (panels, cytoband_path) = prepare_session_geometry(
            session,
            panel_canvas_width,
            self.canvas_geometry().viewport.top(),
        )?;
        self.ensure_engine_retirement_capacity(3)?;
        self.poll_alignment_retirement_tasks();
        anyhow::ensure!(
            self.session.alignment_retirement_tasks.len() <= rgv_core::MAXIMUM_ALIGNMENT_TRACKS,
            "Previous alignment sources are still closing; retry shortly"
        );
        let panel_ids = panels.iter().map(|panel| panel.id).collect::<Vec<_>>();
        let controllers = self.prepare_alignment_track_controllers(
            session.alignment_tracks.clone(),
            session.reference.as_ref().map(source_path),
            session.remote_reference_index_url.clone(),
            &panel_ids,
        )?;
        let reference_engine = if let Some(source) = &session.reference {
            match self.session.start_reference_engine(
                source_path(source),
                reference_open_options_with_soft_masking(
                    session.remote_reference_index_url.clone(),
                    session.reference_show_soft_masking,
                ),
            ) {
                Ok(engine) => Some(engine),
                Err(error) => {
                    for controller in controllers {
                        self.retire_alignment_track_controller(controller);
                    }
                    return Err(error);
                }
            }
        } else {
            None
        };
        let (specifications, tracks) = session_track_specs(session);
        let track_engine = (!specifications.is_empty())
            .then(|| spawn_track_engine_without_aliases(specifications));

        // Commit starts here. No fallible preparation or blocking destructor follows.
        if let Some(error) = landmark_error {
            self.landmark_catalogue_error = Some(error);
        }
        self.session.reference_open_error = None;
        self.automation_auxiliary_open_state.clear();
        self.session.unresolved_session_sources = session.unresolved_local_sources();
        self.session
            .session_migration_notices
            .clone_from(&session.migration_notices);
        self.promoted_read = None;
        self.read_name_editor.clear();
        self.variant_sample_search.clear();
        self.variant_settings_sample_search.clear();
        let alignment = primary_alignment_track(session).cloned();
        self.apply_primary_alignment_config(alignment.as_ref(), session.maximum_alignments)
            .expect("session filters were validated during preparation");
        self.session.track_presentation = session.presentation.clone();
        if self.session.track_presentation.pane_tracks.is_empty()
            && (!session.alignment_tracks.is_empty() || !session.tracks.is_empty())
        {
            self.session.track_presentation =
                WorkspacePresentation::from_legacy(&session.alignment_tracks, &session.tracks);
        }
        self.session.reference_source.clone_from(&session.reference);
        self.session
            .remote_reference_index_url
            .clone_from(&session.remote_reference_index_url);
        self.reference_reverse_complement = session.reference_reverse_complement;
        self.reference_show_soft_masking = session.reference_show_soft_masking;
        self.reference_translation_frames
            .clone_from(&session.reference_translation_frames);
        self.reference_genetic_code = session.reference_genetic_code;
        self.session
            .regions_of_interest
            .clone_from(&session.regions_of_interest);
        self.session.review_items.clone_from(&session.review_items);
        self.session
            .sample_metadata
            .clone_from(&session.sample_metadata);
        self.metadata_filter_column = 0;
        self.metadata_filter_value = None;
        self.metadata_selected_tracks.clear();
        self.metadata_remove_armed = false;
        if let Some(name) = &session.genome_name {
            self.session.assembly_name.clone_from(name);
        }
        self.session
            .assembly_identity
            .clone_from(&session.assembly_identity);
        self.session
            .assembly
            .identity
            .clone_from(&session.assembly_identity);
        self.session.cytoband_path = cytoband_path;
        self.session
            .contig_aliases
            .clone_from(&session.contig_aliases);
        // Restored before the reference reports its dictionary; the reference events carry it
        // onto the assembly they build.
        self.session
            .assembly
            .chromosome_order
            .clone_from(&session.chromosome_order);
        self.session
            .suppressed_builtin_gene_bundles
            .clone_from(&session.suppressed_builtin_gene_bundles);
        self.session.tracks = tracks;
        self.automation_auxiliary_open_state.extend(
            self.session
                .tracks
                .tracks()
                .iter()
                .map(|track| (track.id, AutomationAuxiliaryOpenState::Pending)),
        );
        self.retire_track_engine();
        self.session.track_engine = track_engine;
        self.session.panels = panels;
        self.session.tabs =
            rgv_session::tabs::Tabs::from_session(session, &mut self.session.panels);
        // Panel identity replacement and its geometry must be one state
        // transition. Context refresh and display rebuilding call
        // `active_panel_rect`, so they may not observe the previous session's
        // panel list in the committed layout.
        self.synchronize_panel_widths();
        self.session.reference_dictionary = None;
        self.session.reference_revision = None;
        self.retire_reference_engine();
        self.session.reference_engine = reference_engine;
        self.refresh_active_panel_context();
        self.install_alignment_track_controllers(controllers);
        if alignment.is_some() {
            "Opening alignment tracks…".clone_into(&mut self.session.data_status);
        } else {
            self.session.panels.active_mut().pending_queries.alignment = false;
            self.session.synthetic = false;
            self.session.panels.active_mut().display_list = DisplayList::default();
            self.rebuild_all_panel_displays();
            self.request_all_panel_queries();
            self.mark_display_dirty("explicit display invalidation");
        }
        self.session.current_session_path = None;
        self.session.imported_session_origin = None;
        self.replace_document_identity(false);
        Ok(())
    }

    pub(crate) fn live_session_filters(&self) -> SessionFilters {
        self.session.live_session_filters()
    }

    pub(crate) fn session_document(&self) -> SessionDocument {
        let (locus, panels, active_panel) = session_panel_documents(&self.session.panels);
        let mut alignment_tracks = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.clone())
            .collect::<Vec<_>>();
        if let Some(primary) = alignment_tracks.first_mut() {
            primary.filters = self.live_session_filters();
        }
        SessionDocument {
            schema_version: rgv_core::SESSION_SCHEMA_VERSION,
            migration_notices: Vec::new(),
            locus,
            panels,
            active_panel,
            tabs: self.session.tabs.documents(&self.session.panels),
            alignment_tracks,
            presentation: self.workspace_presentation_snapshot(),
            reference: self.session.reference_source.clone(),
            remote_reference_index_url: self.session.remote_reference_index_url.clone(),
            genome_name: Some(self.session.assembly_name.clone()),
            assembly_identity: self.session.assembly_identity.clone(),
            cytobands: self.session.cytoband_path.as_deref().map(track_source),
            reference_reverse_complement: self.reference_reverse_complement,
            reference_show_soft_masking: self.reference_show_soft_masking,
            reference_translation_frames: self.reference_translation_frames.clone(),
            reference_genetic_code: self.reference_genetic_code,
            regions_of_interest: self.session.regions_of_interest.clone(),
            review_items: self.session.review_items.clone(),
            sample_metadata: self.session.sample_metadata.clone(),
            contig_aliases: self.session.contig_aliases.clone(),
            chromosome_order: self.session.assembly.chromosome_order.clone(),
            landmark_context: self
                .landmark_resolution
                .as_ref()
                .filter(|resolution| {
                    resolution.status == rgv_core::AssemblyResolutionStatus::Matched
                })
                .and_then(|resolution| resolution.bundle_id.as_ref())
                .and_then(|bundle_id| {
                    self.landmark_catalogue
                        .as_ref()?
                        .bundle(bundle_id)
                        .map(|bundle| rgv_core::BuiltInLandmarkContext {
                            bundle_id: bundle.id.clone(),
                            bundle_version: bundle.version.clone(),
                        })
                }),
            suppressed_builtin_gene_bundles: self.session.suppressed_builtin_gene_bundles.clone(),
            tracks: self.session.tracks.tracks().to_vec(),
            maximum_alignments: self.session.workspace_alignment_limit,
        }
    }
}

#[cfg(test)]
mod preparation_tests {
    use super::*;
    use rgv_core::SessionLocus;

    #[test]
    fn unsupported_cytobands_fail_before_any_replacement_is_constructed() {
        let a = SessionDocument::new(SessionLocus {
            contig: "chr1".into(),
            start: 0,
            end: 100,
        });
        let mut b = a.clone();
        b.reference = Some(TrackSource::Local {
            path: "different.fa".into(),
        });
        b.genome_name = Some("different assembly".into());
        b.cytobands = Some(TrackSource::Remote {
            url: "https://example.invalid/bands.txt".into(),
        });
        let (panels_a, _) = prepare_session_geometry(&a, 800.0, 0.0).unwrap();
        assert!(prepare_session_geometry(&b, 800.0, 0.0).is_err());
        assert_eq!(panels_a.active().contig_name, "chr1");
        assert_eq!(panels_a.active().viewport.interval().start(), a.locus.start);
        b.cytobands = None;
        assert!(
            prepare_session_geometry(&b, 800.0, 0.0).is_ok(),
            "missing sources are a recoverable per-source state"
        );
        b.panels[0].locus.end = 0;
        assert!(prepare_session_geometry(&b, 800.0, 0.0).is_err());
    }
}
