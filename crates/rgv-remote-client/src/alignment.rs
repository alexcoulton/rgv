//! An alignment file opened on a server: [`rgv_hts::ServedAlignmentBackend`] over a connection.

use std::{path::Path, sync::Arc};

use rgv_core::{GenomicInterval, ReferenceDictionary};
use rgv_hts::{
    AlignmentError, AlignmentIndexOverview, AlignmentOpenOptions, CoverageTileOutcome,
    CoverageTileRequest, PositionedAlignmentStreamCheckpoint, PositionedChunkReceipt, QueryOptions,
    RemoteCancellation, RemoteError, RemoteIoStats, RemoteTransferBudget, ServedAlignmentBackend,
};
use rgv_model::{AlignmentHeaderMetadata, AlignmentQuery, AlignmentSourceStamp};
use rgv_remote_protocol::message::{
    AlignmentOpened, BeginStream, Credit, ErrorKind, Handle, OpenAlignment, Request, Response,
    ServerPath, StreamItem, WireError,
};

use crate::{
    Client,
    connection::{Connection, Stream},
    location::{ServedLocation, Target},
};

/// Tags a lean read keeps besides those its query names: what RGV draws or links from without
/// being asked (split-read partners, mate CIGARs, base modifications, read groups, haplotypes,
/// edit distance and mismatch strings, splice strand).
const LEAN_READ_TAGS: [[u8; 2]; 11] = [
    *b"SA", *b"MC", *b"MM", *b"ML", *b"MN", *b"RG", *b"HP", *b"PS", *b"NM", *b"MD", *b"XS",
];

/// Most reads a served query or stream may admit. Wider or deeper views are refused as too
/// dense, as any source refuses past its read limit, and show coverage until the user zooms in.
/// Downsampling otherwise lifts the desktop's limit to ten million reads, which over a network
/// meant tens of megabytes per view and scenes past the memory budget on a 30x genome. About
/// 300-400 kb of a 30-50x genome.
pub const SERVED_MAXIMUM_READS: usize = 150_000;

/// What a served source asks the server for: a full-detail request becomes sequence detail with
/// the tags it names and [`LEAN_READ_TAGS`]. Every other tag stays on the server until a read's
/// details are asked for ([`ServedAlignmentSource::record_details`]). On a recalibrated
/// whole-genome CRAM the dropped tags (original qualities and the like) were 90% of the bytes.
/// The read limit is capped at [`SERVED_MAXIMUM_READS`].
#[must_use]
pub fn lean(mut options: QueryOptions) -> QueryOptions {
    options.max_records = options.max_records.min(
        std::num::NonZeroUsize::new(SERVED_MAXIMUM_READS)
            .expect("the served read limit is non-zero"),
    );
    if options.detail == rgv_model::QueryDetail::Full {
        options.detail = rgv_model::QueryDetail::Sequence;
        options.retained_auxiliary_tags.extend(LEAN_READ_TAGS);
        options.retained_auxiliary_tags.sort_unstable();
        options.retained_auxiliary_tags.dedup();
    }
    options
}

struct ActiveStream {
    stream: Stream,
    /// The receipt of the last block, until the engine takes it.
    receipt: Option<PositionedChunkReceipt>,
}

pub struct ServedAlignmentSource {
    client: Arc<Client>,
    target: Target,
    open: OpenAlignment,
    connection: Arc<Connection>,
    handle: Handle,
    header: Arc<AlignmentHeaderMetadata>,
    dictionary: ReferenceDictionary,
    index_overview: Option<AlignmentIndexOverview>,
    normalization_mapped_records: Option<u64>,
    stamp: Option<AlignmentSourceStamp>,
    is_cram: bool,
    cancellation: Option<RemoteCancellation>,
    stream: Option<ActiveStream>,
    stats: RemoteIoStats,
    /// The connection's received-byte count when it was last added to `stats`.
    bytes_seen: u64,
}

/// A companion path (index, reference) when it names a file on the same server; anything else
/// is not the server's to open.
pub(crate) fn companion(path: Option<&Path>, target: &Target) -> Option<ServerPath> {
    let location = ServedLocation::parse(&path?.to_string_lossy()).ok()?;
    (location.target == *target).then_some(location.path)
}

/// The server's stamp with the server's identity folded in, so the same path on two machines is
/// never the same source in a cache.
fn served_stamp(stamp: AlignmentSourceStamp, target: &Target) -> AlignmentSourceStamp {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in target.to_string().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut source = stamp.source();
    for (index, byte) in source.iter_mut().enumerate() {
        *byte ^= hash.to_le_bytes()[index % 8].rotate_left(u32::try_from(index / 8).unwrap_or(0));
    }
    AlignmentSourceStamp::new(source, stamp.revision())
}

impl ServedAlignmentSource {
    /// Opens `location` on its server, connecting first if needed.
    ///
    /// # Errors
    /// When the server cannot be reached or cannot open the file.
    pub fn open(
        client: Arc<Client>,
        location: &ServedLocation,
        options: &AlignmentOpenOptions,
    ) -> Result<Self, AlignmentError> {
        let open = OpenAlignment {
            path: location.path.clone(),
            index_path: companion(options.index_path.as_deref(), &location.target),
            reference_path: companion(options.reference_path.as_deref(), &location.target),
            backend: Some(options.local_bam_backend),
        };
        let connection = client.connection(&location.target)?;
        // Counted from before the open, so its answer is part of this file's traffic.
        let bytes_seen = connection.stats().received_bytes;
        let opened = open_on(&connection, &open)?;
        Ok(Self {
            client,
            target: location.target.clone(),
            open,
            connection,
            handle: opened.handle,
            header: Arc::new(opened.header),
            dictionary: opened.dictionary,
            index_overview: opened.index_overview,
            normalization_mapped_records: opened.normalization_mapped_records,
            stamp: opened
                .stamp
                .map(|stamp| served_stamp(stamp, &location.target)),
            is_cram: opened.is_cram,
            bytes_seen,
            cancellation: None,
            stream: None,
            // The open itself: one round trip (the handshake, when this connected, is the
            // connection's, not this file's).
            stats: RemoteIoStats {
                requests: 1,
                ..RemoteIoStats::default()
            },
        })
    }

    /// Adds what crossed the network since the last count: compressed bytes, as received.
    /// Several files on one connection share its traffic; each counts what arrived while it
    /// was waiting, so the totals add up.
    fn count_received_bytes(&mut self) {
        let received = self.connection.stats().received_bytes;
        self.stats.response_bytes += received.saturating_sub(self.bytes_seen);
        self.bytes_seen = received;
    }

    /// Connects again after a lost connection and reopens the file. A file that changed in
    /// the meantime is [`AlignmentError::SourceChanged`].
    fn reconnect(&mut self) -> Result<(), AlignmentError> {
        self.stream = None;
        let connection = self.client.connection(&self.target)?;
        let opened = open_on(&connection, &self.open)?;
        if opened.stamp.map(|stamp| served_stamp(stamp, &self.target)) != self.stamp {
            return Err(AlignmentError::SourceChanged);
        }
        self.bytes_seen = connection.stats().received_bytes;
        self.connection = connection;
        self.handle = opened.handle;
        Ok(())
    }

    /// Sends a request built for the current handle; after a lost connection, reconnects and
    /// sends it once more. Every request is a read, so repeating one is safe.
    fn call(
        &mut self,
        request: impl Fn(Handle) -> Request,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<Response, AlignmentError> {
        self.stats.requests += 1;
        let answer = match self.connection.call(&request(self.handle), keep_going) {
            Err(error) if error.kind == ErrorKind::ConnectionLost => {
                self.reconnect()?;
                self.stats.retries += 1;
                self.connection.call(&request(self.handle), keep_going)
            }
            other => other,
        };
        self.count_received_bytes();
        if matches!(&answer, Err(error) if error.kind == ErrorKind::Cancelled) {
            self.stats.cancellations += 1;
        }
        answer.map_err(AlignmentError::from)
    }
}

impl ServedAlignmentSource {
    /// The complete record, every tag included, of a read this source returned lean: found
    /// among the reads overlapping `interval` by its `position` in the file, or by name, flags
    /// and start when the position is unknown.
    ///
    /// # Errors
    /// When the server cannot be reached or cannot read the file.
    pub fn record_details(
        &mut self,
        interval: GenomicInterval,
        position: Option<rgv_hts::AlignmentSourcePosition>,
        record: &rgv_model::AlignmentRecord,
    ) -> Result<Option<rgv_model::AlignmentRecord>, AlignmentError> {
        let query = |handle| {
            Request::AlignmentRecord(rgv_remote_protocol::message::AlignmentRecordQuery {
                handle,
                interval,
                position,
                read_name: record.read_name.clone(),
                flags: record.flags.bits(),
                start: record.start,
            })
        };
        match self.call(query, &|| true)? {
            Response::AlignmentRecord(found) => Ok(found.map(|record| *record)),
            other => Err(unexpected(&other)),
        }
    }
}

fn open_on(
    connection: &Connection,
    open: &OpenAlignment,
) -> Result<AlignmentOpened, AlignmentError> {
    match connection.call(&Request::OpenAlignment(open.clone()), &|| true)? {
        Response::AlignmentOpened(opened) => Ok(*opened),
        other => Err(unexpected(&other)),
    }
}

pub(crate) fn unexpected(response: &Response) -> AlignmentError {
    AlignmentError::from(WireError::new(
        ErrorKind::BadRequest,
        format!("unexpected answer from the server: {response:?}"),
    ))
}

impl ServedAlignmentBackend for ServedAlignmentSource {
    fn reference_dictionary(&self) -> &ReferenceDictionary {
        &self.dictionary
    }

    fn header_metadata(&self) -> &Arc<AlignmentHeaderMetadata> {
        &self.header
    }

    fn index_overview(&self) -> Option<&AlignmentIndexOverview> {
        self.index_overview.as_ref()
    }

    fn normalization_mapped_records(&self) -> Option<u64> {
        self.normalization_mapped_records
    }

    fn source_stamp(&self) -> Option<AlignmentSourceStamp> {
        self.stamp
    }

    fn is_cram(&self) -> bool {
        self.is_cram
    }

    fn io_stats(&self) -> RemoteIoStats {
        self.stats
    }

    fn set_transfer_budget(&mut self, _budget: Option<RemoteTransferBudget>) {
        // Served answers are already bounded by what the request asks for; the budget exists
        // to stop byte-range reading from fetching too much, which does not happen here.
    }

    fn set_cancellation(&mut self, cancellation: Option<RemoteCancellation>) {
        self.cancellation = cancellation;
    }

    fn query(
        &mut self,
        interval: GenomicInterval,
        options: QueryOptions,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<AlignmentQuery, AlignmentError> {
        let probe = self.cancellation.clone();
        let keep_going = move || keep_going() && probe.as_ref().is_none_or(|probe| probe());
        let options = lean(options);
        let response = self.call(
            |handle| Request::AlignmentQuery {
                handle,
                interval,
                options: options.clone(),
            },
            &keep_going,
        )?;
        match response {
            Response::AlignmentQuery(result) => Ok(AlignmentQuery {
                interval: result.interval,
                header: Arc::clone(&self.header),
                batch: result.batch,
                pileup: result.pileup,
                junctions: result.junctions,
                pairs: result.pairs,
                reference: result.reference,
                stats: result.stats,
            }),
            other => Err(unexpected(&other)),
        }
    }

    fn coverage_tiles(
        &mut self,
        request: &CoverageTileRequest,
        _transfer_budget: Option<RemoteTransferBudget>,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<CoverageTileOutcome, AlignmentError> {
        let probe = self.cancellation.clone();
        let keep_going = move || keep_going() && probe.as_ref().is_none_or(|probe| probe());
        match self.call(
            |handle| Request::CoverageTiles {
                handle,
                request: request.clone(),
            },
            &keep_going,
        ) {
            Ok(Response::CoverageTiles(outcome)) => Ok(outcome),
            Ok(other) => Err(unexpected(&other)),
            Err(AlignmentError::Remote(RemoteError::Cancelled)) => {
                Ok(CoverageTileOutcome::Cancelled)
            }
            Err(error) => Err(error),
        }
    }

    fn begin_positioned_stream(
        &mut self,
        interval: GenomicInterval,
        admission_interval: GenomicInterval,
        options: QueryOptions,
        skip: Vec<PositionedChunkReceipt>,
    ) -> Result<usize, AlignmentError> {
        // Starting a stream abandons the previous one, as on a local source.
        self.stream = None;
        let options = lean(options);
        let request = |handle| {
            Request::BeginStream(BeginStream {
                handle,
                interval,
                admission_interval,
                options: options.clone(),
                skip: skip
                    .iter()
                    .filter_map(PositionedChunkReceipt::served_token)
                    .collect(),
                credit: Credit::INITIAL,
            })
        };
        if !self.connection.is_alive() {
            self.reconnect()?;
        }
        self.stats.requests += 1;
        let mut stream = self.connection.start_stream(&request(self.handle))?;
        match stream.next(&|| true)? {
            Some((StreamItem::Started { skipped, .. }, _)) => {
                self.stream = Some(ActiveStream {
                    stream,
                    receipt: None,
                });
                Ok(skipped)
            }
            Some((other, _)) => Err(AlignmentError::from(WireError::new(
                ErrorKind::BadRequest,
                format!("the stream began with {other:?}"),
            ))),
            None => Err(AlignmentError::NoActivePositionedStream),
        }
    }

    fn next_positioned_stream_checkpoint(
        &mut self,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<PositionedAlignmentStreamCheckpoint, AlignmentError> {
        let probe = self.cancellation.clone();
        let keep_going = move || keep_going() && probe.as_ref().is_none_or(|probe| probe());
        let active = self
            .stream
            .as_mut()
            .ok_or(AlignmentError::NoActivePositionedStream)?;
        let next = active.stream.next(&keep_going);
        let item = match next {
            Ok(Some(item)) => item,
            Ok(None) => {
                self.stream = None;
                return Err(AlignmentError::NoActivePositionedStream);
            }
            Err(error) => {
                self.stream = None;
                return Err(error.into());
            }
        };
        let (item, size) = item;
        // Inline rather than `count_received_bytes`: `active` still borrows the stream.
        let received = self.connection.stats().received_bytes;
        self.stats.response_bytes += received.saturating_sub(self.bytes_seen);
        self.bytes_seen = received;
        match item {
            StreamItem::Block { block, receipt } => {
                active.stream.grant(Credit {
                    items: 1,
                    bytes: size as u64,
                });
                active.receipt =
                    receipt.map(|token| PositionedChunkReceipt::served(token.id, token.facts));
                Ok(PositionedAlignmentStreamCheckpoint::Block(block))
            }
            StreamItem::Complete(completion) => {
                self.stream = None;
                Ok(PositionedAlignmentStreamCheckpoint::Complete(completion))
            }
            StreamItem::Cancelled(completion) => {
                self.stream = None;
                Ok(PositionedAlignmentStreamCheckpoint::Cancelled(completion))
            }
            StreamItem::Started { .. } => Err(AlignmentError::from(WireError::new(
                ErrorKind::BadRequest,
                "the stream started twice",
            ))),
        }
    }

    fn take_positioned_chunk_receipt(&mut self) -> Option<PositionedChunkReceipt> {
        self.stream.as_mut()?.receipt.take()
    }

    fn cancel_positioned_stream(&mut self) {
        // Dropping the stream tells the server to stop it.
        self.stream = None;
    }
}

impl Drop for ServedAlignmentSource {
    fn drop(&mut self) {
        self.stream = None;
        if self.connection.is_alive() {
            let handle = self.handle;
            let connection = Arc::clone(&self.connection);
            // Closing is a courtesy; do not wait for the answer on the dropping thread.
            std::thread::spawn(move || {
                let _ = connection.call(&Request::Close(handle), &|| true);
            });
        }
    }
}
