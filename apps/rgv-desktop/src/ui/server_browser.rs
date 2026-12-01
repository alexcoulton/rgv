//! **File > Connect to server…** (ADR 0010, phase 2): connect to a server over `ssh`, browse its
//! files and open them as `rgv+ssh://` locations.
//!
//! Connecting and listing folders happen on a worker thread; the window polls for the result
//! each frame and asks for a repaint when one arrives, so a slow `ssh` login never blocks the
//! interface.

use std::sync::mpsc;

use rgv_remote_client::{ServedLocation, Target};
use rgv_remote_protocol::message::{DirectoryEntry, EntryKind, Request, Response, ServerPath};

/// What the browser asks the viewer to open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ServerOpenRequest {
    /// The server as typed, for the recent-servers list.
    pub(crate) server: String,
    pub(crate) server_command: String,
    pub(crate) alignment: Option<String>,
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
    /// The reads and reference, as paths on the server: filled by clicking a file, or typed or
    /// pasted. Empty when none is chosen.
    alignment: String,
    reference: String,
    tracks: Vec<String>,
    error: Option<String>,
    worker: Option<mpsc::Receiver<WorkerResult>>,
    show_all_files: bool,
    /// Put the cursor in the Server field on the next frame.
    focus_server: bool,
    /// The connections to use; the application's own when `None`. Tests supply one.
    client: Option<std::sync::Arc<rgv_remote_client::Client>>,
    /// Connect on the next frame, as if Connect were pressed (`--browse-server`).
    connect_on_show: bool,
}

impl ServerBrowser {
    /// A browser that opens and connects to `server` on its first frame (`--browse-server`).
    pub(crate) fn connecting_on_start(server: Option<String>) -> Self {
        let Some(server) = server else {
            return Self::default();
        };
        Self {
            open: true,
            server,
            connect_on_show: true,
            ..Self::default()
        }
    }

    fn client(&self) -> Option<std::sync::Arc<rgv_remote_client::Client>> {
        self.client.clone().or_else(crate::served_client)
    }

    pub(crate) fn open_window(&mut self) {
        self.open = true;
        self.focus_server = true;
    }

    /// Chooses `path` for what its name says it is: reads, reference or a track.
    fn choose(&mut self, path: String) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        match openable(&name) {
            Some(Openable::Reads) => self.alignment = path,
            Some(Openable::Reference) => self.reference = path,
            Some(Openable::Track) => {
                if !self.tracks.contains(&path) {
                    self.tracks.push(path);
                }
            }
            None => self.error = Some(format!("RGV cannot open {name}")),
        }
    }

    /// Fills the form from a recent server.
    fn choose_recent(&mut self, server: &str, command: &str) {
        server.clone_into(&mut self.server);
        command.clone_into(&mut self.server_command);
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
        self.alignment.clear();
        self.reference.clear();
        self.tracks.clear();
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
                self.list(context, home);
            }
            WorkerResult::Listed {
                path,
                entries,
                chosen_file,
            } => {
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
                self.error = Some(error);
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
                                        let chosen = self.alignment == path
                                            || self.reference == path
                                            || self.tracks.contains(&path);
                                        let text = format!("{name}   {}", human_size(entry.size));
                                        match kind {
                                            Some(Openable::Reads) => {
                                                if ui.selectable_label(chosen, text).clicked() {
                                                    self.alignment.clone_from(&path);
                                                }
                                            }
                                            Some(Openable::Reference) => {
                                                if ui.selectable_label(chosen, text).clicked() {
                                                    self.reference.clone_from(&path);
                                                }
                                            }
                                            Some(Openable::Track) => {
                                                if ui.selectable_label(chosen, text).clicked() {
                                                    if chosen {
                                                        self.tracks.retain(|track| track != &path);
                                                    } else {
                                                        self.tracks.push(path.clone());
                                                    }
                                                }
                                            }
                                            None => {
                                                ui.weak(text);
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                if let Some(path) = go_to {
                    self.list(context, path);
                }
                ui.separator();
                egui::Grid::new("server-browser-selection")
                    .num_columns(3)
                    .show(ui, |ui| {
                        // Clicking a file fills these; a full path can also be typed or pasted.
                        let label = ui.label("Reads");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.alignment)
                                .hint_text("click a BAM or CRAM, or paste its path")
                                .desired_width(460.0),
                        )
                        .labelled_by(label.id);
                        if !self.alignment.is_empty() && ui.small_button("Clear").clicked() {
                            self.alignment.clear();
                        }
                        ui.end_row();
                        let label = ui.label("Reference");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.reference)
                                .hint_text("optional: click a FASTA or 2bit, or paste its path")
                                .desired_width(460.0),
                        )
                        .labelled_by(label.id);
                        if !self.reference.is_empty() && ui.small_button("Clear").clicked() {
                            self.reference.clear();
                        }
                        ui.end_row();
                        ui.label("Tracks");
                        if self.tracks.is_empty() {
                            ui.label("optional: click genes, variants, signal or peak files");
                        } else {
                            ui.label(match self.tracks.as_slice() {
                                [one] => one.clone(),
                                many => format!("{} files", many.len()),
                            });
                            if ui.small_button("Clear").clicked() {
                                self.tracks.clear();
                            }
                        }
                        ui.end_row();
                    });
                let ready = !self.alignment.trim().is_empty()
                    || !self.reference.trim().is_empty()
                    || !self.tracks.is_empty();
                if ui.add_enabled(ready, egui::Button::new("Open")).clicked() {
                    request = Some(ServerOpenRequest {
                        server: self.server.trim().to_owned(),
                        server_command: self.server_command.trim().to_owned(),
                        alignment: self.location(self.alignment.trim()),
                        reference: self.location(self.reference.trim()),
                        tracks: self
                            .tracks
                            .iter()
                            .filter_map(|path| self.location(path))
                            .collect(),
                    });
                }
            });
        self.open = open && request.is_none();
        request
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

        browser.alignment = join(&folder, "sample.bam");
        browser.reference = join(&folder, "genome.fa");
        assert_eq!(
            browser.location(&browser.alignment).as_deref(),
            Some(format!("rgv+ssh://me@test-host{folder}/sample.bam").as_str())
        );

        // A file's path in the folder box opens its folder and chooses the file.
        browser.reference.clear();
        browser.list(&context, join(&folder, "genome.fa"));
        while browser.worker.is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&context, &mut browser, Vec::new());
        }
        assert_eq!(browser.directory, folder);
        assert_eq!(browser.reference, join(&folder, "genome.fa"));

        // A path pasted into the Reference field is used as it is.
        browser.reference.clear();
        let pasted = join(&folder, "genome.fa");
        browser.reference.push_str(&pasted);
        assert_eq!(
            browser.location(&browser.reference).as_deref(),
            Some(format!("rgv+ssh://me@test-host{pasted}").as_str())
        );
        assert!(browser.location("relative/genome.fa").is_none());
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
