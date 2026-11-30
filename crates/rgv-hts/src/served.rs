//! Sources served by `rgv-serve` on another machine (ADR 0010).
//!
//! `rgv-hts` does not know how to reach a server: the client crate depends on `rgv-hts`, not the
//! other way round. Instead the application registers an opener for `rgv+ssh://` locations at
//! startup, and [`crate::ProductionAlignmentSource::open`] and [`crate::FastaReference::open`]
//! hand such locations to it. What comes back implements the traits below, which mirror the
//! methods of the local and HTTP sources, so every caller works unchanged.

use std::sync::{Arc, OnceLock};

use rgv_core::{GenomicInterval, ReferenceDictionary};
use rgv_model::{AlignmentHeaderMetadata, AlignmentQuery, AlignmentSourceStamp, ReferenceSlice};

use crate::{
    AlignmentError, AlignmentOpenOptions, PositionedAlignmentStreamCheckpoint,
    PositionedChunkReceipt, QueryOptions, RemoteCancellation, RemoteIoStats, RemoteTransferBudget,
};

pub use rgv_core::{SERVED_SCHEME, is_served_location};

/// An alignment file opened on a server. The methods have the meaning of the
/// [`crate::ProductionAlignmentSource`] methods of the same names; the header, dictionary,
/// index overview and stamp were sent when the file was opened and answer without a round trip.
pub trait ServedAlignmentBackend: Send {
    fn reference_dictionary(&self) -> &ReferenceDictionary;
    fn header_metadata(&self) -> &Arc<AlignmentHeaderMetadata>;
    fn index_overview(&self) -> Option<&crate::AlignmentIndexOverview>;
    fn normalization_mapped_records(&self) -> Option<u64>;
    fn source_stamp(&self) -> Option<AlignmentSourceStamp>;
    fn is_cram(&self) -> bool;
    /// Round trips and wire bytes so far.
    fn io_stats(&self) -> RemoteIoStats;
    fn set_transfer_budget(&mut self, budget: Option<RemoteTransferBudget>);
    fn set_cancellation(&mut self, cancellation: Option<RemoteCancellation>);
    fn query(
        &mut self,
        interval: GenomicInterval,
        options: QueryOptions,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<AlignmentQuery, AlignmentError>;
    /// Coverage tiles, including the server's own mate-overlap fallback.
    fn coverage_tiles(
        &mut self,
        request: &crate::CoverageTileRequest,
        transfer_budget: Option<RemoteTransferBudget>,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<crate::CoverageTileOutcome, AlignmentError>;
    fn begin_positioned_stream(
        &mut self,
        interval: GenomicInterval,
        admission_interval: GenomicInterval,
        options: QueryOptions,
        skip: Vec<PositionedChunkReceipt>,
    ) -> Result<usize, AlignmentError>;
    fn next_positioned_stream_checkpoint(
        &mut self,
        keep_going: &dyn Fn() -> bool,
    ) -> Result<PositionedAlignmentStreamCheckpoint, AlignmentError>;
    fn take_positioned_chunk_receipt(&mut self) -> Option<PositionedChunkReceipt>;
    fn cancel_positioned_stream(&mut self);
}

/// A FASTA (or 2bit) reference opened on a server.
pub trait ServedReferenceBackend: Send + Sync {
    fn reference_dictionary(&self) -> &ReferenceDictionary;
    fn fetch_slice(&self, interval: GenomicInterval) -> Result<ReferenceSlice, AlignmentError>;
    fn io_stats(&self) -> RemoteIoStats;
    fn set_cancellation(&self, cancellation: Option<RemoteCancellation>);
    fn set_transfer_budget(&self, budget: Option<RemoteTransferBudget>);
}

type AlignmentOpener = dyn Fn(&str, &AlignmentOpenOptions) -> Result<Box<dyn ServedAlignmentBackend>, AlignmentError>
    + Send
    + Sync;
type ReferenceOpener =
    dyn Fn(&str) -> Result<Box<dyn ServedReferenceBackend>, AlignmentError> + Send + Sync;

/// How `rgv+ssh://` locations are opened in this process.
pub struct ServedOpeners {
    pub alignment: Box<AlignmentOpener>,
    pub reference: Box<ReferenceOpener>,
}

static OPENERS: OnceLock<ServedOpeners> = OnceLock::new();

/// Installs the openers for `rgv+ssh://` locations. The first registration wins; later ones
/// are ignored and reported with `false`.
pub fn register_served_openers(openers: ServedOpeners) -> bool {
    OPENERS.set(openers).is_ok()
}

fn openers() -> Result<&'static ServedOpeners, AlignmentError> {
    OPENERS.get().ok_or_else(|| {
        AlignmentError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this program cannot open rgv+ssh:// locations",
        ))
    })
}

pub(crate) fn open_alignment(
    location: &str,
    options: &AlignmentOpenOptions,
) -> Result<Box<dyn ServedAlignmentBackend>, AlignmentError> {
    (openers()?.alignment)(location, options)
}

pub(crate) fn open_reference(
    location: &str,
) -> Result<Box<dyn ServedReferenceBackend>, AlignmentError> {
    (openers()?.reference)(location)
}
