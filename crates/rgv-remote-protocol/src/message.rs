//! Messages carried in frame payloads, encoded with postcard (ADR 0010, "Messages").
//!
//! Client and server must run the same RGV version, which the handshake checks, so these types
//! follow the code rather than a frozen schema: there are no compatibility rules beyond "the
//! versions match".

use rgv_core::{GenomicInterval, ReferenceDictionary};
use rgv_hts::{
    AlignmentBackendPreference, AlignmentIndexOverview, CoverageTileOutcome, CoverageTileRequest,
    PositionedAlignmentBlock, PositionedAlignmentStreamCompletion, ServedReceiptFacts,
};
use rgv_model::{
    AlignmentBatch, AlignmentHeaderMetadata, AlignmentSourceStamp, JunctionSummary, PairSummary,
    PileupSummary, QueryOptions, QueryStats, ReferenceSlice,
};
use serde::{Deserialize, Serialize};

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
    /// Initial grant of a stream: 16 MiB, in at most 1024 items. Bytes are what bound memory;
    /// the item count only stops a stream of tiny items from running unboundedly ahead. The
    /// window must hold a whole round trip of items, or the stream stalls once per window: with
    /// 8 items, a 50 kb full-detail stream took four round trips instead of one.
    pub const INITIAL: Self = Self {
        items: 1024,
        bytes: 16 * 1024 * 1024,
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
    /// Answered by a stream of [`StreamItem`]s.
    BeginStream(BeginStream),
    OpenReference(ServerPath),
    ReferenceSlice {
        handle: Handle,
        interval: GenomicInterval,
    },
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
    CoverageTiles(CoverageTileOutcome),
    ReferenceOpened {
        handle: Handle,
        dictionary: ReferenceDictionary,
    },
    ReferenceSlice(ReferenceSlice),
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
