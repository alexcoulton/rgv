use super::document_state::DocumentTicket;
use super::shell_state::{NewerWriterSave, NotificationSeverity};
use crate::launch::{autosave_directory, autosave_snapshot_path, prune_autosaves};
use crate::sources::opened_project_status;
use crate::workspace::lists::{
    imported_list_status, merge_imported_regions, merge_imported_review_items,
};
use crate::workspace::navigation::{ImportedLocusRequest, imported_locus_request};
use crate::workspace_lists::{WorkspaceListImport, WorkspaceListKind, import_workspace_list};
use crate::{UiPanel, Viewer};
use anyhow::Result;
use rgv_automation::AutomationErrorCode;
use rgv_core::{
    IgvImportReport, MAXIMUM_REGIONS_OF_INTEREST, MAXIMUM_REVIEW_ITEMS, SessionDocument,
};
use rgv_session::session::ImportedSessionOrigin;
use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// All writers share this key, including `SaveThenOpen` and recovery autosaves.
fn normalized_session_destination(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut ancestor = absolute.as_path();
    let mut suffix = Vec::new();
    loop {
        match ancestor.canonicalize() {
            Ok(mut resolved) => {
                for name in suffix.into_iter().rev() {
                    resolved.push(name);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                suffix.push(
                    ancestor
                        .file_name()
                        .ok_or_else(|| std::io::Error::other("invalid project destination"))?,
                );
                ancestor = ancestor
                    .parent()
                    .ok_or_else(|| std::io::Error::other("project destination has no parent"))?;
            }
            Err(error) => return Err(error),
        }
    }
}

fn same_session_destination(left: &Path, right: &Path) -> bool {
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        // Conservative serialization also on case-sensitive volumes: a false
        // positive is a temporary Busy error, never an out-of-order overwrite.
        left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
    } else {
        left == right
    }
}

#[cfg(test)]
mod file_identity_tests {
    use super::*;

    #[test]
    fn destination_identity_covers_new_directories_and_existing_symlinks() {
        let directory = tempfile::tempdir().unwrap();
        let new = directory.path().join("autosaves/nested/project.rgv");
        let normalized = normalized_session_destination(&new).unwrap();
        assert_eq!(
            normalized,
            directory
                .path()
                .canonicalize()
                .unwrap()
                .join("autosaves/nested/project.rgv")
        );
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        assert_eq!(normalized_session_destination(&new).unwrap(), normalized);
        #[cfg(unix)]
        {
            let alias = directory.path().join("alias");
            std::os::unix::fs::symlink(new.parent().unwrap(), &alias).unwrap();
            assert_eq!(
                normalized_session_destination(&alias.join("project.rgv")).unwrap(),
                normalized
            );
        }
    }
}

/// What the user is told when an index has been built. A file that is already open keeps
/// being read the way it was opened.
pub(crate) fn index_built_status(data: &Path, index: &Path) -> String {
    let name = |path: &Path| {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    format!(
        "Built {} for {}. Open the file again to read it through the index.",
        name(index),
        name(data)
    )
}

pub(crate) struct ExportTask {
    pub(crate) path: PathBuf,
    pub(crate) automation_command: Option<usize>,
    pub(crate) automation_data: Option<serde_json::Value>,
    pub(crate) worker: JoinHandle<std::io::Result<()>>,
}

pub(crate) struct NativeWindowCaptureTask {
    pub(crate) path: PathBuf,
    pub(crate) automation_command: usize,
    pub(crate) automation_data: serde_json::Value,
}

pub(crate) struct SessionSaveTask {
    pub(crate) path: PathBuf,
    pub(crate) kind: SessionSaveKind,
    pub(crate) automation_command: Option<usize>,
    pub(crate) ticket: DocumentTicket,
    pub(crate) worker: JoinHandle<std::result::Result<(), String>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SessionSaveKind {
    Manual,
    Autosave,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SessionLoadKind {
    Native,
    IgvImport,
    Recovery,
    RemoteUrl,
}

/// How a session source is named in status text, errors and logs. A remote session URL may be
/// signed or carry a token, so it is never shown verbatim.
pub(crate) fn session_load_label(path: &Path, kind: SessionLoadKind) -> String {
    match kind {
        SessionLoadKind::RemoteUrl => rgv_core::TrackSource::Remote {
            url: path.to_string_lossy().into_owned(),
        }
        .redacted_label(),
        SessionLoadKind::Native | SessionLoadKind::IgvImport | SessionLoadKind::Recovery => {
            path.display().to_string()
        }
    }
}

pub(crate) struct SessionLoadTask {
    pub(crate) path: PathBuf,
    pub(crate) kind: SessionLoadKind,
    pub(crate) ticket: DocumentTicket,
    pub(crate) automation_command: Option<usize>,
    pub(crate) deadline: Option<Instant>,
    pub(crate) save_destination: Option<PathBuf>,
    pub(crate) save_completed: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) worker: JoinHandle<std::result::Result<LoadedSession, String>>,
}

/// What a local-control client may make RGV open (APP-8).
#[derive(Clone, Debug)]
pub(crate) struct ControlSourcePolicy {
    pub(crate) root: PathBuf,
    pub(crate) allow_private_network_urls: bool,
}

/// Why a project must not be opened, or `None` when it may be.
///
/// The project file itself was already confined to the control root, but the sources it names
/// were not: a project inside the root could point the viewer at any file or URL. A project
/// opened by a control client therefore has every source held to the same rules as a
/// `load_track` command. Projects the user opens in the GUI are never restricted.
pub(crate) fn control_project_refusal(
    document: &SessionDocument,
    policy: Option<&ControlSourcePolicy>,
    opened_by_automation: bool,
) -> Option<String> {
    let policy = policy.filter(|_| opened_by_automation)?;
    rgv_automation::check_session_sources_within(
        document,
        &policy.root,
        policy.allow_private_network_urls,
    )
    .err()
    .map(|error| error.to_string())
}

pub(crate) struct LoadedSession {
    pub(crate) document: SessionDocument,
    pub(crate) igv_report: Option<IgvImportReport>,
    /// Set when an imported IGV session's locus was not an interval.
    pub(crate) igv_locus: Option<ImportedLocusRequest>,
}

/// An index being built for a local file, off the UI thread.
pub(crate) struct IndexBuildTask {
    pub(crate) path: PathBuf,
    pub(crate) worker: JoinHandle<std::result::Result<PathBuf, String>>,
}

pub(crate) struct WorkspaceListImportTask {
    pub(crate) path: PathBuf,
    pub(crate) worker: JoinHandle<std::result::Result<WorkspaceListImport, String>>,
}

impl Viewer {
    pub(crate) fn start_export(&mut self, path: PathBuf, contents: String) {
        self.start_export_job(path, move |path| std::fs::write(path, contents));
    }

    /// Call after a project replaced the workspace: logs its migration notices so they are seen
    /// without opening the project-information window, and arms the newer-writer save guard.
    pub(crate) fn arm_newer_writer_guard(&mut self, origin: Option<&Path>) {
        let origin = origin.and_then(|path| normalized_session_destination(path).ok());
        self.shell.newer_writer_guard.project_opened(
            origin.as_deref(),
            rgv_core::newer_writer_notice(&self.session.session_migration_notices),
        );
        for notice in &self.session.session_migration_notices {
            self.session
                .notifications
                .push(NotificationSeverity::Warning, None, notice.clone());
        }
        if !self.session.session_migration_notices.is_empty() {
            self.window.request_redraw();
        }
    }

    pub(crate) fn start_session_save(&mut self, path: PathBuf) {
        if let Err(error) = self.try_start_session_save(path, None) {
            self.report_error(format!("Could not start project save: {error}"));
        }
    }

    pub(crate) fn ensure_session_destination_available(&self, path: &Path) -> Result<PathBuf> {
        let path = normalized_session_destination(path)?;
        anyhow::ensure!(
            !self
                .session_save_tasks
                .iter()
                .any(|task| same_session_destination(&task.path, &path))
                && !self.session_load_tasks.iter().any(|task| task
                    .save_destination
                    .as_ref()
                    .is_some_and(|destination| same_session_destination(destination, &path))),
            "a save to {} is already in progress",
            path.display()
        );
        Ok(path)
    }

    #[allow(clippy::needless_pass_by_value)]
    pub(crate) fn try_start_session_save(
        &mut self,
        path: PathBuf,
        automation_command: Option<usize>,
    ) -> Result<()> {
        let path = self.ensure_session_destination_available(&path)?;
        if let NewerWriterSave::ConfirmFirst { warning } = self
            .shell
            .newer_writer_guard
            .before_save(&path, same_session_destination)
        {
            // CORE-9: the data-loss notice must be seen before the newer file is replaced.
            self.report_warning(warning.clone());
            if automation_command.is_none() {
                anyhow::bail!(warning);
            }
            // An unattended save cannot be asked twice; it proceeds with the warning logged.
        }
        self.observe_document_changes();
        let document = self.session_document();
        let ticket = self.session.document_state.ticket();
        let display_path = path.display().to_string();
        match std::thread::Builder::new()
            .name("rgv-session-save".to_owned())
            .spawn({
                let path = path.clone();
                move || document.write(path).map_err(|error| error.to_string())
            }) {
            Ok(worker) => {
                self.session_save_tasks.push(SessionSaveTask {
                    path,
                    kind: SessionSaveKind::Manual,
                    automation_command,
                    ticket,
                    worker,
                });
                self.session.data_status = format!("Saving project {display_path}…");
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    pub(crate) fn schedule_next_autosave(&mut self) {
        self.next_autosave =
            Instant::now() + Duration::from_secs(self.session.settings.autosave_interval_seconds);
    }

    pub(crate) fn maybe_start_autosave(&mut self, now: Instant) {
        if !self.session.settings.autosave_enabled || now < self.next_autosave {
            return;
        }
        self.next_autosave =
            now + Duration::from_secs(self.session.settings.autosave_interval_seconds);
        if self
            .session_save_tasks
            .iter()
            .any(|task| task.kind == SessionSaveKind::Autosave)
        {
            return;
        }
        self.observe_document_changes();
        // Rewriting an unchanged document would only rotate distinct older snapshots out of the
        // retention window.
        let marker = self.session.document_state.autosave_marker();
        if !crate::app::shell_state::autosave_needed(
            self.session.document_state.is_dirty(),
            marker,
            self.session.last_autosaved,
        ) {
            return;
        }
        let document = self.session_document();
        let ticket = self.session.document_state.ticket();
        let (path, prefix) = autosave_snapshot_path(
            &self.session.settings_path,
            self.session.current_session_path.as_deref(),
            &self.application_instance_id,
            SystemTime::now(),
        );
        let path = match self.ensure_session_destination_available(&path) {
            Ok(path) => path,
            Err(error) => {
                self.report_error(error.to_string());
                return;
            }
        };
        let directory = autosave_directory(&self.session.settings_path);
        let retention = self.session.settings.autosave_retention;
        match std::thread::Builder::new()
            .name("rgv-autosave".to_owned())
            .spawn({
                let path = path.clone();
                move || {
                    document.write(&path).map_err(|error| error.to_string())?;
                    prune_autosaves(&directory, &prefix, retention)
                        .map_err(|error| error.to_string())
                }
            }) {
            Ok(worker) => {
                // Recorded when the write starts; a failed write clears it so the next interval
                // retries.
                self.session.last_autosaved = Some(marker);
                self.session_save_tasks.push(SessionSaveTask {
                    path,
                    kind: SessionSaveKind::Autosave,
                    automation_command: None,
                    ticket,
                    worker,
                });
            }
            Err(error) => {
                self.report_error(format!("Could not start recovery autosave: {error}"));
                self.mark_display_dirty("explicit display invalidation");
            }
        }
    }

    pub(crate) fn poll_session_save_tasks(&mut self) {
        if self.session_save_tasks.is_empty() {
            return;
        }
        let mut index = 0;
        while index < self.session_save_tasks.len() {
            if !self.session_save_tasks[index].worker.is_finished() {
                index += 1;
                continue;
            }
            // Compare the current persisted values before applying this result,
            // not on every redraw while a potentially slow writer is pending.
            self.observe_document_changes();
            let task = self.session_save_tasks.remove(index);
            let path = task.path;
            let outcome = task.worker.join();
            let automation_command = task.automation_command;
            let manual_save_succeeded = match (task.kind, &outcome) {
                (SessionSaveKind::Manual, Ok(Ok(()))) => Some(true),
                (SessionSaveKind::Manual, _) => Some(false),
                (SessionSaveKind::Autosave, Ok(Ok(()))) => None,
                (SessionSaveKind::Autosave, _) => {
                    self.session.last_autosaved = None;
                    None
                }
            };
            let failed = !matches!(outcome, Ok(Ok(())));
            let (status, automation_outcome) = match (task.kind, outcome) {
                (SessionSaveKind::Manual, Ok(Ok(()))) => {
                    if self.session.document_state.complete_save(task.ticket) {
                        self.session.current_session_path = Some(path.clone());
                        self.session
                            .settings
                            .remember_session(path.display().to_string());
                        self.persist_settings();
                    }
                    (
                        format!("Saved project to {}", path.display()),
                        automation_command.map(|_| {
                            let bytes = std::fs::read(&path).unwrap_or_default();
                            let mut digest = String::with_capacity(64);
                            for byte in Sha256::digest(&bytes) {
                                let _ = write!(digest, "{byte:02x}");
                            }
                            Ok((
                                format!("Saved project to {}", path.display()),
                                serde_json::json!({
                                    "path": path.display().to_string(),
                                    "bytes": bytes.len(),
                                    "sha256": digest,
                                }),
                            ))
                        }),
                    )
                }
                (SessionSaveKind::Manual, Ok(Err(error))) => (
                    format!("Could not save project {}: {error}", path.display()),
                    automation_command.map(|_| Err((AutomationErrorCode::Io, error))),
                ),
                (SessionSaveKind::Manual, Err(_)) => {
                    let message = format!(
                        "Project-save worker failed while writing {}",
                        path.display()
                    );
                    (
                        message.clone(),
                        automation_command.map(|_| Err((AutomationErrorCode::Internal, message))),
                    )
                }
                (SessionSaveKind::Autosave, Ok(Ok(()))) => (
                    format!("Recovery autosave updated at {}", path.display()),
                    None,
                ),
                (SessionSaveKind::Autosave, Ok(Err(error))) => {
                    (format!("Could not update recovery autosave: {error}"), None)
                }
                (SessionSaveKind::Autosave, Err(_)) => {
                    ("Recovery-autosave worker failed".to_owned(), None)
                }
            };
            if failed {
                self.report_error(status);
            } else {
                self.session.data_status = status;
            }
            if let (Some(command_index), Some(outcome)) = (automation_command, automation_outcome) {
                self.finish_automation_command(command_index, outcome);
            }
            if let Some(succeeded) = manual_save_succeeded {
                // Resume an exit or project open that was waiting for this save.
                self.unsaved_gate_save_finished(succeeded);
            }
            self.mark_display_dirty("explicit display invalidation");
        }
    }

    pub(crate) fn finish_session_save_tasks(&mut self) {
        for task in self.session_save_tasks.drain(..) {
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, %path, "project save failed during shutdown");
                }
                Err(_) => tracing::warn!(%path, "project-save worker panicked during shutdown"),
            }
        }
    }

    pub(crate) fn start_session_load(&mut self, path: PathBuf, kind: SessionLoadKind) {
        if let Err(error) = self.try_start_session_load(path, kind, None, None, None) {
            self.report_error(format!("Could not start project open: {error}"));
        }
    }

    pub(crate) fn try_start_session_load(
        &mut self,
        path: PathBuf,
        kind: SessionLoadKind,
        automation_command: Option<usize>,
        deadline: Option<Instant>,
        save_destination: Option<PathBuf>,
    ) -> Result<()> {
        self.observe_document_changes();
        // Issuing a request supersedes old ones even if this request fails to start.
        let ticket = self.session.document_state.begin_load();
        anyhow::ensure!(
            self.session_load_tasks.len() < 8,
            "previous project reads are still finishing; retry shortly"
        );
        let save_destination = save_destination
            .map(|path| self.ensure_session_destination_available(&path))
            .transpose()?;
        let save_document = save_destination
            .as_ref()
            .map(|path| (path.clone(), self.session_document()));
        let save_completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let display_path = session_load_label(&path, kind);
        match std::thread::Builder::new()
            .name("rgv-session-load".to_owned())
            .spawn({
                let path = path.clone();
                let save_completed = Arc::clone(&save_completed);
                move || {
                    if let Some((destination, document)) = save_document {
                        document
                            .write(destination)
                            .map_err(|error| error.to_string())?;
                        save_completed.store(true, std::sync::atomic::Ordering::Release);
                    }
                    match kind {
                        SessionLoadKind::Native | SessionLoadKind::Recovery => {
                            SessionDocument::read(path)
                                .map(|document| LoadedSession {
                                    document,
                                    igv_report: None,
                                    igv_locus: None,
                                })
                                .map_err(|error| error.to_string())
                        }
                        SessionLoadKind::IgvImport => std::fs::read_to_string(&path)
                            .map_err(|error| error.to_string())
                            .and_then(|text| {
                                // XML or JSON, decided from the text.
                                SessionDocument::import_igv_any_with_report(&text)
                                    .map_err(|error| error.to_string())
                            })
                            .and_then(|imported| {
                                let igv_locus = imported_locus_request(&imported.locus_resolution);
                                let mut document = imported.document;
                                let parent = path
                                    .parent()
                                    .filter(|parent| !parent.as_os_str().is_empty())
                                    .unwrap_or_else(|| Path::new("."));
                                let parent = std::path::absolute(parent)
                                    .map_err(|error| error.to_string())?;
                                document.resolve_project_paths(parent);
                                let mut report = imported.report;
                                crate::workspace::genomes::resolve_imported_session_genome(
                                    &mut document,
                                    &mut report,
                                );
                                Ok(LoadedSession {
                                    document,
                                    igv_report: Some(report),
                                    igv_locus,
                                })
                            }),
                        SessionLoadKind::RemoteUrl => {
                            const MAX_REMOTE_SESSION_BYTES: usize = 16 * 1024 * 1024;
                            let url = path.to_string_lossy().into_owned();
                            rgv_hts::read_remote_object_bounded(
                                &url,
                                crate::sources::remote_range_config(),
                                MAX_REMOTE_SESSION_BYTES,
                            )
                            .map_err(|error| error.to_string())
                            .and_then(|(bytes, _)| {
                                String::from_utf8(bytes).map_err(|_| {
                                    "remote session response is not valid UTF-8 text".to_owned()
                                })
                            })
                            .and_then(|text| {
                                if text.trim_start().starts_with('<')
                                    || rgv_core::is_igv_json_session(&text)
                                {
                                    let imported =
                                        SessionDocument::import_igv_any_with_report(&text)
                                            .map_err(|error| error.to_string())?;
                                    let igv_locus =
                                        imported_locus_request(&imported.locus_resolution);
                                    let mut document = imported.document;
                                    document.resolve_project_urls(&url);
                                    let mut report = imported.report;
                                    crate::workspace::genomes::resolve_imported_session_genome(
                                        &mut document,
                                        &mut report,
                                    );
                                    Ok(LoadedSession {
                                        document,
                                        igv_report: Some(report),
                                        igv_locus,
                                    })
                                } else {
                                    SessionDocument::from_json(&text)
                                        .map(|mut document| {
                                            document.resolve_project_urls(&url);
                                            LoadedSession {
                                                document,
                                                igv_report: None,
                                                igv_locus: None,
                                            }
                                        })
                                        .map_err(|error| error.to_string())
                                }
                            })
                        }
                    }
                }
            }) {
            Ok(worker) => {
                self.session_load_tasks.push(SessionLoadTask {
                    path,
                    kind,
                    ticket,
                    automation_command,
                    deadline,
                    save_destination,
                    save_completed,
                    worker,
                });
                self.session.data_status = format!("Opening {display_path}…");
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn poll_session_load_tasks(&mut self) {
        if self.session_load_tasks.is_empty() {
            return;
        }
        let mut index = 0;
        while index < self.session_load_tasks.len() {
            if self.session_load_tasks[index]
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                let task = &mut self.session_load_tasks[index];
                task.deadline = None;
                self.session.document_state.cancel_load(task.ticket);
                if let Some(command) = task.automation_command.take() {
                    self.finish_automation_command(
                        command,
                        Err((
                            AutomationErrorCode::Timeout,
                            "project open timed out; late result will not be applied".into(),
                        )),
                    );
                }
            }
            if !self.session_load_tasks[index].worker.is_finished() {
                index += 1;
                continue;
            }
            self.observe_document_changes();
            let task = self.session_load_tasks.remove(index);
            let path = task.path;
            let label = session_load_label(&path, task.kind);
            // A successful save-before-open remains a real save even if parsing
            // the replacement fails. It still only marks its captured revision.
            if task
                .save_completed
                .load(std::sync::atomic::Ordering::Acquire)
                && self.session.document_state.complete_save(task.ticket)
            {
                self.session
                    .current_session_path
                    .clone_from(&task.save_destination);
            }
            // Automation asked for an exact replacement and keeps the strict revision check. A
            // GUI open was already confirmed through the unsaved-changes gate, so revisions
            // bumped by unrelated background work while the file was read do not reject it.
            let can_commit = if task.automation_command.is_some() {
                self.session.document_state.load_can_commit(task.ticket)
            } else {
                self.session.document_state.gui_load_can_commit(task.ticket)
            };
            if !can_commit {
                let current = self.session.document_state.current_load(task.ticket);
                let _ = task.worker.join();
                if current {
                    self.session.data_status =
                        "Project changed while opening; retry to confirm replacement".into();
                }
                if let Some(command) = task.automation_command {
                    self.finish_automation_command(
                        command,
                        Err((
                            if current {
                                AutomationErrorCode::UnsavedChanges
                            } else {
                                AutomationErrorCode::InvalidState
                            },
                            "project open was superseded or the document changed while loading"
                                .into(),
                        )),
                    );
                }
                continue;
            }
            let mut applied = false;
            let mut failure_code = AutomationErrorCode::InvalidState;
            let joined = task.worker.join();
            let refusal = joined.as_ref().ok().and_then(|loaded| {
                loaded.as_ref().ok().and_then(|loaded| {
                    control_project_refusal(
                        &loaded.document,
                        self.control_source_policy.as_ref(),
                        task.automation_command.is_some(),
                    )
                })
            });
            match joined {
                Ok(Ok(_)) if refusal.is_some() => {
                    failure_code = AutomationErrorCode::InvalidCommand;
                    self.report_error(format!(
                        "Did not open {label}: {}",
                        refusal.unwrap_or_default()
                    ));
                }
                Ok(Ok(loaded)) => {
                    let LoadedSession {
                        document,
                        igv_report,
                        igv_locus,
                    } = loaded;
                    let unresolved = document.unresolved_local_sources();
                    match self
                        .apply_session(&document)
                        .and_then(|()| self.adopt_imported_locus(igv_locus))
                    {
                        Ok(()) => {
                            applied = true;
                            self.bump_workspace_revision();
                            self.session.igv_import_report = igv_report;
                            match task.kind {
                                SessionLoadKind::Native => {
                                    self.arm_newer_writer_guard(Some(&path));
                                    self.session.document_state.mark_saved_baseline();
                                    self.session.current_session_path = Some(path.clone());
                                    self.session
                                        .settings
                                        .remember_session(path.display().to_string());
                                    self.persist_settings();
                                    self.session.data_status =
                                        opened_project_status(&path, &unresolved);
                                }
                                SessionLoadKind::IgvImport => {
                                    self.arm_newer_writer_guard(None);
                                    self.session.current_session_path = None;
                                    self.session.imported_session_origin =
                                        Some(ImportedSessionOrigin::IgvFile(path.clone()));
                                    self.session
                                        .settings
                                        .remember_session(path.display().to_string());
                                    self.persist_settings();
                                    self.session.data_status = if unresolved.is_empty() {
                                        format!(
                                            "Imported IGV session {} · {}",
                                            path.display(),
                                            self.session
                                                .igv_import_report
                                                .as_ref()
                                                .map_or_else(String::new, IgvImportReport::summary)
                                        )
                                    } else {
                                        opened_project_status(&path, &unresolved)
                                    };
                                    self.open_panel = Some(UiPanel::IgvImportReport);
                                }
                                SessionLoadKind::Recovery => {
                                    self.arm_newer_writer_guard(None);
                                    self.session.current_session_path = None;
                                    self.recovery_open = false;
                                    self.session.data_status = format!(
                                        "Recovered autosave {} · use Save project as… to keep it",
                                        path.display()
                                    );
                                }
                                SessionLoadKind::RemoteUrl => {
                                    self.arm_newer_writer_guard(None);
                                    self.session.current_session_path = None;
                                    self.session.imported_session_origin =
                                        Some(ImportedSessionOrigin::RemoteUrl(
                                            path.to_string_lossy().into_owned(),
                                        ));
                                    if let Some(report) = &self.session.igv_import_report {
                                        self.session.data_status = format!(
                                            "Imported IGV session {label} · {}",
                                            report.summary()
                                        );
                                        self.open_panel = Some(UiPanel::IgvImportReport);
                                    } else {
                                        self.session.document_state.mark_saved_baseline();
                                        self.session.data_status =
                                            format!("Opened remote session {label}");
                                    }
                                }
                            }
                            self.schedule_next_autosave();
                        }
                        Err(error) => {
                            self.report_error(format!("Could not apply project {label}: {error}"));
                        }
                    }
                }
                Ok(Err(error)) => {
                    failure_code = AutomationErrorCode::Io;
                    self.report_error(format!("Could not open {label}: {error}"));
                }
                Err(_) => {
                    failure_code = AutomationErrorCode::Internal;
                    self.report_error(format!("Project-load worker failed while reading {label}"));
                }
            }
            if let Some(command) = task.automation_command {
                let result = if applied {
                    Ok((
                        self.session.data_status.clone(),
                        serde_json::json!({
                            "application_instance_id": self.application_instance_id,
                            "workspace_revision": self.session.workspace_revision,
                            "settled": self.automation_is_settled(),
                            "panels": self.automation_workspace_snapshot().panels,
                        }),
                    ))
                } else {
                    Err((failure_code, self.session.data_status.clone()))
                };
                self.finish_automation_command(command, result);
            }
            self.mark_display_dirty("explicit display invalidation");
        }
    }

    pub(crate) fn finish_session_load_tasks(&mut self) {
        for task in self.session_load_tasks.drain(..) {
            if task.worker.join().is_err() {
                tracing::warn!(path = %session_load_label(&task.path, task.kind), "project-load worker panicked during shutdown");
            }
        }
    }

    pub(crate) fn start_export_job(
        &mut self,
        path: PathBuf,
        job: impl FnOnce(PathBuf) -> std::io::Result<()> + Send + 'static,
    ) {
        let display_path = path.display().to_string();
        match std::thread::Builder::new()
            .name("rgv-export".to_owned())
            .spawn({
                let path = path.clone();
                move || job(path)
            }) {
            Ok(worker) => {
                self.export_tasks.push(ExportTask {
                    path,
                    automation_command: None,
                    automation_data: None,
                    worker,
                });
                self.session.data_status = format!("Exporting {display_path}…");
            }
            Err(error) => self.report_error(format!("Could not start export: {error}")),
        }
    }

    pub(crate) fn poll_export_tasks(&mut self) {
        let mut index = 0;
        while index < self.export_tasks.len() {
            if !self.export_tasks[index].worker.is_finished() {
                index += 1;
                continue;
            }
            let task = self.export_tasks.remove(index);
            let path = task.path.display().to_string();
            let automation_command = task.automation_command;
            let automation_data = task.automation_data;
            let (status, automation_outcome) = match task.worker.join() {
                Ok(Ok(())) => (
                    format!("Exported {path}"),
                    automation_command.map(|_| {
                        let mut data = automation_data.unwrap_or_else(|| serde_json::json!({}));
                        if let Some(object) = data.as_object_mut() {
                            object.insert("path".to_owned(), path.clone().into());
                        }
                        Ok((format!("Exported {path}"), data))
                    }),
                ),
                Ok(Err(error)) => (
                    format!("Could not export {path}: {error}"),
                    automation_command.map(|_| Err((AutomationErrorCode::Io, error.to_string()))),
                ),
                Err(_) => {
                    let message = format!("Export worker failed while writing {path}");
                    (
                        message.clone(),
                        automation_command.map(|_| Err((AutomationErrorCode::Internal, message))),
                    )
                }
            };
            if status.starts_with("Exported ") {
                self.session.data_status = status;
            } else {
                self.report_error(status);
            }
            if let (Some(command_index), Some(outcome)) = (automation_command, automation_outcome) {
                self.finish_automation_command(command_index, outcome);
            }
            self.mark_display_dirty("explicit display invalidation");
        }
    }

    pub(crate) fn finish_export_tasks(&mut self) {
        for task in self.export_tasks.drain(..) {
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, %path, "export failed during shutdown"),
                Err(_) => tracing::warn!(%path, "export worker panicked during shutdown"),
            }
        }
    }

    /// Builds the index `path` lacks on a worker thread. The whole file is read, which can
    /// take minutes for a large BAM, so the window stays usable meanwhile.
    pub(crate) fn start_index_build(&mut self, path: PathBuf) {
        let display_path = path.display().to_string();
        if rgv_hts::buildable_index_path(&path).is_none() {
            self.report_error(format!(
                "Cannot build an index for {display_path}: choose a BAM, CRAM, bgzipped VCF, BCF or FASTA file"
            ));
            return;
        }
        if self.index_build_tasks.iter().any(|task| task.path == path) {
            self.session.data_status = format!("Already indexing {display_path}…");
            return;
        }
        match std::thread::Builder::new()
            .name("rgv-index-build".to_owned())
            .spawn({
                let path = path.clone();
                move || rgv_hts::build_missing_index(&path)
            }) {
            Ok(worker) => {
                self.index_build_tasks.push(IndexBuildTask { path, worker });
                self.session.data_status = format!("Indexing {display_path}…");
            }
            Err(error) => self.report_error(format!("Could not start indexing: {error}")),
        }
    }

    pub(crate) fn poll_index_build_tasks(&mut self) {
        let mut index = 0;
        while index < self.index_build_tasks.len() {
            if !self.index_build_tasks[index].worker.is_finished() {
                index += 1;
                continue;
            }
            let task = self.index_build_tasks.remove(index);
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(built)) => {
                    self.session.data_status = index_built_status(&task.path, &built);
                }
                Ok(Err(error)) => self.report_error(error),
                Err(_) => self.report_error(format!("Indexing worker failed on {path}")),
            }
            self.window.request_redraw();
        }
    }

    /// Waits for index builds at shutdown: an abandoned build would otherwise be killed
    /// mid-write. The index is written under a temporary name until it is complete.
    pub(crate) fn finish_index_build_tasks(&mut self) {
        for task in self.index_build_tasks.drain(..) {
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, %path, "index build failed during shutdown")
                }
                Err(_) => tracing::warn!(%path, "index build worker panicked"),
            }
        }
    }

    pub(crate) fn start_workspace_list_import(&mut self, path: PathBuf, kind: WorkspaceListKind) {
        let display_path = path.display().to_string();
        match std::thread::Builder::new()
            .name("rgv-list-import".to_owned())
            .spawn({
                let path = path.clone();
                move || import_workspace_list(&path, kind)
            }) {
            Ok(worker) => {
                self.workspace_list_import_tasks
                    .push(WorkspaceListImportTask { path, worker });
                self.session.data_status = format!("Importing {display_path}…");
            }
            Err(error) => self.report_error(format!("Could not start import: {error}")),
        }
    }

    pub(crate) fn poll_workspace_list_import_tasks(&mut self) {
        let mut index = 0;
        while index < self.workspace_list_import_tasks.len() {
            if !self.workspace_list_import_tasks[index].worker.is_finished() {
                index += 1;
                continue;
            }
            let task = self.workspace_list_import_tasks.remove(index);
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(WorkspaceListImport::Regions(imported))) => {
                    let (added, omitted) = merge_imported_regions(
                        &mut self.session.regions_of_interest,
                        imported,
                        MAXIMUM_REGIONS_OF_INTEREST,
                    );
                    if added > 0 {
                        self.rebuild_all_panel_displays();
                    }
                    self.session.data_status =
                        imported_list_status("regions", added, omitted, &path);
                }
                Ok(Ok(WorkspaceListImport::Review(imported))) => {
                    let (added, omitted) = merge_imported_review_items(
                        &mut self.session.review_items,
                        imported,
                        MAXIMUM_REVIEW_ITEMS,
                    );
                    self.session.data_status =
                        imported_list_status("review items", added, omitted, &path);
                }
                Ok(Ok(WorkspaceListImport::SampleMetadata(imported))) => {
                    let rows = imported.rows.len();
                    let columns = imported.columns.len();
                    self.session.sample_metadata = Some(imported);
                    self.metadata_filter_column = 0;
                    self.metadata_filter_value = None;
                    self.metadata_selected_tracks.clear();
                    self.session.data_status =
                        format!("Imported {rows} sample rows and {columns} attributes from {path}");
                }
                Ok(Err(error)) => self.report_error(format!("Could not import {path}: {error}")),
                Err(_) => self.report_error(format!("Import worker failed while reading {path}")),
            }
            self.mark_display_dirty("explicit display invalidation");
        }
    }

    pub(crate) fn finish_workspace_list_import_tasks(&mut self) {
        for task in self.workspace_list_import_tasks.drain(..) {
            let path = task.path.display().to_string();
            match task.worker.join() {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, %path, "workspace-list import failed during shutdown");
                }
                Err(_) => tracing::warn!(%path, "workspace-list import worker panicked"),
            }
        }
    }
}

#[cfg(test)]
mod control_source_tests {
    use super::*;
    use rgv_core::{SessionLocus, TrackSource};

    #[test]
    fn only_projects_opened_by_a_control_client_are_held_to_the_control_root() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("allowed");
        std::fs::create_dir(&root).unwrap();
        let policy = ControlSourcePolicy {
            root: root.clone(),
            allow_private_network_urls: false,
        };
        let project = |source: TrackSource| {
            let mut document = SessionDocument::new(SessionLocus {
                contig: "chr1".to_owned(),
                start: 0,
                end: 100,
            });
            document.reference = Some(source);
            document
        };
        let inside = project(TrackSource::Local {
            path: root.join("ref.fa").display().to_string(),
        });
        let outside = project(TrackSource::Local {
            path: directory.path().join("private.fa").display().to_string(),
        });
        let loopback = project(TrackSource::Remote {
            url: "http://127.0.0.1:8080/ref.fa".to_owned(),
        });

        assert_eq!(control_project_refusal(&inside, Some(&policy), true), None);
        let refusal = control_project_refusal(&outside, Some(&policy), true).unwrap();
        assert!(
            refusal.contains("outside the selected local-control root"),
            "{refusal}"
        );
        assert!(control_project_refusal(&loopback, Some(&policy), true).is_some());

        // The launch flag admits private URLs but never widens the filesystem root.
        let permissive = ControlSourcePolicy {
            allow_private_network_urls: true,
            ..policy.clone()
        };
        assert_eq!(
            control_project_refusal(&loopback, Some(&permissive), true),
            None
        );
        assert!(control_project_refusal(&outside, Some(&permissive), true).is_some());

        // The same projects opened from the GUI, or without local control, are unaffected.
        for document in [&outside, &loopback] {
            assert_eq!(
                control_project_refusal(document, Some(&policy), false),
                None
            );
            assert_eq!(control_project_refusal(document, None, true), None);
        }
    }
    #[test]
    fn remote_session_labels_never_show_signed_query_parameters() {
        let url = "https://user:pw@example.org/s.json?X-Amz-Signature=abc123&token=zzz";
        let label = session_load_label(Path::new(url), SessionLoadKind::RemoteUrl);
        assert!(!label.contains("abc123"), "{label}");
        assert!(!label.contains("zzz"), "{label}");
        assert!(!label.contains("pw@"), "{label}");
        assert!(label.contains("example.org/s.json"), "{label}");
        // Local kinds show the path unchanged.
        assert_eq!(
            session_load_label(Path::new("/tmp/a.xml"), SessionLoadKind::IgvImport),
            "/tmp/a.xml"
        );
    }

    #[test]
    fn new_session_keeps_the_genome_and_drops_the_tracks() {
        let mut current = SessionDocument::new(SessionLocus {
            contig: "chr7".to_owned(),
            start: 100,
            end: 900,
        });
        current.reference = Some(TrackSource::Local {
            path: "/ref/hg38.fa".to_owned(),
        });
        current.genome_name = Some("hg38".to_owned());
        current.cytobands = Some(TrackSource::Local {
            path: "/ref/cytoBand.txt".to_owned(),
        });
        current.reference_show_soft_masking = true;
        current
            .regions_of_interest
            .push(rgv_core::RegionOfInterest {
                id: 1,
                name: "r".to_owned(),
                locus: current.locus.clone(),
                color: [0, 0, 0, 255],
            });
        let fresh = crate::app::shell_controller::new_session_document(&current);
        assert_eq!(fresh.reference, current.reference);
        assert_eq!(fresh.genome_name, current.genome_name);
        assert_eq!(fresh.cytobands, current.cytobands);
        assert!(fresh.reference_show_soft_masking);
        assert_eq!(fresh.locus, current.locus);
        assert!(fresh.tracks.is_empty() && fresh.alignment_tracks.is_empty());
        assert!(fresh.regions_of_interest.is_empty());

        // With no genome there is nothing to keep, so the placeholder locus is used.
        current.reference = None;
        let empty = crate::app::shell_controller::new_session_document(&current);
        assert_eq!(empty.locus.contig, "chr1");
    }
}
