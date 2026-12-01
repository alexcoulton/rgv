//! The server side of `rgv-serve` (ADR 0010): answers protocol requests from files on this
//! machine, using the same `rgv-hts` code RGV uses for local files.
//!
//! [`serve`] reads frames from `input` until it closes and writes answers to `output`. Requests
//! run on a small worker pool; operations on one open file run one at a time (its source sits
//! behind a mutex), operations on different files in parallel. `Cancel` frames set the flag the
//! running operation's cancellation probe reads, and `Credit` frames let a positioned stream send
//! further items.

mod files;
mod receipts;

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

use rgv_core::TrackId;
use rgv_engine::{TrackOpenCache, TrackReader, TrackSpec, open_local_track_reader};
use rgv_hts::{
    AlignmentOpenOptions, AlignmentSource as _, FastaReference,
    PositionedAlignmentStreamCheckpoint, ProductionAlignmentSource, RemoteCancellation,
};
use rgv_hts::{ReadSearchError, ReadSearchEvent, ReadSearchSource};
use rgv_remote_protocol::{
    CompressedLink, Frame, FrameKind, PROTOCOL_VERSION,
    message::{
        AlignmentOpened, AlignmentQueryResult, BeginStream, Credit, ErrorKind, FindReads, Handle,
        Hello, OpenAlignment, ReceiptToken, Request, Response, SearchItem, ServerStats, StreamItem,
        TrackAnswer, TrackOpened, TrackSnapshot, Welcome, WireError, decode, encode,
    },
    read_frame, write_frame_uncompressed,
};

use crate::receipts::ReceiptStore;

/// Most files one connection may hold open.
const MAXIMUM_HANDLES: usize = 256;

/// How the server identifies itself and how much work it does at once.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// RGV version; the client must run exactly the same one.
    pub rgv_version: String,
    pub build: String,
    pub threads: usize,
}

impl ServerConfig {
    /// The default worker count: the machine's cores, at most four, to stay polite on a shared
    /// login node.
    #[must_use]
    pub fn default_threads() -> usize {
        thread::available_parallelism().map_or(1, |cores| cores.get().min(4))
    }
}

enum OpenFile {
    Alignment(Box<AlignmentFile>),
    Reference(Mutex<FastaReference>),
    Track(Mutex<Box<dyn TrackReader>>),
}

/// An open BAM or CRAM. Reads use `source`; coverage uses readers of its own, opened as
/// needed and kept for reuse, so a long coverage computation never holds up reads and a coarse
/// tile can be computed on several threads at once.
struct AlignmentFile {
    source: Mutex<ProductionAlignmentSource>,
    path: std::path::PathBuf,
    options: AlignmentOpenOptions,
    coverage_readers: Mutex<Vec<ProductionAlignmentSource>>,
}

impl AlignmentFile {
    fn coverage_reader(&self) -> Result<ProductionAlignmentSource, WireError> {
        if let Some(reader) = lock(&self.coverage_readers).pop() {
            return Ok(reader);
        }
        ProductionAlignmentSource::open(&self.path, &self.options)
            .map_err(|error| WireError::from(&error))
    }

    fn return_coverage_reader(&self, reader: ProductionAlignmentSource) {
        lock(&self.coverage_readers).push(reader);
    }
}

/// Tiles at least this wide are computed as their children, in parallel (4 Mb tiles, one level
/// below the 16 Mb level, take minutes on one thread for a deep whole-genome file).
const PARALLEL_COVERAGE_TILE_BASES: u64 = 1_000_000;

/// What a running request can be told while it works.
struct InFlight {
    cancelled: AtomicBool,
    /// Items and bytes a stream may still send.
    credit: Mutex<Credit>,
    credit_changed: Condvar,
}

impl InFlight {
    fn new(credit: Credit) -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            credit: Mutex::new(credit),
            credit_changed: Condvar::new(),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let _credit = lock(&self.credit);
        self.credit_changed.notify_all();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn grant(&self, more: Credit) {
        let mut credit = lock(&self.credit);
        credit.items = credit.items.saturating_add(more.items);
        credit.bytes = credit.bytes.saturating_add(more.bytes);
        self.credit_changed.notify_all();
    }

    /// Waits until at least one item may be sent; false when the request was cancelled first.
    fn wait_for_credit(&self) -> bool {
        let mut credit = lock(&self.credit);
        while !self.is_cancelled() && (credit.items == 0 || credit.bytes == 0) {
            credit = self
                .credit_changed
                .wait(credit)
                .unwrap_or_else(PoisonError::into_inner);
        }
        !self.is_cancelled()
    }

    fn spend(&self, bytes: usize) {
        let mut credit = lock(&self.credit);
        credit.items = credit.items.saturating_sub(1);
        credit.bytes = credit.bytes.saturating_sub(bytes as u64);
    }
}

struct Connection {
    config: ServerConfig,
    output: mpsc::Sender<Frame>,
    files: Mutex<HashMap<u64, Arc<OpenFile>>>,
    next_handle: AtomicU64,
    in_flight: Mutex<HashMap<u64, Arc<InFlight>>>,
    cancelled: Arc<Mutex<Cancelled>>,
    receipts: Mutex<ReceiptStore>,
    /// Multi-channel archives (TDF) already open, shared by the tracks showing their channels.
    track_cache: Mutex<TrackOpenCache>,
    greeted: AtomicBool,
    requests: AtomicU64,
    payload_bytes: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The complete record of the read `query` names, among those overlapping its interval: by its
/// position in the file when given, else by name, flags and start.
fn find_record(
    source: &mut ProductionAlignmentSource,
    query: &rgv_remote_protocol::message::AlignmentRecordQuery,
    keep_going: &RemoteCancellation,
) -> Result<Option<rgv_model::AlignmentRecord>, WireError> {
    let options = rgv_model::QueryOptions {
        detail: rgv_model::QueryDetail::Full,
        max_records: std::num::NonZeroUsize::new(1_000_000).expect("nonzero"),
        include_secondary: true,
        include_supplementary: true,
        ..rgv_model::QueryOptions::default()
    };
    let result = source
        .query_with_cancellation(query.interval, options, keep_going)
        .map_err(|error| WireError::from(&error))?;
    let batch = &result.batch;
    let matches = |index: usize| match (query.position, batch.source_position(index)) {
        (Some(wanted), Some(found)) => wanted == found,
        _ => {
            batch.read_name(index) == Some(query.read_name.as_slice())
                && batch.flags(index).map(rgv_model::AlignmentFlags::bits) == Some(query.flags)
                && batch.start(index) == Some(query.start)
        }
    };
    (0..batch.len())
        .find(|&index| matches(index))
        .map(|index| batch.materialize_record(index))
        .transpose()
        .map_err(|error| WireError::new(ErrorKind::Other, error.to_string()))
}

/// Serves one connection: reads frames from `input` until it closes, answers on `output`.
///
/// # Errors
/// A malformed frame or an I/O error on `input`. Errors writing `output` end the connection
/// quietly, since nobody is left to answer.
pub fn serve(
    input: impl Read,
    output: impl Write + Send + 'static,
    config: ServerConfig,
) -> io::Result<()> {
    let (sender, receiver) = mpsc::channel::<Frame>();
    let cancelled = Arc::new(Mutex::new(Cancelled::default()));
    let writer_cancelled = Arc::clone(&cancelled);
    let writer = thread::Builder::new()
        .name("rgv-serve-writer".into())
        .spawn(move || write_frames(output, &receiver, &writer_cancelled))?;
    let (jobs, job_receiver) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let job_receiver = Arc::new(Mutex::new(job_receiver));
    let workers = (0..config.threads.max(1))
        .map(|index| {
            let job_receiver = Arc::clone(&job_receiver);
            thread::Builder::new()
                .name(format!("rgv-serve-worker-{index}"))
                .spawn(move || {
                    loop {
                        let job = lock(&job_receiver).recv();
                        match job {
                            Ok(job) => job(),
                            Err(_) => break,
                        }
                    }
                })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let connection = Arc::new(Connection {
        config,
        output: sender,
        files: Mutex::new(HashMap::new()),
        next_handle: AtomicU64::new(1),
        in_flight: Mutex::new(HashMap::new()),
        cancelled,
        receipts: Mutex::new(ReceiptStore::default()),
        track_cache: Mutex::new(TrackOpenCache::default()),
        greeted: AtomicBool::new(false),
        requests: AtomicU64::new(0),
        payload_bytes: AtomicU64::new(0),
    });
    let result =
        CompressedLink::reader(input).and_then(|input| read_requests(input, &connection, &jobs));
    // The client is gone: stop whatever is still running, then let the workers drain.
    for in_flight in lock(&connection.in_flight).values() {
        in_flight.cancel();
    }
    drop(jobs);
    for worker in workers {
        let _ = worker.join();
    }
    drop(connection);
    let _ = writer.join();
    result
}

/// Requests the client has cancelled. Their frames still queued for sending are dropped, so a
/// cancelled stream's read-ahead never delays what the client asked for next (a zoom-in waited
/// behind up to 16 MB of reads it no longer wanted). An id is forgotten when its final frame
/// is dropped; the set is also bounded, for ids cancelled after their answer had gone.
#[derive(Default)]
struct Cancelled {
    ids: std::collections::HashSet<u64>,
}

const MAXIMUM_REMEMBERED_CANCELLATIONS: usize = 4096;

impl Cancelled {
    fn insert(&mut self, id: u64) {
        if self.ids.len() >= MAXIMUM_REMEMBERED_CANCELLATIONS {
            self.ids.clear();
        }
        self.ids.insert(id);
    }

    /// Whether `frame` belongs to a cancelled request and should not be sent.
    fn drops(&mut self, frame: &Frame) -> bool {
        if !self.ids.contains(&frame.request_id) {
            return false;
        }
        if frame.is_final {
            self.ids.remove(&frame.request_id);
        }
        true
    }
}

fn write_frames(output: impl Write, frames: &mpsc::Receiver<Frame>, cancelled: &Mutex<Cancelled>) {
    // One compressed stream for the whole connection (`CompressedLink`), so each frame is
    // compressed with the context of those before it.
    let Ok(output) = CompressedLink::writer(output) else {
        return;
    };
    let mut output = io::BufWriter::new(output);
    let write = |output: &mut io::BufWriter<_>, frame: &Frame| {
        lock(cancelled).drops(frame) || write_frame_uncompressed(output, frame).is_ok()
    };
    while let Ok(frame) = frames.recv() {
        if !write(&mut output, &frame) {
            return;
        }
        // Flush once the queue is momentarily empty, so bursts go out together.
        while let Ok(frame) = frames.try_recv() {
            if !write(&mut output, &frame) {
                return;
            }
        }
        if output.flush().is_err() {
            return;
        }
    }
}

fn read_requests(
    mut input: impl Read,
    connection: &Arc<Connection>,
    jobs: &mpsc::Sender<Box<dyn FnOnce() + Send>>,
) -> io::Result<()> {
    loop {
        let frame = match read_frame(&mut input) {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(()),
            Err(error) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    error.to_string(),
                ));
            }
        };
        match frame.kind {
            FrameKind::Request => {
                let request = match decode::<Request>(&frame.payload) {
                    Ok(request) => request,
                    Err(error) => {
                        connection.send_error(
                            frame.request_id,
                            WireError::new(ErrorKind::BadRequest, error.to_string()),
                        );
                        continue;
                    }
                };
                connection.requests.fetch_add(1, Ordering::Relaxed);
                if let Request::Hello(hello) = &request {
                    connection.greet(frame.request_id, hello);
                    continue;
                }
                if !connection.greeted.load(Ordering::Relaxed) {
                    connection.send_error(
                        frame.request_id,
                        WireError::new(ErrorKind::BadRequest, "the first request must be Hello"),
                    );
                    continue;
                }
                let credit = match &request {
                    Request::BeginStream(begin) => begin.credit,
                    _ => Credit { items: 0, bytes: 0 },
                };
                let in_flight = Arc::new(InFlight::new(credit));
                lock(&connection.in_flight).insert(frame.request_id, Arc::clone(&in_flight));
                let connection = Arc::clone(connection);
                let id = frame.request_id;
                if jobs
                    .send(Box::new(move || {
                        connection.handle(id, request, &in_flight);
                        lock(&connection.in_flight).remove(&id);
                    }))
                    .is_err()
                {
                    return Ok(());
                }
            }
            FrameKind::Cancel => {
                lock(&connection.cancelled).insert(frame.request_id);
                if let Some(in_flight) = lock(&connection.in_flight).get(&frame.request_id) {
                    in_flight.cancel();
                }
            }
            FrameKind::Credit => {
                if let Ok(credit) = decode::<Credit>(&frame.payload)
                    && let Some(in_flight) = lock(&connection.in_flight).get(&frame.request_id)
                {
                    in_flight.grant(credit);
                }
            }
            FrameKind::Response | FrameKind::StreamItem | FrameKind::Error => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the client sent a frame only a server sends",
                ));
            }
        }
    }
}

impl Connection {
    fn send(&self, frame: Frame) {
        self.payload_bytes
            .fetch_add(frame.payload.len() as u64, Ordering::Relaxed);
        // A closed channel means the connection is ending; nothing to tell anyone.
        let _ = self.output.send(frame);
    }

    fn send_response(&self, id: u64, response: &Response) {
        match encode(response) {
            Ok(payload) => self.send(Frame::new(FrameKind::Response, id, payload)),
            Err(error) => self.send_error(id, WireError::new(ErrorKind::Other, error.to_string())),
        }
    }

    #[allow(clippy::needless_pass_by_value)] // Every caller has just built the error.
    fn send_error(&self, id: u64, error: WireError) {
        let payload = encode(&error).unwrap_or_default();
        self.send(Frame::new(FrameKind::Error, id, payload));
    }

    /// Sends one stream item; returns its encoded size, or `None` when it could not be encoded
    /// (an error was sent instead and the stream is over).
    fn send_stream_item(&self, id: u64, item: &StreamItem, is_final: bool) -> Option<usize> {
        match encode(item) {
            Ok(payload) => {
                let size = payload.len();
                let mut frame = Frame::new(FrameKind::StreamItem, id, payload);
                frame.is_final = is_final;
                self.send(frame);
                Some(size)
            }
            Err(error) => {
                self.send_error(id, WireError::new(ErrorKind::Other, error.to_string()));
                None
            }
        }
    }

    fn greet(&self, id: u64, hello: &Hello) {
        if hello.protocol != PROTOCOL_VERSION || hello.rgv_version != self.config.rgv_version {
            self.send_error(
                id,
                WireError::new(
                    ErrorKind::VersionMismatch,
                    format!(
                        "this server runs RGV {} (protocol {}), the client RGV {} (protocol {}); \
                         install rgv-serve {} on the server",
                        self.config.rgv_version,
                        PROTOCOL_VERSION,
                        hello.rgv_version,
                        hello.protocol,
                        hello.rgv_version
                    ),
                ),
            );
            return;
        }
        self.greeted.store(true, Ordering::Relaxed);
        self.send_response(
            id,
            &Response::Welcome(Welcome {
                protocol: PROTOCOL_VERSION,
                rgv_version: self.config.rgv_version.clone(),
                build: self.config.build.clone(),
                hostname: files::hostname(),
                cores: thread::available_parallelism()
                    .map_or(1, |cores| u32::try_from(cores.get()).unwrap_or(u32::MAX)),
                threads: u32::try_from(self.config.threads).unwrap_or(u32::MAX),
            }),
        );
    }

    fn handle(&self, id: u64, request: Request, in_flight: &Arc<InFlight>) {
        if let Request::BeginStream(begin) = request {
            self.stream(id, begin, in_flight);
            return;
        }
        if let Request::FindReads(find) = request {
            self.find_reads(id, &find, in_flight);
            return;
        }
        match self.answer(request, in_flight) {
            Ok(response) => self.send_response(id, &response),
            Err(error) => self.send_error(id, error),
        }
    }

    /// Searches a file for reads by name on this server's threads, streaming hits as they are
    /// found and progress at most four times a second.
    fn find_reads(&self, id: u64, find: &FindReads, in_flight: &Arc<InFlight>) {
        let source = (|| -> Result<ReadSearchSource, WireError> {
            Ok(ReadSearchSource {
                path: files::local_path(&find.path)?,
                index_path: find
                    .index_path
                    .as_ref()
                    .map(files::local_path)
                    .transpose()?,
                reference_path: find
                    .reference_path
                    .as_ref()
                    .map(files::local_path)
                    .transpose()?,
            })
        })();
        let source = match source {
            Ok(source) => source,
            Err(error) => {
                self.send_error(id, error);
                return;
            }
        };
        let send = |item: &SearchItem, is_final: bool| match encode(item) {
            Ok(payload) => {
                let mut frame = Frame::new(FrameKind::StreamItem, id, payload);
                frame.is_final = is_final;
                self.send(frame);
            }
            Err(error) => self.send_error(id, WireError::new(ErrorKind::Other, error.to_string())),
        };
        let last_progress = Mutex::new(std::time::Instant::now());
        let result = rgv_hts::search_reads(
            &source,
            &find.search,
            self.config.threads,
            &|| !in_flight.is_cancelled(),
            &|event| match event {
                ReadSearchEvent::Hit(hit) => send(&SearchItem::Hit(hit), false),
                ReadSearchEvent::Progress(progress) => {
                    let mut last = lock(&last_progress);
                    if last.elapsed() >= std::time::Duration::from_millis(250)
                        || progress.done == progress.total
                    {
                        *last = std::time::Instant::now();
                        send(&SearchItem::Progress(progress), false);
                    }
                }
            },
        );
        match result {
            Ok(end) => send(&SearchItem::Done(end), true),
            Err(error) => {
                let kind = match &error {
                    ReadSearchError::UnknownContig(_) => ErrorKind::NotFound,
                    ReadSearchError::Open { message, .. }
                        if message.contains("ermission denied") =>
                    {
                        ErrorKind::PermissionDenied
                    }
                    _ => ErrorKind::Other,
                };
                self.send_error(id, WireError::new(kind, error.to_string()));
            }
        }
    }

    fn file(&self, handle: Handle) -> Result<Arc<OpenFile>, WireError> {
        lock(&self.files)
            .get(&handle.0)
            .cloned()
            .ok_or_else(|| WireError::new(ErrorKind::UnknownHandle, "no such open file"))
    }

    fn alignment<R>(
        &self,
        handle: Handle,
        work: impl FnOnce(&mut ProductionAlignmentSource) -> Result<R, WireError>,
    ) -> Result<R, WireError> {
        match &*self.file(handle)? {
            OpenFile::Alignment(file) => work(&mut lock(&file.source)),
            OpenFile::Reference(_) | OpenFile::Track(_) => Err(WireError::new(
                ErrorKind::BadRequest,
                "the handle does not name an alignment",
            )),
        }
    }

    /// Coverage tiles, on readers separate from the reads. A coarse tile is computed as its
    /// children (one level finer) split across the server's threads, then merged with
    /// [`rgv_hts::CoverageTile::from_children`], which is exact. The merged production's record
    /// counters are the children's sums (a read crossing a child boundary is counted in each);
    /// nothing but diagnostics reads them.
    fn coverage(
        &self,
        handle: Handle,
        request: &rgv_hts::CoverageTileRequest,
        keep_going: &RemoteCancellation,
    ) -> Result<Response, WireError> {
        let file = self.file(handle)?;
        let OpenFile::Alignment(file) = &*file else {
            return Err(WireError::new(
                ErrorKind::BadRequest,
                "the handle does not name an alignment",
            ));
        };
        let compute = |request: &rgv_hts::CoverageTileRequest| {
            let mut reader = file.coverage_reader()?;
            let outcome = reader
                .coverage_tiles(request, None, keep_going)
                .map_err(|error| WireError::from(&error));
            file.return_coverage_reader(reader);
            outcome
        };
        let parameters = request.parameters;
        let wide = parameters
            .tile_bases(request.level)
            .is_some_and(|bases| bases >= PARALLEL_COVERAGE_TILE_BASES);
        let threads = self.config.threads.max(1);
        if threads == 1 || request.level == 0 || !wide {
            return compute(request).map(Response::CoverageTiles);
        }
        let Some(contig_length) = lock(&file.source)
            .reference_dictionary()
            .get(request.contig)
            .map(|contig| contig.length())
        else {
            return compute(request).map(Response::CoverageTiles);
        };
        // Go down enough levels that there is a child for every thread (each level has
        // `level_factor` times as many tiles), but not below 64 kb tiles.
        let factor = u64::from(parameters.level_factor());
        let parents = request.tiles.end.saturating_sub(request.tiles.start).max(1);
        let mut depth = 1_u8;
        while depth < request.level
            && parents.saturating_mul(factor.saturating_pow(u32::from(depth))) < threads as u64
            && parameters
                .tile_bases(request.level - depth - 1)
                .is_some_and(|bases| bases >= 65_536)
        {
            depth += 1;
        }
        let child_level = request.level - depth;
        let scale = factor.saturating_pow(u32::from(depth));
        // The last parent's descendants may run past the contig's end; those are not tiles.
        let valid = parameters.tile_range(child_level, 0, contig_length, contig_length);
        let children = request.tiles.start.saturating_mul(scale).max(valid.start)
            ..request.tiles.end.saturating_mul(scale).min(valid.end);
        if children.is_empty() {
            return compute(request).map(Response::CoverageTiles);
        }
        let count = children.end - children.start;
        let per_job = count.div_ceil(threads as u64).max(1);
        let jobs = (0..count.div_ceil(per_job))
            .map(|job| rgv_hts::CoverageTileRequest {
                level: child_level,
                tiles: children.start + job * per_job
                    ..(children.start + (job + 1) * per_job).min(children.end),
                ..request.clone()
            })
            .collect::<Vec<_>>();
        let outcomes = thread::scope(|scope| {
            let running = jobs
                .iter()
                .map(|job| scope.spawn(|| compute(job)))
                .collect::<Vec<_>>();
            running
                .into_iter()
                .map(|running| {
                    running.join().unwrap_or_else(|_| {
                        Err(WireError::new(ErrorKind::Other, "a coverage thread failed"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })?;
        let mut productions = Vec::with_capacity(outcomes.len());
        for outcome in outcomes {
            match outcome {
                rgv_hts::CoverageTileOutcome::Complete(production) => productions.push(production),
                rgv_hts::CoverageTileOutcome::Cancelled => {
                    return Ok(Response::CoverageTiles(
                        rgv_hts::CoverageTileOutcome::Cancelled,
                    ));
                }
            }
        }
        // Children that counted overlapping mates differently (one overflowed its count-once
        // window) cannot be merged into one honest tile: compute the parent directly.
        let consistent = productions.windows(2).all(|pair| {
            pair[0].overlap_collapse_complete == pair[1].overlap_collapse_complete
                && pair[0].mate_overlap_not_collapsed == pair[1].mate_overlap_not_collapsed
        });
        if !consistent {
            return compute(request).map(Response::CoverageTiles);
        }
        // Merge one level at a time up to the requested level.
        let mut level_tiles = productions
            .iter()
            .flat_map(|production| production.tiles.iter().cloned())
            .collect::<Vec<_>>();
        for level in child_level + 1..=request.level {
            let scale = factor.saturating_pow(u32::from(request.level - level));
            let mut merged = Vec::new();
            for index in
                request.tiles.start.saturating_mul(scale)..request.tiles.end.saturating_mul(scale)
            {
                let id = rgv_hts::CoverageTileId {
                    contig: request.contig,
                    level,
                    index,
                };
                if parameters.tile_bin_count(id, contig_length).is_none() {
                    continue;
                }
                let children = level_tiles.iter().collect::<Vec<_>>();
                match rgv_hts::CoverageTile::from_children(id, parameters, contig_length, &children)
                {
                    Ok(tile) => merged.push(tile),
                    Err(_) => return compute(request).map(Response::CoverageTiles),
                }
            }
            level_tiles = merged;
        }
        let tiles = level_tiles;
        let first = &productions[0];
        let mut merged = rgv_hts::CoverageTileProduction {
            tiles,
            records_seen: 0,
            records_eligible: 0,
            collapsed_mate_bases: 0,
            overlap_collapse_complete: first.overlap_collapse_complete,
            mate_overlap_not_collapsed: first.mate_overlap_not_collapsed,
            telemetry: first.telemetry,
        };
        for production in &productions {
            merged.records_seen += production.records_seen;
            merged.records_eligible += production.records_eligible;
            merged.collapsed_mate_bases += production.collapsed_mate_bases;
            merged.telemetry.bins = merged.telemetry.bins.max(production.telemetry.bins);
            merged.telemetry.peak_pending_boundaries = merged
                .telemetry
                .peak_pending_boundaries
                .max(production.telemetry.peak_pending_boundaries);
            merged.telemetry.peak_pending_mates = merged
                .telemetry
                .peak_pending_mates
                .max(production.telemetry.peak_pending_mates);
            merged.telemetry.peak_scratch_segments = merged
                .telemetry
                .peak_scratch_segments
                .max(production.telemetry.peak_scratch_segments);
        }
        Ok(Response::CoverageTiles(
            rgv_hts::CoverageTileOutcome::Complete(merged),
        ))
    }

    /// Runs `work` on the track `handle` names, with `keep_going` as its cancellation probe,
    /// and returns its result with the track's diagnostics after it.
    fn track<T>(
        &self,
        handle: Handle,
        keep_going: &RemoteCancellation,
        work: impl FnOnce(&mut dyn TrackReader) -> Result<T, String>,
    ) -> Result<TrackAnswer<T>, WireError> {
        match &*self.file(handle)? {
            OpenFile::Track(reader) => {
                let mut reader = lock(reader);
                reader.set_cancellation(Some(Arc::clone(keep_going)));
                let value = work(reader.as_mut());
                reader.set_cancellation(None);
                let value = value.map_err(|error| WireError::new(ErrorKind::Other, error))?;
                Ok(TrackAnswer {
                    value,
                    diagnostics: reader.diagnostics(),
                })
            }
            OpenFile::Alignment(_) | OpenFile::Reference(_) => Err(WireError::new(
                ErrorKind::BadRequest,
                "the handle does not name a track",
            )),
        }
    }

    fn insert(&self, file: OpenFile) -> Result<Handle, WireError> {
        let mut files = lock(&self.files);
        if files.len() >= MAXIMUM_HANDLES {
            return Err(WireError::new(
                ErrorKind::Limit,
                format!("at most {MAXIMUM_HANDLES} files can be open at once"),
            ));
        }
        let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
        files.insert(handle, Arc::new(file));
        Ok(Handle(handle))
    }

    fn answer(&self, request: Request, in_flight: &Arc<InFlight>) -> Result<Response, WireError> {
        let keep_going: RemoteCancellation = {
            let in_flight = Arc::clone(in_flight);
            Arc::new(move || !in_flight.is_cancelled())
        };
        match request {
            Request::Hello(_) | Request::BeginStream(_) | Request::FindReads(_) => {
                unreachable!("answered before dispatch")
            }
            Request::Ping => Ok(Response::Pong),
            Request::ServerStats => Ok(Response::ServerStats(ServerStats {
                open_handles: lock(&self.files).len() as u64,
                requests: self.requests.load(Ordering::Relaxed),
                payload_bytes: self.payload_bytes.load(Ordering::Relaxed),
                wire_bytes: 0,
            })),
            Request::Close(handle) => {
                lock(&self.files).remove(&handle.0);
                Ok(Response::Closed)
            }
            Request::Home => files::home().map(Response::Home),
            Request::ListDirectory(path) => files::list_directory(&path).map(Response::Directory),
            Request::Stat(path) => files::stat(&path).map(Response::Entry),
            Request::OpenAlignment(open) => self.open_alignment(&open),
            Request::AlignmentQuery {
                handle,
                interval,
                options,
            } => self.alignment(handle, |source| {
                let query = source
                    .query_with_cancellation(interval, options, &keep_going)
                    .map_err(|error| WireError::from(&error))?;
                Ok(Response::AlignmentQuery(Box::new(AlignmentQueryResult {
                    interval: query.interval,
                    batch: query.batch,
                    pileup: query.pileup,
                    junctions: query.junctions,
                    pairs: query.pairs,
                    reference: query.reference,
                    stats: query.stats,
                })))
            }),
            Request::AlignmentRecord(query) => self.alignment(query.handle, |source| {
                find_record(source, &query, &keep_going)
                    .map(|record| Response::AlignmentRecord(record.map(Box::new)))
            }),
            Request::CoverageTiles { handle, request } => {
                self.coverage(handle, &request, &keep_going)
            }
            Request::OpenReference(path) => {
                // A served 2bit always reports its soft-masking: reading the mask tables is a
                // local read here, and whether masked bases are drawn is the viewer's choice,
                // made at layout. A FASTA returns its bases as stored either way.
                let reference = FastaReference::open_with_options(
                    files::local_path(&path)?,
                    &rgv_hts::FastaOpenOptions {
                        two_bit_soft_masking: true,
                        ..rgv_hts::FastaOpenOptions::default()
                    },
                )
                .map_err(|error| WireError::from(&error))?;
                let dictionary = reference.reference_dictionary().clone();
                let handle = self.insert(OpenFile::Reference(Mutex::new(reference)))?;
                Ok(Response::ReferenceOpened { handle, dictionary })
            }
            Request::ReferenceSlice { handle, interval } => match &*self.file(handle)? {
                OpenFile::Reference(reference) => lock(reference)
                    .fetch_slice(interval)
                    .map(Response::ReferenceSlice)
                    .map_err(|error| WireError::from(&error)),
                OpenFile::Alignment(_) | OpenFile::Track(_) => Err(WireError::new(
                    ErrorKind::BadRequest,
                    "the handle does not name a reference",
                )),
            },
            Request::OpenTrack(open) => self.open_track(&open),
            Request::TrackQuery {
                handle,
                contig,
                start,
                end,
                options,
            } => self
                .track(handle, &keep_going, |reader| {
                    reader.query(&contig, start, end, &options)
                })
                .map(|answer| {
                    Response::TrackSnapshot(Box::new(TrackAnswer {
                        value: TrackSnapshot::from(answer.value),
                        diagnostics: answer.diagnostics,
                    }))
                }),
            Request::TrackAdjacentFeature {
                handle,
                contig,
                position,
                forward,
            } => self
                .track(handle, &keep_going, |reader| {
                    reader.adjacent_feature(&contig, position, forward)
                })
                .map(Response::TrackFeature),
            Request::TrackSearch { handle, query } => self
                .track(handle, &keep_going, |reader| reader.search(&query))
                .map(Response::TrackSearch),
        }
    }

    fn open_track(
        &self,
        open: &rgv_remote_protocol::message::OpenTrack,
    ) -> Result<Response, WireError> {
        let path = files::local_path(&open.path)?;
        if files::is_url(&path) {
            return Err(WireError::new(
                ErrorKind::BadRequest,
                "rgv-serve opens files on its own machine, not URLs",
            ));
        }
        let specification = TrackSpec {
            id: TrackId::new(1),
            name: String::new(),
            path: path.clone(),
            kind: open.kind,
            index_url: None,
        };
        let reader = open_local_track_reader(&specification, &mut lock(&self.track_cache))
            .map_err(|error| {
                let kind = if path.exists() {
                    ErrorKind::Other
                } else {
                    ErrorKind::NotFound
                };
                WireError::new(kind, format!("{}: {error}", path.display()))
            })?;
        let channels = reader.channels();
        let diagnostics = reader.diagnostics();
        let handle = self.insert(OpenFile::Track(Mutex::new(reader)))?;
        Ok(Response::TrackOpened(TrackOpened {
            handle,
            channels,
            diagnostics,
        }))
    }

    fn open_alignment(&self, open: &OpenAlignment) -> Result<Response, WireError> {
        let path = files::local_path(&open.path)?;
        let options = AlignmentOpenOptions {
            index_path: open
                .index_path
                .as_ref()
                .map(files::local_path)
                .transpose()?,
            reference_path: open
                .reference_path
                .as_ref()
                .map(files::local_path)
                .transpose()?,
            local_bam_backend: open.backend.unwrap_or_default(),
            // As on the desktop: a small BAM with no index is decoded whole, under the same
            // size cap, rather than refused. A larger one fails with the `samtools index` hint.
            allow_unindexed_bam_in_memory: true,
            ..AlignmentOpenOptions::default()
        };
        if files::is_url(&path) {
            return Err(WireError::new(
                ErrorKind::BadRequest,
                "rgv-serve opens files on its own machine, not URLs",
            ));
        }
        let source = ProductionAlignmentSource::open(&path, &options)
            .map_err(|error| WireError::from(&error))?;
        let opened = AlignmentOpened {
            handle: Handle(0),
            header: source.header_metadata().as_ref().clone(),
            dictionary: source.reference_dictionary().clone(),
            index_overview: source.index_overview().cloned(),
            normalization_mapped_records: source.normalization_mapped_records(),
            stamp: source.source_stamp(),
            is_cram: source.is_cram(),
        };
        let handle = self.insert(OpenFile::Alignment(Box::new(AlignmentFile {
            source: Mutex::new(source),
            path,
            options,
            coverage_readers: Mutex::new(Vec::new()),
        })))?;
        Ok(Response::AlignmentOpened(Box::new(AlignmentOpened {
            handle,
            ..opened
        })))
    }

    /// Runs a positioned stream, sending items as far ahead as the client's credit allows. The
    /// source is locked per checkpoint, not for the whole stream, so other requests on the same
    /// file interleave with it exactly as calls on a local source would.
    fn stream(&self, id: u64, begin: BeginStream, in_flight: &Arc<InFlight>) {
        let keep_going = {
            let in_flight = Arc::clone(in_flight);
            move || !in_flight.is_cancelled()
        };
        let started = self.alignment(begin.handle, |source| {
            let (skip, unknown) = lock(&self.receipts).resolve(&begin.skip);
            let skipped = source
                .begin_positioned_stream_resuming(
                    begin.interval,
                    begin.admission_interval,
                    begin.options,
                    skip,
                )
                .map_err(|error| WireError::from(&error))?;
            Ok(StreamItem::Started { skipped, unknown })
        });
        match started {
            Ok(item) => {
                if self.send_stream_item(id, &item, false).is_none() {
                    return;
                }
            }
            Err(error) => return self.send_error(id, error),
        }
        loop {
            if !in_flight.wait_for_credit() {
                let _ = self.alignment(begin.handle, |source| {
                    source.cancel_positioned_stream();
                    Ok(())
                });
                return self.send_error(id, WireError::new(ErrorKind::Cancelled, "cancelled"));
            }
            let next = self.alignment(begin.handle, |source| {
                let checkpoint = source
                    .next_positioned_stream_checkpoint(&keep_going)
                    .map_err(|error| WireError::from(&error))?;
                let receipt = match &checkpoint {
                    PositionedAlignmentStreamCheckpoint::Block(_) => source
                        .take_positioned_chunk_receipt()
                        .map(|receipt| lock(&self.receipts).insert(receipt)),
                    _ => None,
                };
                Ok((checkpoint, receipt))
            });
            let (item, is_final) = match next {
                Ok((PositionedAlignmentStreamCheckpoint::Block(block), receipt)) => (
                    StreamItem::Block {
                        block,
                        receipt: receipt.map(|(id, facts)| ReceiptToken { id, facts }),
                    },
                    false,
                ),
                Ok((PositionedAlignmentStreamCheckpoint::Complete(completion), _)) => {
                    (StreamItem::Complete(completion), true)
                }
                Ok((PositionedAlignmentStreamCheckpoint::Cancelled(completion), _)) => {
                    (StreamItem::Cancelled(completion), true)
                }
                Err(error) => return self.send_error(id, error),
            };
            let Some(size) = self.send_stream_item(id, &item, is_final) else {
                return;
            };
            if is_final {
                return;
            }
            in_flight.spend(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_remote_protocol::read_frame;

    /// Writes `frames` through the connection writer with `cancelled_ids` already cancelled, and
    /// returns the request ids of the frames that reached the wire.
    fn written(frames: Vec<Frame>, cancelled_ids: &[u64]) -> Vec<(u64, bool)> {
        let cancelled = Mutex::new(Cancelled::default());
        for id in cancelled_ids {
            lock(&cancelled).insert(*id);
        }
        let (sender, receiver) = mpsc::channel();
        for frame in frames {
            sender.send(frame).unwrap();
        }
        drop(sender);
        let mut wire = Vec::new();
        write_frames(&mut wire, &receiver, &cancelled);
        let mut reader = CompressedLink::reader(wire.as_slice()).unwrap();
        let mut seen = Vec::new();
        while let Ok(Some(frame)) = read_frame(&mut reader) {
            seen.push((frame.request_id, frame.is_final));
        }
        seen
    }

    fn item(id: u64, is_final: bool) -> Frame {
        let mut frame = Frame::new(FrameKind::StreamItem, id, vec![0; 64]);
        frame.is_final = is_final;
        frame
    }

    #[test]
    fn queued_frames_of_a_cancelled_request_are_not_sent() {
        let frames = vec![
            item(1, false),
            item(2, false),
            item(1, false),
            item(2, false),
            item(1, true),
            item(2, true),
        ];
        assert_eq!(
            written(frames, &[1]),
            vec![(2, false), (2, false), (2, true)]
        );
    }

    #[test]
    fn a_cancelled_request_is_forgotten_after_its_final_frame() {
        let mut cancelled = Cancelled::default();
        cancelled.insert(7);
        assert!(cancelled.drops(&item(7, false)));
        assert!(cancelled.drops(&item(7, true)));
        assert!(cancelled.ids.is_empty());
        assert!(!cancelled.drops(&item(8, true)));
    }
}
