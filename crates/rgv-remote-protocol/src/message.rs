//! Messages carried in frame payloads, encoded with postcard (ADR 0010, "Messages").
//!
//! Client and server must run the same RGV version, which the handshake checks, so these types
//! follow the code rather than a frozen schema: there are no compatibility rules beyond "the
//! versions match".

use rgv_core::{GenomicInterval, ReferenceDictionary};
use rgv_engine::{
    TrackQueryOptions, TrackSearchMatches, TrackSearchQuery, TrackSnapshotData,
    TrackSourceDiagnostics, TrackSpecKind,
};
use rgv_hts::FeatureRecord;
use rgv_hts::{
    AlignmentBackendPreference, AlignmentIndexOverview, CoverageTileOutcome, CoverageTileRequest,
    PositionedAlignmentBlock, PositionedAlignmentStreamCompletion, ReadSearch, ReadSearchEnd,
    ReadSearchHit, ReadSearchProgress, ServedReceiptFacts,
};
use rgv_model::{
    AlignmentBatch, AlignmentHeaderMetadata, AlignmentRecord, AlignmentSourcePosition,
    AlignmentSourceStamp, JunctionSummary, PairSummary, PileupSummary, QueryOptions, QueryStats,
    ReferenceSlice,
};
use rgv_model::{
    CopyNumberQuery, GwasQuery, InteractionQuery, MutationQuery, QuantitativeQuery, VariantQuery,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A server-side open file: an alignment, a reference or (phase 3) a track.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct Handle(pub u64);

/// A path on the server, as raw bytes: Linux paths need not be UTF-8, and the client never
/// interprets them as local paths.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct ServerPath(#[serde(with = "serde_bytes")] pub Vec<u8>);

impl ServerPath {
    /// The path for display; invalid UTF-8 is replaced.
    #[must_use]
    pub fn display(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl From<&str> for ServerPath {
    fn from(path: &str) -> Self {
        Self(path.as_bytes().to_vec())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub rgv_version: String,
    /// Build identity (commit or "unknown"), shown in diagnostics.
    pub build: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    pub rgv_version: String,
    pub build: String,
    pub hostname: String,
    /// Cores the server machine reports.
    pub cores: u32,
    /// Worker threads this server will use.
    pub threads: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OpenAlignment {
    pub path: ServerPath,
    pub index_path: Option<ServerPath>,
    pub reference_path: Option<ServerPath>,
    pub backend: Option<AlignmentBackendPreference>,
}

/// Everything the client keeps from an opened alignment, so the source's accessors answer
/// without a round trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlignmentOpened {
    pub handle: Handle,
    pub header: AlignmentHeaderMetadata,
    pub dictionary: ReferenceDictionary,
    pub index_overview: Option<AlignmentIndexOverview>,
    pub normalization_mapped_records: Option<u64>,
    pub stamp: Option<AlignmentSourceStamp>,
    pub is_cram: bool,
}

/// Which read [`Request::AlignmentRecord`] asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlignmentRecordQuery {
    pub handle: Handle,
    /// An interval the read overlaps (its own start is enough).
    pub interval: GenomicInterval,
    pub position: Option<AlignmentSourcePosition>,
    #[serde(with = "serde_bytes")]
    pub read_name: Vec<u8>,
    pub flags: u16,
    pub start: u64,
}

/// An `AlignmentQuery` without its header, which the client attaches from
/// [`AlignmentOpened::header`]: it is identical on every query and can be large.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlignmentQueryResult {
    pub interval: GenomicInterval,
    pub batch: AlignmentBatch,
    pub pileup: PileupSummary,
    pub junctions: JunctionSummary,
    pub pairs: PairSummary,
    pub reference: Option<ReferenceSlice>,
    pub stats: QueryStats,
}

/// A positioned-chunk receipt the server keeps (ADR 0010, "Receipts and reconnection"): its id
/// in the server's store plus the facts the client needs to answer `can_resume` itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReceiptToken {
    pub id: u64,
    pub facts: ServedReceiptFacts,
}

/// How much more a stream may send before the client grants more.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    pub items: u32,
    pub bytes: u64,
}

impl Credit {
    /// Initial grant of a stream: 2 MiB, in at most 256 items. The window must hold a round
    /// trip of items or the stream stalls once per window (with 8 items, a 50 kb stream took
    /// four round trips instead of one). It must also stay small, because a stream cancelled
    /// by a zoom-in may already have filled it: 16 MiB meant about five seconds of unwanted
    /// reads on a 3 MB/s link before the new view's reads arrived.
    pub const INITIAL: Self = Self {
        items: 256,
        bytes: 2 * 1024 * 1024,
    };
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BeginStream {
    pub handle: Handle,
    pub interval: GenomicInterval,
    pub admission_interval: GenomicInterval,
    pub options: QueryOptions,
    pub skip: Vec<u64>,
    pub credit: Credit,
}

/// A search for reads by name in a BAM or CRAM on the server, answered by a stream of
/// [`SearchItem`]s. Only hits and progress cross the network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FindReads {
    pub path: ServerPath,
    pub index_path: Option<ServerPath>,
    pub reference_path: Option<ServerPath>,
    pub search: ReadSearch,
}

/// One item of a [`Request::FindReads`] answer. `Done` comes last, in a final frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SearchItem {
    Hit(ReadSearchHit),
    Progress(ReadSearchProgress),
    Done(ReadSearchEnd),
}

/// An annotation track to open on the server (phase 3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenTrack {
    pub path: ServerPath,
    pub kind: TrackSpecKind,
}

/// What the client keeps from an opened track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackOpened {
    pub handle: Handle,
    /// Every channel of a multi-channel archive (TDF) and the one this track shows.
    pub channels: Option<(Vec<String>, usize)>,
    pub diagnostics: Option<TrackSourceDiagnostics>,
}

/// A track query's result with the source's diagnostics after it: what a source reports about
/// skipped input can change with every query, and the client answers `diagnostics()` from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackAnswer<T> {
    pub value: T,
    pub diagnostics: Option<TrackSourceDiagnostics>,
}

/// [`TrackSnapshotData`] owned: the engine shares query results behind `Arc`s, which the wire
/// carries by value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TrackSnapshot {
    Features(Vec<FeatureRecord>),
    Variants(VariantQuery),
    Quantitative(QuantitativeQuery),
    CopyNumber(CopyNumberQuery),
    Mutations(MutationQuery),
    Interactions(InteractionQuery),
    Gwas(GwasQuery),
}

impl From<TrackSnapshotData> for TrackSnapshot {
    fn from(data: TrackSnapshotData) -> Self {
        match data {
            TrackSnapshotData::Features(features) => Self::Features(features),
            TrackSnapshotData::Variants(query) => Self::Variants(Arc::unwrap_or_clone(query)),
            TrackSnapshotData::Quantitative(query) => {
                Self::Quantitative(Arc::unwrap_or_clone(query))
            }
            TrackSnapshotData::CopyNumber(query) => Self::CopyNumber(Arc::unwrap_or_clone(query)),
            TrackSnapshotData::Mutations(query) => Self::Mutations(Arc::unwrap_or_clone(query)),
            TrackSnapshotData::Interactions(query) => {
                Self::Interactions(Arc::unwrap_or_clone(query))
            }
            TrackSnapshotData::Gwas(query) => Self::Gwas(Arc::unwrap_or_clone(query)),
        }
    }
}

impl From<TrackSnapshot> for TrackSnapshotData {
    fn from(snapshot: TrackSnapshot) -> Self {
        match snapshot {
            TrackSnapshot::Features(features) => Self::Features(features),
            TrackSnapshot::Variants(query) => Self::Variants(Arc::new(query)),
            TrackSnapshot::Quantitative(query) => Self::Quantitative(Arc::new(query)),
            TrackSnapshot::CopyNumber(query) => Self::CopyNumber(Arc::new(query)),
            TrackSnapshot::Mutations(query) => Self::Mutations(Arc::new(query)),
            TrackSnapshot::Interactions(query) => Self::Interactions(Arc::new(query)),
            TrackSnapshot::Gwas(query) => Self::Gwas(Arc::new(query)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EntryKind {
    File,
    Directory,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DirectoryEntry {
    pub name: ServerPath,
    pub kind: EntryKind,
    pub size: u64,
    /// Seconds since the Unix epoch, when known.
    pub modified: Option<i64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ServerStats {
    pub open_handles: u64,
    pub requests: u64,
    pub payload_bytes: u64,
    pub wire_bytes: u64,
}

/// Client to server; the frame's request id names the answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Hello(Hello),
    Ping,
    ServerStats,
    Close(Handle),
    Home,
    ListDirectory(ServerPath),
    Stat(ServerPath),
    OpenAlignment(OpenAlignment),
    AlignmentQuery {
        handle: Handle,
        interval: GenomicInterval,
        options: QueryOptions,
    },
    CoverageTiles {
        handle: Handle,
        request: CoverageTileRequest,
    },
    /// One read's complete record, with every tag: what the inspector shows for a read whose
    /// scene copy is lean. The read is found among those overlapping `interval` by its exact
    /// position in the file or, when that is unknown, by name, flags and start.
    AlignmentRecord(AlignmentRecordQuery),
    /// Answered by a stream of [`StreamItem`]s.
    BeginStream(BeginStream),
    OpenReference(ServerPath),
    ReferenceSlice {
        handle: Handle,
        interval: GenomicInterval,
    },
    OpenTrack(OpenTrack),
    TrackQuery {
        handle: Handle,
        contig: String,
        start: u64,
        end: u64,
        options: Box<TrackQueryOptions>,
    },
    TrackAdjacentFeature {
        handle: Handle,
        contig: String,
        position: u64,
        forward: bool,
    },
    TrackSearch {
        handle: Handle,
        query: TrackSearchQuery,
    },
    /// Answered by a stream of [`SearchItem`]s.
    FindReads(FindReads),
}

/// The single answer to a request that is not a stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Welcome(Welcome),
    Pong,
    ServerStats(ServerStats),
    Closed,
    Home(ServerPath),
    Directory(Vec<DirectoryEntry>),
    Entry(DirectoryEntry),
    AlignmentOpened(Box<AlignmentOpened>),
    AlignmentQuery(Box<AlignmentQueryResult>),
    AlignmentRecord(Option<Box<AlignmentRecord>>),
    CoverageTiles(CoverageTileOutcome),
    ReferenceOpened {
        handle: Handle,
        dictionary: ReferenceDictionary,
    },
    ReferenceSlice(ReferenceSlice),
    TrackOpened(TrackOpened),
    TrackSnapshot(Box<TrackAnswer<TrackSnapshot>>),
    TrackFeature(TrackAnswer<Option<FeatureRecord>>),
    TrackSearch(TrackAnswer<Option<TrackSearchMatches>>),
}

/// One item of a [`Request::BeginStream`] answer. `Started` comes first; `Complete` or
/// `Cancelled` comes last, in a final frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StreamItem {
    Started {
        /// Chunks skipped because the client holds them.
        skipped: usize,
        /// Tokens the server no longer recognises; those chunks are treated as not held.
        unknown: Vec<u64>,
    },
    Block {
        block: PositionedAlignmentBlock,
        receipt: Option<ReceiptToken>,
    },
    Complete(PositionedAlignmentStreamCompletion),
    Cancelled(PositionedAlignmentStreamCompletion),
}

/// Why a request failed. The client maps these back to the error types its callers match on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ErrorKind {
    /// The versions or protocol differ; nothing else will be answered.
    VersionMismatch,
    NotFound,
    PermissionDenied,
    /// The file is not one the server can open this way.
    Unsupported,
    /// The file changed since it was opened.
    SourceChanged,
    UnknownContig,
    UnknownHandle,
    Cancelled,
    /// A server limit (handles, frame size, receipt store) was reached.
    Limit,
    /// The connection to the server ended; only the client produces this.
    ConnectionLost,
    /// The request could not be decoded or is not valid in this state.
    BadRequest,
    /// Anything else; the message says what.
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WireError {
    pub kind: ErrorKind,
    pub message: String,
    /// The contig of an [`ErrorKind::UnknownContig`] error.
    pub contig: Option<u32>,
}

impl WireError {
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            contig: None,
        }
    }
}

impl std::fmt::Display for WireError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for WireError {}

/// Encodes a message for a frame payload.
///
/// # Errors
/// Only when a value refuses to serialise (a batch record that cannot be materialised).
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_stdvec(message)
}

/// Decodes a frame payload.
///
/// # Errors
/// When the payload is not a valid encoding of `T`, including values that fail validation on
/// decode.
pub fn decode<'a, T: Deserialize<'a>>(payload: &'a [u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(payload)
}
