use crate::sources::{
    reference_open_options_with_soft_masking, source_display_name, source_path, track_source,
    upsert_primary_alignment_config,
};
use crate::ui::TrackFrameKey;
use crate::workspace::alignments::{AlignmentTrackController, spawn_alignment_track_controller};
use crate::{SYNTHETIC_ALIGNMENT_TRACK_ID, UiPanel, Viewer, clear_removed_alignment_panel_state};
use anyhow::Result;
use rgv_alignment_scene::AlignmentPanelSceneStore;
use rgv_core::{
    GenomeConfiguration, MAXIMUM_ALIGNMENT_TRACKS, PanelId, SessionAlignmentTrack, TrackId,
    TrackSource,
};
use rgv_layout::DisplayList;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

impl Viewer {
    pub(crate) fn alignment_track_limit_reached(&mut self) -> bool {
        if self.session.alignment_tracks.len() >= MAXIMUM_ALIGNMENT_TRACKS {
            self.session.data_status =
                format!("A workspace supports at most {MAXIMUM_ALIGNMENT_TRACKS} alignment tracks");
            return true;
        }
        false
    }

    pub(crate) fn add_alignment_track(
        &mut self,
        source: TrackSource,
        opened_name: &str,
        remote_index_url: Option<String>,
    ) {
        let mut configs = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.clone())
            .collect::<Vec<_>>();
        let next_id = self.allocate_track_id();
        let mut config = SessionAlignmentTrack::new(next_id, opened_name.to_owned(), source);
        if let Some(filters) = self.new_alignment_track_filters() {
            config.filters = filters;
        }
        config.remote_index_url = remote_index_url;
        config.maximum_alignments = config
            .maximum_alignments
            .min(self.session.workspace_alignment_limit)
            .max(1);
        configs.push(config);
        match self.replace_alignment_track_controllers(configs) {
            Ok(()) => {
                self.invalidate_navigation_contract("alignment source set changed");
                self.begin_all_panel_refresh_transactions();
                self.session.panels.active_mut().pending_queries.alignment = false;
                self.session.synthetic = false;
                self.session.data_status =
                    format!("Opening {opened_name} and rebalancing alignment-track caches…");
                self.rebuild_genomic_display(self.session.panels.active().id);
                self.mark_display_dirty("explicit display invalidation");
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }

    pub(crate) fn open_alignment_source(&mut self, path: &Path) {
        self.open_alignment_source_with_remote_index(path, None);
    }

    pub(crate) fn open_alignment_source_with_remote_index(
        &mut self,
        path: &Path,
        remote_index_url: Option<String>,
    ) {
        if self.alignment_track_limit_reached() {
            return;
        }
        let source = track_source(path);
        let opened_name = source_display_name(Some(&source), "Alignments");
        // Said up front and kept in the notification log: an unindexed BAM is not opened the
        // way the user's other BAMs are, and a large one will be refused.
        if remote_index_url.is_none() && rgv_hts::local_bam_lacks_index(path) {
            self.session.notifications.push(
                rgv_session::notifications::NotificationSeverity::Warning,
                None,
                unindexed_bam_notice(&opened_name),
            );
        }
        if !self.session.alignment_tracks.is_empty() {
            self.add_alignment_track(source, &opened_name, remote_index_url);
            return;
        }
        let source_changed = self.primary_alignment_source() != Some(&source);
        let name = if source_changed {
            opened_name
        } else {
            self.primary_alignment_name().to_owned()
        };
        let mut configs = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.clone())
            .collect::<Vec<_>>();
        let config = upsert_primary_alignment_config(
            &mut configs,
            self.session.tracks.tracks(),
            source.clone(),
            &name,
        );
        config.remote_index_url = remote_index_url;
        // A different file starts from the user's default preset when there is one; the same
        // file reopened keeps what it had.
        config.filters = source_changed
            .then(|| self.new_alignment_track_filters())
            .flatten()
            .unwrap_or_else(|| self.primary_alignment_filters().clone());
        config.maximum_alignments = self
            .primary_alignment_limit()
            .min(self.session.workspace_alignment_limit)
            .max(1);
        let cache_bytes =
            NonZeroUsize::new(self.session.alignment_scene_budget.budget_bytes.max(1))
                .expect("scene budget is non-zero");
        let controller = spawn_alignment_track_controller(
            configs.remove(0),
            cache_bytes,
            self.session.alignment_scene_ledger.clone(),
            self.session.reference_source.as_ref().map(source_path),
            self.session.remote_reference_index_url.clone(),
            &self
                .session
                .panels
                .iter()
                .map(|panel| panel.id)
                .collect::<Vec<_>>(),
        );
        match controller {
            Ok(controller) => {
                // The built-in demo's contig is a placeholder: nothing is carried over from it,
                // and the file opens at its default locus.
                if !self.session.synthetic {
                    let interval = self.session.panels.active().viewport.interval();
                    self.session.panels.active_mut().requested_locus = Some(format!(
                        "{}:{}-{}",
                        self.session.panels.active().contig_name,
                        interval.start() + 1,
                        interval.end()
                    ));
                }
                self.session.panels.active().generation_clock.advance();
                crate::workspace::alignments::connect_reference_slice_sinks(
                    self.session.reference_engine.as_ref(),
                    [&controller],
                );
                if self.session.alignment_tracks.is_empty() {
                    self.session.alignment_tracks.push(controller);
                } else {
                    self.session.alignment_tracks[0] = controller;
                }
                self.invalidate_navigation_contract("alignment source changed");
                self.begin_all_panel_refresh_transactions();
                self.reconcile_track_presentation();
                self.session.panels.active_mut().pending_queries.alignment = false;
                self.session.panels.active_mut().selected_chain = None;
                self.session.panels.active_mut().display_list = DisplayList::default();
                self.session.synthetic = false;
                self.session.data_status = format!("Opening {}…", source.redacted_label());
                self.mark_display_dirty("explicit display invalidation");
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }

    pub(crate) fn open_reference_source(&mut self, path: &Path) {
        self.forget_chromosome_order_unless_reference_is(path);
        self.open_reference_source_with_remote_index(path, None);
    }

    /// A preferred contig order belongs to the genome it came with. When the user opens a
    /// different reference by itself the order is dropped, so one genome's order is not carried
    /// onto another that happens to share contig names. A genome configuration sets its own
    /// order and does not come through here.
    pub(crate) fn forget_chromosome_order_unless_reference_is(&mut self, path: &Path) {
        if self.session.reference_source.as_ref() != Some(&track_source(path)) {
            self.session.assembly.chromosome_order.clear();
        }
    }

    pub(crate) fn open_reference_source_with_remote_index(
        &mut self,
        path: &Path,
        remote_index_url: Option<String>,
    ) {
        if let Err(error) = self.ensure_engine_retirement_capacity(2) {
            self.report_error(error.to_string());
            return;
        }
        self.session.reference_open_error = None;
        self.session.remote_reference_index_url = remote_index_url;
        let source = track_source(path);
        let source_label = source.redacted_label();
        let engine = match self.session.start_reference_engine(
            path.to_path_buf(),
            reference_open_options_with_soft_masking(
                self.session.remote_reference_index_url.clone(),
                self.reference_show_soft_masking,
            ),
        ) {
            Ok(engine) => engine,
            Err(error) => {
                self.report_error(error.to_string());
                return;
            }
        };
        self.reference_remote_io_stats = None;
        self.session.install_reference_engine(engine, source);
        // The retired engine took its slice sinks with it: reconnect every scene engine.
        crate::workspace::alignments::connect_reference_slice_sinks(
            self.session.reference_engine.as_ref(),
            &self.session.alignment_tracks,
        );
        self.session.rerequest_panel_references();
        if !self.session.alignment_tracks.is_empty() {
            let configs = self
                .session
                .alignment_tracks
                .iter()
                .map(|track| track.config.clone())
                .collect::<Vec<_>>();
            if let Err(error) = self.replace_alignment_track_controllers(configs) {
                self.report_error(error.to_string());
                return;
            }
        }
        self.session.synthetic = false;
        self.primary_alignment_filters_mut().show_reference = true;
        self.session.data_status = format!("Opening reference genome {source_label}…");
        self.invalidate_navigation_contract("reference source changed");
        self.begin_all_panel_refresh_transactions();
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("explicit display invalidation");
    }

    /// Opens the current 2bit reference again with its soft-mask tables, for the first time
    /// soft-masking is shown. Only the reference engine is replaced: the alignment tracks, the
    /// reference lane's visibility and the view are left as they are, because the sequence
    /// itself has not changed.
    pub(crate) fn reload_reference_with_soft_masking(&mut self) {
        let Some(source) = self.session.reference_source.clone() else {
            return;
        };
        if let Err(error) = self.ensure_engine_retirement_capacity(1) {
            self.report_error(error.to_string());
            return;
        }
        let engine = match self.session.start_reference_engine(
            source_path(&source),
            reference_open_options_with_soft_masking(
                self.session.remote_reference_index_url.clone(),
                true,
            ),
        ) {
            Ok(engine) => engine,
            Err(error) => {
                self.report_error(error.to_string());
                return;
            }
        };
        // The dictionary is the same file's, so it is kept while the new engine reports it
        // again; clearing it would blank every panel for the length of the reopen.
        let dictionary = self.session.reference_dictionary.clone();
        let revision = self.session.reference_revision;
        self.session.install_reference_engine(engine, source);
        self.session.reference_dictionary = dictionary;
        self.session.reference_revision = revision;
        crate::workspace::alignments::connect_reference_slice_sinks(
            self.session.reference_engine.as_ref(),
            &self.session.alignment_tracks,
        );
        self.session.rerequest_panel_references();
        "Reading soft-masking from the reference…".clone_into(&mut self.session.data_status);
    }

    /// Opens an RGV genome configuration, or an IGV genome description (loaded in the
    /// background because its resources may need downloading).
    pub(crate) fn open_genome_configuration(&mut self, path: &Path) -> Result<()> {
        let configuration = match GenomeConfiguration::read(path) {
            Ok(configuration) => configuration,
            Err(error) => {
                if crate::workspace::genomes::is_igv_genome_description(path) {
                    self.start_genome_load(path.to_string_lossy().into_owned());
                    return Ok(());
                }
                return Err(error.into());
            }
        };
        self.apply_genome_configuration(&configuration)?;
        self.session.data_status = format!("Opening genome configuration {}…", path.display());
        Ok(())
    }

    pub(crate) fn prepare_alignment_track_controllers(
        &mut self,
        configs: Vec<SessionAlignmentTrack>,
        reference_path: Option<PathBuf>,
        remote_reference_index_url: Option<String>,
        panel_ids: &[PanelId],
    ) -> Result<Vec<AlignmentTrackController>> {
        self.session.prepare_alignment_track_controllers(
            configs,
            reference_path,
            remote_reference_index_url,
            panel_ids,
        )
    }

    pub(crate) fn install_alignment_track_controllers(
        &mut self,
        controllers: Vec<AlignmentTrackController>,
    ) {
        // Covers a session load too: its new reference engine is installed before this call.
        self.session.swap_alignment_track_controllers(controllers);
        self.reset_alignment_scene_panel_authority();
        self.reconcile_track_presentation();
    }

    pub(crate) fn replace_alignment_track_controllers(
        &mut self,
        configs: Vec<SessionAlignmentTrack>,
    ) -> Result<()> {
        let controllers = self
            .session
            .prepare_alignment_track_controllers_for_workspace(configs)?;
        self.install_alignment_track_controllers(controllers);
        Ok(())
    }

    pub(super) fn reset_alignment_scene_panel_authority(&mut self) {
        let track_ids = self
            .session
            .alignment_tracks
            .iter()
            .filter(|track| track.scene_engine.is_some())
            .map(|track| track.config.id)
            .collect::<Vec<_>>();
        self.alignment_panel_scene_stores = self
            .session
            .panels
            .iter()
            .map(|panel| {
                (
                    panel.id,
                    AlignmentPanelSceneStore::new(track_ids.iter().copied()),
                )
            })
            .collect();
        self.alignment_presented_epoch = None;
        self.alignment_gpu_residency_bundle = None;
        self.alignment_gpu_prefetch.clear();
        self.alignment_gpu_publication_retry = None;
        self.alignment_capacity_reclaim = None;
        self.alignment_gpu_speculation_gate.reset();
        self.alignment_scene_publication_authority.reset();
    }

    pub(crate) fn retire_alignment_track_controller(
        &mut self,
        controller: AlignmentTrackController,
    ) {
        self.session.retire_alignment_track_controller(controller);
    }

    pub(crate) fn activate_first_alignment_track(&mut self) -> Result<()> {
        if let Some((config, filter_editor, active_filters)) =
            self.session.alignment_tracks.first().map(|track| {
                (
                    track.config.clone(),
                    track.filter_editor.clone(),
                    track.active_filters.clone(),
                )
            })
        {
            self.apply_primary_alignment_config(
                Some(&config),
                self.session.workspace_alignment_limit,
            )?;
            let primary = self
                .session
                .alignment_tracks
                .first_mut()
                .expect("primary alignment still exists");
            primary.filter_editor = filter_editor;
            primary.active_filters = active_filters;
        } else {
            self.apply_primary_alignment_config(None, self.session.workspace_alignment_limit)?;
        }
        Ok(())
    }

    pub(crate) fn remove_alignment_track(&mut self, id: TrackId) -> Result<bool> {
        if id == SYNTHETIC_ALIGNMENT_TRACK_ID {
            return Ok(false);
        }
        let Some(index) = self
            .session
            .alignment_tracks
            .iter()
            .position(|track| track.config.id == id)
        else {
            return Ok(false);
        };
        let removed_was_primary = index == 0;
        let removed_track = self.session.alignment_tracks.remove(index);
        self.retire_alignment_track_controller(removed_track);
        self.reset_alignment_scene_panel_authority();
        self.session.track_presentation.remove_source(id);
        self.normalize_alignment_track_groups();
        if self
            .promoted_read
            .is_some_and(|(track_id, _)| track_id == id)
        {
            self.promoted_read = None;
        }
        self.metadata_selected_tracks.remove(&id);
        if matches!(
            self.open_panel,
            Some(UiPanel::TrackSettings(TrackFrameKey::Alignment(track_id))) if track_id == id
        ) {
            self.open_panel = None;
        }
        if self.resizing_annotation_track.is_some_and(
            |(key, _)| matches!(key, TrackFrameKey::Alignment(track_id) if track_id == id),
        ) {
            self.resizing_annotation_track = None;
        }
        if self
            .resizing_read_track
            .is_some_and(|(track_id, _)| track_id == id)
        {
            self.resizing_read_track = None;
        }
        if self
            .vertical_overview_drag
            .is_some_and(|drag| drag.track_id == id)
        {
            self.vertical_overview_drag = None;
        }
        if removed_was_primary {
            self.activate_first_alignment_track()?;
        }
        for panel in self.session.panels.iter_mut() {
            clear_removed_alignment_panel_state(panel, id, removed_was_primary);
        }
        for track in &self.session.alignment_tracks {
            for projection in track.projections.values() {
                projection.advance_scene_generation();
            }
        }
        self.invalidate_navigation_contract("alignment source removed");
        self.begin_all_panel_refresh_transactions();
        self.request_all_alignment_queries();
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("explicit display invalidation");
        Ok(true)
    }
}

/// What the user is told when a BAM with no index is opened by decoding it whole.
pub(crate) fn unindexed_bam_notice(name: &str) -> String {
    format!(
        "{name} has no .bai or .csi index, so it is being read whole into memory. \
         Use File > Build index for a file… (or `samtools index`) and open it again to read \
         it like an indexed BAM; a large unindexed file is refused."
    )
}
