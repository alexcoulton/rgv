//! **Find read…**: go to a read by its name (FEATURE_PLAN step 2).
//!
//! BAM and CRAM are indexed by position, so a name is found by reading records. The window
//! climbs from cheap to expensive: the reads already loaded (instant), then a region the user
//! names, and only on request the current chromosome or the whole file, run in the background
//! with progress and a Cancel button. Files on a server are searched by `rgv-serve`, so only
//! the hits cross the network. A hit's other alignments come from its `SA` tag and mate fields
//! and are listed without another search.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use rgv_core::TrackId;
use rgv_hts::{
    ReadSearch, ReadSearchEnd, ReadSearchEvent, ReadSearchHit, ReadSearchProgress,
    ReadSearchSource, parse_supplementary_tag,
};

/// Where the user asked to look.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FindScope {
    /// Loaded reads first, then the region if one is given, then offer the rest.
    Auto,
    Loaded,
    Region,
    Chromosome,
    WholeFile,
}

impl FindScope {
    const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Loaded reads, then ask",
            Self::Loaded => "Loaded reads only",
            Self::Region => "A region",
            Self::Chromosome => "This chromosome",
            Self::WholeFile => "Whole file",
        }
    }
}

/// Where a result came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FoundBy {
    /// The alignment itself was found (in loaded reads or the file).
    Search,
    /// Listed in a found alignment's `SA` tag.
    SupplementaryTag,
    /// The mate position of a found alignment.
    Mate,
}

/// One row of the result list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FoundAlignment {
    pub(crate) read_name: String,
    /// `None` for an unmapped read without a position.
    pub(crate) contig: Option<String>,
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) reverse: Option<bool>,
    pub(crate) flags: Option<u16>,
    pub(crate) kind: String,
    pub(crate) mapping_quality: Option<u8>,
    pub(crate) found_by: FoundBy,
}

impl FoundAlignment {
    pub(crate) fn from_hit(hit: &ReadSearchHit) -> Self {
        Self {
            read_name: hit.read_name.clone(),
            contig: if hit.is_unmapped() && hit.contig.is_none() {
                None
            } else {
                hit.contig.clone()
            },
            start: hit.start,
            end: hit.end,
            reverse: Some(hit.is_reverse()),
            flags: Some(hit.flags),
            kind: hit.kind(),
            mapping_quality: Some(hit.mapping_quality),
            found_by: FoundBy::Search,
        }
    }

    /// The locus shown when going to this alignment: the read with room either side.
    pub(crate) fn locus(&self) -> Option<String> {
        let contig = self.contig.as_ref()?;
        let span = self.end.saturating_sub(self.start).max(1);
        let pad = (span / 5).max(100);
        Some(format!(
            "{contig}:{}-{}",
            self.start.saturating_sub(pad).saturating_add(1),
            self.end.saturating_add(pad)
        ))
    }

    fn position_label(&self) -> String {
        self.contig.as_ref().map_or_else(
            || "unmapped, no position".to_owned(),
            |contig| format!("{contig}:{}-{}", group(self.start + 1), group(self.end)),
        )
    }
}

/// The alignments a search found, followed by the other alignments they point to through their
/// `SA` tags and mate fields, without duplicates.
pub(crate) fn with_related(hits: &[ReadSearchHit]) -> Vec<FoundAlignment> {
    let mut rows = hits
        .iter()
        .map(FoundAlignment::from_hit)
        .collect::<Vec<_>>();
    let known = |rows: &[FoundAlignment], contig: &str, start: u64| {
        rows.iter()
            .any(|row| row.contig.as_deref() == Some(contig) && row.start == start)
    };
    for hit in hits {
        for entry in hit
            .supplementary
            .as_deref()
            .map(parse_supplementary_tag)
            .unwrap_or_default()
        {
            if known(&rows, &entry.contig, entry.start) {
                continue;
            }
            let length = reference_length(&entry.cigar).max(1);
            rows.push(FoundAlignment {
                read_name: hit.read_name.clone(),
                contig: Some(entry.contig),
                start: entry.start,
                end: entry.start + length,
                reverse: Some(entry.reverse),
                flags: None,
                kind: "other part (SA tag)".to_owned(),
                mapping_quality: Some(entry.mapping_quality),
                found_by: FoundBy::SupplementaryTag,
            });
        }
        if let (Some(contig), Some(start)) = (&hit.mate_contig, hit.mate_start)
            && hit.flags & 0x1 != 0
            && !known(&rows, contig, start)
        {
            rows.push(FoundAlignment {
                read_name: hit.read_name.clone(),
                contig: Some(contig.clone()),
                start,
                end: start + 1,
                reverse: Some(hit.flags & 0x20 != 0),
                flags: None,
                kind: "mate".to_owned(),
                mapping_quality: None,
                found_by: FoundBy::Mate,
            });
        }
    }
    rows
}

/// Reference bases a CIGAR string covers (M, D, N, =, X).
fn reference_length(cigar: &str) -> u64 {
    let mut length = 0;
    let mut number = 0_u64;
    for character in cigar.chars() {
        if let Some(digit) = character.to_digit(10) {
            number = number.saturating_mul(10).saturating_add(u64::from(digit));
        } else {
            if matches!(character, 'M' | 'D' | 'N' | '=' | 'X') {
                length += number;
            }
            number = 0;
        }
    }
    length
}

fn group(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// The file a search reads.
#[derive(Clone, Debug)]
pub(crate) enum SearchTarget {
    Local(ReadSearchSource),
    /// A file on a server (`rgv+ssh://`), searched there.
    Served {
        location: String,
        index: Option<PathBuf>,
        reference: Option<PathBuf>,
    },
}

/// A background search the viewer has resolved from a request.
#[derive(Clone, Debug)]
pub(crate) struct SearchJob {
    pub(crate) track: TrackId,
    pub(crate) target: SearchTarget,
    pub(crate) search: ReadSearch,
    /// "chr7:5,526,401-5,530,600", "chr7" or "the whole file", for messages.
    pub(crate) area_label: String,
}

/// What the window asks the viewer to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FindReadRequest {
    /// Look up `names` among the loaded reads of `track` in the active panel, then call
    /// [`FindReadWindow::loaded_results`].
    LookUpLoaded { track: TrackId, names: Vec<String> },
    /// Resolve a file search and call [`FindReadWindow::start`] (or [`FindReadWindow::failed`]).
    Search {
        track: TrackId,
        names: Vec<String>,
        area: AreaRequest,
        first_hit_only: bool,
    },
    /// Go to an alignment in the active panel, or in a new panel, and select the read.
    GoTo {
        track: TrackId,
        alignment: FoundAlignment,
        new_panel: bool,
    },
}

/// The area of a search, before the viewer resolves it against the track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AreaRequest {
    /// A locus typed by the user.
    Region(String),
    /// The active panel's chromosome.
    Chromosome,
    WholeFile,
}

/// What the window needs to know about the viewer each frame.
pub(crate) struct FindReadContext {
    /// Alignment tracks, by id and name.
    pub(crate) tracks: Vec<(TrackId, String)>,
    /// The active panel's track selection, preferred when the window opens.
    pub(crate) selected_track: Option<TrackId>,
    /// The active panel's chromosome.
    pub(crate) chromosome: Option<String>,
    /// Total bases of the genome, for a whole-file time estimate.
    pub(crate) genome_bases: u64,
}

enum RunEvent {
    Hit(ReadSearchHit),
    Progress(ReadSearchProgress),
    Done(Result<ReadSearchEnd, String>),
}

struct Run {
    job: SearchJob,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<RunEvent>,
    started: Instant,
    progress: Option<ReadSearchProgress>,
}

/// The Find read window and the search it is running.
pub(crate) struct FindReadWindow {
    open: bool,
    focus_names: bool,
    names: String,
    scope: FindScope,
    region: String,
    first_hit_only: bool,
    track: Option<TrackId>,
    run: Option<Run>,
    hits: Vec<ReadSearchHit>,
    results: Vec<FoundAlignment>,
    status: Option<String>,
    /// After an automatic search found nothing: offer the chromosome and the whole file.
    offer_more: bool,
    /// Measured search speed per track, in bases per second, for estimates.
    speed: HashMap<TrackId, f64>,
    /// Why the last request failed, for automation.
    error: Option<String>,
}

impl Default for FindReadWindow {
    fn default() -> Self {
        Self {
            open: false,
            focus_names: false,
            names: String::new(),
            scope: FindScope::Auto,
            region: String::new(),
            first_hit_only: true,
            track: None,
            run: None,
            hits: Vec::new(),
            results: Vec::new(),
            status: None,
            offer_more: false,
            speed: HashMap::new(),
            error: None,
        }
    }
}

impl FindReadWindow {
    /// Opens the window, with `name` filled in when given (from a read's context menu).
    pub(crate) fn open_window(&mut self, name: Option<&str>, track: Option<TrackId>) {
        self.open = true;
        self.focus_names = true;
        if let Some(name) = name {
            name.clone_into(&mut self.names);
        }
        if track.is_some() {
            self.track = track;
        }
    }

    pub(crate) fn results(&self) -> &[FoundAlignment] {
        &self.results
    }

    pub(crate) fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Why the last request or search failed, if it did.
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) const fn track(&self) -> Option<TrackId> {
        self.track
    }

    pub(crate) const fn is_searching(&self) -> bool {
        self.run.is_some()
    }

    pub(crate) fn set_query(&mut self, names: &str, scope: FindScope, region: &str) {
        names.clone_into(&mut self.names);
        self.scope = scope;
        region.clone_into(&mut self.region);
    }

    fn names(&self) -> Vec<String> {
        self.names
            .lines()
            .map(|line| {
                String::from_utf8_lossy(rgv_hts::normalize_read_name(line.trim().as_bytes()))
                    .into_owned()
            })
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// The answer to [`FindReadRequest::LookUpLoaded`]: the loaded alignments with a matching
    /// name. In automatic mode an empty answer moves on to the region, or offers more.
    pub(crate) fn loaded_results(&mut self, hits: Vec<ReadSearchHit>) -> Option<FindReadRequest> {
        self.error = None;
        self.hits = hits;
        self.results = with_related(&self.hits);
        if !self.hits.is_empty() {
            self.offer_more = false;
            self.status = Some(format!(
                "Found {} among the loaded reads.",
                plural(self.hits.len(), "alignment")
            ));
            return None;
        }
        if self.scope == FindScope::Auto && !self.region.trim().is_empty() {
            self.status = Some("Not among the loaded reads; searching the region…".to_owned());
            return Some(
                self.search_request(AreaRequest::Region(self.region.trim().to_owned()), false),
            );
        }
        self.status = Some("Not among the loaded reads.".to_owned());
        self.offer_more = self.scope == FindScope::Auto;
        None
    }

    /// Starts a resolved search in the background, cancelling any running one.
    pub(crate) fn start(&mut self, job: SearchJob) {
        self.cancel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let thread_cancel = Arc::clone(&cancel);
        let thread_job = job.clone();
        let spawned = std::thread::Builder::new()
            .name("rgv-find-read".into())
            .spawn(move || run_search(&thread_job, &thread_cancel, &sender));
        if let Err(error) = spawned {
            self.failed(format!("Could not start the search: {error}"));
            return;
        }
        self.hits.clear();
        self.results.clear();
        self.offer_more = false;
        self.error = None;
        self.status = Some(format!("Searching {}…", job.area_label));
        self.run = Some(Run {
            job,
            cancel,
            receiver,
            started: Instant::now(),
            progress: None,
        });
    }

    /// A request could not be turned into a search.
    pub(crate) fn failed(&mut self, message: String) {
        self.error = Some(message.clone());
        self.status = Some(message);
        self.offer_more = false;
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(run) = self.run.take() {
            run.cancel.store(true, Ordering::Relaxed);
            self.status = Some(format!("Search of {} cancelled.", run.job.area_label));
        }
    }

    /// Takes what the background search has sent; true when anything changed.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(run) = self.run.as_mut() else {
            return false;
        };
        let mut changed = false;
        let mut finished = None;
        while let Ok(event) = run.receiver.try_recv() {
            changed = true;
            match event {
                RunEvent::Hit(hit) => self.hits.push(hit),
                RunEvent::Progress(progress) => run.progress = Some(progress),
                RunEvent::Done(result) => finished = Some(result),
            }
        }
        if changed {
            self.results = with_related(&self.hits);
        }
        let Some(result) = finished else {
            return changed;
        };
        let run = self.run.take().expect("a run is in progress");
        let elapsed = run.started.elapsed();
        let area = &run.job.area_label;
        self.status = Some(match result {
            Ok(end) => {
                if end == ReadSearchEnd::Complete
                    && let Some(progress) = run.progress
                    && elapsed > Duration::from_millis(200)
                {
                    self.speed
                        .insert(run.job.track, progress.total as f64 / elapsed.as_secs_f64());
                }
                let seconds = elapsed.as_secs_f64();
                match (end, self.hits.len()) {
                    (ReadSearchEnd::Cancelled, _) => format!("Search of {area} cancelled."),
                    (ReadSearchEnd::TooManyHits, count) => format!(
                        "Stopped after {count} alignments in {area}: the name matches too many \
                         reads."
                    ),
                    (_, 0) => {
                        self.offer_more = self.scope == FindScope::Auto
                            && !run.job.area_label.starts_with("the whole");
                        format!("Not found in {area} ({seconds:.1} s).")
                    }
                    (ReadSearchEnd::StoppedAtFirstHit, _) => format!(
                        "Found in {area} ({seconds:.1} s). Its other alignments are listed from \
                         its SA tag and mate."
                    ),
                    (_, count) => format!(
                        "Found {} in {area} ({seconds:.1} s).",
                        plural(count, "alignment")
                    ),
                }
            }
            Err(error) => {
                let message = format!("Search of {area} failed: {error}");
                self.error = Some(message.clone());
                message
            }
        });
        true
    }

    fn search_request(&self, area: AreaRequest, first_hit_only: bool) -> FindReadRequest {
        FindReadRequest::Search {
            track: self.track.unwrap_or(TrackId::new(0)),
            names: self.names(),
            area,
            first_hit_only,
        }
    }

    fn estimate(&self, bases: u64) -> String {
        self.track
            .and_then(|track| self.speed.get(&track))
            .map_or_else(
                || "may take minutes on a whole-genome file".to_owned(),
                |speed| {
                    let seconds = bases as f64 / speed;
                    if seconds < 90.0 {
                        format!("roughly {seconds:.0} s")
                    } else {
                        format!("roughly {:.0} min", seconds / 60.0)
                    }
                },
            )
    }

    /// Draws the window. Returns what the viewer should do, if anything.
    pub(crate) fn show(
        &mut self,
        context: &egui::Context,
        find: &FindReadContext,
    ) -> Option<FindReadRequest> {
        if self.poll() {
            context.request_repaint();
        }
        if !self.open {
            return None;
        }
        if self
            .track
            .is_none_or(|track| !find.tracks.iter().any(|(id, _)| *id == track))
        {
            self.track = find
                .selected_track
                .filter(|track| find.tracks.iter().any(|(id, _)| id == track))
                .or_else(|| find.tracks.first().map(|(id, _)| *id));
        }
        let mut open = self.open;
        let mut request = None;
        egui::Window::new("Find read")
            .open(&mut open)
            .default_width(620.0)
            .resizable(true)
            .show(context, |ui| {
                request = self.contents(ui, find);
            });
        self.open = open;
        if !self.open {
            self.cancel();
        }
        if self.run.is_some() {
            context.request_repaint_after(Duration::from_millis(250));
        }
        request
    }

    fn contents(&mut self, ui: &mut egui::Ui, find: &FindReadContext) -> Option<FindReadRequest> {
        let mut request = None;
        if find.tracks.is_empty() {
            ui.label("Open a BAM or CRAM to search its reads.");
            return None;
        }
        ui.label("Read name (one per line; /1, /2 and anything after a space are ignored):");
        let names = ui.add(
            egui::TextEdit::multiline(&mut self.names)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("A00123:8:H5KJ7DSXY:1:1101:1234:5678"),
        );
        if std::mem::take(&mut self.focus_names) {
            names.request_focus();
        }
        if find.tracks.len() > 1 {
            ui.horizontal(|ui| {
                ui.label("Reads:");
                let selected = find
                    .tracks
                    .iter()
                    .find(|(id, _)| Some(*id) == self.track)
                    .map_or("", |(_, name)| name.as_str());
                egui::ComboBox::from_id_salt("find-read-track")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for (id, name) in &find.tracks {
                            ui.selectable_value(&mut self.track, Some(*id), name);
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            ui.label("Search:");
            egui::ComboBox::from_id_salt("find-read-scope")
                .selected_text(self.scope.label())
                .show_ui(ui, |ui| {
                    for scope in [
                        FindScope::Auto,
                        FindScope::Loaded,
                        FindScope::Region,
                        FindScope::Chromosome,
                        FindScope::WholeFile,
                    ] {
                        ui.selectable_value(&mut self.scope, scope, scope.label());
                    }
                });
            if matches!(self.scope, FindScope::Auto | FindScope::Region) {
                ui.add(
                    egui::TextEdit::singleline(&mut self.region)
                        .desired_width(220.0)
                        .hint_text(if self.scope == FindScope::Auto {
                            "region (optional), e.g. chr7:5.5M-5.6M"
                        } else {
                            "e.g. chr7:5,500,000-5,600,000"
                        }),
                );
            }
        });
        if self.scope == FindScope::WholeFile {
            ui.checkbox(
                &mut self.first_hit_only,
                "Stop at the first match (its other alignments are listed from it)",
            );
        }
        let names = self.names();
        let track = self.track?;
        ui.horizontal(|ui| {
            let searching = self.run.is_some();
            let find_button =
                ui.add_enabled(!names.is_empty() && !searching, egui::Button::new("Find"));
            let submitted = !names.is_empty()
                && ui.input(|input| input.key_pressed(egui::Key::Enter) && input.modifiers.command);
            if find_button.clicked() || (submitted && !searching) {
                self.offer_more = false;
                self.status = None;
                request = Some(match self.scope {
                    FindScope::Auto | FindScope::Loaded => FindReadRequest::LookUpLoaded {
                        track,
                        names: names.clone(),
                    },
                    FindScope::Region => self
                        .search_request(AreaRequest::Region(self.region.trim().to_owned()), false),
                    FindScope::Chromosome => self.search_request(AreaRequest::Chromosome, false),
                    FindScope::WholeFile => {
                        self.search_request(AreaRequest::WholeFile, self.first_hit_only)
                    }
                });
            }
            if searching && ui.button("Cancel").clicked() {
                self.cancel();
            }
        });
        if let Some(run) = &self.run {
            let fraction = run.progress.map_or(0.0, |progress| {
                progress.done as f32 / progress.total.max(1) as f32
            });
            let elapsed = run.started.elapsed().as_secs_f32();
            let remaining =
                (fraction > 0.02 && elapsed > 1.0).then(|| elapsed / fraction - elapsed);
            let mut text = format!("{:.0}% of {}", fraction * 100.0, run.job.area_label);
            if let Some(progress) = run.progress {
                text.push_str(&format!(", {} reads read", group(progress.records_read)));
            }
            if let Some(remaining) = remaining {
                if remaining < 90.0 {
                    text.push_str(&format!(", about {remaining:.0} s left"));
                } else {
                    text.push_str(&format!(", about {:.0} min left", remaining / 60.0));
                }
            }
            ui.add(egui::ProgressBar::new(fraction).text(text));
        }
        if let Some(status) = &self.status {
            ui.label(status);
        }
        if self.offer_more && self.run.is_none() {
            ui.horizontal(|ui| {
                if let Some(chromosome) = &find.chromosome
                    && ui.button(format!("Search {chromosome}")).clicked()
                {
                    request = Some(self.search_request(AreaRequest::Chromosome, false));
                }
                if ui.button("Search the whole file").clicked() {
                    request = Some(self.search_request(AreaRequest::WholeFile, true));
                }
                ui.weak(format!("Whole file: {}.", self.estimate(find.genome_bases)));
            });
        }
        if !self.results.is_empty() {
            ui.separator();
            if let Some(go) = self.result_table(ui, track) {
                request = Some(go);
            }
        }
        request
    }

    fn result_table(&self, ui: &mut egui::Ui, track: TrackId) -> Option<FindReadRequest> {
        let mut request = None;
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("find-read-results")
                    .striped(true)
                    .num_columns(6)
                    .show(ui, |ui| {
                        for heading in ["Position", "Strand", "Kind", "MAPQ", "Read", ""] {
                            ui.strong(heading);
                        }
                        ui.end_row();
                        for alignment in &self.results {
                            ui.label(alignment.position_label());
                            ui.label(match alignment.reverse {
                                Some(true) => "−",
                                Some(false) => "+",
                                None => "",
                            });
                            ui.label(&alignment.kind);
                            ui.label(
                                alignment
                                    .mapping_quality
                                    .map_or_else(String::new, |quality| quality.to_string()),
                            );
                            ui.label(&alignment.read_name);
                            ui.horizontal(|ui| {
                                let placed = alignment.contig.is_some();
                                if ui.add_enabled(placed, egui::Button::new("Go")).clicked() {
                                    request = Some(FindReadRequest::GoTo {
                                        track,
                                        alignment: alignment.clone(),
                                        new_panel: false,
                                    });
                                }
                                if ui
                                    .add_enabled(placed, egui::Button::new("New panel"))
                                    .clicked()
                                {
                                    request = Some(FindReadRequest::GoTo {
                                        track,
                                        alignment: alignment.clone(),
                                        new_panel: true,
                                    });
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        request
    }
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Runs `job` on this thread, sending hits, progress (at most ten times a second) and the end.
fn run_search(job: &SearchJob, cancel: &AtomicBool, sender: &mpsc::Sender<RunEvent>) {
    let keep_going = || !cancel.load(Ordering::Relaxed);
    let last_progress = std::sync::Mutex::new(Instant::now() - Duration::from_secs(1));
    let send = |event: ReadSearchEvent| {
        let forward = match event {
            ReadSearchEvent::Hit(hit) => Some(RunEvent::Hit(hit)),
            ReadSearchEvent::Progress(progress) => {
                let mut last = last_progress
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (last.elapsed() >= Duration::from_millis(100) || progress.done == progress.total)
                    .then(|| {
                        *last = Instant::now();
                        RunEvent::Progress(progress)
                    })
            }
        };
        if let Some(event) = forward {
            let _ = sender.send(event);
            crate::wake_ui();
        }
    };
    let result = match &job.target {
        SearchTarget::Local(source) => {
            let threads =
                std::thread::available_parallelism().map_or(2, |cores| cores.get().min(8));
            rgv_hts::search_reads(source, &job.search, threads, &keep_going, &send)
                .map_err(|error| error.to_string())
        }
        SearchTarget::Served {
            location,
            index,
            reference,
        } => match crate::served_client() {
            None => Err("files on a server are not available in this window".to_owned()),
            Some(client) => rgv_remote_client::find_reads(
                &client,
                location,
                index.as_deref(),
                reference.as_deref(),
                job.search.clone(),
                &keep_going,
                &mut |event| send(event),
            )
            .map_err(|error| error.message),
        },
    };
    let _ = sender.send(RunEvent::Done(result));
    crate::wake_ui();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(contig: &str, start: u64, flags: u16, supplementary: Option<&str>) -> ReadSearchHit {
        ReadSearchHit {
            read_name: "r1".to_owned(),
            contig: Some(contig.to_owned()),
            start,
            end: start + 150,
            flags,
            mapping_quality: 60,
            mate_contig: Some("chr9".to_owned()),
            mate_start: Some(5_000),
            supplementary: supplementary.map(str::to_owned),
        }
    }

    #[test]
    fn a_hit_lists_its_other_parts_and_mate_once() {
        let rows = with_related(&[hit(
            "chr1",
            100,
            0x1 | 0x40,
            Some("chr2,201,-,30S20M,50,0;chr1,101,+,150M,60,0;"),
        )]);
        let summary = rows
            .iter()
            .map(|row| (row.position_label(), row.kind.clone(), row.found_by))
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            vec![
                (
                    "chr1:101-250".to_owned(),
                    "primary, read 1".to_owned(),
                    FoundBy::Search
                ),
                (
                    "chr2:201-220".to_owned(),
                    "other part (SA tag)".to_owned(),
                    FoundBy::SupplementaryTag
                ),
                (
                    "chr9:5,001-5,001".to_owned(),
                    "mate".to_owned(),
                    FoundBy::Mate
                ),
            ]
        );
    }

    #[test]
    fn going_to_an_alignment_pads_the_read() {
        let row = FoundAlignment::from_hit(&hit("chr1", 1_000, 0, None));
        assert_eq!(row.locus().as_deref(), Some("chr1:901-1250"));
        let long = FoundAlignment { end: 21_000, ..row };
        assert_eq!(long.locus().as_deref(), Some("chr1:1-25000"));
        let unmapped = FoundAlignment {
            contig: None,
            ..long
        };
        assert_eq!(unmapped.locus(), None);
    }

    #[test]
    fn automatic_search_moves_from_loaded_reads_to_the_region_then_offers_more() {
        let mut window = FindReadWindow::default();
        window.open_window(Some("r1/2"), Some(TrackId::new(3)));
        window.set_query("r1/2", FindScope::Auto, "chr1:1-1000");
        let next = window.loaded_results(Vec::new());
        assert_eq!(
            next,
            Some(FindReadRequest::Search {
                track: TrackId::new(3),
                names: vec!["r1".to_owned()],
                area: AreaRequest::Region("chr1:1-1000".to_owned()),
                first_hit_only: false,
            })
        );
        window.set_query("r1", FindScope::Auto, "");
        assert_eq!(window.loaded_results(Vec::new()), None);
        assert!(window.offer_more);
        assert!(
            window
                .loaded_results(vec![hit("chr1", 5, 0, None)])
                .is_none()
        );
        assert_eq!(
            window.results().len(),
            1,
            "an unpaired read has no mate row"
        );
    }
}
