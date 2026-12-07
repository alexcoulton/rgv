//! Annotation tracks read on another machine (ADR 0010, phase 3).
//!
//! The engine's own [`TrackSource`] trait borrows its settings and stays private. A
//! [`TrackReader`] is its public, owned twin, so a track can be opened in one process and
//! queried from another:
//!
//! - `rgv-serve` opens a file on its machine with [`open_local_track_reader`], which uses the
//!   same readers the desktop uses, and answers queries with the results.
//! - The desktop registers an opener for `rgv+ssh://` locations
//!   ([`register_served_track_opener`]); [`crate::track_engine`] hands it such tracks, and the
//!   reader it returns is used through the private trait like any other source. Both the
//!   legacy and the tile pipeline open tracks this way, so both show served tracks.

use std::sync::OnceLock;

use rgv_core::{CopyNumberTrackSettings, InteractionTrackSettings, VariantTrackSettings};
use rgv_hts::{FeatureRecord, HttpRangeConfig, RemoteCancellation, RemoteTransferBudget};

use crate::{
    TrackSnapshotData, TrackSourceDiagnostics, TrackSpec,
    track_engine::TdfSourceCache,
    track_source::{SearchRequest, SourceSearch, TrackQuerySettings, TrackSource},
};

/// The per-track display settings that change what a query returns, owned.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackQueryOptions {
    pub variant: Option<VariantTrackSettings>,
    pub interaction: Option<InteractionTrackSettings>,
    pub copy_number: Option<CopyNumberTrackSettings>,
}

impl TrackQueryOptions {
    fn from_settings(settings: TrackQuerySettings<'_>) -> Self {
        Self {
            variant: settings.variant.cloned(),
            interaction: settings.interaction.cloned(),
            copy_number: settings.copy_number.cloned(),
        }
    }

    fn settings(&self) -> TrackQuerySettings<'_> {
        TrackQuerySettings {
            variant: self.variant.as_ref(),
            interaction: self.interaction.as_ref(),
            copy_number: self.copy_number.as_ref(),
        }
    }
}

/// A name search, owned.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackSearchQuery {
    /// The query exactly as typed.
    pub query: String,
    /// The query trimmed and lower-cased.
    pub normalized: String,
    pub limit: usize,
    pub include_variant_ids: bool,
}

/// Name-search results from one track.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackSearchMatches {
    /// Matched term and the feature it belongs to.
    pub hits: Vec<(String, FeatureRecord)>,
    pub index_truncated: bool,
    pub scan_truncated: bool,
}

/// An open annotation track, wherever it is read. The methods mean what the engine's private
/// track-source methods of the same names mean.
pub trait TrackReader: Send {
    /// Everything the track shows in `[start, end)` of `contig`.
    ///
    /// # Errors
    /// The source's own error, as text.
    fn query(
        &mut self,
        contig: &str,
        start: u64,
        end: u64,
        options: &TrackQueryOptions,
    ) -> Result<TrackSnapshotData, String>;

    /// The nearest feature after (or before) `position`.
    ///
    /// # Errors
    /// The source's own error, as text.
    fn adjacent_feature(
        &mut self,
        contig: &str,
        position: u64,
        forward: bool,
    ) -> Result<Option<FeatureRecord>, String>;

    /// Features whose name matches; `None` for kinds that are not searchable.
    ///
    /// # Errors
    /// The source's own error, as text.
    fn search(&mut self, query: &TrackSearchQuery) -> Result<Option<TrackSearchMatches>, String>;

    /// For a multi-channel archive: every channel name and the channel this track shows.
    fn channels(&self) -> Option<(Vec<String>, usize)>;

    /// Input the source had to skip.
    fn diagnostics(&self) -> Option<TrackSourceDiagnostics>;

    /// Installs the probe that abandons the operations that follow once it returns false.
    fn set_cancellation(&mut self, keep_going: Option<RemoteCancellation>);
}

/// The files of multi-channel archives (TDF) already open, shared by the tracks that show
/// their channels. A server keeps one per connection.
#[derive(Default)]
pub struct TrackOpenCache {
    tdf_sources: TdfSourceCache,
}

/// Opens a track on this machine with the desktop's own readers (`rgv-serve`).
///
/// # Errors
/// When the file cannot be opened as `specification.kind`.
pub fn open_local_track_reader(
    specification: &TrackSpec,
    cache: &mut TrackOpenCache,
) -> Result<Box<dyn TrackReader>, String> {
    if rgv_core::is_served_location(&specification.path.to_string_lossy()) {
        return Err("rgv-serve opens files on its own machine, not rgv+ssh:// locations".into());
    }
    crate::track_engine::open_track_source(
        specification,
        &mut cache.tdf_sources,
        &HttpRangeConfig::default(),
    )
    .map(|source| Box::new(LocalReader(source)) as Box<dyn TrackReader>)
}

/// Opens a track wherever it is, as the engine itself does: a local file, a URL read through
/// `remote`, or a file on a paired server. For a reader of its own beside the engine's, which
/// a query over some span other than the view's need not wait for or disturb.
///
/// # Errors
/// When the source cannot be opened as `specification.kind`.
pub fn open_track_reader(
    specification: &TrackSpec,
    cache: &mut TrackOpenCache,
    remote: &HttpRangeConfig,
) -> Result<Box<dyn TrackReader>, String> {
    crate::track_engine::open_track_source(specification, &mut cache.tdf_sources, remote)
        .map(|source| Box::new(LocalReader(source)) as Box<dyn TrackReader>)
}

/// A local track source behind the public trait.
struct LocalReader(Box<dyn TrackSource>);

impl TrackReader for LocalReader {
    fn query(
        &mut self,
        contig: &str,
        start: u64,
        end: u64,
        options: &TrackQueryOptions,
    ) -> Result<TrackSnapshotData, String> {
        self.0.query(contig, start, end, options.settings())
    }

    fn adjacent_feature(
        &mut self,
        contig: &str,
        position: u64,
        forward: bool,
    ) -> Result<Option<FeatureRecord>, String> {
        self.0.adjacent_feature(contig, position, forward)
    }

    fn search(&mut self, query: &TrackSearchQuery) -> Result<Option<TrackSearchMatches>, String> {
        self.0
            .search(SearchRequest {
                query: &query.query,
                normalized: &query.normalized,
                limit: query.limit,
                include_variant_ids: query.include_variant_ids,
            })
            .map(|found| {
                found.map(|found| TrackSearchMatches {
                    hits: found.hits,
                    index_truncated: found.index_truncated,
                    scan_truncated: found.scan_truncated,
                })
            })
    }

    fn channels(&self) -> Option<(Vec<String>, usize)> {
        self.0.channels()
    }

    fn diagnostics(&self) -> Option<TrackSourceDiagnostics> {
        self.0.diagnostics()
    }

    fn set_cancellation(&mut self, keep_going: Option<RemoteCancellation>) {
        self.0.set_remote_control(keep_going, None);
    }
}

/// A track read elsewhere, behind the engine's private trait.
pub(crate) struct ServedSource(Box<dyn TrackReader>);

impl TrackSource for ServedSource {
    fn query(
        &mut self,
        contig: &str,
        start: u64,
        end: u64,
        settings: TrackQuerySettings<'_>,
    ) -> Result<TrackSnapshotData, String> {
        self.0.query(
            contig,
            start,
            end,
            &TrackQueryOptions::from_settings(settings),
        )
    }

    fn adjacent_feature(
        &mut self,
        contig: &str,
        position: u64,
        forward: bool,
    ) -> Result<Option<FeatureRecord>, String> {
        self.0.adjacent_feature(contig, position, forward)
    }

    fn search(&mut self, request: SearchRequest<'_>) -> Result<Option<SourceSearch>, String> {
        self.0
            .search(&TrackSearchQuery {
                query: request.query.to_owned(),
                normalized: request.normalized.to_owned(),
                limit: request.limit,
                include_variant_ids: request.include_variant_ids,
            })
            .map(|found| {
                found.map(|found| SourceSearch {
                    hits: found.hits,
                    index_truncated: found.index_truncated,
                    scan_truncated: found.scan_truncated,
                })
            })
    }

    fn channels(&self) -> Option<(Vec<String>, usize)> {
        self.0.channels()
    }

    fn set_remote_control(
        &mut self,
        keep_going: Option<RemoteCancellation>,
        // A served answer is bounded by what the query asks for; the transfer budget exists to
        // stop byte-range reading from fetching too much, which does not happen here.
        _budget: Option<RemoteTransferBudget>,
    ) {
        self.0.set_cancellation(keep_going);
    }

    fn diagnostics(&self) -> Option<TrackSourceDiagnostics> {
        self.0.diagnostics()
    }
}

type ServedTrackOpener = dyn Fn(&TrackSpec) -> Result<Box<dyn TrackReader>, String> + Send + Sync;

static SERVED_TRACK_OPENER: OnceLock<Box<ServedTrackOpener>> = OnceLock::new();

/// Installs the opener for tracks at `rgv+ssh://` locations. The first registration wins;
/// later ones are ignored and reported with `false`.
pub fn register_served_track_opener(
    opener: impl Fn(&TrackSpec) -> Result<Box<dyn TrackReader>, String> + Send + Sync + 'static,
) -> bool {
    SERVED_TRACK_OPENER.set(Box::new(opener)).is_ok()
}

/// Opens a track at an `rgv+ssh://` location through the registered opener; `None` when the
/// location is not served.
pub(crate) fn open_served_track(
    specification: &TrackSpec,
) -> Option<Result<Box<dyn TrackSource>, String>> {
    if !rgv_core::is_served_location(&specification.path.to_string_lossy()) {
        return None;
    }
    Some(match SERVED_TRACK_OPENER.get() {
        Some(opener) => opener(specification)
            .map(|reader| Box::new(ServedSource(reader)) as Box<dyn TrackSource>),
        None => Err("this program cannot open rgv+ssh:// tracks".to_owned()),
    })
}
