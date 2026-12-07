//! **File > Connect to server…** (ADR 0010, phase 2): connect to a server over `ssh`, browse its
//! files and open them as `rgv+ssh://` locations.
//!
//! Any number of files are chosen, each a row with what it is opened as, and the folder and
//! files used on a server are remembered for the next time it is connected to
//! ([`crate::server_memory`]).
//!
//! Connecting and listing folders happen on a worker thread; the window polls for the result
//! each frame and asks for a repaint when one arrives, so a slow `ssh` login never blocks the
//! interface.

use std::{path::PathBuf, sync::mpsc};

use crate::server_memory::{RememberedFile, RememberedKind, RememberedServer, ServerMemory};

use rgv_remote_client::{ServedLocation, Target};
use rgv_remote_protocol::message::{DirectoryEntry, EntryKind, Request, Response, ServerPath};

/// What the browser asks the viewer to open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ServerOpenRequest {
    /// The server as typed, for the recent-servers list.
    pub(crate) server: String,
    pub(crate) server_command: String,
    /// Every reads file chosen, in the order listed.
    pub(crate) alignments: Vec<String>,
    pub(crate) reference: Option<String>,
    pub(crate) tracks: Vec<String>,
}

enum WorkerResult {
    Connected {
        target: Target,
        summary: String,
        home: ServerPath,
    },
    Listed {
        path: ServerPath,
        entries: Vec<DirectoryEntry>,
        /// A file path given instead of a folder: its folder was listed, and this is the file.
        chosen_file: Option<String>,
    },
    Failed(String),
}

#[derive(Default)]
enum Connection {
    #[default]
    Disconnected,
    Connecting,
    Connected {
        target: Target,
        summary: String,
    },
}

/// What a file in the listing can be opened as.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Openable {
    Reads,
    Reference,
    /// An annotation track: genes, variants, signal, peaks and the rest.
    Track,
}

impl Openable {
    const ALL: [Self; 3] = [Self::Reads, Self::Reference, Self::Track];

    const fn text(self) -> &'static str {
        match self {
            Self::Reads => "Reads",
            Self::Reference => "Reference",
            Self::Track => "Track",
        }
    }

    const fn remembered(self) -> RememberedKind {
        match self {
            Self::Reads => RememberedKind::Reads,
            Self::Reference => RememberedKind::Reference,
            Self::Track => RememberedKind::Track,
        }
    }

    const fn of(kind: RememberedKind) -> Self {
        match kind {
            RememberedKind::Reads => Self::Reads,
            RememberedKind::Reference => Self::Reference,
            RememberedKind::Track => Self::Track,
        }
    }
}

/// One file to open: its path on the server, typed, pasted or clicked in the listing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct FileRow {
    path: String,
    /// What it is opened as when the user has said; otherwise its name decides.
    kind: Option<Openable>,
}

impl FileRow {
    fn name(&self) -> &str {
        let path = self.path.trim();
        path.rsplit('/').next().unwrap_or(path)
    }

    /// What the file is opened as: what the user chose, or else what its name says.
    fn opened_as(&self) -> Option<Openable> {
        self.kind.or_else(|| openable(self.name()))
    }
}

/// The paths chosen, by what each is opened as.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Selection {
    alignments: Vec<String>,
    reference: Option<String>,
    tracks: Vec<String>,
}

impl Selection {
    fn is_empty(&self) -> bool {
        self.alignments.is_empty() && self.reference.is_none() && self.tracks.is_empty()
    }
}

/// Sorts `rows` into what can be opened, or says what stops them being opened. Rows left
/// empty are passed over.
fn selection(rows: &[FileRow]) -> Result<Selection, String> {
    let mut chosen = Selection::default();
    for row in rows {
        let path = row.path.trim();
        if path.is_empty() {
            continue;
        }
        if !path.starts_with('/') {
            return Err(format!(
                "{path} is not a full path. A path on the server starts with /."
            ));
        }
        match row.opened_as() {
            Some(Openable::Reads) => chosen.alignments.push(path.to_owned()),
            Some(Openable::Track) => chosen.tracks.push(path.to_owned()),
            Some(Openable::Reference) => {
                if let Some(other) = &chosen.reference {
                    return Err(format!(
                        "Two references are listed, {other} and {path}. A workspace has one."
                    ));
                }
                chosen.reference = Some(path.to_owned());
            }
            None => {
                return Err(format!(
                    "RGV cannot tell what {} is from its name. Choose Reads, Reference or \
                     Track beside it.",
                    row.name()
                ));
            }
        }
    }
    Ok(chosen)
}

fn openable(name: &str) -> Option<Openable> {
    if name.to_ascii_lowercase().ends_with(".2bit") {
        return Some(Openable::Reference);
    }
    let source = rgv_core::classify_genomic_source(name)?;
    Some(match source.format {
        rgv_core::GenomicSourceFormat::Bam
        | rgv_core::GenomicSourceFormat::Cram
        | rgv_core::GenomicSourceFormat::Sam => Openable::Reads,
        rgv_core::GenomicSourceFormat::Fasta => Openable::Reference,
        _ => Openable::Track,
    })
}

fn human_size(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", value / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", value / 1e6),
        _ => format!("{:.1} GB", value / 1e9),
    }
}

fn join(directory: &str, name: &str) -> String {
    if directory.ends_with('/') {
        format!("{directory}{name}")
    } else {
        format!("{directory}/{name}")
    }
}

fn parent(directory: &str) -> String {
    let trimmed = directory.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(index) => trimmed[..index].to_owned(),
    }
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent window, form and listing states.
pub(crate) struct ServerBrowser {
    open: bool,
    server: String,
    server_command: String,
    connection: Connection,
    directory: String,
    directory_input: String,
    entries: Vec<DirectoryEntry>,
    listing: bool,
    /// The files to open, as paths on the server: any number, each added by clicking a file
    /// in the listing or by typing or pasting its path.
    rows: Vec<FileRow>,
    /// The servers used before, and what was opened on each.
    memory: ServerMemory,
    /// The folder to list once connected, in place of the home folder: the one looked in
    /// last time. Listing falls back to `home` when it is no longer there.
    folder_to_restore: Option<String>,
    home: Option<String>,
    error: Option<String>,
    worker: Option<mpsc::Receiver<WorkerResult>>,
    show_all_files: bool,
    /// Put the cursor in the Server field on the next frame.
    focus_server: bool,
    /// The connections to use; the application's own when `None`. Tests supply one.
    client: Option<std::sync::Arc<rgv_remote_client::Client>>,
    /// Connect on the next frame, as if Connect were pressed (`--browse-server`).
    connect_on_show: bool,
    /// Open the files listed on the next frame they can be, as if Open were pressed: a script's
    /// way to press it.
    open_on_show: bool,
}

impl ServerBrowser {
    /// A browser that opens and connects to `server` on its first frame (`--browse-server`).
    ///
    /// What is remembered of each server is kept in `memory_path`.
    pub(crate) fn connecting_on_start(server: Option<String>, memory_path: PathBuf) -> Self {
        let memory = ServerMemory::load(memory_path);
        let Some(server) = server else {
            return Self {
                memory,
                ..Self::default()
            };
        };
        Self {
            open: true,
            server,
            connect_on_show: true,
            memory,
            ..Self::default()
        }
    }

    /// Presses Open for a script: the files listed are opened once the server is connected.
    pub(crate) fn press_open(&mut self) {
        self.open_on_show = true;
    }

    /// Forgets every server remembered and removes their file (**Clear recent**).
    pub(crate) fn forget_servers(&mut self) {
        self.memory.clear();
    }

    fn client(&self) -> Option<std::sync::Arc<rgv_remote_client::Client>> {
        self.client.clone().or_else(crate::served_client)
    }

    pub(crate) fn open_window(&mut self) {
        self.open = true;
        self.focus_server = true;
    }

    /// Adds `path` to the files to open, as what its name says it is. A reference takes the
    /// place of the one listed, since a workspace has one; a path already listed is left.
    fn choose(&mut self, path: String) {
        let path = path.trim().to_owned();
        if path.is_empty() || self.rows.iter().any(|row| row.path.trim() == path) {
            return;
        }
        let row = FileRow { path, kind: None };
        match row.opened_as() {
            Some(Openable::Reference) => {
                match self
                    .rows
                    .iter_mut()
                    .find(|other| other.opened_as() == Some(Openable::Reference))
                {
                    Some(other) => *other = row,
                    None => self.rows.push(row),
                }
            }
            Some(_) => self.rows.push(row),
            None => self.error = Some(format!("RGV cannot open {}", row.name())),
        }
        // A row left empty for typing into is not kept above what was just added.
        self.rows.retain(|row| !row.path.trim().is_empty());
    }

    /// Adds every path of `text`, one to a line: a list pasted from a sample sheet. A path
    /// whose name RGV does not know is listed all the same, for its kind to be chosen.
    fn choose_lines(&mut self, text: &str) {
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if self.rows.iter().any(|row| row.path.trim() == line) {
                continue;
            }
            let row = FileRow {
                path: line.to_owned(),
                kind: None,
            };
            if row.opened_as().is_some() {
                self.choose(line.to_owned());
            } else {
                self.rows.push(row);
            }
        }
        self.rows.retain(|row| !row.path.trim().is_empty());
    }

    /// Fills the form from a recent server.
    fn choose_recent(&mut self, server: &str, command: &str) {
        server.clone_into(&mut self.server);
        command.clone_into(&mut self.server_command);
    }

    /// Lists the files and looks in the folder that were used on this server last time.
    fn restore_remembered(&mut self) {
        self.rows.clear();
        self.folder_to_restore = None;
        let Some(remembered) = self.memory.get(&self.server) else {
            return;
        };
        self.rows = remembered
            .files
            .iter()
            .map(|file| FileRow {
                path: file.path.clone(),
                kind: file.kind.map(Openable::of),
            })
            .collect();
        if !remembered.folder.is_empty() {
            self.folder_to_restore = Some(remembered.folder.clone());
        }
    }

    /// Remembers this server with the folder on show and the files listed.
    fn remember(&mut self) {
        let files = self
            .rows
            .iter()
            .filter(|row| !row.path.trim().is_empty())
            .map(|row| RememberedFile {
                path: row.path.trim().to_owned(),
                kind: row.kind.map(Openable::remembered),
            })
            .collect();
        self.memory.remember(RememberedServer {
            server: self.server.trim().to_owned(),
            server_command: self.server_command.trim().to_owned(),
            folder: self.directory.clone(),
            files,
        });
    }

    fn target(&self) -> Result<Target, String> {
        let server = self.server.trim();
        if server.is_empty() || server.contains(char::is_whitespace) || server.contains('/') {
            return Err("Enter the server as you would give it to ssh, such as me@cluster.example.org or an alias from ~/.ssh/config.".to_owned());
        }
        // A location needs a path; only its target is wanted here.
        ServedLocation::parse(&format!("rgv+ssh://{server}/x"))
            .map(|location| location.target)
            .map_err(|error| error.to_string())
    }

    fn connect(&mut self, context: &egui::Context) {
        let target = match self.target() {
            Ok(target) => target,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let command = self.server_command.trim();
        crate::set_server_command(&target, (!command.is_empty()).then(|| command.to_owned()));
        self.error = None;
        self.entries.clear();
        self.restore_remembered();
        self.connection = Connection::Connecting;
        let (sender, receiver) = mpsc::channel();
        self.worker = Some(receiver);
        let context = context.clone();
        let client = self.client();
        std::thread::spawn(move || {
            let result = (|| {
                let client = client.ok_or("remote files are not available")?;
                let connection = client
                    .connection(&target)
                    .map_err(|error| error.to_string())?;
                let summary = connection.welcome().map_or_else(String::new, |welcome| {
                    format!(
                        "{} · rgv-serve {} · {} cores",
                        welcome.hostname, welcome.rgv_version, welcome.cores
                    )
                });
                let home = match connection.call(&Request::Home, &|| true) {
                    Ok(Response::Home(home)) => home,
                    Ok(_) => ServerPath::from("/"),
                    Err(error) => return Err(error.to_string()),
                };
                Ok(WorkerResult::Connected {
                    target,
                    summary,
                    home,
                })
            })();
            let _ = sender.send(result.unwrap_or_else(WorkerResult::Failed));
            context.request_repaint();
        });
    }

    fn list(&mut self, context: &egui::Context, path: String) {
        let Connection::Connected { target, .. } = &self.connection else {
            return;
        };
        let target = target.clone();
        self.listing = true;
        self.error = None;
        let (sender, receiver) = mpsc::channel();
        self.worker = Some(receiver);
        let context = context.clone();
        let client = self.client();
        std::thread::spawn(move || {
            let result = (|| {
                let client = client.ok_or("remote files are not available")?;
                let connection = client
                    .connection(&target)
                    .map_err(|error| error.to_string())?;
                // A file rather than a folder (a pasted path): list its folder and choose it.
                let (folder, chosen_file) = match connection
                    .call(&Request::Stat(ServerPath::from(path.as_str())), &|| true)
                {
                    Ok(Response::Entry(entry)) if entry.kind == EntryKind::File => {
                        (parent(&path), Some(path.clone()))
                    }
                    _ => (path.clone(), None),
                };
                let folder = ServerPath::from(folder.as_str());
                match connection.call(&Request::ListDirectory(folder.clone()), &|| true) {
                    Ok(Response::Directory(entries)) => Ok(WorkerResult::Listed {
                        path: folder,
                        entries,
                        chosen_file,
                    }),
                    Ok(other) => Err(format!("unexpected answer: {other:?}")),
                    Err(error) => Err(error.to_string()),
                }
            })();
            let _ = sender.send(result.unwrap_or_else(WorkerResult::Failed));
            context.request_repaint();
        });
    }

    fn poll(&mut self, context: &egui::Context) {
        let Some(worker) = &self.worker else {
            return;
        };
        let Ok(result) = worker.try_recv() else {
            return;
        };
        self.worker = None;
        self.listing = false;
        match result {
            WorkerResult::Connected {
                target,
                summary,
                home,
            } => {
                self.connection = Connection::Connected { target, summary };
                let home = home.display().into_owned();
                self.home = Some(home.clone());
                let folder = self.folder_to_restore.clone().unwrap_or(home);
                self.list(context, folder);
            }
            WorkerResult::Listed {
                path,
                entries,
                chosen_file,
            } => {
                self.folder_to_restore = None;
                self.directory = path.display().into_owned();
                self.directory_input.clone_from(&self.directory);
                self.entries = entries;
                if let Some(file) = chosen_file {
                    self.choose(file);
                }
            }
            WorkerResult::Failed(error) => {
                if matches!(self.connection, Connection::Connecting) {
                    self.connection = Connection::Disconnected;
                }
                // The folder looked in last time is gone or closed to us: the home folder is
                // listed in its place, and the message says why.
                if let (Some(folder), Some(home)) =
                    (self.folder_to_restore.take(), self.home.clone())
                    && matches!(self.connection, Connection::Connected { .. })
                {
                    self.list(context, home);
                    self.error = Some(format!(
                        "The folder looked in last time, {folder}, could not be listed \
                         ({error}). Showing the home folder."
                    ));
                } else {
                    self.error = Some(error);
                }
            }
        }
    }

    fn location(&self, path: &str) -> Option<String> {
        let Connection::Connected { target, .. } = &self.connection else {
            return None;
        };
        if !path.starts_with('/') {
            return None;
        }
        Some(format!("{}{target}{path}", rgv_core::SERVED_SCHEME))
    }

    /// Draws the window when it is open. Returns the files to open when the user asks.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn show(
        &mut self,
        context: &egui::Context,
        recent: &[(String, String)],
    ) -> Option<ServerOpenRequest> {
        self.poll(context);
        if !self.open {
            return None;
        }
        if std::mem::take(&mut self.connect_on_show) {
            self.connect(context);
        }
        let mut open = self.open;
        let mut request = None;
        egui::Window::new("Connect to server")
            .default_pos([260.0, 80.0])
            .default_width(640.0)
            .default_height(520.0)
            .collapsible(false)
            .open(&mut open)
            .show(context, |ui| {
                ui.label(
                    "Open files on a cluster or server. RGV connects with your own ssh and \
                     rgv-serve reads the files there.",
                );
                let mut submitted = false;
                egui::Grid::new("server-browser-form")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        let label = ui.label("Server");
                        let server = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.server)
                                    .hint_text("me@cluster.example.org")
                                    .desired_width(360.0),
                            )
                            .labelled_by(label.id);
                        if std::mem::take(&mut self.focus_server) {
                            server.request_focus();
                        }
                        ui.end_row();
                        let label = ui.label("rgv-serve on the server");
                        let command = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.server_command)
                                    .hint_text("rgv-serve (or its full path)")
                                    .desired_width(360.0),
                            )
                            .labelled_by(label.id);
                        ui.end_row();
                        // Enter in either field connects.
                        submitted = (server.lost_focus() || command.lost_focus())
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    });
                ui.horizontal(|ui| {
                    let connecting = matches!(self.connection, Connection::Connecting);
                    if ui
                        .add_enabled(!connecting, egui::Button::new("Connect"))
                        .clicked()
                        || (submitted && !connecting)
                    {
                        self.connect(context);
                    }
                    if !recent.is_empty() {
                        egui::ComboBox::from_id_salt("server-browser-recent")
                            .selected_text("Recent servers")
                            .show_ui(ui, |ui| {
                                for (server, command) in recent {
                                    if ui.selectable_label(false, server).clicked() {
                                        self.choose_recent(server, command);
                                    }
                                }
                            });
                    }
                    match &self.connection {
                        Connection::Disconnected => {}
                        Connection::Connecting => {
                            ui.spinner();
                            ui.label("Connecting…");
                        }
                        Connection::Connected { summary, .. } => {
                            ui.label(format!("Connected: {summary}"));
                        }
                    }
                });
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if !matches!(self.connection, Connection::Connected { .. }) {
                    return;
                }
                ui.separator();
                let mut go_to = None;
                let mut toggled = None;
                ui.horizontal(|ui| {
                    if ui.button("Up").clicked() {
                        go_to = Some(parent(&self.directory));
                    }
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.directory_input).desired_width(420.0),
                    );
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        go_to = Some(self.directory_input.trim().to_owned());
                    }
                    if self.listing {
                        ui.spinner();
                    }
                    ui.checkbox(&mut self.show_all_files, "All files");
                });
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for entry in &self.entries {
                            let name = entry.name.display();
                            if name.starts_with('.') && !self.show_all_files {
                                continue;
                            }
                            let path = join(&self.directory, &name);
                            match entry.kind {
                                EntryKind::Directory => {
                                    if ui.link(format!("{name}/")).clicked() {
                                        go_to = Some(path);
                                    }
                                }
                                EntryKind::File | EntryKind::Other => {
                                    let kind = openable(&name);
                                    if kind.is_none() && !self.show_all_files {
                                        continue;
                                    }
                                    ui.horizontal(|ui| {
                                        let text = format!("{name}   {}", human_size(entry.size));
                                        if kind.is_some() {
                                            let chosen =
                                                self.rows.iter().any(|row| row.path.trim() == path);
                                            if ui.selectable_label(chosen, text).clicked() {
                                                toggled = Some((path.clone(), chosen));
                                            }
                                        } else {
                                            ui.weak(text);
                                        }
                                    });
                                }
                            }
                        }
                    });
                // A click on a file adds it to the files to open; a click on one listed there
                // takes it off.
                if let Some((path, chosen)) = toggled {
                    if chosen {
                        self.rows.retain(|row| row.path.trim() != path);
                    } else {
                        self.choose(path);
                    }
                }
                if let Some(path) = go_to {
                    self.list(context, path);
                }
                ui.separator();
                self.show_files_to_open(ui);
                let chosen = selection(&self.rows);
                ui.horizontal(|ui| {
                    let ready = chosen.as_ref().is_ok_and(|chosen| !chosen.is_empty());
                    let pressed = ready && std::mem::take(&mut self.open_on_show);
                    if (ui.add_enabled(ready, egui::Button::new("Open")).clicked() || pressed)
                        && let Ok(chosen) = &chosen
                    {
                        self.remember();
                        request = Some(ServerOpenRequest {
                            server: self.server.trim().to_owned(),
                            server_command: self.server_command.trim().to_owned(),
                            alignments: chosen
                                .alignments
                                .iter()
                                .filter_map(|path| self.location(path))
                                .collect(),
                            reference: chosen
                                .reference
                                .as_deref()
                                .and_then(|path| self.location(path)),
                            tracks: chosen
                                .tracks
                                .iter()
                                .filter_map(|path| self.location(path))
                                .collect(),
                        });
                    }
                    match &chosen {
                        Ok(chosen) if !chosen.is_empty() => {
                            let count = |count: usize, one: &str, many: &str| match count {
                                0 => None,
                                1 => Some(format!("1 {one}")),
                                count => Some(format!("{count} {many}")),
                            };
                            let parts = [
                                count(chosen.alignments.len(), "reads file", "reads files"),
                                chosen.reference.as_ref().map(|_| "a reference".to_owned()),
                                count(chosen.tracks.len(), "track", "tracks"),
                            ];
                            ui.weak(parts.into_iter().flatten().collect::<Vec<_>>().join(", "));
                        }
                        Ok(_) => {}
                        Err(problem) => {
                            ui.colored_label(ui.visuals().error_fg_color, problem);
                        }
                    }
                });
            });
        self.open = open && request.is_none();
        request
    }

    /// The files to open: a row a file, with what it is opened as, its path and a button to
    /// take it off; and a button for another row. Several paths pasted at once, one to a line,
    /// become a row each.
    fn show_files_to_open(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Files to open").strong());
            ui.weak("Click files above, or add paths here. Any number of reads files and tracks.");
        });
        // Paths pasted together, one to a line. The field pasted into joins them into one
        // line, so that field is put back as it was and the paths are added as rows.
        let pasted = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Paste(text)
                    if text.lines().filter(|line| !line.trim().is_empty()).count() > 1 =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
        });
        let mut removed = None;
        let mut pasted_into = None;
        egui::ScrollArea::vertical()
            .id_salt("server-browser-files")
            .max_height(170.0)
            .show(ui, |ui| {
                for (index, row) in self.rows.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let opened_as = row.opened_as();
                        let mut kind = opened_as;
                        egui::ComboBox::from_id_salt(("server-browser-kind", index))
                            .width(104.0)
                            .selected_text(opened_as.map_or("Choose\u{2026}", Openable::text))
                            .show_ui(ui, |ui| {
                                for choice in Openable::ALL {
                                    ui.selectable_value(&mut kind, Some(choice), choice.text());
                                }
                            })
                            .response
                            .on_hover_text(
                                "What this file is opened as. Its name decides until you choose.",
                            );
                        if kind != opened_as {
                            row.kind = kind;
                        }
                        let before = row.path.clone();
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut row.path)
                                .hint_text("/path/on/the/server/file.bam")
                                .desired_width((ui.available_width() - 34.0).max(120.0)),
                        );
                        // A long path shows its start; the whole of it is on hover.
                        let field = if row.path.trim().is_empty() {
                            field
                        } else {
                            field.on_hover_text(row.path.trim())
                        };
                        field.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::TextEdit,
                                true,
                                format!("Path of file {}", index + 1),
                            )
                        });
                        if pasted.is_some() && field.changed() {
                            row.path = before;
                            pasted_into = Some(index);
                        }
                        if ui
                            .add(crate::ui::icons::IconButton::new(
                                crate::ui::icons::AppIcon::Close,
                                "Take this file off the list",
                            ))
                            .on_hover_text("Take this file off the list")
                            .clicked()
                        {
                            removed = Some(index);
                        }
                    });
                }
            });
        if let Some(index) = removed {
            self.rows.remove(index);
        }
        if let (Some(text), Some(_)) = (&pasted, pasted_into) {
            self.choose_lines(text);
        }
        ui.horizontal(|ui| {
            if ui
                .button("+ Add a path")
                .on_hover_text(
                    "Another row to type or paste a path into. Paste several paths, one to a \
                     line, to add them all.",
                )
                .clicked()
            {
                self.rows.push(FileRow::default());
            }
            if !self.rows.is_empty() && ui.button("Clear all").clicked() {
                self.rows.clear();
            }
        });
    }
}

// Unix only: these browse this machine's temporary folders as a server's, whose paths must be
// absolute POSIX paths (`rgv-serve` runs on Linux).
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn files_are_offered_by_kind() {
        assert_eq!(openable("V2d1.bam"), Some(Openable::Reads));
        assert_eq!(openable("x.CRAM"), Some(Openable::Reads));
        assert_eq!(openable("ucsc.hg19.fasta"), Some(Openable::Reference));
        assert_eq!(openable("hs1.fa.gz"), Some(Openable::Reference));
        assert_eq!(openable("V2d1.bam.bai"), None);
        assert_eq!(openable("notes.txt"), None);
        assert_eq!(openable("calls.vcf.gz"), Some(Openable::Track));
        assert_eq!(openable("genes.gff3"), Some(Openable::Track));
        assert_eq!(openable("signal.bw"), Some(Openable::Track));
        assert_eq!(openable("hs1.2bit"), Some(Openable::Reference));
    }

    #[test]
    fn paths_move_up_and_down() {
        assert_eq!(join("/nemo/project", "a.bam"), "/nemo/project/a.bam");
        assert_eq!(join("/", "nemo"), "/nemo");
        assert_eq!(parent("/nemo/project/"), "/nemo");
        assert_eq!(parent("/nemo"), "/");
        assert_eq!(parent("/"), "/");
    }

    /// A server running on a thread of this test, connected by pipes.
    struct InProcess;

    impl rgv_remote_client::Connector for InProcess {
        fn connect(&self, _target: &Target) -> std::io::Result<rgv_remote_client::Link> {
            let (client_reader, server_writer) = std::io::pipe()?;
            let (server_reader, client_writer) = std::io::pipe()?;
            std::thread::spawn(move || {
                let _ = rgv_remote_server::serve(
                    server_reader,
                    server_writer,
                    rgv_remote_server::ServerConfig {
                        rgv_version: "browser-test".to_owned(),
                        build: "test".to_owned(),
                        threads: 1,
                    },
                );
            });
            Ok(rgv_remote_client::Link {
                reader: Box::new(client_reader),
                writer: Box::new(client_writer),
                child: None,
                diagnostics: std::sync::Arc::default(),
            })
        }
    }

    fn frame(
        context: &egui::Context,
        browser: &mut ServerBrowser,
        events: Vec<egui::Event>,
    ) -> Option<ServerOpenRequest> {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..egui::RawInput::default()
        };
        let mut request = None;
        let _ = context.run_ui(input, |ui| request = browser.show(ui.ctx(), &[]));
        request
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Typing a server and pressing Enter connects, lists the home folder, and a folder of the
    /// server lists its openable files first; a choice becomes `rgv+ssh://` locations.
    #[test]
    fn a_server_is_connected_to_and_browsed_from_the_keyboard() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("cohort")).unwrap();
        std::fs::write(directory.path().join("sample.bam"), b"x").unwrap();
        std::fs::write(directory.path().join("sample.bam.bai"), b"x").unwrap();
        std::fs::write(directory.path().join("genome.fa"), b">a\nACGT\n").unwrap();
        std::fs::write(directory.path().join("notes.txt"), b"x").unwrap();

        let mut browser = ServerBrowser {
            client: Some(rgv_remote_client::Client::new(
                std::sync::Arc::new(InProcess),
                "browser-test",
            )),
            ..ServerBrowser::default()
        };
        browser.open_window();
        let context = egui::Context::default();
        frame(&context, &mut browser, Vec::new());
        frame(&context, &mut browser, Vec::new());
        frame(
            &context,
            &mut browser,
            vec![egui::Event::Text("me@test-host".to_owned())],
        );
        assert_eq!(browser.server, "me@test-host");
        frame(&context, &mut browser, vec![key(egui::Key::Enter)]);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !(matches!(browser.connection, Connection::Connected { .. })
            && browser.worker.is_none())
        {
            assert!(std::time::Instant::now() < deadline, "{:?}", browser.error);
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&context, &mut browser, Vec::new());
        }
        assert!(browser.error.is_none(), "{:?}", browser.error);

        let folder = directory.path().display().to_string();
        browser.list(&context, folder.clone());
        while browser.worker.is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&context, &mut browser, Vec::new());
        }
        assert_eq!(browser.directory, folder);
        let names = browser
            .entries
            .iter()
            .map(|entry| entry.name.display().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "cohort",
                "genome.fa",
                "notes.txt",
                "sample.bam",
                "sample.bam.bai"
            ]
        );

        browser.choose(join(&folder, "sample.bam"));
        browser.choose(join(&folder, "genome.fa"));
        let chosen = selection(&browser.rows).unwrap();
        assert_eq!(
            browser.location(&chosen.alignments[0]).as_deref(),
            Some(format!("rgv+ssh://me@test-host{folder}/sample.bam").as_str())
        );

        // A file's path in the folder box opens its folder and chooses the file.
        browser.rows.clear();
        browser.list(&context, join(&folder, "genome.fa"));
        while browser.worker.is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&context, &mut browser, Vec::new());
        }
        assert_eq!(browser.directory, folder);
        assert_eq!(
            selection(&browser.rows).unwrap().reference,
            Some(join(&folder, "genome.fa"))
        );
        assert!(browser.location("relative/genome.fa").is_none());
    }

    fn row(path: &str) -> FileRow {
        FileRow {
            path: path.to_owned(),
            kind: None,
        }
    }

    #[test]
    fn any_number_of_reads_and_tracks_are_listed_and_one_reference() {
        let mut browser = ServerBrowser::default();
        for path in [
            "/data/tumour.bam",
            "/data/normal.bam",
            "/data/genes.gtf.gz",
            "/ref/hg19.fa",
            "/data/calls.vcf.gz",
            "/data/normal.bam",
        ] {
            browser.choose(path.to_owned());
        }
        let chosen = selection(&browser.rows).unwrap();
        // A path listed twice is one row.
        assert_eq!(chosen.alignments, ["/data/tumour.bam", "/data/normal.bam"]);
        assert_eq!(chosen.tracks, ["/data/genes.gtf.gz", "/data/calls.vcf.gz"]);
        assert_eq!(chosen.reference.as_deref(), Some("/ref/hg19.fa"));
        // A second reference takes the place of the first, where the first stood.
        browser.choose("/ref/hg38.fa".to_owned());
        assert_eq!(browser.rows.len(), 5);
        assert_eq!(
            selection(&browser.rows).unwrap().reference.as_deref(),
            Some("/ref/hg38.fa")
        );
    }

    #[test]
    fn what_stops_the_files_being_opened_is_said() {
        // Rows left empty are passed over.
        assert!(selection(&[row(""), row("  ")]).unwrap().is_empty());
        assert!(
            selection(&[row("data/a.bam")])
                .unwrap_err()
                .contains("starts with /")
        );
        assert!(
            selection(&[row("/data/a.bam"), row("/data/reads.dat")])
                .unwrap_err()
                .contains("cannot tell what reads.dat is")
        );
        assert!(
            selection(&[row("/ref/a.fa"), row("/ref/b.fa")])
                .unwrap_err()
                .contains("Two references")
        );
        // A kind chosen by hand decides, whatever the name says.
        let chosen = selection(&[
            FileRow {
                path: "/data/reads.dat".to_owned(),
                kind: Some(Openable::Reads),
            },
            FileRow {
                path: "/data/b.fa".to_owned(),
                kind: Some(Openable::Track),
            },
        ])
        .unwrap();
        assert_eq!(chosen.alignments, ["/data/reads.dat"]);
        assert_eq!(chosen.tracks, ["/data/b.fa"]);
        assert_eq!(chosen.reference, None);
    }

    #[test]
    fn paths_pasted_one_to_a_line_become_a_row_each() {
        let mut browser = ServerBrowser {
            rows: vec![row("/data/a.bam"), row("")],
            ..ServerBrowser::default()
        };
        browser.choose_lines("/data/b.bam\n  /data/a.bam  \n\n/data/odd.dat\r\n/data/genes.bed\n");
        assert_eq!(
            browser
                .rows
                .iter()
                .map(|row| row.path.as_str())
                .collect::<Vec<_>>(),
            [
                "/data/a.bam",
                "/data/b.bam",
                "/data/odd.dat",
                "/data/genes.bed"
            ]
        );
        // The one RGV does not know by name is listed for its kind to be chosen.
        assert_eq!(browser.rows[2].opened_as(), None);
    }

    #[test]
    fn the_folder_and_files_of_a_server_are_there_the_next_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("servers.json");
        let mut browser = ServerBrowser::connecting_on_start(None, path.clone());
        browser.server = "me@cluster".to_owned();
        browser.server_command = "/opt/rgv-serve".to_owned();
        browser.directory = "/data/cohort".to_owned();
        browser.rows = vec![
            row("/data/cohort/a.bam"),
            FileRow {
                path: "/data/cohort/odd.dat".to_owned(),
                kind: Some(Openable::Track),
            },
            row(""),
        ];
        browser.remember();

        // Another run of the application, connecting to the same server.
        let mut later = ServerBrowser::connecting_on_start(None, path.clone());
        later.server = "me@cluster".to_owned();
        later.restore_remembered();
        assert_eq!(later.folder_to_restore.as_deref(), Some("/data/cohort"));
        assert_eq!(
            later.rows,
            vec![
                row("/data/cohort/a.bam"),
                FileRow {
                    path: "/data/cohort/odd.dat".to_owned(),
                    kind: Some(Openable::Track),
                },
            ]
        );
        // A server not used before starts with nothing listed.
        later.server = "someone@elsewhere".to_owned();
        later.restore_remembered();
        assert!(later.rows.is_empty());
        assert_eq!(later.folder_to_restore, None);
        // Clear recent forgets them and removes the file.
        later.forget_servers();
        assert!(!path.exists());
    }

    /// Connecting restores the folder and files used last time; a folder that has gone is
    /// said to have, and the home folder is listed in its place.
    #[test]
    fn a_remembered_folder_is_listed_on_connecting_and_home_when_it_has_gone() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join("sample.bam"), b"x").unwrap();
        let memory = directory.path().join("servers.json");
        let connect = |browser: &mut ServerBrowser| {
            browser.client = Some(rgv_remote_client::Client::new(
                std::sync::Arc::new(InProcess),
                "browser-test",
            ));
            browser.server = "me@test-host".to_owned();
            let context = egui::Context::default();
            browser.connect(&context);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                frame(&context, browser, Vec::new());
                if matches!(browser.connection, Connection::Connected { .. })
                    && browser.worker.is_none()
                {
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "{:?}", browser.error);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };

        let mut first = ServerBrowser::connecting_on_start(None, memory.clone());
        first.server = "me@test-host".to_owned();
        first.directory = data.display().to_string();
        first.rows = vec![row(&join(&first.directory, "sample.bam"))];
        first.remember();

        let mut second = ServerBrowser::connecting_on_start(None, memory.clone());
        second.open_window();
        connect(&mut second);
        assert!(second.error.is_none(), "{:?}", second.error);
        assert_eq!(second.directory, data.display().to_string());
        assert_eq!(second.rows, first.rows);

        std::fs::remove_dir_all(&data).unwrap();
        let mut third = ServerBrowser::connecting_on_start(None, memory);
        third.open_window();
        connect(&mut third);
        assert_ne!(third.directory, data.display().to_string());
        assert!(!third.directory.is_empty());
        let error = third.error.clone().unwrap_or_default();
        assert!(error.contains("could not be listed"), "{error}");
        // The files are still listed: only the folder to look in fell back.
        assert_eq!(third.rows, first.rows);
    }

    #[test]
    fn a_server_that_is_not_a_target_is_explained() {
        let mut browser = ServerBrowser {
            server: "two words".to_owned(),
            ..ServerBrowser::default()
        };
        assert!(browser.target().is_err());
        browser.server = "me@cluster:2222".to_owned();
        assert_eq!(browser.target().unwrap().port, Some(2222));
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(715_451_731), "715.5 MB");
        assert_eq!(human_size(3_199_905_909), "3.2 GB");
    }
}
