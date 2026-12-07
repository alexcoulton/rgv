use crate::app::alignment_context::AlignmentContextMenuState;
use crate::app::tasks::{
    ExportTask, NativeWindowCaptureTask, SessionLoadTask, SessionSaveTask, WorkspaceListImportTask,
};
use crate::automation::{AutomationAuxiliaryOpenState, AutomationRunner};
use crate::display::hit_test::JunctionArcHitTestResult;
use crate::launch::{LaunchOptions, RunMarker, discover_recovery_candidates};
use crate::runtime::Application;
use crate::workspace::navigation_transaction::NavigationPresentationPhase;
use crate::workspace::panels::ViewPanelController;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod action;
mod app;
mod askpass;
mod automation;
mod control_service;
mod diagnostics;
mod display;
mod igv_port;
mod inspection;
mod launch;
mod runtime;
mod server_memory;
mod sources;
mod splicing;
mod theme;
mod ui;
mod workspace;
mod workspace_lists;

use anyhow::{Context as _, Result};
use clap::Parser;
use control_service::ControlService;

use diagnostics::Diagnostics;
use rgv_alignment_scene::{
    AlignmentCamera, AlignmentDerivedLaneKind, AlignmentHandle, AlignmentHit, AlignmentPageKey,
    AlignmentPanelSceneFrame, AlignmentPanelSceneStore, AlignmentSceneCamera,
    AlignmentSceneSnapshot, AllocationLedger, CpuClipRect, LedgerError, LedgerProgressEpoch,
    LedgerProgressSubscription, SummaryRevision,
};
use rgv_core::{
    DesktopSettings, GeneticCode, GenomeLandmarkCatalogue, GenomicInterval, GenomicSourceFormat,
    LandmarkSearchIndex, PanelId, PresentationNodeId, QuantitativeArithmetic,
    ReferenceTranslationFrame, ReviewStatus, TrackConfig, TrackId, TrackKind, VariantFieldScope,
    VariantMissingValueRule, Viewport, classify_genomic_source,
};
use rgv_engine::{
    AlignmentIndividualReadCapability, AlignmentSceneRequestToken, AlignmentVerticalResidency,
    TrackSearchResults, TrackSpecKind,
};
use rgv_hts::RemoteIoStats;

use rgv_layout::{DisplayList, JunctionArcComponent};
use rgv_render::{
    AlignmentGpuFrame, AlignmentGpuPrefetchCursor, AlignmentGpuPrepareStats, AlignmentGpuRenderer,
    AlignmentGpuResidencyLease, AlignmentSummaryGpuFrame, AlignmentSummaryGpuPageKey,
    AlignmentSummaryGpuPrefetchCursor, AlignmentSummaryGpuPrepareStats,
    AlignmentSummaryGpuRenderer, AlignmentSummaryGpuResidencyLease,
    AlignmentSummaryJunctionComponentToken, ContextSceneGpuFrame, ContextSceneGpuRenderer,
    GpuBudgetPressure, RectangleRenderer,
};
use ui::{TrackFrameKey, UiCommand, WorkspaceLayoutSnapshot};
use winit::{
    dpi::PhysicalPosition,
    event_loop::{ControlFlow, EventLoop},
    keyboard::ModifiersState,
    window::Window,
};

const SYNTHETIC_CONTIG_LENGTH: u64 = 250_000_000;
const INITIAL_INTERVAL_START: u64 = 1_000_000;
const INITIAL_INTERVAL_END: u64 = 1_100_000;
const LOCUS_EDITOR_ID: &str = "rgv-locus-editor";
const COMMAND_SEARCH_ID: &str = "rgv-command-search";
// The vertical navigator is a logarithmic camera over read-row density. Keep a
// finite range so malformed input cannot create unbounded geometry, but allow
// enough expansion for close inspection rather than stopping at the old 21 px
// row height.
const MIN_VERTICAL_DENSITY: f32 = 0.35;
const MAX_VERTICAL_DENSITY: f32 = 9.0;
use rgv_session::alignment::lanes::MAX_ALIGNMENT_ROW_HEIGHT;
const EVENT_SEQUENCE_PREVIEW_BASES: usize = 120;
const EVENT_SEQUENCE_COPY_BASES: usize = 1_000_000;
const SEQUENCE_COPY_BASES: usize = 1_000_000;
const AUXILIARY_VALUE_DISPLAY_BYTES: usize = 4_096;
const AUXILIARY_TAGS_COPY_BYTES: usize = 1_000_000;
const VARIANT_ALLELE_PREVIEW_BASES: usize = 4_096;
const VARIANT_DETAILS_COPY_BYTES: usize = 1_000_000;
const MAX_VARIANT_EXPORT_BYTES: usize = 16 * 1024 * 1024;
const MAX_VARIANT_EXPORT_FIELD_BYTES: usize = 64 * 1024;
const MAX_RNA_EXPORT_BYTES: usize = 16 * 1024 * 1024;
const MAX_SASHIMI_EXPORT_TRACKS: usize = 16;
const MAX_OVERLAY_GUTTER_MEMBERS: usize = 64;
use rgv_session::alignment::lanes::SYNTHETIC_ALIGNMENT_TRACK_ID;
const MAX_RENDERED_REGIONS_OF_INTEREST: usize = 10_000;
const MAX_METADATA_FILTER_VALUES: usize = 4_096;
const MAX_METADATA_VISIBLE_COLUMNS: usize = 12;
const MAX_AUTOMATION_EXPORT_BYTES: usize = 64 * 1024 * 1024;
const AUTOMATION_SOURCE_OPEN_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_AUTOMATION_FULL_PANEL_HEIGHT: u32 = 16_384;
const MAX_AUTOMATION_FRAME_SAMPLES: usize = 4_096;

fn apply_accessibility_preferences(context: &egui::Context, settings: &DesktopSettings) {
    // The theme setting drives egui's visuals, the chrome painted by `ui/` and (through
    // `Viewer::apply_theme_to_renderers`) the alignment palette and canvas colour.
    theme::set_active(settings.theme);
    let active = theme::active();
    context.set_theme(active.egui_theme());
    context.set_zoom_factor(f32::from(settings.interface_scale_percent) / 100.0);
    context.set_visuals(themed_visuals(&active, settings.high_contrast));
    context.style_mut_of(active.egui_theme(), |style| {
        style.animation_time = if settings.reduced_motion { 0.0 } else { 0.2 };
        theme::apply_metrics(style);
    });
    ui::read_hover::set_tooltip_preferences(settings.hover_tooltips, settings.tooltip_delay_ms);
    if settings.reduced_motion {
        context.clear_animations();
    }
}

/// The egui visuals of `active`, with the high-contrast adjustments applied on top.
fn themed_visuals(active: &theme::DesktopTheme, high_contrast: bool) -> egui::Visuals {
    let mut visuals = active.visuals();
    if high_contrast {
        // Authored for the light theme (black on white); `adapt` mirrors it for a dark one.
        let ink = active.adapt(egui::Color32::BLACK);
        let paper = active.adapt(egui::Color32::WHITE);
        visuals.override_text_color = Some(ink);
        visuals.faint_bg_color = paper;
        visuals.extreme_bg_color = paper;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.25, ink);
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.5, ink);
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(2.0, ink);
        visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0, ink);
        visuals.widgets.open.bg_stroke = egui::Stroke::new(2.0, ink);
        visuals.selection.bg_fill = active.adapt(egui::Color32::from_rgb(0, 64, 160));
        visuals.selection.stroke = egui::Stroke::new(2.0, paper);
    }
    visuals
}

static DESKTOP_UI_WAKER: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> =
    std::sync::OnceLock::new();

/// Wakes the event loop from a desktop-owned worker thread (the control service), so the
/// window does not have to poll for its requests. A no-op before the event loop exists.
pub(crate) fn wake_ui() {
    if let Some(waker) = DESKTOP_UI_WAKER.get() {
        waker();
    }
}

/// Answers `ssh`'s question and returns the exit code when `ssh` started RGV as its askpass
/// program; `None` for a normal start.
#[must_use]
pub fn askpass_if_requested() -> Option<std::process::ExitCode> {
    askpass::run_if_requested()
}

static SERVED_CLIENT: std::sync::OnceLock<Arc<rgv_remote_client::Client>> =
    std::sync::OnceLock::new();

/// The `rgv-serve` command chosen for each server in **Connect to server…**, by target.
static SERVER_COMMANDS: std::sync::LazyLock<
    std::sync::RwLock<std::collections::HashMap<String, String>>,
> = std::sync::LazyLock::new(Default::default);

/// The connections to servers of this process, once [`install_served_sources`] ran.
pub(crate) fn served_client() -> Option<Arc<rgv_remote_client::Client>> {
    SERVED_CLIENT.get().cloned()
}

/// Sets (or, with `None`, clears) the `rgv-serve` command used on `target`.
pub(crate) fn set_server_command(target: &rgv_remote_client::Target, command: Option<String>) {
    let mut commands = SERVER_COMMANDS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match command {
        Some(command) => commands.insert(target.to_string(), command),
        None => commands.remove(&target.to_string()),
    };
}

/// Lets every part of RGV open `rgv+ssh://` locations: files on a server reached over the
/// user's own `ssh`, read there by `rgv-serve` (ADR 0010). The `rgv-serve` command on a server
/// is the one chosen for it in **Connect to server…**, else `RGV_SERVE_COMMAND`, else
/// `rgv-serve`; `RGV_SSH` names the local `ssh` program.
fn install_served_sources() {
    let environment = rgv_remote_client::SshConnector::from_environment();
    let default_command = environment.server_command;
    let connector = rgv_remote_client::SshConnector {
        askpass: askpass::program(),
        program: environment.program,
        server_command: Arc::new(move |target| {
            SERVER_COMMANDS
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&target.to_string())
                .cloned()
                .unwrap_or_else(|| default_command(target))
        }),
    };
    let client = rgv_remote_client::Client::new(Arc::new(connector), env!("CARGO_PKG_VERSION"));
    rgv_remote_client::install(&client);
    let _ = SERVED_CLIENT.set(client);
}

/// The file a panic is written to before the process ends: `last-crash.txt` beside the
/// settings. A panic's own message goes to standard error, which an app opened from the
/// Finder or the Dock has nowhere to show.
fn crash_log_path() -> Option<std::path::PathBuf> {
    Some(
        launch::default_landmark_user_directory()?
            .parent()?
            .join("last-crash.txt"),
    )
}

/// Records every panic (what, where, and the stack) in the crash log, then lets the usual
/// handling run.
fn install_crash_log() {
    let Some(path) = crash_log_path() else {
        return;
    };
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        use std::io::Write as _;
        let thread = std::thread::current();
        let report = format!(
            "RGV {} · thread {}\n{panic}\n\n{}\n",
            env!("CARGO_PKG_VERSION"),
            thread.name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture()
        );
        if let Some(directory) = path.parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        if let Ok(mut file) = std::fs::File::create(&path) {
            let _ = file.write_all(report.as_bytes());
        }
        usual(panic);
    }));
}

/// The file warnings and errors are also written to: `rgv.log` beside the settings. Standard
/// error is lost when RGV is opened from the Finder or the Dock, and a failure is usually
/// noticed only after the fact, so its record has to outlive the window it happened in.
fn failure_log_path() -> Option<std::path::PathBuf> {
    Some(
        launch::default_landmark_user_directory()?
            .parent()?
            .join("rgv.log"),
    )
}

/// Once the failure log is larger than this it is moved aside to `rgv.log.1` (replacing the
/// previous one) and started again, so the two files together never hold more than twice
/// this. The check is made on every write, not only at launch: a warning repeated in a loop
/// must not be able to fill the disk.
const FAILURE_LOG_ROTATE_BYTES: u64 = 4 * 1024 * 1024;

/// The failure log as a writer which rotates itself.
struct FailureLog {
    path: std::path::PathBuf,
    file: std::fs::File,
    written: u64,
}

impl FailureLog {
    fn open() -> Option<Self> {
        let path = failure_log_path()?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        let written = file.metadata().map_or(0, |metadata| metadata.len());
        Some(Self {
            path,
            file,
            written,
        })
    }
}

impl std::io::Write for FailureLog {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.written > FAILURE_LOG_ROTATE_BYTES {
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
            self.file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            self.written = 0;
        }
        let count = self.file.write(bytes)?;
        self.written = self.written.saturating_add(count as u64);
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Logging goes to standard error as before (level set by `RUST_LOG`, `rgv=info` by default),
/// and every warning and error from RGV's own code also goes to the failure log.
fn install_logging() {
    use tracing_subscriber::{Layer as _, layer::SubscriberExt as _, util::SubscriberInitExt as _};
    let console = tracing_subscriber::fmt::layer().with_filter(
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "rgv=info".into()),
    );
    let file = FailureLog::open().map(|file| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .with_filter(tracing_subscriber::EnvFilter::new("rgv=warn"))
    });
    tracing_subscriber::registry()
        .with(console)
        .with(file)
        .init();
    tracing::warn!(
        version = env!("CARGO_PKG_VERSION"),
        process = std::process::id(),
        "RGV started; warnings and errors from this run follow"
    );
}

pub fn run() -> Result<()> {
    let process_started = Instant::now();
    install_logging();
    install_crash_log();
    install_served_sources();

    let mut options = LaunchOptions::parse();
    options.load_session()?;
    let mut run_marker = RunMarker::start(
        options
            .settings_path
            .as_deref()
            .unwrap_or_else(|| Path::new("rgv-settings.json")),
    );
    options.recovered_unclean_exit = run_marker.previous_unclean_exit();
    if options.recovered_unclean_exit {
        options.recovery_candidates = discover_recovery_candidates(
            options
                .settings_path
                .as_deref()
                .unwrap_or_else(|| Path::new("rgv-settings.json")),
        );
    }
    let event_loop = match EventLoop::new().context("failed to create native event loop") {
        Ok(event_loop) => event_loop,
        Err(error) => {
            run_marker.finish();
            return Err(error);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    // Workers wake the event loop when they publish, so results are picked up at once instead
    // of at the next poll. One pending wake is enough however many results arrive.
    let worker_wake_pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let proxy = event_loop.create_proxy();
        let pending = Arc::clone(&worker_wake_pending);
        let waker = move || {
            if !pending.swap(true, std::sync::atomic::Ordering::AcqRel) {
                let _ = proxy.send_event(());
            }
        };
        let _ = DESKTOP_UI_WAKER.set(Box::new(waker.clone()));
        rgv_engine::set_ui_waker(waker);
    }
    let result = event_loop
        .run_app(&mut Application {
            viewer: None,
            options,
            process_started,
            worker_wake_pending,
        })
        .context("RGV event loop failed");
    run_marker.finish();
    result
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UiPanel {
    CommandPalette,
    RemoteSource,
    Settings,
    ProjectIssues,
    IgvImportReport,
    Metadata,
    Regions,
    Review,
    TrackSettings(TrackFrameKey),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum RemoteSourceKind {
    #[default]
    Alignment,
    Reference,
    IndexedTrack,
    Session,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct RemoteSourceEditor {
    kind: RemoteSourceKind,
    source_url: String,
    index_url: String,
    reference_url: String,
    reference_index_url: String,
    /// Tracks only: the format of a source whose URL does not say what it is.
    format: Option<GenomicSourceFormat>,
    error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RemoteSourceRequest {
    kind: RemoteSourceKind,
    source_url: String,
    index_url: Option<String>,
    reference_url: Option<String>,
    reference_index_url: Option<String>,
    format: Option<GenomicSourceFormat>,
}

struct CachedModificationCodes {
    panel_id: PanelId,
    track_id: TrackId,
    authority: Arc<AlignmentSceneSnapshot>,
    codes: Vec<rgv_hts::ModificationCode>,
}

fn normalized_remote_url(value: &str, label: &str) -> Result<String> {
    let value = value.trim();
    if !(value.starts_with("https://") || value.starts_with("http://")) {
        anyhow::bail!("{label} must start with https:// or http://");
    }
    if value.chars().any(char::is_whitespace) {
        anyhow::bail!("{label} cannot contain whitespace");
    }
    Ok(value.to_owned())
}

fn optional_remote_url(value: &str, label: &str) -> Result<Option<String>> {
    (!value.trim().is_empty())
        .then(|| normalized_remote_url(value, label))
        .transpose()
}

/// The formats offered for a track URL that does not name its own.
pub(crate) const REMOTE_TRACK_FORMAT_CHOICES: [GenomicSourceFormat; 21] = [
    GenomicSourceFormat::Bed,
    GenomicSourceFormat::Gff3,
    GenomicSourceFormat::Gtf,
    GenomicSourceFormat::GenePred,
    GenomicSourceFormat::RefFlat,
    GenomicSourceFormat::NarrowPeak,
    GenomicSourceFormat::BroadPeak,
    GenomicSourceFormat::Psl,
    GenomicSourceFormat::Vcf,
    GenomicSourceFormat::Bcf,
    GenomicSourceFormat::BigWig,
    GenomicSourceFormat::Tdf,
    GenomicSourceFormat::BedGraph,
    GenomicSourceFormat::Wig,
    GenomicSourceFormat::BedPe,
    GenomicSourceFormat::Interact,
    GenomicSourceFormat::Seg,
    GenomicSourceFormat::MutationMaf,
    GenomicSourceFormat::Gwas,
    GenomicSourceFormat::BigBed,
    GenomicSourceFormat::BigGenePred,
];

/// Whether a remote track of this kind is read through a separate tabix or CSI index.
const fn remote_track_takes_index(kind: TrackSpecKind) -> bool {
    matches!(
        kind,
        TrackSpecKind::VcfOrBcf
            | TrackSpecKind::Bed
            | TrackSpecKind::Gff3
            | TrackSpecKind::Gtf
            | TrackSpecKind::GenePred
            | TrackSpecKind::RefFlat
            | TrackSpecKind::NarrowPeak
            | TrackSpecKind::BroadPeak
            | TrackSpecKind::Psl
    )
}

fn validate_remote_source_editor(editor: &RemoteSourceEditor) -> Result<RemoteSourceRequest> {
    let source_url = normalized_remote_url(&editor.source_url, "Source URL")?;
    let classified_source = classify_genomic_source(&source_url);
    let index_url = (editor.kind != RemoteSourceKind::Session)
        .then(|| optional_remote_url(&editor.index_url, "Index URL"))
        .transpose()?
        .flatten();
    let (reference_url, reference_index_url) = if editor.kind == RemoteSourceKind::Alignment {
        (
            optional_remote_url(&editor.reference_url, "Reference FASTA URL")?,
            optional_remote_url(&editor.reference_index_url, "Reference FASTA index URL")?,
        )
    } else {
        (None, None)
    };
    match editor.kind {
        RemoteSourceKind::Alignment
            if !matches!(
                classified_source.map(|source| source.format),
                Some(GenomicSourceFormat::Bam | GenomicSourceFormat::Cram)
            ) =>
        {
            anyhow::bail!("an alignment URL must end in .bam or .cram")
        }
        RemoteSourceKind::Reference
            if classified_source.map(|source| source.format)
                != Some(GenomicSourceFormat::Fasta) =>
        {
            anyhow::bail!("a reference URL must end in .fa, .fasta, .fna, .fa.gz, or .2bit")
        }
        RemoteSourceKind::IndexedTrack => {
            let format = editor
                .format
                .or(classified_source.map(|source| source.format));
            anyhow::ensure!(
                format.is_some(),
                "the URL does not say what kind of track this is: choose its format"
            );
            anyhow::ensure!(
                format.is_some_and(GenomicSourceFormat::supports_remote),
                "this track format is not supported for remote sources"
            );
            // Every text format is downloaded whole when it has no index, so each format that
            // opens from a file opens from a URL.
            let (specification, _, _) =
                crate::sources::inferred_desktop_track(Path::new(&source_url), editor.format)?;
            // bigWig, bigBed and TDF carry their index inside the file.
            anyhow::ensure!(
                index_url.is_none() || remote_track_takes_index(specification),
                "this track format has its index inside the file; leave the index URL empty"
            );
        }
        RemoteSourceKind::Alignment | RemoteSourceKind::Reference | RemoteSourceKind::Session => {}
    }
    if reference_index_url.is_some() && reference_url.is_none() {
        anyhow::bail!("a reference FAI URL requires a reference FASTA URL")
    }
    Ok(RemoteSourceRequest {
        kind: editor.kind,
        source_url,
        index_url,
        reference_url,
        reference_index_url,
        format: (editor.kind == RemoteSourceKind::IndexedTrack)
            .then_some(editor.format)
            .flatten(),
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QuantitativeBulkAction {
    Autoscale,
    Overlay,
    Separate,
}

type MetadataTrackRow = (TrackId, String, Option<String>, TrackKind);

#[derive(Clone, Copy)]
struct HorizontalOverviewDrag {
    anchor_fraction: f64,
    last_pointer_x: f64,
    last_pointer_y: f64,
}

#[derive(Clone, Copy)]
struct VerticalOverviewDrag {
    panel_id: PanelId,
    track_id: TrackId,
    grab_offset: f32,
    press_x: f32,
    press_y: f32,
    last_pointer_x: f32,
    thumb_grab_fraction: f32,
    virtual_pointer_y: f32,
    virtual_scroll_fraction: f32,
    density_dragging: bool,
    pending_motion_x: f64,
    pending_motion_y: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OverviewCapture {
    Horizontal,
    VerticalDensity,
    /// A drag on a panel's ruler: the pointer is held so the drag is not stopped by the edge
    /// of the screen, which the ruler sits close to.
    Ruler,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HoverInspectorTarget {
    Modification(TrackId, u64),
    Pileup(TrackId, u64),
    Junction(TrackId, u64, u64, JunctionArcComponent),
    Read(AlignmentHit),
}

impl HoverInspectorTarget {
    const fn track_id(self) -> TrackId {
        match self {
            Self::Modification(track_id, _)
            | Self::Pileup(track_id, _)
            | Self::Junction(track_id, _, _, _) => track_id,
            Self::Read(hit) => hit.track,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct JunctionArcKey {
    track_id: TrackId,
    start: u64,
    end: u64,
    component: JunctionArcComponent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct JunctionArcHover {
    key: JunctionArcKey,
    interaction_token: u32,
    distance_points: f32,
    content_revision: u64,
    /// The splice site the pointer is at, when it is within a few points of an arc's end.
    splice_site: Option<rgv_model::SpliceSite>,
    evidence: rgv_model::JunctionEvidence,
    presentation: rgv_model::JunctionPresentation,
}

const fn summary_junction_component(
    component: JunctionArcComponent,
) -> AlignmentSummaryJunctionComponentToken {
    match component {
        JunctionArcComponent::Positive => AlignmentSummaryJunctionComponentToken::Positive,
        JunctionArcComponent::Negative => AlignmentSummaryJunctionComponentToken::Negative,
        JunctionArcComponent::Unknown => AlignmentSummaryJunctionComponentToken::Unknown,
    }
}

const fn layout_junction_component(
    component: AlignmentSummaryJunctionComponentToken,
) -> Option<JunctionArcComponent> {
    match component {
        AlignmentSummaryJunctionComponentToken::Positive => Some(JunctionArcComponent::Positive),
        AlignmentSummaryJunctionComponentToken::Negative => Some(JunctionArcComponent::Negative),
        AlignmentSummaryJunctionComponentToken::Unknown => Some(JunctionArcComponent::Unknown),
        AlignmentSummaryJunctionComponentToken::Annotation => None,
    }
}

fn native_junction_interaction_token(key: JunctionArcKey) -> u32 {
    let start = key.start ^ (key.start >> 32);
    let end = key.end ^ (key.end >> 32);
    let component = match key.component {
        JunctionArcComponent::Positive => 1_u64,
        JunctionArcComponent::Negative => 2_u64,
        JunctionArcComponent::Unknown => 3_u64,
    };
    let mixed = start
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add(end.rotate_left(17))
        .wrapping_add(component);
    let token = mixed as u32;
    if token == 0 { 1 } else { token }
}

const SASHIMI_HIT_DURATION_SAMPLE_CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum SashimiHitTestGate {
    #[default]
    NotObserved,
    PointerConsumed,
    Dragging,
    OutsideCanvas,
    PresentationUnsettled,
    OutsidePanel,
    OutsideSashimiLane,
    SceneUnavailable,
    Tested,
}

impl SashimiHitTestGate {
    const fn label(self) -> &'static str {
        match self {
            Self::NotObserved => "not observed",
            Self::PointerConsumed => "pointer consumed",
            Self::Dragging => "dragging",
            Self::OutsideCanvas => "outside canvas",
            Self::PresentationUnsettled => "presentation unsettled",
            Self::OutsidePanel => "outside active panel",
            Self::OutsideSashimiLane => "outside Sashimi lane",
            Self::SceneUnavailable => "scene lane unavailable",
            Self::Tested => "curve tested",
        }
    }
}

#[derive(Debug)]
struct SashimiInteractionDiagnostics {
    hit_tests: u64,
    bounds_candidates: u64,
    curve_evaluations: u64,
    acquisitions: u64,
    transfers: u64,
    clears: u64,
    hysteresis_retentions: u64,
    stale_revision_rejections: u64,
    hover_redraws: u64,
    hover_layout_rebuilds: u64,
    hit_duration_micros: [u64; SASHIMI_HIT_DURATION_SAMPLE_CAPACITY],
    hit_duration_count: usize,
    next_hit_duration: usize,
    latest_pointer: Option<egui::Pos2>,
    latest_phase: Option<NavigationPresentationPhase>,
    latest_result: JunctionArcHitTestResult,
    latest_hover_overlay_count: usize,
}

impl Default for SashimiInteractionDiagnostics {
    fn default() -> Self {
        Self {
            hit_tests: 0,
            bounds_candidates: 0,
            curve_evaluations: 0,
            acquisitions: 0,
            transfers: 0,
            clears: 0,
            hysteresis_retentions: 0,
            stale_revision_rejections: 0,
            hover_redraws: 0,
            hover_layout_rebuilds: 0,
            hit_duration_micros: [0; SASHIMI_HIT_DURATION_SAMPLE_CAPACITY],
            hit_duration_count: 0,
            next_hit_duration: 0,
            latest_pointer: None,
            latest_phase: None,
            latest_result: JunctionArcHitTestResult::default(),
            latest_hover_overlay_count: 0,
        }
    }
}

impl SashimiInteractionDiagnostics {
    fn record_latest_probe(
        &mut self,
        pointer: egui::Pos2,
        phase: NavigationPresentationPhase,
        result: JunctionArcHitTestResult,
    ) {
        self.latest_pointer = Some(pointer);
        self.latest_phase = Some(phase);
        self.latest_result = result;
        if result.hover.is_none() {
            self.latest_hover_overlay_count = 0;
        }
    }

    fn record_hit_test(
        &mut self,
        result: JunctionArcHitTestResult,
        previous: Option<JunctionArcHover>,
        current: Option<JunctionArcHover>,
        duration: Option<Duration>,
        hover_redraw: bool,
    ) {
        self.hit_tests = self.hit_tests.saturating_add(1);
        self.bounds_candidates = self
            .bounds_candidates
            .saturating_add(result.bounds_candidates as u64);
        self.curve_evaluations = self
            .curve_evaluations
            .saturating_add(result.curve_evaluations as u64);
        self.stale_revision_rejections = self
            .stale_revision_rejections
            .saturating_add(result.stale_revision_rejections as u64);
        self.hysteresis_retentions = self
            .hysteresis_retentions
            .saturating_add(u64::from(result.hysteresis_retained));
        match (previous, current) {
            (None, Some(_)) => self.acquisitions = self.acquisitions.saturating_add(1),
            (Some(previous), Some(current)) if previous.key != current.key => {
                self.transfers = self.transfers.saturating_add(1);
            }
            (Some(_), None) => self.clears = self.clears.saturating_add(1),
            (None, None) | (Some(_), Some(_)) => {}
        }
        self.hover_redraws = self.hover_redraws.saturating_add(u64::from(hover_redraw));
        if let Some(duration) = duration {
            self.hit_duration_micros[self.next_hit_duration] =
                u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
            self.next_hit_duration =
                (self.next_hit_duration + 1) % SASHIMI_HIT_DURATION_SAMPLE_CAPACITY;
            self.hit_duration_count = self
                .hit_duration_count
                .saturating_add(1)
                .min(SASHIMI_HIT_DURATION_SAMPLE_CAPACITY);
        }
    }

    fn duration_summary_micros(&self) -> (u64, u64, u64) {
        if self.hit_duration_count == 0 {
            return (0, 0, 0);
        }
        let mut samples = self.hit_duration_micros;
        let samples = &mut samples[..self.hit_duration_count];
        samples.sort_unstable();
        let median = samples[(samples.len() - 1) / 2];
        let p95 = samples[((samples.len() - 1) * 95) / 100];
        let maximum = samples[samples.len() - 1];
        (median, p95, maximum)
    }
}

fn clear_removed_alignment_panel_state(
    panel: &mut ViewPanelController,
    removed: TrackId,
    removed_was_primary: bool,
) {
    panel.selected_presentation_nodes.retain(
        |node| !matches!(node, PresentationNodeId::Track { track_id, .. } if *track_id == removed),
    );
    panel.presentation_selection_anchor = panel.presentation_selection_anchor.filter(
        |node| !matches!(node, PresentationNodeId::Track { track_id, .. } if *track_id == removed),
    );
    panel.read_panel_scrolls.remove(&removed);
    if let Some(cache) = panel.scroll_display_cache.as_mut() {
        cache
            .read_panels
            .retain(|read_panel| read_panel.track_id != removed);
    }
    if removed_was_primary {
        panel.vertical_scroll_points = 0.0;
        panel.vertical_content_origin_points = 0.0;
        panel.latent_vertical_scroll_fraction = None;
    }
    panel
        .track_frames
        .retain(|frame| frame.key != TrackFrameKey::Alignment(removed));
    panel
        .selected_alignment_tracks
        .retain(|candidate| *candidate != removed);
    panel
        .selected_read_tracks
        .retain(|candidate| *candidate != removed);
    if panel.read_selection_anchor == Some(removed) {
        panel.read_selection_anchor = panel.selected_read_tracks.last().copied();
    }
    if panel.alignment_selection_anchor == Some(removed) {
        panel.alignment_selection_anchor = panel.selected_alignment_tracks.last().copied();
    }
    let removed_owned_evidence = panel.selected_alignment_track == Some(removed)
        || panel
            .selected_alignment_hit
            .is_some_and(|hit| hit.track == removed);
    if removed_owned_evidence {
        panel.selected_alignment_track = None;
        panel.selected_pileup_position = None;
        panel.selected_modification_position = None;
        panel.selected_junction = None;
        panel.selected_junction_component = None;
        panel.selected_chain = None;
    }
    if panel
        .pending_read_selection
        .as_ref()
        .is_some_and(|pending| pending.track_id == removed)
    {
        panel.pending_read_selection = None;
    }
    if panel
        .pending_alignment_reveal
        .is_some_and(|(track_id, _)| track_id == removed)
    {
        panel.pending_alignment_reveal = None;
    }
    panel.hovered_alignment_hit = panel
        .hovered_alignment_hit
        .filter(|hit| hit.track != removed);
    panel.selected_alignment_hit = panel
        .selected_alignment_hit
        .filter(|hit| hit.track != removed);
    panel.hover_inspector_target = panel
        .hover_inspector_target
        .filter(|target| target.track_id() != removed);
    panel.hovered_junction_arc = panel
        .hovered_junction_arc
        .filter(|hover| hover.key.track_id != removed);
    if panel.selected_track == Some(TrackFrameKey::Alignment(removed)) {
        panel.selected_track = panel
            .selected_alignment_tracks
            .last()
            .copied()
            .or_else(|| panel.selected_read_tracks.last().copied())
            .map(TrackFrameKey::Alignment);
    }
}

fn clear_removed_auxiliary_panel_state(
    panel: &mut ViewPanelController,
    removed: &HashSet<TrackId>,
) {
    panel.selected_presentation_nodes.retain(|node| {
        !matches!(node, PresentationNodeId::Track { track_id, .. } if removed.contains(track_id))
    });
    panel.presentation_selection_anchor = panel.presentation_selection_anchor.filter(|node| {
        !matches!(node, PresentationNodeId::Track { track_id, .. } if removed.contains(track_id))
    });
    panel
        .track_snapshots
        .retain(|snapshot| !removed.contains(&snapshot.id));
    panel
        .track_snapshot_intervals
        .retain(|track_id, _| !removed.contains(track_id));
    panel
        .track_snapshot_generations
        .retain(|track_id, _| !removed.contains(track_id));
    panel.context_scene.remove_auxiliary(removed);
    panel
        .track_query_error_generations
        .retain(|track_id, _| !removed.contains(track_id));
    panel.track_frames.retain(
        |frame| !matches!(frame.key, TrackFrameKey::Auxiliary(id) if removed.contains(&id)),
    );
    panel.selected_feature = panel
        .selected_feature
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_variant = panel
        .selected_variant
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_gwas = panel
        .selected_gwas
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_quantitative = panel
        .selected_quantitative
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_copy_number = panel
        .selected_copy_number
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_mutation = panel
        .selected_mutation
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.selected_interaction = panel
        .selected_interaction
        .filter(|selection| !removed.contains(&selection.track_id));
    panel.hover_inspector_target = panel
        .hover_inspector_target
        .filter(|target| !removed.contains(&target.track_id()));
    if matches!(
        panel.selected_track,
        Some(TrackFrameKey::Auxiliary(id)) if removed.contains(&id)
    ) {
        panel.selected_track = None;
    }
    panel.track_settled_generation = None;
}

fn clear_removed_quantitative_dependencies(
    tracks: &mut [TrackConfig],
    removed: &HashSet<TrackId>,
) -> usize {
    let mut cleared = 0;
    for track in tracks {
        if track
            .quantitative
            .operand_track
            .is_some_and(|id| removed.contains(&id))
        {
            track.quantitative.operand_track = None;
            track.quantitative.arithmetic = QuantitativeArithmetic::None;
            cleared += 1;
        }
    }
    cleared
}

fn auxiliary_query_track_ids(tracks: &[TrackConfig]) -> Vec<TrackId> {
    // Query demand is source lifecycle state, not presentation state. Keeping
    // loaded auxiliary sources warm makes either pane eye instant to restore
    // and prevents a hidden arithmetic operand from being dropped.
    tracks.iter().map(|track| track.id).collect()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum VariantPredicateOperator {
    #[default]
    Exists,
    Equals,
    NotEquals,
    Contains,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
}

#[derive(Clone, Copy)]
struct AutomationAlignmentHandleTarget {
    panel_id: PanelId,
    track_id: TrackId,
    handle: AlignmentHandle,
}

/// Exact camera-and-layout destination for one native alignment publication. This deliberately
/// excludes scene content, styling, hover, and selection: those can require a newer publication
/// attempt without making pixels from the last successful attempt geometrically untruthful.
#[derive(Clone, Debug, PartialEq)]
struct AlignmentSceneTargetIdentity {
    workspace_layout_revision: u64,
    surface_size: [u32; 2],
    scale_factor: f64,
    panels: Vec<AlignmentPanelTargetIdentity>,
}

#[derive(Clone, Debug, PartialEq)]
struct AlignmentPanelTargetIdentity {
    panel_id: PanelId,
    viewport: Viewport,
    lanes: Vec<AlignmentLaneTargetIdentity>,
}

#[derive(Clone, Debug, PartialEq)]
struct AlignmentLaneTargetIdentity {
    track_id: TrackId,
    preparation_camera: AlignmentSceneCamera,
    read_camera: Option<AlignmentCamera>,
    derived_lanes: Vec<AlignmentDerivedLaneTargetIdentity>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct AlignmentDerivedLaneTargetIdentity {
    kind: AlignmentDerivedLaneKind,
    clip: CpuClipRect,
}

impl AlignmentSceneTargetIdentity {
    fn from_panel_frames(
        workspace_layout_revision: u64,
        surface_size: [u32; 2],
        scale_factor: f64,
        frames: &HashMap<PanelId, AlignmentPanelSceneFrame>,
    ) -> Self {
        let mut panels = frames
            .values()
            .map(|frame| {
                let mut lanes = frame
                    .lanes
                    .iter()
                    .map(|lane| AlignmentLaneTargetIdentity {
                        track_id: lane.track_id,
                        preparation_camera: lane.preparation_camera,
                        read_camera: lane.read_camera,
                        derived_lanes: lane
                            .derived_lanes
                            .iter()
                            .map(|derived| AlignmentDerivedLaneTargetIdentity {
                                kind: derived.kind(),
                                clip: derived.clip,
                            })
                            .collect(),
                    })
                    .collect::<Vec<_>>();
                lanes.sort_by_key(|lane| lane.track_id);
                AlignmentPanelTargetIdentity {
                    panel_id: frame.panel_id,
                    viewport: frame.viewport,
                    lanes,
                }
            })
            .collect::<Vec<_>>();
        panels.sort_by_key(|panel| panel.panel_id);
        Self {
            workspace_layout_revision,
            surface_size,
            scale_factor,
            panels,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AlignmentScenePublicationAttempt {
    target: AlignmentSceneTargetIdentity,
    target_revision: u64,
    sequence: u64,
    target_changed: bool,
}

/// Separates live camera/layout identity from attempts to publish content for that target. A
/// recoverable failure therefore cannot invalidate a still-exact prior frame merely because a
/// hover, selection, or same-target scene refresh tried to replace it.
#[derive(Clone, Debug, Default, PartialEq)]
struct AlignmentScenePublicationAuthority {
    /// Last target whose semantic/native epoch committed successfully. It continues to own
    /// rollback resources even while a newer desired target is being prepared.
    target: Option<AlignmentSceneTargetIdentity>,
    target_revision: u64,
    target_revision_clock: u64,
    /// Current live camera/layout target. Render, hit, live-region, and scroll exactness gate on
    /// this identity immediately; a failed changed-target attempt cannot present old pixels as
    /// though they described the new destination.
    desired_target: Option<AlignmentSceneTargetIdentity>,
    desired_target_revision: u64,
    attempt_sequence: u64,
}

impl AlignmentScenePublicationAuthority {
    fn begin_attempt(
        &mut self,
        target: &AlignmentSceneTargetIdentity,
    ) -> AlignmentScenePublicationAttempt {
        self.attempt_sequence = self
            .attempt_sequence
            .checked_add(1)
            .expect("alignment scene publication attempt space was exhausted");
        let target_changed = self.target.as_ref() != Some(target);
        let target_revision = if !target_changed {
            self.target_revision
        } else if self.desired_target.as_ref() == Some(target) {
            self.desired_target_revision
        } else {
            self.target_revision_clock
                .checked_add(1)
                .expect("alignment scene target revision space was exhausted")
        };
        self.target_revision_clock = self.target_revision_clock.max(target_revision);
        self.desired_target = Some(target.clone());
        self.desired_target_revision = target_revision;
        AlignmentScenePublicationAttempt {
            target: target.clone(),
            target_revision,
            sequence: self.attempt_sequence,
            target_changed,
        }
    }

    /// Transfers committed ownership only after semantic and native publication succeeded.
    /// Same-target failure therefore retains exact pixels/hits; changed-target failure leaves the
    /// old resources privately owned for rollback while desired-target gating keeps them off the
    /// live render and interaction paths.
    fn commit_attempt(&mut self, attempt: &AlignmentScenePublicationAttempt) -> bool {
        if attempt.sequence != self.attempt_sequence {
            return false;
        }
        if self.desired_target.as_ref() != Some(&attempt.target)
            || self.desired_target_revision != attempt.target_revision
        {
            return false;
        }
        self.target = Some(attempt.target.clone());
        self.target_revision = attempt.target_revision;
        true
    }

    const fn desired_target_revision(&self) -> u64 {
        self.desired_target_revision
    }

    fn desired_target_matches(&self, target: &AlignmentSceneTargetIdentity) -> bool {
        self.desired_target.as_ref() == Some(target)
    }

    /// Whether the committed row profile remains an exact semantic authority for one lane even
    /// though the complete pixel target changed. Row activity depends on the lane's genomic
    /// interval and atlas lineage, not its visible-row camera, clip, scale factor, or surface
    /// allocation. Atlas-lineage changes are reconciled separately when a semantic epoch commits.
    fn committed_row_target_matches_desired(&self, panel_id: PanelId, track_id: TrackId) -> bool {
        fn lane(
            target: &AlignmentSceneTargetIdentity,
            panel_id: PanelId,
            track_id: TrackId,
        ) -> Option<&AlignmentLaneTargetIdentity> {
            target
                .panels
                .iter()
                .find(|panel| panel.panel_id == panel_id)
                .and_then(|panel| panel.lanes.iter().find(|lane| lane.track_id == track_id))
        }
        let (Some(committed), Some(desired)) = (
            self.target
                .as_ref()
                .and_then(|target| lane(target, panel_id, track_id)),
            self.desired_target
                .as_ref()
                .and_then(|target| lane(target, panel_id, track_id)),
        ) else {
            return false;
        };
        committed.read_camera.is_some()
            && desired.read_camera.is_some()
            && committed.preparation_camera.interval() == desired.preparation_camera.interval()
    }

    const fn attempt_sequence(&self) -> u64 {
        self.attempt_sequence
    }

    const fn authorizes_target(&self, revision: u64) -> bool {
        revision != 0 && revision == self.desired_target_revision
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Exact read-lane authority published with the native frame. Hit testing consumes this record
/// rather than inferring visibility from a semantic snapshot that may have survived a failed or
/// superseded GPU replacement.
#[derive(Clone, Debug, PartialEq)]
struct AlignmentNativeReadAuthority {
    panel_id: PanelId,
    track_id: TrackId,
    target_revision: u64,
    source_request_token: AlignmentSceneRequestToken,
    desired_request_token: AlignmentSceneRequestToken,
    source_camera: AlignmentSceneCamera,
    scene_revision: rgv_alignment_scene::SceneRevision,
    /// Exact row blocks represented by the immutable native read pages committed with this
    /// authority. Camera-only epochs retain these pages even when their independently captured
    /// semantic lane has no snapshot, so scroll materialization must travel with the native
    /// authority rather than being inferred from that optional snapshot.
    materialized_row_ranges: Arc<[(usize, usize)]>,
    clip: CpuClipRect,
}

/// Source provenance committed beside one panel lane, including lanes whose exact pixels or
/// vertical activity are still pending. This is presentation authority, not worker staging state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AlignmentCommittedLaneAuthority {
    panel_id: PanelId,
    track_id: TrackId,
    target_revision: u64,
    source_request_token: AlignmentSceneRequestToken,
    desired_request_token: AlignmentSceneRequestToken,
    source_camera: AlignmentSceneCamera,
    individual_reads: AlignmentIndividualReadCapability,
    semantic_target_complete: bool,
    reference_ready: bool,
    vertical_residency: AlignmentVerticalResidency,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AlignmentGpuPreparedAuthority {
    read_pages: Arc<[AlignmentPageKey]>,
    summary_pages: Arc<[AlignmentSummaryGpuPageKey]>,
}

/// The only published native alignment presentation. Reads and every supported derived lane are
/// assigned together after one shared replacement bundle settles, so the render loop cannot
/// observe a mixture of camera epochs. A rolled-back older bundle may remain owned for the next
/// retry. It remains visible after a failed same-target attempt, but is stale-gated as soon as the
/// exact camera/layout target changes. Renderer-local sequences must match the successful attempt.
struct AlignmentGpuFrameBundle {
    target_revision: u64,
    publication_attempt_sequence: u64,
    /// Exact immutable prepared-page authority minted by the content replacement. Camera-only
    /// frames and redraw-driven prefetch clone this authority instead of rebuilding complete
    /// scene manifests on the UI thread.
    prepared_authority: AlignmentGpuPreparedAuthority,
    reads: Option<AlignmentGpuFrame>,
    summaries: Option<AlignmentSummaryGpuFrame>,
    lane_authorities: Vec<AlignmentCommittedLaneAuthority>,
    read_authorities: Vec<AlignmentNativeReadAuthority>,
}

/// The single presentation commit point for semantic panel captures and their native derivative.
/// `gpu_bundle` is `None` only synchronously while a replacement transaction has detached the old
/// resources; no render, display, or hit-test code runs in that interval.
struct PresentedAlignmentEpoch {
    panel_frames: HashMap<PanelId, AlignmentPanelSceneFrame>,
    gpu_bundle: Option<AlignmentGpuFrameBundle>,
}

impl PresentedAlignmentEpoch {
    fn new(
        panel_frames: HashMap<PanelId, AlignmentPanelSceneFrame>,
        gpu_bundle: AlignmentGpuFrameBundle,
    ) -> Self {
        Self {
            panel_frames,
            gpu_bundle: Some(gpu_bundle),
        }
    }
}

#[derive(Clone, Copy)]
struct PresentedAlignmentLane<'a> {
    target_revision: u64,
    lane: &'a rgv_alignment_scene::AlignmentPanelLaneFrame,
    source: &'a AlignmentCommittedLaneAuthority,
    read_authority: Option<&'a AlignmentNativeReadAuthority>,
}

fn alignment_gpu_sequences_match_attempt(
    publication_attempt_sequence: u64,
    read_sequences: Option<&[u64]>,
    summary_sequences: Option<&[u64]>,
) -> bool {
    read_sequences.is_none_or(|sequences| {
        sequences
            .iter()
            .all(|sequence| *sequence == publication_attempt_sequence)
    }) && summary_sequences.is_none_or(|sequences| {
        sequences
            .iter()
            .all(|sequence| *sequence == publication_attempt_sequence)
    })
}

fn alignment_gpu_bundle_is_current(
    bundle: &AlignmentGpuFrameBundle,
    authority: &AlignmentScenePublicationAuthority,
) -> bool {
    // Desired, rather than merely committed, target authority is intentional: an old rollback
    // epoch must never render or answer hits as if it described a newer camera/layout target.
    authority.authorizes_target(bundle.target_revision)
        && alignment_gpu_sequences_match_attempt(
            bundle.publication_attempt_sequence,
            bundle
                .reads
                .as_ref()
                .map(|frame| frame.camera_sequences.as_ref()),
            bundle
                .summaries
                .as_ref()
                .map(|frame| frame.camera_sequences.as_ref()),
        )
}

/// Speculative complete-scene pins are one unit because either renderer may need their shared
/// budget for the next foreground bundle. Partial acquisition is never published here.
struct AlignmentGpuResidencyBundle {
    authority: AlignmentGpuPreparedAuthority,
    _reads: Option<AlignmentGpuResidencyLease>,
    _summaries: Option<AlignmentSummaryGpuResidencyLease>,
}

struct AlignmentGpuPrefetchState {
    reads: bool,
    summaries: bool,
    read_cursor: Option<AlignmentGpuPrefetchCursor>,
    summary_cursor: Option<AlignmentSummaryGpuPrefetchCursor>,
    read_residency: Option<AlignmentGpuResidencyLease>,
    summary_residency: Option<AlignmentSummaryGpuResidencyLease>,
    read_retention_limited: bool,
    summary_retention_limited: bool,
    page_quantum: usize,
    summaries_next: bool,
}

impl Default for AlignmentGpuPrefetchState {
    fn default() -> Self {
        Self {
            reads: false,
            summaries: false,
            read_cursor: None,
            summary_cursor: None,
            read_residency: None,
            summary_residency: None,
            read_retention_limited: false,
            summary_retention_limited: false,
            page_quantum: 1,
            summaries_next: false,
        }
    }
}

/// A recoverable foreground GPU publication refusal. Keeping the original ledger or aggregate
/// replacement pressure typed lets the scheduler determine whether the exact obstruction still
/// exists without parsing a user-facing diagnostic or discarding semantic/GPU retirement credit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AlignmentGpuPublicationBlocker {
    Ledger(LedgerError),
    /// Aggregate replacement pressure carries a cause-specific physical-overlap model and the
    /// exact old-epoch retirement credit. Flattening this into `LedgerError::BudgetExceeded`
    /// would make the retry gate treat guaranteed retirement as continuing occupancy.
    AggregateGpu(GpuBudgetPressure),
    /// A shared-ledger policy edit raced a replacement plan. The mismatch itself proves that the
    /// refused plan is obsolete, so the next attempt must re-snapshot and re-plan exactly once.
    PolicyRevisionChanged {
        planned: u64,
        current: u64,
    },
}

/// Progress gate for one exact desired-target publication attempt. `Ready` is used only when the
/// refusal itself proves that the obstruction settled before it could be recorded (for example,
/// the reported replacement bundle is no longer active in the first post-error snapshot).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AlignmentGpuPublicationRetryGate {
    AwaitingLedgerProgress(LedgerProgressEpoch),
    ReadyAfterObservedProgress,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AlignmentGpuPublicationRetry {
    target_revision: u64,
    attempt_sequence: u64,
    blocker: AlignmentGpuPublicationBlocker,
    gate: AlignmentGpuPublicationRetryGate,
}

/// One deterministic cross-owner reclaim cycle for an exact foreground publication. Every source
/// engine gets at most one correlated eviction request. The cycle either creates enough exact
/// headroom or relinquishes cache ownership for one exact retry, otherwise it settles as an
/// interactive `BudgetLimited` result; it never polls or converts capacity pressure into source
/// failure.
#[derive(Clone, Debug)]
struct AlignmentCapacityReclaimCycle {
    request_id: u64,
    target_revision: u64,
    attempt_sequence: u64,
    blocker: AlignmentGpuPublicationBlocker,
    pressure: GpuBudgetPressure,
    target_charged: usize,
    pending_tracks: HashSet<TrackId>,
    released_bytes: usize,
    relinquished_cache_entries: usize,
}

impl AlignmentGpuPrefetchState {
    const fn pending(&self) -> bool {
        self.reads || self.summaries
    }

    fn reset(&mut self, reads: bool, summaries: bool) {
        *self = Self {
            reads,
            summaries,
            ..Self::default()
        };
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum AlignmentGpuSpeculationPhase {
    #[default]
    Eligible,
    Warming,
    Resident,
    DemandPaged,
    Suppressed,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct AlignmentGpuSpeculationGate {
    authority: Option<AlignmentGpuPreparedAuthority>,
    budget_bytes: usize,
    phase: AlignmentGpuSpeculationPhase,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct GenomeOverviewTrackCacheKey {
    track_id: TrackId,
    index_overview_identity: Option<usize>,
    summary_revision: Option<SummaryRevision>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct GenomeOverviewCacheKey {
    contig_name: String,
    contig_length: u64,
    tracks: Vec<GenomeOverviewTrackCacheKey>,
}

#[derive(Clone, Debug)]
struct CachedGenomeOverview {
    key: GenomeOverviewCacheKey,
    data: ui::GenomeOverviewData,
}

#[allow(clippy::struct_excessive_bools)]
struct Viewer {
    /// Session-level state and logic: the document, panels, tracks, the reference and track
    /// engines, undo history, notifications and settings. Headless; see `rgv-session`.
    session: rgv_session::Session<ViewPanelController>,
    application_instance_id: String,
    next_evidence_revision: u64,
    automation_alignment_handles: HashMap<String, AutomationAlignmentHandleTarget>,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    rectangle_renderer: RectangleRenderer,
    context_scene_gpu_renderer: ContextSceneGpuRenderer,
    context_scene_gpu_frame: ContextSceneGpuFrame,
    alignment_ledger_progress: LedgerProgressSubscription,
    /// The ledger every alignment GPU page, page table and frame slot is charged to. Under the
    /// strict memory policy it is `alignment_scene_ledger` itself. Under the bounded policy it
    /// is a private ledger holding only the GPU share of the cache budget, so GPU occupancy can
    /// neither refuse CPU scene work nor be relieved by it.
    alignment_gpu_ledger: AllocationLedger,
    alignment_gpu_ledger_progress: LedgerProgressSubscription,
    alignment_gpu_renderer: AlignmentGpuRenderer,
    alignment_summary_gpu_renderer: AlignmentSummaryGpuRenderer,
    alignment_gpu_last_prepare_stats: AlignmentGpuPrepareStats,
    alignment_summary_gpu_last_prepare_stats: AlignmentSummaryGpuPrepareStats,
    /// Rolling per-frame timings reported under `alignment_scene_diagnostics`.
    alignment_frame_timings: workspace::alignment_management::frame_timings::AlignmentFrameTimings,
    alignment_presented_epoch: Option<PresentedAlignmentEpoch>,
    alignment_gpu_residency_bundle: Option<AlignmentGpuResidencyBundle>,
    alignment_gpu_prefetch: AlignmentGpuPrefetchState,
    alignment_gpu_publication_retry: Option<AlignmentGpuPublicationRetry>,
    /// Most recent typed aggregate GPU admission pressure. Retained after recovery or
    /// `BudgetLimited` settlement so diagnostics do not depend on parsing status text.
    alignment_last_gpu_budget_pressure: Option<GpuBudgetPressure>,
    /// Set while the presented read frame leaves visible pages out for lack of GPU budget.
    alignment_gpu_partial_top_up:
        Option<workspace::alignment_management::gpu_publication::AlignmentGpuPartialTopUp>,
    /// True only inside a top-up attempt, where a camera-only capture must not settle for the
    /// pages already known to be deferred.
    alignment_gpu_top_up_in_progress: bool,
    alignment_capacity_reclaim: Option<AlignmentCapacityReclaimCycle>,
    alignment_capacity_reclaim_clock: u64,
    /// The alignment target last settled as limited by the GPU budget, and when. The same
    /// target is not put through reclaim again straight away: see
    /// `alignment_gpu_budget_limit_is_settled`.
    alignment_gpu_budget_limited: Option<(u64, std::time::Instant)>,
    alignment_gpu_speculation_gate: AlignmentGpuSpeculationGate,
    alignment_panel_scene_stores: HashMap<PanelId, AlignmentPanelSceneStore>,
    alignment_scene_publication_authority: AlignmentScenePublicationAuthority,
    /// Scene-frame preparation and gesture dispatches owed to the next frame by input handling.
    alignment_frame_work: workspace::alignment_management::frame_work::AlignmentFrameWork,
    egui_context: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    /// Lays out read-level text from the presented alignment bundle after the egui pass, into
    /// its own atlas texture in `egui_renderer`.
    presented_text_painter: ui::presented_text::PresentedTextPainter,
    /// Read-stack hover: the hovered event or read, its highlight fade and tooltip delay.
    read_hover: ui::read_hover::ReadHoverAnimator,
    /// The hovered variant marker or genotype cell, animated like a hovered read. Updated while
    /// painting, from the pointer the frame is drawn for.
    variant_hover:
        std::cell::RefCell<ui::read_hover::HoverAnimator<rgv_session::selection::VariantSelection>>,
    /// The hovered coverage column, animated like a hovered read, and where each lit column
    /// was last drawn.
    coverage_hover: std::cell::RefCell<
        ui::read_hover::HoverAnimator<ui::frame::coverage_hover::CoverageHoverTarget>,
    >,
    coverage_hover_rects:
        std::cell::RefCell<Vec<(ui::frame::coverage_hover::CoverageHoverTarget, egui::Rect)>>,
    /// The hovered record of any other annotation lane (a feature, a GWAS point, a
    /// quantitative bar, a copy-number segment, a mutation, an interaction), animated like a
    /// hovered read.
    annotation_hover: std::cell::RefCell<
        ui::read_hover::HoverAnimator<ui::frame::annotation_hover::AnnotationHoverTarget>,
    >,
    /// Where each highlighted annotation target was last drawn, so one fading out keeps its
    /// place.
    annotation_hover_outlines: std::cell::RefCell<
        Vec<(
            ui::frame::annotation_hover::AnnotationHoverTarget,
            ui::frame::annotation_hover::TargetOutlines,
        )>,
    >,
    /// A pointer position set through automation, in window points: every frame is drawn as
    /// if the pointer rested there, so hover can be exercised and captured without the mouse.
    automation_pointer: Option<egui::Pos2>,
    /// Whether automation holds the primary button down at that position, and whether the
    /// press has been given to the interface yet.
    automation_pointer_down: bool,
    automation_pointer_pressed: bool,
    /// Where each highlighted variant target was last drawn, so one fading out keeps its place.
    variant_hover_rects:
        std::cell::RefCell<Vec<(rgv_session::selection::VariantSelection, egui::Rect)>>,
    /// The hovered target's tooltip lines and its read's record, built once per target.
    read_hover_tooltip: std::cell::RefCell<ui::read_hover::ReadHoverTooltipCache>,
    /// The hover is held in place: the window was covered or lost focus while the pointer
    /// rested over it, so egui no longer reports a pointer. Released by the next pointer move.
    read_hover_held: bool,
    /// Where the tooltip was last placed from, in points: the anchor a held tooltip stays at.
    read_hover_anchor: std::cell::Cell<Option<egui::Pos2>>,
    /// Annotation status line of the hovered junction's tooltip, keyed by that junction.
    sashimi_hover_annotation: Option<((TrackId, u64, u64), Option<String>)>,
    /// Resolved Sashimi presentation of each captured `(panel, track)` lane.
    sashimi_presentations: std::collections::HashMap<
        (PanelId, TrackId),
        crate::workspace::alignment_management::sashimi_presentation::SashimiLanePresentation,
    >,
    workspace_layout: WorkspaceLayoutSnapshot,
    genomic_canvas_layer_id: Option<egui::LayerId>,
    pane_divider_rect: Option<egui::Rect>,
    composite_display_list: DisplayList,
    /// Canonical workspace annotation row heights, keyed by presentation
    /// identity. Every locus uses this table before its display is clipped.
    shared_annotation_frame_heights: BTreeMap<PresentationNodeId, f32>,
    /// Persistent coverage-tile cache shared by every alignment source. `None` until first
    /// used, while the setting disables it, or when no cache directory can be created.
    alignment_coverage_sidecar: Option<Arc<rgv_hts::CoverageSidecarCache>>,
    alignment_depth_pyramid_gpu_renderer: rgv_render::AlignmentDepthPyramidGpuRenderer,
    /// This frame's coverage-pyramid draws, captured after the pane layout is final.
    alignment_depth_pyramid_gpu_frame: Option<rgv_render::AlignmentDepthPyramidGpuFrame>,
    /// Pyramid pages the GPU ledger refused in the last prepared frame, per `(panel, track)`
    /// lane (only lanes with a refusal); a lane with a refusal is presented as pending, not
    /// complete, while every other lane keeps its own mode.
    alignment_depth_pyramid_pages_refused: BTreeMap<(PanelId, TrackId), usize>,
    automation_auxiliary_open_state: HashMap<TrackId, AutomationAuxiliaryOpenState>,
    reference_remote_io_stats: Option<RemoteIoStats>,
    landmark_resource_root: Option<PathBuf>,
    /// Where `landmark_resource_root` was found (command line, environment, setting, ...).
    landmark_resource_source: Option<rgv_core::LandmarkRootSource>,
    landmark_catalogue: Option<GenomeLandmarkCatalogue>,
    landmark_catalogue_error: Option<String>,
    landmark_resolution: Option<rgv_core::AssemblyResolution>,
    landmark_search_index: Option<LandmarkSearchIndex>,
    announced_status: String,
    reference_reverse_complement: bool,
    reference_show_soft_masking: bool,
    reference_translation_frames: Vec<ReferenceTranslationFrame>,
    reference_genetic_code: GeneticCode,
    metadata_filter_column: usize,
    metadata_filter_value: Option<String>,
    metadata_selected_tracks: BTreeSet<TrackId>,
    metadata_bulk_height: f32,
    metadata_remove_armed: bool,
    review_status_filter: Option<ReviewStatus>,
    style_tag_editor: String,
    read_name_editor: String,
    variant_sample_search: String,
    variant_settings_sample_search: String,
    variant_predicate_scope: VariantFieldScope,
    variant_predicate_key: String,
    variant_predicate_operator: VariantPredicateOperator,
    variant_predicate_value: String,
    variant_predicate_missing: VariantMissingValueRule,
    modification_code_cache: Option<CachedModificationCodes>,
    export_tasks: Vec<ExportTask>,
    pending_native_window_capture: Option<NativeWindowCaptureTask>,
    session_save_tasks: Vec<SessionSaveTask>,
    session_load_tasks: Vec<SessionLoadTask>,
    workspace_list_import_tasks: Vec<WorkspaceListImportTask>,
    /// Colour, display and arrangement choices made from a read's context menu are applied to
    /// every alignment track, not only the one clicked.
    alignment_actions_apply_to_all: bool,
    /// Tracks whose header has already been looked at for a matching preset.
    alignment_preset_suggested: std::collections::HashSet<TrackId>,
    /// Started with `--synthetic-workload`: with nothing open, the built-in synthetic reads
    /// are shown instead of the "Open a genome" screen.
    synthetic_workload: bool,
    /// Reads marked alongside the selected one, by name, per alignment track.
    marked_reads: app::marked_reads::MarkedReads,
    /// The stretch of a Downsampled strip clicked for its details, which Properties shows
    /// while nothing else is selected.
    sampling_inspection: Option<ui::frame::sampling_marks::SamplingInspection>,
    /// Coverage and junction counts for the genes splicing comparisons show.
    splice_counts: splicing::counts::SpliceCountsLoader,
    splice_annotations: splicing::annotations::AnnotationLoader,
    /// Why each annotation track that could not be opened could not, for its lane to say.
    track_open_failures: std::collections::BTreeMap<rgv_core::TrackId, String>,
    /// What the tab each comparison was opened from hid, for the tabs of tracks opened from
    /// the comparison.
    splicing_origin_visibility: HashMap<rgv_session::tabs::TabId, rgv_core::PresentationVisibility>,
    /// Work waiting for a view to hold every read; see [`workspace::every_read`].
    every_read: workspace::every_read::EveryReadRequests,
    index_build_tasks: Vec<crate::app::tasks::IndexBuildTask>,
    genome_tasks: Vec<crate::workspace::genomes::GenomeTask>,
    /// The most recent landmark install request; older completions are stale.
    landmark_install_ticket: u64,
    hosted_genomes: crate::workspace::genomes::HostedGenomes,
    /// Ephemeral selection ordering; never written to sessions or diagnostics.
    promoted_read: Option<(TrackId, u64)>,
    display_dirty: bool,
    display_upload_pending_metrics: bool,
    pending_resolution_query_refresh: Option<Instant>,
    automation_properties_resize_active: bool,
    properties_resize_gesture_active: bool,
    workspace_layout_recomputations: u64,
    resize_query_refreshes: u64,
    dragging: bool,
    drag_origin_interval: Option<GenomicInterval>,
    cursor: PhysicalPosition<f64>,
    last_cursor: Option<PhysicalPosition<f64>>,
    press_cursor: Option<PhysicalPosition<f64>>,
    smoothed_frame_ms: f64,
    next_egui_repaint: Option<Instant>,
    modifiers: ModifiersState,
    pending_command: Option<UiCommand>,
    open_panel: Option<UiPanel>,
    remote_source_editor: RemoteSourceEditor,
    /// **File > Connect to server…** (ADR 0010). Drawn from `&Viewer`, so behind a cell.
    server_browser: std::cell::RefCell<ui::server_browser::ServerBrowser>,
    /// **Find read…** and its background search.
    find_read: std::cell::RefCell<ui::find_read::FindReadWindow>,
    /// The panels before **View chimeric alignments in split screen**, for **Back to previous
    /// view**.
    panels_before_split: Option<inspection::chimeric_split::PanelsBeforeSplit>,
    /// **Show supplementary alignments diagram…**.
    supplementary_diagram:
        std::cell::RefCell<ui::supplementary_diagram::SupplementaryDiagramWindow>,
    diagnostics_open: bool,
    diagnostics: Diagnostics,
    manual_diagnostic_trace_autostart_pending: bool,
    genome_overview_cache: BTreeMap<PanelId, CachedGenomeOverview>,
    genome_overview_recomputations: u64,
    sashimi_interaction_diagnostics: SashimiInteractionDiagnostics,
    command_search: String,
    annotation_search_generation: u64,
    annotation_navigation_generation: u64,
    annotation_search_results: TrackSearchResults,
    pending_annotation_navigation: Option<String>,
    /// Why the last name submitted from the locus box went nowhere, shown beside the box.
    locus_search_note: Option<workspace::navigation_controller::LocusSearchNote>,
    /// Files of an IGV-style command line still to open, each with the name it was given.
    launch_files: Vec<(std::path::PathBuf, Option<String>)>,
    /// Where an IGV script's `snapshot` lines write, once `snapshotDirectory` has said.
    igv_snapshot_directory: Option<std::path::PathBuf>,
    /// The region whose bar was clicked: Delete removes it.
    selected_region: Option<u64>,
    /// The names IGV scripts gave their overlays, for `separate <name>`.
    igv_overlay_names: std::collections::HashMap<String, u32>,
    /// The gene lists window: what is selected, the page last opened, the entry editor.
    gene_lists_ui: ui::gene_lists::GeneListsUi,
    /// Sample sorts asked for during a frame, applied once it has committed.
    deferred_sample_sorts: Vec<workspace::region_tools::DeferredSampleSort>,
    /// The region-drawing mode, when it is on.
    region_draw: Option<workspace::region_tools::RegionDraw>,
    /// Regions to add to the workspace's list at the next frame's commit.
    regions_to_add: Vec<workspace::region_tools::RegionToAdd>,
    /// A region whose sequence is copied once the panel that went to it holds its bases.
    pending_region_copy: Option<rgv_core::RegionOfInterest>,
    /// A locus box entry whose names are being resolved through the annotation.
    pending_locus_names: Option<workspace::locus_names::PendingLocusNames>,
    /// A mutation that was navigated to, waiting for its reference to load.
    pending_mutation_check: Option<workspace::locus_names::PendingMutationCheck>,
    /// Derived strings of the read shown in the inspector, reused across frames.
    read_inspector_derived: std::cell::RefCell<crate::inspection::read::ReadInspectorDerivedCache>,
    /// Complete tags of selected reads from a server, fetched on demand (ADR 0010).
    served_details: std::cell::RefCell<crate::inspection::served_details::ServedDetails>,
    /// The modification codes each presented read panel's legend lists; see
    /// [`ui::modification_legend`].
    modification_legend_codes:
        std::cell::RefCell<crate::ui::modification_legend::ModificationLegendCodes>,
    /// Window-shell policy state: unsaved-changes gate, notification window, newer-writer guard.
    shell: app::shell_state::ShellState,
    /// Health of the GPU device this viewer currently owns; shared with the wgpu callbacks.
    gpu_device_health: Arc<rgv_render::GpuDeviceHealth>,
    gpu_recovery: app::viewer_runtime::GpuRecoveryState,
    next_autosave: Instant,
    recovery_candidates: Vec<PathBuf>,
    recovery_open: bool,
    automation: Option<AutomationRunner>,
    control_service: Option<ControlService>,
    /// IGV's port protocol, when `--igv-port` asked for it.
    igv_port: Option<igv_port::IgvPortService>,
    /// Present while local control is enabled.
    control_source_policy: Option<app::tasks::ControlSourcePolicy>,
    automation_exit_requested: bool,
    exit_confirmation_open: bool,
    user_exit_requested: bool,
    /// Independent ceiling for non-alignment contextual lane geometry. Alignment resources are
    /// admitted exclusively through `alignment_scene_ledger`.
    context_lane_gpu_budget_bytes: usize,
    /// The experimental track tile pipeline: its engine, renderer and per-lane state. Empty
    /// and untouched while `settings.track_pipeline` is `Legacy`.
    track_tiles: workspace::track_tiles::TrackTilePipelineState,
    /// Whether the panel's track selection was last made on the track headers (not by picking
    /// something drawn in a track): only then does Delete remove the selected tracks.
    tracks_selected_from_headers: bool,
    /// The end of the selected interaction that is selected, when one is.
    interaction_end: Option<(
        rgv_session::selection::InteractionSelection,
        ui::frame::annotation_parts::InteractionEnd,
    )>,
    /// The part of the selected feature that is selected, when one is.
    feature_part: Option<app::feature_export::SelectedFeaturePart>,
    locus_editor: String,
    resizing_annotation_track: Option<(TrackFrameKey, f32)>,
    resizing_read_track: Option<(TrackId, f32)>,
    resizing_read_pane: Option<f32>,
    /// Set while a change to one linked track is being carried to the others, so that carrying
    /// it does not itself ask to be carried.
    linking_tracks: bool,
    /// The one alignment track shown while the others are put aside, if any. Not saved, and
    /// not a change to which tracks are hidden: leaving it brings back exactly what was there.
    focused_alignment_track: Option<rgv_core::TrackId>,
    /// Heights the annotation lanes are held to for the pass being built, when the annotation
    /// pane is too short for them all: each shrinks in proportion towards its minimum so that
    /// every lane stays in view. Empty when they fit.
    annotation_squish: Vec<(ui::TrackFrameKey, f32)>,
    /// The least the annotation lanes can be squished to. The divider between the panes stops
    /// here, so the read pane cannot be drawn over an annotation lane.
    annotation_minimum_content_height: f32,
    active_stack_scrollbar_gesture: Option<(PanelId, ui::TrackPane)>,
    horizontal_overview_drag: Option<HorizontalOverviewDrag>,
    /// Where across its panel, in points, the base a ruler drag took hold of now stands.
    ruler_drag_anchor: Option<f64>,
    vertical_overview_drag: Option<VerticalOverviewDrag>,
    overview_capture: Option<OverviewCapture>,
    captured_motion: (f64, f64),
    captured_motion_distance: f64,
    suppress_horizontal_overview_click: bool,
    alignment_context_menu: Option<AlignmentContextMenuState>,
    /// The right-click menu of a gene-model feature, while open.
    feature_context_menu: Option<inspection::gene_transcripts::FeatureContextMenuState>,
    /// The right-click menu of a variant site or genotype cell, while open.
    variant_context_menu: Option<inspection::variant_context::VariantContextMenuState>,
}

impl Viewer {}

#[cfg(test)]
mod tests;
