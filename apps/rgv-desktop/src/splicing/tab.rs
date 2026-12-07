//! The splicing comparison as a tab of the window: which gene, which tracks, the counts asked
//! for each, and the drawing of it.
//!
//! The tab's own panels show nothing (every row is hidden while it is on screen), so no reads
//! are loaded on its account. What it draws comes from the counts in [`super::counts`], and it
//! is painted over the track area.

use super::{
    annotations::{FeaturesKey, FeaturesRequest, FeaturesState},
    counts::{CountsKey, CountsRequest, CountsState},
    scene::{
        Anchor, AnnotationData, AnnotationRow, GUTTER_WIDTH, GeneModel, MODEL_LINE, PLOT_MARGIN,
        Palette, Rgb, Row, RowData, SAMPLE_COLORS, SceneOptions, SceneTarget, Shape, SplicingScene,
        build_scene_with, grouped, scene_axis,
    },
};
use crate::Viewer;
use anyhow::{Context as _, Result};
use rgv_core::{PresentationNodeId, PresentationVisibility, SplicingView, TrackChannel, TrackId};
use rgv_session::tabs::TabId;

/// One compared track as shown this frame.
#[derive(Clone, Debug)]
pub(crate) struct SplicingRowFrame {
    pub(crate) track_id: TrackId,
    /// The height the row was dragged to, if it was.
    pub(crate) height: Option<f32>,
    /// The sample of the sample table this file is, when it is one.
    pub(crate) sample: Option<String>,
    /// The row is hidden: it is a strip with its name, and nothing is counted for it.
    pub(crate) hidden: bool,
    pub(crate) name: String,
    pub(crate) state: CountsState,
}

/// A track that can have a row in the comparison, and whether its row is showing.
#[derive(Clone, Debug)]
pub(crate) struct SplicingRowChoice {
    pub(crate) track_id: TrackId,
    pub(crate) name: String,
    /// An alignment file (a sample row); otherwise a gene or feature track.
    pub(crate) alignment: bool,
    pub(crate) shown: bool,
}

/// One feature or gene track as shown under the gene model this frame.
#[derive(Clone, Debug)]
pub(crate) struct SplicingAnnotationFrame {
    pub(crate) track_id: TrackId,
    /// The row is hidden: it is a strip with its name, and nothing is read for it.
    pub(crate) hidden: bool,
    pub(crate) name: String,
    pub(crate) state: FeaturesState,
}

/// The comparison on screen this frame.
#[derive(Clone, Debug)]
pub(crate) struct SplicingFrame {
    pub(crate) view: SplicingView,
    /// The span shown and counted: the gene with its flank, kept within the sequence.
    pub(crate) shown: (u64, u64),
    pub(crate) rows: Vec<SplicingRowFrame>,
    /// The feature and gene tracks drawn under the gene model, and what each holds here.
    pub(crate) annotations: Vec<SplicingAnnotationFrame>,
    /// Every track that can have a row, shown or hidden: what the Rows menu lists.
    pub(crate) all_rows: Vec<SplicingRowChoice>,
    /// The track groups of the project that have rows here: name and members.
    pub(crate) groups: Vec<(String, Vec<TrackId>)>,
    /// How many attribute columns the sample strip shows beside the sample rows; none when
    /// the strip is off or no sample table is loaded.
    pub(crate) strip_columns: usize,
    /// The reference bases of the span shown, forward strand, from `shown.0`: for the sequence
    /// drawn when zoomed in and the motif at each end of a junction.
    pub(crate) reference: Option<std::sync::Arc<Vec<u8>>>,
}

/// The flanks offered in the comparison's toolbar, in bases either side of the gene.
const FLANK_CHOICES: [u64; 6] = [0, 1_000, 5_000, 10_000, 50_000, 100_000];

/// The flank that would bring all of the junction `start..end` into view with some ground past
/// its far end, rounded up to a round length. `None` when it is already shown or lies further
/// than a flank reaches.
fn flank_holding(view: &SplicingView, start: u64, end: u64) -> Option<u64> {
    let needed = view
        .start
        .saturating_sub(start)
        .max(end.saturating_sub(view.end));
    if needed <= view.flank {
        return None;
    }
    let roomy = needed + (needed / 10).max(200);
    let step = match roomy {
        0..=10_000 => 500,
        10_001..=100_000 => 5_000,
        _ => 50_000,
    };
    let flank = roomy.div_ceil(step) * step;
    (flank <= SplicingView::MAXIMUM_FLANK).then_some(flank)
}

/// The longest gene whose reference sequence is read for the comparison.
const MAXIMUM_REFERENCE_SPAN: u64 = 5_000_000;

/// How far the comparison zooms in: this many points to a base, enough to read the letters.
const MAXIMUM_POINTS_PER_BASE: f32 = 14.0;
/// The widest the zoomed drawing may be, in points, which keeps positions exact.
const MAXIMUM_ZOOMED_WIDTH: f32 = 4_000_000.0;
/// Points to a base from which the reference sequence is drawn, and from which its letters are.
const SEQUENCE_POINTS_PER_BASE: f32 = 1.0;
const LETTER_POINTS_PER_BASE: f32 = 9.0;

/// How the comparison is looked at: magnified `zoom` times along the gene, and moved `pan`
/// points from its start. One for each gene, kept while the tab is open.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    zoom: f32,
    pan: f32,
}

impl Camera {
    const WHOLE_GENE: Self = Self {
        zoom: 1.0,
        pan: 0.0,
    };

    /// Keeps the view inside the gene.
    fn clamped(self, axis_width: f32, view_width: f32, maximum_zoom: f32) -> Self {
        let zoom = self.zoom.clamp(1.0, maximum_zoom.max(1.0));
        let content = 2.0 * PLOT_MARGIN + axis_width * zoom;
        Self {
            zoom,
            pan: self.pan.clamp(0.0, (content - view_width).max(0.0)),
        }
    }

    /// Magnifies by `factor` keeping the place `anchor` points from the plot's left edge where
    /// it is on screen.
    fn zoomed(
        self,
        factor: f32,
        anchor: f32,
        axis_width: f32,
        view_width: f32,
        maximum_zoom: f32,
    ) -> Self {
        let zoom = (self.zoom * factor).clamp(1.0, maximum_zoom.max(1.0));
        let along = (self.pan + anchor - PLOT_MARGIN) / (axis_width * self.zoom);
        Self {
            zoom,
            pan: PLOT_MARGIN + along * axis_width * zoom - anchor,
        }
        .clamped(axis_width, view_width, maximum_zoom)
    }
}

/// The pan that keeps the same place at the plot's left edge when the axis goes from
/// `previous` points wide to `width`: the drawing scales with the axis, the margin does not.
fn rescaled_pan(pan: f32, previous: f32, width: f32) -> f32 {
    PLOT_MARGIN + (pan - PLOT_MARGIN) * width / previous.max(1.0)
}

/// Most bases of an exon shown beside a junction the view moves to.
const JUNCTION_CONTEXT_BASES: u64 = 300;

/// The stretch to show for the junction `start..end`: the junction with the exon it leaves and
/// the exon it enters, or as much of each as [`JUNCTION_CONTEXT_BASES`]. An end that is in no
/// exon gets a quarter of the junction's length beside it.
fn junction_surroundings(pieces: &[super::axis::AxisPiece], start: u64, end: u64) -> (u64, u64) {
    let beside = ((end - start) / 4).clamp(20, JUNCTION_CONTEXT_BASES);
    let exon_at = |position: u64| {
        pieces
            .iter()
            .find(|piece| piece.exon && piece.start <= position && position < piece.end)
    };
    let left = start.checked_sub(1).and_then(exon_at).map_or_else(
        || start.saturating_sub(beside),
        |exon| exon.start.max(start.saturating_sub(JUNCTION_CONTEXT_BASES)),
    );
    let right = exon_at(end).map_or(end + beside, |exon| {
        exon.end.min(end + JUNCTION_CONTEXT_BASES)
    });
    (left, right)
}

/// The view that shows the positions `left..right` across four fifths of the plot, or as
/// close to that as the zoom goes.
///
/// `across` gives where the two positions stand, in points from the axis's start, when the
/// comparison is magnified by a zoom. A squeezed intron keeps its width as the rest grows, so
/// the stretch between two positions does not grow in proportion and the zoom is searched for.
fn camera_showing(
    across: impl Fn(f32) -> (f32, f32),
    axis_width: f32,
    view_width: f32,
    maximum_zoom: f32,
) -> Camera {
    let wanted = 0.8 * view_width;
    let maximum_zoom = maximum_zoom.max(1.0);
    let extent = |zoom: f32| {
        let (left, right) = across(zoom);
        (right - left).abs()
    };
    let zoom = if extent(1.0) >= wanted {
        1.0
    } else if extent(maximum_zoom) <= wanted {
        maximum_zoom
    } else {
        let (mut low, mut high) = (1.0_f32, maximum_zoom);
        for _ in 0..24 {
            let middle = 0.5 * (low + high);
            if extent(middle) < wanted {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    };
    let (left, right) = across(zoom);
    Camera {
        zoom,
        pan: PLOT_MARGIN + 0.5 * (left + right) - view_width * 0.5,
    }
    .clamped(axis_width, view_width, maximum_zoom)
}

/// The gene whose reference is held, and its bases once they have been read.
struct HeldReference {
    key: (std::path::PathBuf, String, u64, u64),
    bases: std::sync::Mutex<Option<std::sync::Arc<Vec<u8>>>>,
}

/// Reads the forward-strand bases of `contig:start..end` from the reference at `path`: a local
/// file, a URL, or a file on a paired server. The contig is found by name, since the reference
/// need not number its sequences as the alignments do.
fn read_gene_reference(
    path: &std::path::Path,
    options: &rgv_hts::FastaOpenOptions,
    contig: &str,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, String> {
    let reference = rgv_hts::FastaReference::open_with_options(path, options)
        .map_err(|error| error.to_string())?;
    let id = reference
        .reference_dictionary()
        .id_by_name(contig)
        .ok_or_else(|| format!("the reference has no sequence named {contig}"))?;
    let interval =
        rgv_core::GenomicInterval::new(id, start, end).map_err(|error| error.to_string())?;
    reference.fetch(interval).map_err(|error| error.to_string())
}

/// Room at the right of a row's name for its eye and settings button.
const ROW_BUTTONS_WIDTH: f32 = 52.0;

/// Where the comparison wants the sample strip painted: a band and its row for each sample
/// that has attributes, and how many attribute columns.
pub(crate) type SampleStripPlacement = (
    Vec<(egui::Rect, crate::ui::frame::sample_strip::StripRow)>,
    usize,
);

/// Where the comparison leaves its [`SampleStripPlacement`] for the window.
pub(crate) fn sample_strip_placement_id() -> egui::Id {
    egui::Id::new("splicing-sample-strip")
}

/// Where the frame says where the right-hand panel is, so the comparison stops short of it.
pub(crate) fn properties_panel_rect_id() -> egui::Id {
    egui::Id::new("properties-panel-rect")
}

/// Where a script's request to zoom the comparison waits for the next frame.
pub(crate) fn camera_request_id() -> egui::Id {
    egui::Id::new("splicing-camera-request")
}

/// The two bases at each end of the intron `start..end`, read along the transcript: `GT–AG`
/// for nearly every real junction. `reference` holds the forward strand from `origin`.
pub(super) fn splice_motif(
    reference: &[u8],
    origin: u64,
    start: u64,
    end: u64,
    forward: Option<bool>,
) -> Option<String> {
    let at = |position: u64| -> Option<u8> {
        let offset = usize::try_from(position.checked_sub(origin)?).ok()?;
        reference.get(offset).map(u8::to_ascii_uppercase)
    };
    if end < start + 4 {
        return None;
    }
    let left = [at(start)?, at(start + 1)?];
    let right = [at(end - 2)?, at(end - 1)?];
    let complement = |base: u8| match base {
        b'A' => b'T',
        b'C' => b'G',
        b'G' => b'C',
        b'T' => b'A',
        other => other,
    };
    let (donor, acceptor) = if forward == Some(false) {
        (
            [complement(right[1]), complement(right[0])],
            [complement(left[1]), complement(left[0])],
        )
    } else {
        (left, right)
    };
    Some(format!(
        "{}–{}",
        String::from_utf8_lossy(&donor),
        String::from_utf8_lossy(&acceptor)
    ))
}

/// Whether a motif is one the spliceosome uses: the common `GT–AG` or its two rarer kin.
pub(super) fn usual_splice_motif(motif: &str) -> bool {
    matches!(motif, "GT–AG" | "GC–AG" | "AT–AC")
}

/// What the comparison's controls asked for this frame. Applied after the frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SplicingRequest {
    MinimumReads(u32),
    SharedScale(bool),
    Squeeze(bool),
    /// Show and count this many bases either side of the gene.
    Flank(u64),
    /// Show or hide the row of a track.
    RowShown(TrackId, bool),
    /// Show or hide the rows of several tracks: a group's.
    RowsShown(Vec<TrackId>, bool),
    /// Give a sample's row this height, in points.
    RowHeight(TrackId, f32),
    /// Put a track's row before another's, or last among its kind.
    RowMoved {
        track_id: TrackId,
        before: Option<TrackId>,
    },
    /// Give a row's track another name.
    RowRenamed(TrackId, String),
    /// Open the display settings of a row's track beside the comparison.
    RowSettings {
        track_id: TrackId,
        alignment: bool,
    },
    /// The figure as SVG text, to be written where the user says.
    ExportSvg(String),
    /// Show this junction's reads in a tab of tracks.
    OpenJunction {
        start: u64,
        end: u64,
        /// The row whose arc was clicked, and the reads it counted there.
        row: usize,
        reads: u32,
    },
    Retry,
}

/// The gene one transcript record belongs to, with every transcript of it in `records`.
pub(crate) fn gene_of(
    records: &[rgv_hts::FeatureRecord],
    chosen: usize,
    tracks: Vec<TrackId>,
) -> Option<SplicingView> {
    let record = records.get(chosen)?;
    let identity = record.presentation_identity();
    let symbol = identity.display_symbol.or(identity.record_name);
    let gene_id = identity.gene_id;
    // The other transcripts of the same gene: same strand, same symbol or gene id, touching.
    let same_gene = |other: &rgv_hts::FeatureRecord| {
        let other_identity = other.presentation_identity();
        other.strand == record.strand
            && other.contig == record.contig
            && other.start < record.end
            && other.end > record.start
            && ((gene_id.is_some() && other_identity.gene_id == gene_id)
                || (symbol.is_some()
                    && other_identity.display_symbol.or(other_identity.record_name) == symbol))
    };
    let transcripts = records
        .iter()
        .enumerate()
        .filter(|(index, other)| *index == chosen || same_gene(other))
        .map(|(_, other)| other)
        .collect::<Vec<_>>();
    let start = transcripts.iter().map(|record| record.start).min()?;
    let end = transcripts.iter().map(|record| record.end).max()?;
    let exons = super::axis::merged_exons(
        (start, end),
        &transcripts
            .iter()
            .flat_map(|record| {
                if record.blocks.is_empty() {
                    vec![(record.start, record.end)]
                } else {
                    record.blocks.clone()
                }
            })
            .collect::<Vec<_>>(),
    );
    let coding = transcripts
        .iter()
        .filter_map(|record| record.coding_interval)
        .reduce(|(start, end), (other_start, other_end)| {
            (start.min(other_start), end.max(other_end))
        });
    Some(SplicingView {
        gene: symbol.or(gene_id).unwrap_or("Unnamed feature").to_owned(),
        contig: record.contig.clone(),
        start,
        end,
        forward: match record.strand {
            rgv_hts::Strand::Forward => Some(true),
            rgv_hts::Strand::Reverse => Some(false),
            rgv_hts::Strand::Unstranded => None,
        },
        exons,
        coding,
        tracks,
        minimum_reads: 10,
        shared_scale: true,
        squeeze: true,
        flank: 0,
        annotations: Vec::new(),
        rows: None,
        row_heights: Vec::new(),
    })
}

impl Viewer {
    /// The gene a comparison opened now would be of: the selected feature, or else the gene
    /// model under the middle of the view.
    /// The alignment tracks showing, which a comparison gives a row each.
    fn splicing_tracks(&self) -> Result<Vec<TrackId>> {
        let tracks = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.id)
            .filter(|id| {
                self.session
                    .track_presentation
                    .effective_track_visibility(TrackChannel::Annotation, *id)
                    .unwrap_or(true)
            })
            .collect::<Vec<_>>();
        anyhow::ensure!(
            !tracks.is_empty(),
            "there is no alignment track showing to compare"
        );
        Ok(tracks)
    }

    pub(crate) fn splicing_view_for_current_view(&self) -> Result<SplicingView> {
        let panel = self.session.panels.active();
        let tracks = self.splicing_tracks()?;
        if let Some(selection) = panel.selected_feature
            && let Some(records) = self.feature_lane_records(selection.track_id)
            && let Some(view) = gene_of(records, selection.record_index, tracks.clone())
        {
            return Ok(view);
        }
        let interval = panel.viewport.interval();
        let centre = interval.start() + interval.len() / 2;
        panel
            .track_snapshots
            .iter()
            .filter_map(|snapshot| match &snapshot.data {
                rgv_engine::TrackSnapshotData::Features(records) => Some(records.as_slice()),
                _ => None,
            })
            .find_map(|records| {
                // Of the transcripts over the middle of the view, the one with most exons.
                let chosen = records
                    .iter()
                    .enumerate()
                    .filter(|(_, record)| record.start <= centre && centre < record.end)
                    .max_by_key(|(_, record)| record.blocks.len())
                    .map(|(index, _)| index)?;
                gene_of(records, chosen, tracks.clone())
            })
            .context(
                "no gene is under the middle of the view: select a gene, or centre one, and try again",
            )
    }

    /// Opens a splicing comparison of the gene at the current view beside the tab on screen.
    pub(crate) fn open_splicing_tab(&mut self) -> Result<TabId> {
        let view = self.splicing_view_for_current_view()?;
        self.open_splicing_tab_on(view)
    }

    /// Opens a splicing comparison of the gene `selection` belongs to, whatever is selected
    /// or centred: the gene a right-click named.
    pub(crate) fn open_splicing_tab_of(
        &mut self,
        selection: crate::inspection::model::FeatureSelection,
    ) -> Result<TabId> {
        let tracks = self.splicing_tracks()?;
        let view = self
            .feature_lane_records(selection.track_id)
            .and_then(|records| gene_of(records, selection.record_index, tracks))
            .context("that gene is no longer loaded: try again")?;
        self.open_splicing_tab_on(view)
    }

    /// Every track that can have a row in a comparison, in the order the tracks are kept in:
    /// its id, its name, and whether it is an alignment file (a sample row) or a gene or
    /// feature track (an annotation row).
    pub(crate) fn splicing_row_candidates(&self) -> Vec<(TrackId, String, bool)> {
        let candidate = |track_id: TrackId| {
            if let Some(track) = self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == track_id)
            {
                return Some((track_id, track.config.name.clone(), true));
            }
            self.session
                .tracks
                .tracks()
                .iter()
                .find(|track| {
                    track.id == track_id
                        && matches!(
                            track.kind,
                            rgv_core::TrackKind::Feature | rgv_core::TrackKind::GeneModel
                        )
                })
                .map(|track| (track_id, track.name.clone(), false))
        };
        let mut found: Vec<(TrackId, String, bool)> = Vec::new();
        let ordered = self
            .session
            .track_presentation
            .pane_tracks
            .iter()
            .filter(|node| node.channel == TrackChannel::Annotation)
            .map(|node| node.track_id);
        // Tracks the presentation has no row for yet follow, in the order they were loaded.
        let loaded = self
            .session
            .alignment_tracks
            .iter()
            .map(|track| track.config.id)
            .chain(self.session.tracks.tracks().iter().map(|track| track.id));
        for track_id in ordered.chain(loaded) {
            if found.iter().all(|(other, _, _)| *other != track_id)
                && let Some(row) = candidate(track_id)
            {
                found.push(row);
            }
        }
        found
    }

    /// Brings the comparison on screen in step with the document's tracks: its sample and
    /// annotation rows are the tracks that exist now, in their order, less the rows hidden.
    /// A comparison saved before rows could be hidden keeps the rows it listed.
    fn sync_splicing_rows(&mut self) {
        let Some(view) = self.session.tabs.current_splicing() else {
            return;
        };
        let candidates = self.splicing_row_candidates();
        let mut next = view.clone();
        if next.rows.is_none() {
            for (track_id, _, _) in &candidates {
                if !view.tracks.contains(track_id) && !view.annotations.contains(track_id) {
                    next.set_row_hidden(*track_id, true);
                }
            }
            next.rows
                .get_or_insert_with(PresentationVisibility::default);
        }
        let shown = |alignment: bool| {
            candidates
                .iter()
                .filter(|(track_id, _, is_alignment)| {
                    *is_alignment == alignment && !next.row_hidden(*track_id)
                })
                .map(|(track_id, _, _)| *track_id)
                .collect::<Vec<_>>()
        };
        let (tracks, annotations) = (shown(true), shown(false));
        next.tracks = tracks;
        next.annotations = annotations;
        next.row_heights
            .retain(|(track_id, _)| candidates.iter().any(|(other, _, _)| other == track_id));
        if next != *view
            && let Some(view) = self.session.tabs.current_splicing_mut()
        {
            *view = next;
        }
    }

    fn open_splicing_tab_on(&mut self, mut view: SplicingView) -> Result<TabId> {
        // The feature and gene tracks showing now are drawn under the gene, in their order.
        view.annotations = self
            .session
            .tracks
            .tracks()
            .iter()
            .filter(|track| {
                matches!(
                    track.kind,
                    rgv_core::TrackKind::Feature | rgv_core::TrackKind::GeneModel
                ) && self
                    .session
                    .track_presentation
                    .effective_track_visibility(TrackChannel::Annotation, track.id)
                    .unwrap_or(true)
            })
            .map(|track| track.id)
            .collect();
        // Its rows start as what this tab shows; from then on they are the comparison's own.
        let mut rows = self.session.track_presentation.visibility();
        for (track_id, _, _) in self.splicing_row_candidates() {
            if !view.tracks.contains(&track_id) && !view.annotations.contains(&track_id) {
                rows.hidden.push(PresentationNodeId::Track {
                    channel: TrackChannel::Annotation,
                    track_id,
                });
            }
        }
        rows.hidden.sort_unstable();
        rows.hidden.dedup();
        view.rows = Some(rows);
        self.before_tab_change();
        // Every row hidden: the comparison's own panels load and draw nothing.
        let presentation = &self.session.track_presentation;
        let origin = presentation.visibility();
        let hidden = PresentationVisibility {
            hidden: std::iter::once(PresentationNodeId::Reference)
                .chain(
                    presentation
                        .pane_tracks
                        .iter()
                        .map(|node| PresentationNodeId::Track {
                            channel: node.channel,
                            track_id: node.track_id,
                        }),
                )
                .collect(),
            hidden_composites: Vec::new(),
        };
        let change = self
            .session
            .tabs
            .open_splicing(&mut self.session.panels, view, hidden);
        let id = self.session.tabs.current_id();
        self.splicing_origin_visibility.insert(id, origin);
        self.after_tab_change(change, "splicing comparison opened");
        Ok(id)
    }

    /// The comparison on screen, with its counts asked for and whatever has arrived taken in.
    /// `None` when the tab on screen is an ordinary tab of tracks.
    pub(crate) fn prepare_splicing_frame(&mut self) -> Option<SplicingFrame> {
        self.sync_splicing_rows();
        let view = self.session.tabs.current_splicing()?.clone();
        let all_rows = self
            .splicing_row_candidates()
            .into_iter()
            .map(|(track_id, name, alignment)| SplicingRowChoice {
                track_id,
                name,
                alignment,
                shown: !view.row_hidden(track_id),
            })
            .collect::<Vec<_>>();
        self.splice_counts.poll();
        let reference_path = self
            .session
            .reference_source
            .as_ref()
            .map(crate::sources::source_path);
        let remote_reference_index_url = self.session.remote_reference_index_url.clone();
        // The flank stops at the end of the sequence, as the files compared give its length.
        let sequence_length = view.tracks.iter().find_map(|track_id| {
            let track = self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == *track_id)?;
            let dictionary = track.dictionary.as_ref()?;
            rgv_core::contig_spellings(&view.contig)
                .into_iter()
                .find_map(|spelling| dictionary.id_by_name(&spelling))
                .and_then(|id| dictionary.get(id))
                .map(rgv_core::Contig::length)
        });
        let shown = {
            let (start, end) = view.shown_span();
            (
                start,
                sequence_length.map_or(end, |length| end.min(length).max(view.end)),
            )
        };
        // The sample attribute strip, as a tab of tracks shows it beside each sample's lane.
        let sample_table = self
            .session
            .sample_metadata
            .as_ref()
            .filter(|table| self.session.settings.sample_strip && !table.columns.is_empty());
        let table_columns = sample_table.map_or(0, |table| {
            table
                .columns
                .len()
                .min(crate::ui::frame::sample_strip::MAX_STRIP_COLUMNS)
        });
        let samples = view
            .tracks
            .iter()
            .map(|track_id| {
                let sample = sample_table.and_then(|table| {
                    self.track_sample(table, crate::ui::TrackFrameKey::Alignment(*track_id))
                        .filter(|sample| table.row(sample).is_some())
                });
                (*track_id, sample)
            })
            .collect::<Vec<_>>();
        let sample_of = |track_id: TrackId| {
            samples
                .iter()
                .find(|(other, _)| *other == track_id)
                .and_then(|(_, sample)| sample.clone())
        };
        let mut rows = Vec::with_capacity(view.tracks.len());
        // A row for every alignment file: a hidden one is a strip and is not counted.
        for choice in all_rows.iter().filter(|row| row.alignment) {
            let track_id = &choice.track_id;
            if !choice.shown {
                rows.push(SplicingRowFrame {
                    track_id: choice.track_id,
                    height: None,
                    sample: None,
                    hidden: true,
                    name: choice.name.clone(),
                    state: CountsState::Loading,
                });
                continue;
            }
            let Some(track) = self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == *track_id)
            else {
                continue;
            };
            let name = track.config.name.clone();
            let Some(contig) = track.dictionary.as_ref().and_then(|dictionary| {
                rgv_core::contig_spellings(&view.contig)
                    .into_iter()
                    .find_map(|spelling| dictionary.id_by_name(&spelling))
            }) else {
                rows.push(SplicingRowFrame {
                    track_id: *track_id,
                    height: None,
                    sample: sample_of(*track_id),
                    hidden: false,
                    name,
                    state: if track.dictionary.is_some() {
                        CountsState::Failed(format!("this file has no {}", view.contig).into())
                    } else {
                        CountsState::Loading
                    },
                });
                continue;
            };
            let filters = self.alignment_filters_for_track(*track_id);
            let eligibility = rgv_session::alignment::coverage::alignment_coverage_eligibility(
                &filters,
                &track.active_filters,
            )
            .eligibility;
            let options = rgv_hts::QueryOptions {
                include_secondary: eligibility.include_secondary,
                include_supplementary: eligibility.include_supplementary,
                filter: eligibility.filter,
                overlapping_mate_policy: eligibility.overlapping_mate_policy,
                minimum_junction_flank: filters.minimum_junction_flank,
                ..rgv_hts::QueryOptions::default()
            };
            let key = CountsKey {
                track_id: *track_id,
                contig,
                start: shown.0,
                end: shown.1,
                filters: options.fingerprint(),
            };
            if self.splice_counts.state(&key).is_none() {
                let (path, open_options) =
                    rgv_session::alignment::track::alignment_source_open_request(
                        &track.config,
                        reference_path.clone(),
                        remote_reference_index_url.clone(),
                    );
                self.splice_counts.ensure(CountsRequest {
                    key: key.clone(),
                    path,
                    open_options,
                    options,
                });
            }
            rows.push(SplicingRowFrame {
                track_id: *track_id,
                height: view
                    .row_heights
                    .iter()
                    .find(|(row, _)| row == track_id)
                    .map(|(_, height)| *height),
                sample: sample_of(*track_id),
                hidden: false,
                name,
                state: self
                    .splice_counts
                    .state(&key)
                    .cloned()
                    .unwrap_or(CountsState::Loading),
            });
        }
        self.splice_annotations.poll();
        let mut annotations = Vec::with_capacity(view.annotations.len());
        for choice in all_rows.iter().filter(|row| !row.alignment) {
            let track_id = &choice.track_id;
            if !choice.shown {
                annotations.push(SplicingAnnotationFrame {
                    track_id: choice.track_id,
                    hidden: true,
                    name: choice.name.clone(),
                    state: FeaturesState::Loading,
                });
                continue;
            }
            let Some(track) = self
                .session
                .tracks
                .tracks()
                .iter()
                .find(|track| track.id == *track_id)
            else {
                continue;
            };
            let Some(kind) =
                crate::sources::track_spec_kind(track.kind, &track.source, track.format)
            else {
                continue;
            };
            let path = crate::sources::source_path(&track.source);
            let key = FeaturesKey {
                track_id: *track_id,
                path: path.clone(),
                contig: view.contig.clone(),
                start: shown.0,
                end: shown.1,
            };
            if self.splice_annotations.state(&key).is_none() {
                self.splice_annotations.ensure(FeaturesRequest {
                    key: key.clone(),
                    specification: rgv_engine::TrackSpec {
                        id: track.id,
                        name: track.name.clone(),
                        path,
                        kind,
                        index_url: track.remote_index_url.clone(),
                    },
                    remote: crate::sources::remote_range_config(),
                });
            }
            annotations.push(SplicingAnnotationFrame {
                track_id: *track_id,
                hidden: false,
                name: track.name.clone(),
                state: self
                    .splice_annotations
                    .state(&key)
                    .cloned()
                    .unwrap_or(FeaturesState::Loading),
            });
        }
        let reference = self.splicing_reference(
            &view,
            shown,
            reference_path.as_deref(),
            remote_reference_index_url.as_deref(),
        );
        let strip_columns = if rows.iter().any(|row| row.sample.is_some()) {
            table_columns
        } else {
            0
        };
        Some(SplicingFrame {
            view,
            shown,
            rows,
            strip_columns,
            groups: self
                .session
                .track_presentation
                .groups
                .iter()
                .filter(|group| group.channel == TrackChannel::Annotation)
                .map(|group| {
                    (
                        group.label.clone(),
                        group
                            .members
                            .iter()
                            .copied()
                            .filter(|member| all_rows.iter().any(|row| row.track_id == *member))
                            .collect::<Vec<_>>(),
                    )
                })
                .filter(|(_, members)| !members.is_empty())
                .collect(),
            annotations,
            all_rows,
            reference,
        })
    }

    /// The reference bases of the gene's span, read once and kept while that gene is compared.
    ///
    /// They are read on a thread of their own, as the counts are: a reference on a paired server
    /// or at a URL can take seconds, and the window does not wait for it. Until they arrive
    /// (and if they cannot be read) the comparison is drawn without its sequence and motifs.
    fn splicing_reference(
        &self,
        view: &SplicingView,
        shown: (u64, u64),
        reference_path: Option<&std::path::Path>,
        remote_index_url: Option<&str>,
    ) -> Option<std::sync::Arc<Vec<u8>>> {
        let path = reference_path?;
        let id = egui::Id::new("splicing-comparison-reference");
        let key = (path.to_path_buf(), view.contig.clone(), shown.0, shown.1);
        if let Some(held) = self
            .egui_context
            .data(|data| data.get_temp::<std::sync::Arc<HeldReference>>(id))
            && held.key == key
        {
            return held
                .bases
                .lock()
                .ok()
                .and_then(|bases| bases.as_ref().cloned());
        }
        let held = std::sync::Arc::new(HeldReference {
            key,
            bases: std::sync::Mutex::new(None),
        });
        self.egui_context.data_mut(|data| {
            data.insert_temp(id, std::sync::Arc::clone(&held));
        });
        if shown.1.saturating_sub(shown.0) > MAXIMUM_REFERENCE_SPAN {
            return None;
        }
        let options = rgv_hts::FastaOpenOptions {
            remote_index_url: remote_index_url.map(str::to_owned),
            remote_range: crate::sources::remote_range_config(),
            ..rgv_hts::FastaOpenOptions::default()
        };
        let context = self.egui_context.clone();
        let (path, contig, start, end) = held.key.clone();
        let spawned = std::thread::Builder::new()
            .name("rgv-splicing-reference".to_owned())
            .spawn(
                move || match read_gene_reference(&path, &options, &contig, start, end) {
                    Ok(bases) => {
                        if let Ok(mut slot) = held.bases.lock() {
                            *slot = Some(std::sync::Arc::new(bases));
                        }
                        context.request_repaint();
                    }
                    Err(error) => tracing::warn!(
                        reference = %path.display(),
                        %contig,
                        start,
                        end,
                        %error,
                        "the splicing comparison is shown without its reference sequence"
                    ),
                },
            );
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start reading the splicing comparison's reference");
        }
        None
    }

    pub(crate) fn apply_splicing_request(&mut self, request: SplicingRequest) {
        match request {
            SplicingRequest::MinimumReads(minimum) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    view.minimum_reads = minimum.clamp(1, 1_000_000);
                }
            }
            SplicingRequest::SharedScale(shared) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    view.shared_scale = shared;
                }
            }
            SplicingRequest::Squeeze(squeeze) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    view.squeeze = squeeze;
                }
            }
            SplicingRequest::Flank(flank) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    view.flank = flank.min(SplicingView::MAXIMUM_FLANK);
                }
            }
            SplicingRequest::RowShown(track_id, shown) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    view.set_row_hidden(track_id, !shown);
                }
            }
            SplicingRequest::RowsShown(track_ids, shown) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    for track_id in track_ids {
                        view.set_row_hidden(track_id, !shown);
                    }
                }
            }
            SplicingRequest::RowHeight(track_id, height) => {
                if let Some(view) = self.session.tabs.current_splicing_mut() {
                    let height = height.clamp(
                        super::scene::ROW_HEIGHT_RANGE.0,
                        super::scene::ROW_HEIGHT_RANGE.1,
                    );
                    view.row_heights.retain(|(row, _)| *row != track_id);
                    view.row_heights.push((track_id, height));
                }
            }
            SplicingRequest::RowMoved { track_id, before } => {
                // The order of rows is the order of the document's tracks, which every tab
                // shares: the move goes through the same path as a drag in a tab of tracks.
                let node = |track_id| PresentationNodeId::Track {
                    channel: TrackChannel::Annotation,
                    track_id,
                };
                if let Err(error) = self.apply_track_intents(&[rgv_core::TrackIntent::MoveNode {
                    target: node(track_id),
                    before: before.map(node),
                }]) {
                    self.report_error(error.to_string());
                }
            }
            SplicingRequest::RowRenamed(track_id, name) => {
                // The same path a rename in a tab of tracks takes, so it can be undone.
                let renamed = crate::action::translate::track_label_actions(
                    &self.session,
                    track_id,
                    crate::action::translate::TrackLabelEdit::Name(name),
                )
                .and_then(|actions| {
                    for action in actions {
                        self.apply_action(action)?;
                    }
                    Ok(())
                });
                if let Err(error) = renamed {
                    self.report_error(error.to_string());
                }
            }
            SplicingRequest::RowSettings {
                track_id,
                alignment,
            } => {
                self.egui_context.data_mut(|data| {
                    data.insert_temp(
                        crate::ui::alignment_display_side_id(),
                        crate::ui::AlignmentDisplaySide::Summaries,
                    );
                });
                self.open_panel = Some(crate::UiPanel::TrackSettings(if alignment {
                    crate::ui::TrackFrameKey::Alignment(track_id)
                } else {
                    crate::ui::TrackFrameKey::Auxiliary(track_id)
                }));
            }
            SplicingRequest::Retry => {
                self.splice_counts.forget_failures();
                self.splice_annotations.forget_failures();
            }
            SplicingRequest::ExportSvg(svg) => {
                let name = self
                    .session
                    .tabs
                    .current_splicing()
                    .map_or_else(|| "splicing".to_owned(), |view| view.gene.clone());
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(format!("{name}-splicing.svg"))
                    .add_filter("SVG", &["svg"])
                    .save_file()
                {
                    match std::fs::write(&path, svg) {
                        Ok(()) => {
                            self.session.data_status =
                                format!("Wrote the comparison to {}", path.display());
                        }
                        Err(error) => self
                            .report_error(format!("Could not write {}: {error}", path.display())),
                    }
                }
            }
            SplicingRequest::OpenJunction {
                start,
                end,
                row,
                reads,
            } => {
                if let Err(error) = self.open_junction_in_tracks_tab(start, end, row, reads) {
                    self.report_error(error.to_string());
                }
            }
        }
        self.session.bump_workspace_revision();
        self.window.request_redraw();
    }

    /// Opens a tab of tracks beside the comparison, on the junction with a margin either side,
    /// hiding what the tab the comparison was opened from hid. The junction is selected
    /// there in the lane of the sample whose arc was clicked, that sample is brought to the
    /// top, and the tab is named after the junction.
    fn open_junction_in_tracks_tab(
        &mut self,
        start: u64,
        end: u64,
        row: usize,
        reads: u32,
    ) -> Result<()> {
        let view = self
            .session
            .tabs
            .current_splicing()
            .cloned()
            .context("no comparison is on screen")?;
        // The tab of tracks shows the rows the comparison shows.
        let origin = view.rows.clone().unwrap_or_else(|| {
            self.splicing_origin_visibility
                .get(&self.session.tabs.current_id())
                .cloned()
                .unwrap_or_default()
        });
        let margin = ((end - start) / 4).max(200);
        let locus = format!(
            "{}:{}-{}",
            view.contig,
            start.saturating_sub(margin) + 1,
            end + margin
        );
        self.before_tab_change();
        let change = self
            .session
            .tabs
            .open_tracks(&mut self.session.panels, origin);
        self.after_tab_change(change, "junction opened in a tab of tracks");
        let panel_id = self.session.panels.active().id;
        if let Some(track_id) = view.tracks.get(row).copied() {
            let sample = self
                .session
                .alignment_tracks
                .iter()
                .find(|track| track.config.id == track_id)
                .map_or_else(
                    || "this sample".to_owned(),
                    |track| track.config.name.clone(),
                );
            self.session.panels.active_mut().followed_junction =
                Some(crate::workspace::panels::FollowedJunction {
                    start,
                    end,
                    track_id,
                    sample,
                    reads,
                    brought_to_top: false,
                });
        }
        // The comparison draws junctions the lanes would hide as weak; this one is drawn.
        self.session.panels.active_mut().kept_junction = Some((start, end));
        let index = self.session.tabs.current_index();
        self.rename_tab(index, Some(junction_tab_name(&view, start, end)));
        self.navigate_to_locus(panel_id, &locus)
    }

    /// Opens a junction of the comparison on screen as a click on its arc in `track_id`'s row
    /// does, with the reads that row counted there.
    pub(crate) fn open_counted_junction(
        &mut self,
        track_id: TrackId,
        start: u64,
        end: u64,
    ) -> Result<()> {
        let frame = self
            .prepare_splicing_frame()
            .context("the tab on screen is not a splicing comparison")?;
        let row = frame
            .view
            .tracks
            .iter()
            .position(|id| *id == track_id)
            .context("that track has no row in the comparison")?;
        // The frame's rows include the hidden ones, so the row is found by its track.
        let reads = match frame
            .rows
            .iter()
            .find(|row| row.track_id == track_id)
            .map(|row| &row.state)
        {
            Some(CountsState::Ready(counts)) => counts
                .junctions
                .iter()
                .find(|junction| junction.start == start && junction.end == end)
                .map(|junction| junction.depth)
                .context("that row counted no such junction")?,
            _ => anyhow::bail!("that row's counts have not arrived"),
        };
        self.open_junction_in_tracks_tab(start, end, row, reads)
    }

    /// Finishes opening a junction from a comparison, once the tab's first layout and its
    /// Sashimi lanes exist: the clicked sample's rows are brought to the top of their
    /// sections, and the junction is selected in that sample's lane exactly as a click on
    /// its arc there selects it, so it is picked out and a click anywhere else lets it go.
    pub(crate) fn bring_followed_sample_to_top(&mut self) {
        let panel = self.session.panels.active();
        let Some(followed) = panel.followed_junction.clone() else {
            return;
        };
        if !panel.navigation_presentation.is_interactive() {
            return;
        }
        let track_id = followed.track_id;
        if !followed.brought_to_top {
            // How far a pane must scroll for the sample's row to stand at its top.
            let offset = |pane: &crate::ui::PaneLayoutSnapshot, scroll: f32| {
                pane.items
                    .iter()
                    .find(|item| {
                        matches!(item.id, PresentationNodeId::Track { track_id: id, .. } if id == track_id)
                    })
                    .map(|item| (scroll + item.row_rect.top() - pane.pane_rect.top()).max(0.0))
            };
            let annotation = offset(
                &panel.pane_layout.annotation,
                panel.pane_layout.annotation.scroll_points,
            );
            let reads = offset(
                &panel.pane_layout.reads,
                panel.pane_layout.reads.stack_scroll_points,
            );
            if annotation.is_none() && reads.is_none() {
                // Not laid out yet; the next frame asks again.
                return;
            }
            if let Some(annotation) = annotation {
                self.session.panels.annotation_scroll_points =
                    annotation.min(crate::workspace::panels::maximum_annotation_scroll_points(
                        &self.session.panels,
                    ));
            }
            let panel = self.session.panels.active_mut();
            if let Some(reads) = reads {
                let maximum = (panel.pane_layout.reads.content_bottom
                    - panel.pane_layout.reads.pane_rect.bottom())
                .max(0.0);
                panel.read_stack_scroll_points = reads.min(maximum);
            }
            if let Some(followed) = panel.followed_junction.as_mut() {
                followed.brought_to_top = true;
            }
            self.rebuild_all_panel_displays();
            self.mark_display_dirty("followed junction's sample brought to the top");
            self.window.request_redraw();
        }
        // The lane says which strand it draws the junction under; until the lane is there
        // the selection waits. A lane that does not show the junction leaves nothing to select.
        let panel_id = self.session.panels.active().id;
        let Some(presentation) = self.sashimi_presentation(panel_id, track_id) else {
            return;
        };
        let component = presentation
            .table
            .get(followed.start, followed.end)
            .filter(|junction| !junction.weak && !junction.filtered)
            .map(|junction| match junction.strand {
                rgv_model::JunctionStrand::Positive => crate::JunctionArcComponent::Positive,
                rgv_model::JunctionStrand::Negative => crate::JunctionArcComponent::Negative,
                rgv_model::JunctionStrand::Unknown => crate::JunctionArcComponent::Unknown,
            });
        let panel = self.session.panels.active_mut();
        panel.followed_junction = None;
        if let Some(component) = component {
            panel.selected_alignment_track = Some(track_id);
            panel.selected_junction = Some((followed.start, followed.end));
            panel.selected_junction_component = Some(component);
            self.prepare_alignment_scene_frame();
            self.mark_display_dirty("followed junction selected");
            self.window.request_redraw();
        }
    }
}

/// What a tab opened on a junction is called: the gene and the exons the junction joins,
/// numbered along the transcript, or where it starts when it joins no two known exons.
pub(crate) fn junction_tab_name(view: &SplicingView, start: u64, end: u64) -> String {
    let exons = super::axis::merged_exons((view.start, view.end), &view.exons);
    let forward = view.forward != Some(false);
    let number = |index: usize| {
        if forward {
            index + 1
        } else {
            exons.len() - index
        }
    };
    let left = exons.iter().position(|exon| exon.1 == start);
    let right = exons.iter().position(|exon| exon.0 == end);
    match (left, right) {
        (Some(left), Some(right)) => {
            let (from, to) = if forward {
                (number(left), number(right))
            } else {
                (number(right), number(left))
            };
            format!("{} \u{b7} exons {from} to {to}", view.gene)
        }
        _ => format!(
            "{} \u{b7} junction {}:{}",
            view.gene,
            view.contig,
            start + 1
        ),
    }
}

fn color(rgb: Rgb) -> egui::Color32 {
    egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// Paints `scene` with its top-left corner at `origin`. With junctions picked out, those
/// are drawn a little heavier in every row and every other arc faded, as the inline
/// Sashimi lane shows the junction under the pointer.
fn paint_scene(
    painter: &egui::Painter,
    origin: egui::Pos2,
    scene: &SplicingScene,
    picked: &[(u64, u64)],
) {
    let at = |point: [f32; 2]| origin + egui::vec2(point[0], point[1]);
    for shape in &scene.shapes {
        match shape {
            Shape::Rect {
                min,
                size,
                radius,
                fill,
                stroke,
                opacity,
            } => {
                let rect = egui::Rect::from_min_size(at(*min), egui::vec2(size[0], size[1]));
                if let Some(fill) = fill {
                    painter.rect_filled(rect, *radius, color(*fill).gamma_multiply(*opacity));
                }
                if let Some(stroke) = stroke {
                    painter.rect_stroke(
                        rect,
                        *radius,
                        egui::Stroke::new(1.0, color(*stroke)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            Shape::Area {
                top,
                baseline,
                fill,
                opacity,
            } => {
                // A strip of quads between the line and its baseline: the area is not convex.
                let fill = color(*fill).gamma_multiply(*opacity);
                let mut mesh = egui::Mesh::default();
                for point in top {
                    mesh.colored_vertex(at(*point), fill);
                    mesh.colored_vertex(at([point[0], *baseline]), fill);
                }
                for index in 0..top.len().saturating_sub(1) as u32 {
                    let base = index * 2;
                    mesh.add_triangle(base, base + 1, base + 2);
                    mesh.add_triangle(base + 1, base + 3, base + 2);
                }
                painter.add(egui::Shape::mesh(mesh));
            }
            Shape::Line {
                from,
                to,
                color: line,
                width,
            } => {
                painter.line_segment(
                    [at(*from), at(*to)],
                    egui::Stroke::new(*width, color(*line)),
                );
            }
            Shape::Arc {
                from,
                control,
                to,
                color: arc,
                width,
                junction,
            } => {
                let (width, stroke) = if picked.is_empty() {
                    (*width, color(*arc))
                } else if picked.contains(junction) {
                    (*width + 1.5, color(*arc))
                } else {
                    (*width, color(*arc).gamma_multiply(0.22))
                };
                painter.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
                    [at(*from), at(*control), at(*to)],
                    false,
                    egui::Color32::TRANSPARENT,
                    egui::Stroke::new(width, stroke),
                ));
            }
            Shape::Text {
                at: position,
                text,
                size,
                anchor,
                color: text_color,
                mono,
                bold,
            } => {
                let font = if *mono {
                    egui::FontId::monospace(*size)
                } else if *bold {
                    crate::theme::medium_font(painter.ctx(), *size)
                } else {
                    egui::FontId::proportional(*size)
                };
                // The scene places text by its baseline; egui by the box, a little lower.
                painter.text(
                    at([position[0], position[1] + size * 0.25]),
                    match anchor {
                        Anchor::Start => egui::Align2::LEFT_BOTTOM,
                        Anchor::Middle => egui::Align2::CENTER_BOTTOM,
                        Anchor::End => egui::Align2::RIGHT_BOTTOM,
                    },
                    text,
                    font,
                    color(*text_color),
                );
            }
        }
    }
}

/// One row of the comparison as its controls are placed: whose it is and where.
struct RowSpot<'a> {
    track_id: TrackId,
    name: &'a str,
    /// A sample's row; otherwise an annotation's.
    alignment: bool,
    /// The row is hidden and drawn as a strip.
    hidden: bool,
    top: f32,
    bottom: f32,
}

/// The controls of each row, over the names the scene has drawn: an eye that hides the row, a
/// settings button, the name itself (dragged to reorder, right-clicked for a menu) and, on a
/// sample's row, the bottom edge that resizes it. They are the pieces the track sidebar is
/// made of. Returns what was asked for, if anything.
#[allow(clippy::too_many_lines)]
fn show_row_controls(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    origin: egui::Pos2,
    scene: &SplicingScene,
    frame: &SplicingFrame,
) -> Option<SplicingRequest> {
    use crate::ui::tracks::controls::{
        ResizeEdgeEvent, context_menu_at_once, eye_button, rename_editor, resize_edge,
        row_name_events, row_name_response, settings_button,
    };
    let mut request = None;
    // The row whose name is being edited: its track, the text so far, and whether the editor
    // has yet to take the focus.
    let rename_id = egui::Id::new("splicing-row-rename");
    let mut renaming = ui.data(|data| data.get_temp::<(TrackId, String, bool)>(rename_id));
    let spots = frame
        .rows
        .iter()
        .zip(&scene.rows)
        .map(|(row, bounds)| RowSpot {
            track_id: row.track_id,
            name: &row.name,
            alignment: true,
            hidden: row.hidden,
            top: bounds[0],
            bottom: bounds[1],
        })
        .chain(
            frame
                .annotations
                .iter()
                .zip(&scene.annotation_rows)
                .map(|(row, bounds)| RowSpot {
                    track_id: row.track_id,
                    name: &row.name,
                    alignment: false,
                    hidden: row.hidden,
                    top: bounds[0],
                    bottom: bounds[1],
                }),
        )
        .collect::<Vec<_>>();
    // Where a row let go at `pointer` would land: before the first row of its kind whose
    // middle is below the pointer, or last.
    let landing = |moved: &RowSpot<'_>, pointer: egui::Pos2| {
        spots
            .iter()
            .filter(|other| other.alignment == moved.alignment && other.track_id != moved.track_id)
            .find(|other| pointer.y < origin.y + (other.top + other.bottom) * 0.5)
    };
    let gutter_right = origin.x + GUTTER_WIDTH;
    for spot in &spots {
        let id = egui::Id::new(("splicing-row", spot.track_id));
        let row = egui::Rect::from_min_max(
            egui::pos2(origin.x, origin.y + spot.top),
            egui::pos2(gutter_right, origin.y + spot.bottom),
        );
        let header_y = row.top()
            + if spot.hidden {
                13.0
            } else if spot.alignment {
                22.0
            } else {
                20.0
            };
        let settings_rect = egui::Rect::from_center_size(
            egui::pos2(gutter_right - 16.0, header_y),
            egui::vec2(18.0, 18.0),
        );
        let eye_rect = egui::Rect::from_center_size(
            egui::pos2(gutter_right - 38.0, header_y),
            egui::vec2(16.0, 16.0),
        );
        // The name stops short of the sample strip, where there is one.
        let strip_width = crate::ui::frame::sample_strip::strip_width(frame.strip_columns);
        let name_rect = egui::Rect::from_min_max(
            egui::pos2(row.left() + 4.0, row.top() + 6.0),
            egui::pos2(
                eye_rect.left() - 4.0 - strip_width,
                row.top() + if spot.hidden { 24.0 } else { 38.0 },
            ),
        )
        .intersect(row);
        let settings = SplicingRequest::RowSettings {
            track_id: spot.track_id,
            alignment: spot.alignment,
        };
        let renaming_this = renaming
            .as_ref()
            .is_some_and(|(track_id, _, _)| *track_id == spot.track_id);
        let name = row_name_response(ui, name_rect, id.with("name"), renaming_this);
        let events = row_name_events(ui, &name, renaming_this, name_rect, true);
        if events.rename_by_double_click {
            renaming = Some((spot.track_id, spot.name.to_owned(), true));
        }
        if renaming_this && let Some((_, draft, request_focus)) = renaming.as_mut() {
            let editor = egui::Rect::from_min_max(
                egui::pos2(
                    row.left() + if spot.alignment { 30.0 } else { 12.0 },
                    header_y - 11.0,
                ),
                egui::pos2(eye_rect.left() - 6.0, header_y + 11.0),
            );
            // Over the name the scene has written.
            ui.painter()
                .rect_filled(editor.expand(2.0), 2.0, ui.visuals().panel_fill.to_opaque());
            if let Some(entered) = rename_editor(
                ui,
                editor,
                id.with("rename"),
                draft,
                request_focus,
                egui::FontId::proportional(13.0),
            ) {
                if let Some(entered) = entered.filter(|entered| entered != spot.name) {
                    request = Some(SplicingRequest::RowRenamed(spot.track_id, entered));
                }
                renaming = None;
            }
        }
        if let Some(pointer) = events.carried {
            // A line where the row would land.
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let y = landing(spot, pointer).map_or_else(
                || {
                    spots
                        .iter()
                        .filter(|other| other.alignment == spot.alignment)
                        .map(|other| origin.y + other.bottom)
                        .fold(row.bottom(), f32::max)
                },
                |before| origin.y + before.top,
            );
            ui.painter().hline(
                origin.x..=origin.x + scene.size[0],
                y,
                egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
            );
        }
        if let Some(pointer) = events.dropped {
            request = Some(SplicingRequest::RowMoved {
                track_id: spot.track_id,
                before: landing(spot, pointer).map(|before| before.track_id),
            });
        }
        context_menu_at_once(ui, &name, |ui| {
            if ui.button("Rename…").clicked() {
                renaming = Some((spot.track_id, spot.name.to_owned(), true));
                ui.close();
            }
            if ui
                .button(if spot.hidden { "Show Row" } else { "Hide Row" })
                .clicked()
            {
                request = Some(SplicingRequest::RowShown(spot.track_id, spot.hidden));
                ui.close();
            }
            if ui.button("Display Settings…").clicked() {
                request = Some(settings.clone());
                ui.close();
            }
        });
        name.on_hover_text(format!(
            "{}\nDrag to reorder, double-click to rename, right-click for more",
            spot.name
        ));
        if eye_button(
            ui,
            painter,
            eye_rect,
            id.with("eye"),
            spot.hidden,
            format!(
                "{} row {}",
                spot.name,
                if spot.hidden { "hidden" } else { "visible" }
            ),
        )
        .on_hover_text(if spot.hidden {
            "Show this row"
        } else {
            "Hide this row"
        })
        .clicked()
        {
            request = Some(SplicingRequest::RowShown(spot.track_id, spot.hidden));
        }
        if settings_button(ui, painter, settings_rect, id.with("settings"), spot.name)
            .on_hover_text("Display settings")
            .clicked()
        {
            request = Some(settings);
        }
        if !spot.alignment || spot.hidden {
            continue;
        }
        // A sample's row is resized by its bottom edge. The height being dragged to is kept
        // while the drag goes on, since each change lays the rows out again.
        let handle = egui::Rect::from_min_max(
            egui::pos2(row.left(), row.bottom() - 5.0),
            egui::pos2(gutter_right, row.bottom() + 5.0),
        );
        let dragged_id = id.with("dragged-height");
        for event in resize_edge(
            ui,
            painter,
            handle,
            id.with("resize"),
            format!("Resize the row of {}", spot.name),
        ) {
            let current = ui
                .data(|data| data.get_temp::<f32>(dragged_id))
                .unwrap_or(spot.bottom - spot.top);
            let next = match event {
                ResizeEdgeEvent::Started => Some(spot.bottom - spot.top),
                ResizeEdgeEvent::Dragged(delta) | ResizeEdgeEvent::Keyboard(delta) => {
                    Some(current + delta)
                }
                ResizeEdgeEvent::Stopped => None,
            };
            match next {
                Some(height) => {
                    ui.data_mut(|data| data.insert_temp(dragged_id, height));
                    if (height - (spot.bottom - spot.top)).abs() > f32::EPSILON {
                        request = Some(SplicingRequest::RowHeight(spot.track_id, height));
                    }
                }
                None => ui.data_mut(|data| data.remove::<f32>(dragged_id)),
            }
        }
    }
    ui.data_mut(|data| match renaming {
        Some(state) => {
            data.insert_temp(rename_id, state);
        }
        None => data.remove::<(TrackId, String, bool)>(rename_id),
    });
    request
}

/// The colour of a sample: by its place among every alignment file of the document in the order
/// they were opened, so a sample keeps its colour when rows are hidden or reordered.
pub(super) fn sample_color(frame: &SplicingFrame, track_id: TrackId, otherwise: usize) -> Rgb {
    let mut samples = frame
        .all_rows
        .iter()
        .filter(|row| row.alignment)
        .map(|row| row.track_id)
        .collect::<Vec<_>>();
    samples.sort_unstable();
    let index = samples
        .iter()
        .position(|other| *other == track_id)
        .unwrap_or(otherwise);
    SAMPLE_COLORS[index % SAMPLE_COLORS.len()]
}

/// The rows of a frame as the scene takes them.
fn scene_rows(frame: &SplicingFrame) -> Vec<Row<'_>> {
    frame
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| Row {
            height: row.height,
            name: &row.name,
            color: sample_color(frame, row.track_id, index),
            data: match &row.state {
                _ if row.hidden => RowData::Hidden,
                CountsState::Loading => RowData::Loading,
                CountsState::Failed(message) => RowData::Failed(message),
                CountsState::Ready(counts) => RowData::Ready(counts),
            },
        })
        .collect()
}

/// The annotation rows of a frame as the scene takes them.
fn scene_annotation_rows(frame: &SplicingFrame) -> Vec<AnnotationRow<'_>> {
    frame
        .annotations
        .iter()
        .map(|row| AnnotationRow {
            name: &row.name,
            data: match &row.state {
                _ if row.hidden => AnnotationData::Hidden,
                FeaturesState::Loading => AnnotationData::Loading,
                FeaturesState::Failed(message) => AnnotationData::Failed(message),
                FeaturesState::Ready(found) => AnnotationData::Ready {
                    features: &found.features,
                    truncated: found.truncated,
                },
            },
        })
        .collect()
}

fn gene_model(view: &SplicingView, shown: (u64, u64)) -> GeneModel {
    GeneModel {
        name: view.gene.clone(),
        contig: view.contig.clone(),
        start: view.start,
        end: view.end,
        shown,
        forward: view.forward,
        exons: view.exons.clone(),
        coding: view.coding,
    }
}

/// Draws the comparison over the track area, with its own controls along the top, and returns
/// what those controls asked for.
#[allow(clippy::too_many_lines)]
pub(crate) fn show_splicing_tab(
    ui: &egui::Ui,
    frame: &SplicingFrame,
    tab_strip_shown: bool,
) -> Option<SplicingRequest> {
    let mut request = None;
    {
        let screen = ui.ctx().content_rect();
        let top = crate::ui::MENU_HEIGHT
            + if tab_strip_shown {
                crate::ui::frame::tab_strip::TAB_STRIP_HEIGHT
            } else {
                0.0
            };
        // The right-hand panel stays in view beside the comparison, for a row's settings.
        let right = ui
            .ctx()
            .data(|data| data.get_temp::<egui::Rect>(properties_panel_rect_id()))
            .map_or(screen.right(), |panel| {
                panel.left().clamp(screen.left() + 200.0, screen.right())
            });
        let area = egui::Rect::from_min_max(
            egui::pos2(screen.left(), screen.top() + top),
            egui::pos2(right, screen.bottom() - crate::ui::STATUS_HEIGHT),
        );
        if area.height() < 40.0 || area.width() < 200.0 {
            return None;
        }
        let palette = if ui.visuals().dark_mode {
            Palette::DARK
        } else {
            Palette::LIGHT
        };
        let options = SceneOptions {
            minimum_reads: frame.view.minimum_reads,
            shared_scale: frame.view.shared_scale,
            squeeze: frame.view.squeeze,
            // A sample's name is cut shorter where the sample strip stands beside it.
            name_characters: if frame.strip_columns == 0 {
                super::scene::NAME_CHARACTERS
            } else {
                (((GUTTER_WIDTH
                    - ROW_BUTTONS_WIDTH
                    - crate::ui::frame::sample_strip::strip_width(frame.strip_columns)
                    - 38.0)
                    / 7.6) as usize)
                    .clamp(6, super::scene::NAME_CHARACTERS)
            },
        };
        let gene = gene_model(&frame.view, frame.shown);
        let rows = scene_rows(frame);
        let annotation_rows = scene_annotation_rows(frame);
        let loading = frame
            .rows
            .iter()
            .any(|row| !row.hidden && matches!(row.state, CountsState::Loading));
        let reading = frame
            .annotations
            .iter()
            .any(|row| !row.hidden && matches!(row.state, FeaturesState::Loading));
        let failed = frame
            .rows
            .iter()
            .any(|row| !row.hidden && matches!(row.state, CountsState::Failed(_)))
            || frame
                .annotations
                .iter()
                .any(|row| !row.hidden && matches!(row.state, FeaturesState::Failed(_)));
        // The bar runs the width of the window, over the toolbar it stands in for; the plot
        // under it stops at the right-hand panel. They are two areas, so that the panel beside
        // the plot still takes the pointer.
        let bar = egui::Rect::from_min_max(
            area.min,
            egui::pos2(screen.right(), area.top() + crate::ui::NAVIGATION_HEIGHT),
        );
        let (camera_id, mut camera, button_zoom, export_clicked) =
            egui::Area::new(egui::Id::new("splicing-comparison-bar"))
                .order(egui::Order::Middle)
                // No fade: the window repaints on demand, and a fade left half done shows the
                // toolbar underneath through the comparison.
                .fade_in(false)
                .fixed_pos(bar.min)
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(bar);
                    // The whole bar takes the pointer, so nothing reaches the toolbar under it.
                    let (_, _swallow) =
                        ui.allocate_exact_size(bar.size(), egui::Sense::click_and_drag());
                    // Opaque: the toolbar underneath must not show through.
                    ui.painter()
                        .rect_filled(bar, 0.0, ui.visuals().panel_fill.to_opaque());
                    let mut bar_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(bar.shrink2(egui::vec2(12.0, 4.0)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    let bar_ui = &mut bar_ui;
                    bar_ui.label(egui::RichText::new(&frame.view.gene).strong());
                    bar_ui.label(
                        egui::RichText::new(format!(
                            "{}:{}-{}",
                            frame.view.contig,
                            grouped(frame.view.start + 1),
                            grouped(frame.view.end)
                        ))
                        .monospace()
                        .weak(),
                    );
                    bar_ui.separator();
                    // Where the controls do not fit beside Export, the two drawing choices
                    // go into a menu and the longest label is shortened. Their full width is
                    // remembered from when they were last laid out in full.
                    let full_width_id = egui::Id::new("splicing-bar-full-width");
                    let room = bar.width() - 24.0 - 130.0;
                    let compact = bar_ui
                        .ctx()
                        .data(|data| data.get_temp::<f32>(full_width_id))
                        .is_some_and(|full| full > room);
                    bar_ui
                        .label(if compact {
                            "Min reads"
                        } else {
                            "Minimum junction reads"
                        })
                        .on_hover_text("Junctions with fewer reads than this are not drawn");
                    let mut minimum = frame.view.minimum_reads;
                    if bar_ui
                        .add(
                            egui::DragValue::new(&mut minimum)
                                .range(1..=1_000_000)
                                .speed(1.0),
                        )
                        .changed()
                    {
                        request = Some(SplicingRequest::MinimumReads(minimum));
                    }
                    let drawing_choices =
                        |ui: &mut egui::Ui, request: &mut Option<SplicingRequest>| {
                            let mut shared = frame.view.shared_scale;
                            if ui
                                .checkbox(&mut shared, "Same scale")
                                .on_hover_text(
                                    "One depth scale and one arc-width scale for every sample, \
                                     so rows compare directly",
                                )
                                .changed()
                            {
                                *request = Some(SplicingRequest::SharedScale(shared));
                            }
                            let mut squeeze = frame.view.squeeze;
                            if ui.checkbox(&mut squeeze, "Squeeze introns").changed() {
                                *request = Some(SplicingRequest::Squeeze(squeeze));
                            }
                        };
                    if compact {
                        bar_ui.menu_button("View", |ui| drawing_choices(ui, &mut request));
                    } else {
                        drawing_choices(bar_ui, &mut request);
                    }
                    // The ground either side of the gene: what is upstream and downstream of it.
                    let flank_text = |flank: u64| {
                        if flank == 0 {
                            "None".to_owned()
                        } else {
                            super::scene::length_text(flank)
                        }
                    };
                    bar_ui.label("Flank");
                    // Typed or dragged, in kilobases. A drag is applied when it is let go, so
                    // the reads are counted once and not for every value passed through.
                    let pending_id = egui::Id::new("splicing-flank-pending");
                    let mut kilobases = bar_ui
                        .ctx()
                        .data(|data| data.get_temp::<f64>(pending_id))
                        .unwrap_or(frame.view.flank as f64 / 1.0e3);
                    let typed = bar_ui
                        .add(
                            egui::DragValue::new(&mut kilobases)
                                .range(0.0..=SplicingView::MAXIMUM_FLANK as f64 / 1.0e3)
                                .speed(0.25)
                                .max_decimals(3)
                                .suffix(" kb"),
                        )
                        .on_hover_text(
                            "Kilobases shown and counted either side of the gene. Click to type \
                         a value, or drag",
                        );
                    if typed.dragged() || typed.has_focus() {
                        bar_ui
                            .ctx()
                            .data_mut(|data| data.insert_temp(pending_id, kilobases));
                    } else if bar_ui
                        .ctx()
                        .data_mut(|data| data.remove_temp::<f64>(pending_id))
                        .is_some()
                        || typed.changed()
                    {
                        let flank = (kilobases * 1.0e3).round().max(0.0) as u64;
                        if flank != frame.view.flank {
                            request = Some(SplicingRequest::Flank(flank));
                        }
                    }
                    egui::ComboBox::from_id_salt("splicing-flank")
                        .selected_text("Presets")
                        .width(76.0)
                        .show_ui(bar_ui, |ui| {
                            for flank in FLANK_CHOICES {
                                if ui
                                    .selectable_label(frame.view.flank == flank, flank_text(flank))
                                    .clicked()
                                    && frame.view.flank != flank
                                {
                                    request = Some(SplicingRequest::Flank(flank));
                                }
                            }
                        })
                        .response
                        .on_hover_text(
                            "Bases shown and counted either side of the gene, for what happens \
                         upstream and downstream of it",
                        );
                    // Every track that can have a row, ticked while its row shows.
                    let hidden = frame.all_rows.iter().filter(|row| !row.shown).count();
                    bar_ui
                        .menu_button(
                            if hidden == 0 {
                                "Rows".to_owned()
                            } else {
                                format!("Rows · {hidden} hidden")
                            },
                            |ui| {
                                for (alignment, heading) in
                                    [(true, "Samples"), (false, "Annotations")]
                                {
                                    if frame.all_rows.iter().any(|row| row.alignment == alignment) {
                                        ui.label(egui::RichText::new(heading).weak());
                                    }
                                    for row in frame
                                        .all_rows
                                        .iter()
                                        .filter(|row| row.alignment == alignment)
                                    {
                                        let mut shown = row.shown;
                                        if ui.checkbox(&mut shown, &row.name).changed() {
                                            request = Some(SplicingRequest::RowShown(
                                                row.track_id,
                                                shown,
                                            ));
                                        }
                                    }
                                }
                                // A group of tracks is shown or hidden whole.
                                if !frame.groups.is_empty() {
                                    ui.separator();
                                    ui.label(egui::RichText::new("Groups").weak());
                                }
                                for (label, members) in &frame.groups {
                                    let mut shown = members.iter().all(|member| {
                                        frame
                                            .all_rows
                                            .iter()
                                            .any(|row| row.track_id == *member && row.shown)
                                    });
                                    if ui
                                        .checkbox(
                                            &mut shown,
                                            format!("{label} · {} tracks", members.len()),
                                        )
                                        .changed()
                                    {
                                        request = Some(SplicingRequest::RowsShown(
                                            members.clone(),
                                            shown,
                                        ));
                                    }
                                }
                            },
                        )
                        .response
                        .on_hover_text("Show or hide rows of the comparison");
                    if failed && bar_ui.button("Try again").clicked() {
                        request = Some(SplicingRequest::Retry);
                    }
                    if loading || reading {
                        bar_ui.add(egui::Spinner::new().size(14.0));
                    }
                    if loading {
                        bar_ui.label(egui::RichText::new("Counting reads…").weak());
                    }
                    // Zoom and pan along the gene. Scroll or pinch over the plot to zoom about the
                    // pointer, drag to move; these buttons do the same about the middle.
                    let camera_id = egui::Id::new((
                        "splicing-camera",
                        frame.view.gene.as_str(),
                        frame.shown.0,
                        frame.shown.1,
                    ));
                    let mut camera = ui
                        .ctx()
                        .data(|data| data.get_temp::<Camera>(camera_id))
                        .unwrap_or(Camera::WHOLE_GENE);
                    let mut button_zoom = 1.0_f32;
                    bar_ui.separator();
                    if bar_ui
                        .add_enabled(
                            camera.zoom > 1.0,
                            crate::ui::icons::IconButton::new(
                                crate::ui::icons::AppIcon::ZoomOut,
                                "Zoom out",
                            ),
                        )
                        .on_hover_text("Zoom out")
                        .clicked()
                    {
                        button_zoom = 1.0 / 1.6;
                    }
                    if bar_ui
                        .add(crate::ui::icons::IconButton::new(
                            crate::ui::icons::AppIcon::ZoomIn,
                            "Zoom in",
                        ))
                        .on_hover_text("Zoom in")
                        .clicked()
                    {
                        button_zoom = 1.6;
                    }
                    if bar_ui
                        .add_enabled(camera.zoom > 1.0, egui::Button::new("Fit"))
                        .on_hover_text("Show the whole gene again")
                        .clicked()
                    {
                        camera = Camera::WHOLE_GENE;
                    }
                    if !compact {
                        let full = bar_ui.min_rect().width();
                        bar_ui
                            .ctx()
                            .data_mut(|data| data.insert_temp(full_width_id, full));
                    }
                    let export = bar_ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled(!loading, egui::Button::new("Export SVG…"))
                                .on_hover_text("Save this figure as an SVG file")
                        })
                        .inner;
                    (camera_id, camera, button_zoom, export.clicked())
                })
                .inner;
        let plot = egui::Rect::from_min_max(egui::pos2(area.left(), bar.bottom()), area.max);
        egui::Area::new(egui::Id::new("splicing-comparison"))
            .order(egui::Order::Middle)
            .fade_in(false)
            .fixed_pos(plot.min)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(plot);
                // The whole plot takes the pointer, so nothing reaches the hidden tracks.
                let (_, _swallow) =
                    ui.allocate_exact_size(plot.size(), egui::Sense::click_and_drag());
                // Opaque: the tracks underneath must not show through.
                ui.painter()
                    .rect_filled(plot, 0.0, ui.visuals().panel_fill.to_opaque());
                ui.painter().hline(
                    plot.x_range(),
                    plot.top(),
                    egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                );
                let wanted = [plot.width(), plot.height()];
                // Zoomed in, the same scene is laid out wider and looked at through the plot:
                // the gutter of names stays put and the rest moves under it.
                let axis_width = (plot.width() - GUTTER_WIDTH - 2.0 * PLOT_MARGIN).max(100.0);
                let view_width = (plot.width() - GUTTER_WIDTH).max(1.0);
                // How many points a base has before any zoom, where the axis is to scale. With
                // introns squeezed the exons have more room than the gene's length suggests.
                let unzoomed = scene_axis(&gene, plot.width(), options);
                let points_per_base = unzoomed
                    .pieces()
                    .iter()
                    .filter(|piece| !piece.squeezed)
                    .map(|piece| (piece.right - piece.left) / piece.bases().max(1) as f32)
                    .fold(0.0_f32, f32::max)
                    .max(f32::EPSILON);
                let maximum_zoom = (MAXIMUM_POINTS_PER_BASE / points_per_base)
                    .min(MAXIMUM_ZOOMED_WIDTH / axis_width)
                    .max(1.0);
                // The view is kept in points along the drawing, and the drawing is as wide as
                // the plot. When the plot changes width (the panel beside it dragged, the
                // window resized) the same place is kept at the plot's left edge, so the view
                // does not slide along the gene.
                let width_id = camera_id.with("axis-width");
                if let Some(previous) = ui.ctx().data(|data| data.get_temp::<f32>(width_id))
                    && (previous - axis_width).abs() > 0.25
                {
                    camera.pan = rescaled_pan(camera.pan, previous, axis_width);
                }
                ui.ctx()
                    .data_mut(|data| data.insert_temp(width_id, axis_width));
                camera = camera
                    .zoomed(
                        button_zoom,
                        view_width * 0.5,
                        axis_width,
                        view_width,
                        maximum_zoom,
                    )
                    .clamped(axis_width, view_width, maximum_zoom);
                // A script asked for a zoom: that much, with that part of the gene in the middle.
                if let Some((zoom, along)) = ui
                    .ctx()
                    .data_mut(|data| data.remove_temp::<(f32, f32)>(camera_request_id()))
                {
                    let zoom = zoom.clamp(1.0, maximum_zoom);
                    camera = Camera {
                        zoom,
                        pan: PLOT_MARGIN + along * axis_width * zoom - view_width * 0.5,
                    }
                    .clamped(axis_width, view_width, maximum_zoom);
                }
                // The Junctions list chose a junction: both its ends are brought into view,
                // with room either side, zooming no further out than the whole gene.
                if let Some((start, end)) = ui.ctx().data_mut(|data| {
                    data.remove_temp::<(u64, u64)>(super::table::move_to_junction_id())
                }) {
                    let (left, right) = junction_surroundings(unzoomed.pieces(), start, end);
                    camera = camera_showing(
                        |zoom| {
                            let axis = scene_axis(
                                &gene,
                                GUTTER_WIDTH + 2.0 * PLOT_MARGIN + axis_width * zoom,
                                options,
                            );
                            (axis.x(left), axis.x(right))
                        },
                        axis_width,
                        view_width,
                        maximum_zoom,
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(camera_id, camera));
                }
                let zoomed = [
                    GUTTER_WIDTH + 2.0 * PLOT_MARGIN + axis_width * camera.zoom,
                    plot.height(),
                ];
                let scene =
                    build_scene_with(&gene, &rows, &annotation_rows, zoomed, options, palette);
                if export_clicked {
                    // The exported figure is the one on screen, on a light ground.
                    // A figure has no use for the strips of hidden rows.
                    let mut shown_rows = scene_rows(frame);
                    shown_rows.retain(|row| !matches!(row.data, RowData::Hidden));
                    let mut shown_annotations = scene_annotation_rows(frame);
                    shown_annotations.retain(|row| !matches!(row.data, AnnotationData::Hidden));
                    let figure = build_scene_with(
                        &gene,
                        &shown_rows,
                        &shown_annotations,
                        wanted,
                        options,
                        Palette::LIGHT,
                    );
                    request = Some(SplicingRequest::ExportSvg(figure.to_svg()));
                }
                let mut plot_ui = ui.new_child(egui::UiBuilder::new().max_rect(plot));
                egui::ScrollArea::vertical()
                    .id_salt("splicing-comparison-rows")
                    .auto_shrink([false, false])
                    .show(&mut plot_ui, |ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(scene.size[0].min(plot.width()), scene.size[1]),
                            egui::Sense::click_and_drag(),
                        );
                        let plot_left_edge = rect.left() + GUTTER_WIDTH;
                        let gutter_painter = ui.painter_at(
                            egui::Rect::from_min_max(
                                rect.min,
                                egui::pos2(plot_left_edge, rect.bottom()),
                            )
                            .intersect(plot),
                        );
                        let painter = ui.painter_at(
                            egui::Rect::from_min_max(
                                egui::pos2(plot_left_edge, rect.top()),
                                rect.max,
                            )
                            .intersect(plot),
                        );
                        let pointer = response.hover_pos();
                        let over_plot = pointer.is_some_and(|pointer| pointer.x >= plot_left_edge);
                        // Scroll or pinch zooms about the pointer, a sideways scroll or a drag
                        // moves along the gene. The wheel is taken here so the rows do not
                        // scroll as well; over the names it scrolls the rows as before.
                        let mut next_camera = camera;
                        if over_plot && let Some(pointer) = pointer {
                            let (pinch, scroll) =
                                ui.input(|input| (input.zoom_delta(), input.smooth_scroll_delta));
                            let factor = pinch * (scroll.y * 0.006).exp();
                            if scroll != egui::Vec2::ZERO {
                                ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
                            }
                            next_camera.pan -= scroll.x;
                            if (factor - 1.0).abs() > f32::EPSILON {
                                next_camera = next_camera.zoomed(
                                    factor,
                                    pointer.x - plot_left_edge,
                                    axis_width,
                                    view_width,
                                    maximum_zoom,
                                );
                            }
                        }
                        // A drag that began on the edge of the panel beside the plot is that
                        // panel being resized, which reaches a few points into the plot.
                        let resizing_panel = ui.input(|input| {
                            input
                                .pointer
                                .press_origin()
                                .is_some_and(|origin| origin.x > plot.right() - 8.0)
                        });
                        if response.dragged() && !resizing_panel {
                            next_camera.pan -= response.drag_delta().x;
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        next_camera = next_camera.clamped(axis_width, view_width, maximum_zoom);
                        // A move shows at once; a change of zoom needs the scene laid out again.
                        if (next_camera.zoom - camera.zoom).abs() <= f32::EPSILON {
                            camera = next_camera;
                        } else {
                            ui.ctx().request_repaint();
                        }
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(camera_id, next_camera);
                        });
                        let pan = camera.pan;
                        let target = pointer.and_then(|pointer| {
                            let local = pointer - rect.min;
                            let x = if over_plot { local.x + pan } else { local.x };
                            scene.target_at([x, local.y], frame.view.forward)
                        });
                        // The junction under the pointer is picked out in every row; with
                        // none there, what the list beside the plot has under the pointer or
                        // chosen: a junction, or every junction of an isoform.
                        let picked = match target {
                            Some(SceneTarget::Junction(arc)) => vec![(arc.start, arc.end)],
                            _ => super::table::picked_junctions(ui.ctx()),
                        };
                        let picked = picked.as_slice();
                        paint_scene(&gutter_painter, rect.min, &scene, picked);
                        if let Some(asked) =
                            show_row_controls(ui, &gutter_painter, rect.min, &scene, frame)
                        {
                            request = Some(asked);
                        }
                        // Where the sample strip goes this frame, for the window to paint: a band beside the
                        // names, a row to each sample that has attributes.
                        let strip_width =
                            crate::ui::frame::sample_strip::strip_width(frame.strip_columns);
                        let strip = (strip_width > 0.0).then(|| {
                            let right = rect.left() + GUTTER_WIDTH - ROW_BUTTONS_WIDTH;
                            let rows = frame
                                .rows
                                .iter()
                                .zip(&scene.rows)
                                .filter_map(|(row, bounds)| {
                                    // Beside the name, as tall as the name's line.
                                    let band = egui::Rect::from_min_max(
                                        egui::pos2(
                                            right - strip_width,
                                            rect.top() + bounds[0] + 10.0,
                                        ),
                                        egui::pos2(right, rect.top() + bounds[0] + 34.0),
                                    )
                                    .intersect(plot);
                                    (band.height() > 4.0).then_some((
                                        band,
                                        crate::ui::frame::sample_strip::StripRow {
                                            sample: row.sample.clone()?,
                                            top: band.top(),
                                            bottom: band.bottom(),
                                            clip: band.y_range(),
                                            cohort_track: None,
                                        },
                                    ))
                                })
                                .collect::<Vec<_>>();
                            (rows, frame.strip_columns)
                        });
                        ui.data_mut(|data| match strip {
                            Some(strip) => {
                                data.insert_temp(sample_strip_placement_id(), strip);
                            }
                            None => {
                                data.remove::<SampleStripPlacement>(sample_strip_placement_id())
                            }
                        });
                        let origin = rect.min - egui::vec2(pan, 0.0);
                        paint_scene(&painter, origin, &scene, picked);
                        if let Some(reference) = frame.reference.as_deref() {
                            paint_reference_sequence(
                                &painter,
                                origin,
                                &scene,
                                reference,
                                frame.shown.0,
                            );
                            // The sequence needs a point to a base. Until the view is that
                            // close, the place it will be drawn says so, so it is not taken
                            // for missing.
                            let close_enough = scene.axis.pieces().iter().any(|piece| {
                                !piece.squeezed
                                    && (piece.right - piece.left) / piece.bases().max(1) as f32
                                        >= SEQUENCE_POINTS_PER_BASE
                            });
                            if !close_enough {
                                gutter_painter.text(
                                    egui::pos2(
                                        rect.left() + 14.0,
                                        rect.top() + scene.model[0] + 80.0,
                                    ),
                                    egui::Align2::LEFT_CENTER,
                                    "Zoom in to see the sequence",
                                    egui::FontId::proportional(11.5),
                                    ui.visuals().weak_text_color(),
                                );
                            }
                        }
                        let (Some(pointer), Some(target)) = (pointer, target) else {
                            return;
                        };
                        match target {
                            SceneTarget::Junction(arc) => {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                // A junction that runs off the edge is brought into view by
                                // widening the flank to hold it; one too far for that, and
                                // every junction wholly shown, opens its reads.
                                let widened = arc
                                    .leaves
                                    .and_then(|_| flank_holding(&frame.view, arc.start, arc.end));
                                if response.clicked() {
                                    request = Some(match widened {
                                        Some(flank) => SplicingRequest::Flank(flank),
                                        None => SplicingRequest::OpenJunction {
                                            start: arc.start,
                                            end: arc.end,
                                            // Its place among the rows that show.
                                            row: frame.rows[..arc.row.min(frame.rows.len())]
                                                .iter()
                                                .filter(|row| !row.hidden)
                                                .count(),
                                            reads: arc.depth,
                                        },
                                    });
                                }
                                let motif = frame.reference.as_deref().and_then(|reference| {
                                    splice_motif(
                                        reference,
                                        frame.shown.0,
                                        arc.start,
                                        arc.end,
                                        frame.view.forward,
                                    )
                                });
                                junction_card(
                                    ui,
                                    pointer,
                                    plot,
                                    frame,
                                    arc.start,
                                    arc.end,
                                    motif.as_deref(),
                                    widened,
                                );
                            }
                            SceneTarget::Depth {
                                position, piece, ..
                            } => {
                                // A line down every row at the pointer, so the same place
                                // is read across the samples.
                                let rows_bottom = scene.rows.last().map_or(0.0, |row| row[1]);
                                painter.vline(
                                    pointer.x.round() + 0.5,
                                    rect.top()..=rect.top() + rows_bottom,
                                    egui::Stroke::new(
                                        1.0,
                                        ui.visuals().text_color().gamma_multiply(0.45),
                                    ),
                                );
                                // What one point across the plot covers: a base where the
                                // axis is to scale, many where it is squeezed.
                                let local_x = pointer.x - rect.min.x - scene.plot_left + pan;
                                let (span_start, span_end) = match (
                                    scene.axis.position(local_x),
                                    scene.axis.position(local_x + 1.0),
                                ) {
                                    (Some((from, _)), Some((to, _))) if to > from => (from, to),
                                    _ => (position, position + 1),
                                };
                                depth_card(ui, pointer, plot, frame, span_start, span_end, piece);
                            }
                            SceneTarget::Feature(target) => {
                                let Some((row, feature)) = frame
                                    .annotations
                                    .get(target.row)
                                    .and_then(|row| match &row.state {
                                        FeaturesState::Ready(found) => {
                                            found.features.get(target.index).map(|f| (row, f))
                                        }
                                        _ => None,
                                    })
                                else {
                                    return;
                                };
                                let ring = crate::ui::read_hover::palette_color32(
                                    crate::theme::active().palette().color(
                                        rgv_render::palette::PaletteToken::INTERACTION_HOVERED,
                                    ),
                                );
                                painter.rect_stroke(
                                    egui::Rect::from_min_size(
                                        egui::pos2(
                                            rect.left() + target.min[0] - pan - 2.0,
                                            rect.top() + target.min[1] - 2.0,
                                        ),
                                        egui::vec2(target.size[0] + 4.0, target.size[1] + 4.0),
                                    ),
                                    3.0,
                                    egui::Stroke::new(2.0, ring),
                                    egui::StrokeKind::Outside,
                                );
                                feature_card(ui, pointer, plot, frame, &row.name, feature);
                            }
                            SceneTarget::Model { piece, exon_number } => {
                                // The ring the Genes track draws round the part under the
                                // pointer, coming in over a moment.
                                let strength = ui.ctx().animate_bool_with_time(
                                    egui::Id::new(("splicing-model-hover", piece.start)),
                                    true,
                                    0.12,
                                );
                                let ring = crate::ui::read_hover::palette_color32(
                                    crate::theme::active().palette().color(
                                        rgv_render::palette::PaletteToken::INTERACTION_HOVERED,
                                    ),
                                );
                                let centre = rect.top() + scene.model[0] + MODEL_LINE;
                                let half = if piece.exon { 15.0 } else { 9.0 };
                                let part = egui::Rect::from_min_max(
                                    egui::pos2(
                                        rect.left() + scene.plot_left + piece.left - 2.0 - pan,
                                        centre - half,
                                    ),
                                    egui::pos2(
                                        rect.left() + scene.plot_left + piece.right + 2.0 - pan,
                                        centre + half,
                                    ),
                                );
                                painter.rect_stroke(
                                    part,
                                    3.0,
                                    egui::Stroke::new(2.0, ring.gamma_multiply(strength)),
                                    egui::StrokeKind::Outside,
                                );
                                model_card(ui, pointer, plot, frame, piece, exon_number);
                            }
                        }
                    });
            });
        match super::table::side_list(ui.ctx()) {
            Some(super::table::SideList::Junctions) => {
                if let Some(asked) = super::table::show_junctions_tab(ui.ctx(), frame) {
                    request = Some(asked);
                }
            }
            Some(super::table::SideList::Isoforms) => {
                super::isoform_table::show_isoforms_tab(ui.ctx(), frame);
            }
            // With neither list on show nothing is picked out on its account.
            None => super::table::set_picked_junctions(ui.ctx(), Vec::new()),
        }
        if loading || reading {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
    request
}

/// The reference sequence along the top of the gene's row, where the comparison is zoomed in far
/// enough to tell bases apart: a coloured cell a base, with its letter once that fits. The two
/// bases at each end of every junction drawn are outlined, so an arc's exact landing is read
/// off the sequence. Squeezed introns show none; their bases share too few points.
fn paint_reference_sequence(
    painter: &egui::Painter,
    origin: egui::Pos2,
    scene: &SplicingScene,
    reference: &[u8],
    reference_start: u64,
) {
    let clip = painter.clip_rect();
    let top = origin.y + scene.model[0] + 6.0;
    let cell = egui::vec2(0.0, 13.0);
    let left = origin.x + scene.plot_left;
    let colour = |base: u8| match base.to_ascii_uppercase() {
        b'A' => egui::Color32::from_rgb(26, 150, 65),
        b'C' => egui::Color32::from_rgb(43, 108, 212),
        b'G' => egui::Color32::from_rgb(224, 138, 0),
        b'T' => egui::Color32::from_rgb(215, 25, 28),
        _ => egui::Color32::from_gray(150),
    };
    for piece in scene.axis.pieces() {
        let per_base = (piece.right - piece.left) / piece.bases().max(1) as f32;
        if piece.squeezed || per_base < SEQUENCE_POINTS_PER_BASE {
            continue;
        }
        // Only the bases on screen are drawn.
        let first = (((clip.left() - left - piece.left) / per_base)
            .floor()
            .max(0.0) as u64)
            .min(piece.bases());
        let last = (((clip.right() - left - piece.left) / per_base)
            .ceil()
            .max(0.0) as u64)
            .min(piece.bases());
        for offset in first..last {
            let position = piece.start + offset;
            let Some(base) = position
                .checked_sub(reference_start)
                .and_then(|index| reference.get(usize::try_from(index).ok()?))
                .copied()
            else {
                continue;
            };
            let x = left + piece.left + offset as f32 * per_base;
            let rect = egui::Rect::from_min_size(
                egui::pos2(x, top),
                egui::vec2(per_base.max(1.0), cell.y),
            );
            painter.rect_filled(rect, 0.0, colour(base).gamma_multiply(0.55));
            if per_base >= LETTER_POINTS_PER_BASE {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    char::from(base.to_ascii_uppercase()),
                    egui::FontId::monospace(10.0),
                    egui::Color32::BLACK,
                );
            }
        }
        // The splice sites of the junctions drawn: the intron's first two and last two bases.
        if per_base >= 4.0 {
            let mut ends = scene
                .arcs
                .iter()
                .flat_map(|arc| [arc.start, arc.end.saturating_sub(2)])
                .filter(|site| *site >= piece.start && site + 2 <= piece.end)
                .collect::<Vec<_>>();
            ends.sort_unstable();
            ends.dedup();
            for site in ends {
                let x = left + piece.left + (site - piece.start) as f32 * per_base;
                painter.rect_stroke(
                    egui::Rect::from_min_size(
                        egui::pos2(x, top - 1.0),
                        egui::vec2(2.0 * per_base, cell.y + 2.0),
                    ),
                    1.0,
                    egui::Stroke::new(1.5, egui::Color32::BLACK),
                    egui::StrokeKind::Outside,
                );
            }
        }
    }
}

/// One line of a card: a sample's colour, if it is a sample's, a name and a value.
struct CardLine {
    swatch: Option<Rgb>,
    name: String,
    value: String,
}

/// A card beside the pointer, kept inside `within`: a heading, a line of coordinates, lines of
/// names and values, and a closing hint.
fn card(
    ui: &egui::Ui,
    pointer: egui::Pos2,
    within: egui::Rect,
    heading: &str,
    coordinates: &str,
    lines: &[CardLine],
    hint: Option<&str>,
) {
    let font = egui::FontId::proportional(12.5);
    let mono = egui::FontId::monospace(12.0);
    let strong = ui.visuals().strong_text_color();
    let weak = ui.visuals().weak_text_color();
    let line = 18.0;
    let width = 310.0_f32;
    let height = 54.0
        + lines.len() as f32 * line
        + if lines.is_empty() { 0.0 } else { 6.0 }
        + if hint.is_some() { 24.0 } else { 4.0 };
    let mut min = pointer + egui::vec2(14.0, 14.0);
    if min.x + width > within.right() {
        min.x = pointer.x - 14.0 - width;
    }
    if min.y + height > within.bottom() {
        min.y = pointer.y - 14.0 - height;
    }
    let card = egui::Rect::from_min_size(min, egui::vec2(width, height));
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("splicing-card"),
    ));
    painter.rect_filled(card.expand(1.0), 8.0, ui.visuals().window_stroke.color);
    painter.rect_filled(card, 7.0, ui.visuals().window_fill);
    let left = card.left() + 12.0;
    painter.text(
        egui::pos2(left, card.top() + 10.0),
        egui::Align2::LEFT_TOP,
        heading,
        crate::theme::medium_font(ui.ctx(), 13.0),
        strong,
    );
    painter.text(
        egui::pos2(left, card.top() + 30.0),
        egui::Align2::LEFT_TOP,
        coordinates,
        mono.clone(),
        weak,
    );
    let mut y = card.top() + 54.0;
    for entry in lines {
        let name_left = if let Some(swatch) = entry.swatch {
            painter.rect_filled(
                egui::Rect::from_min_size(egui::pos2(left, y + 3.0), egui::vec2(9.0, 9.0)),
                2.0,
                color(swatch),
            );
            left + 16.0
        } else {
            left
        };
        let shown = if entry.name.chars().count() > 28 {
            format!("{}…", entry.name.chars().take(27).collect::<String>())
        } else {
            entry.name.clone()
        };
        painter.text(
            egui::pos2(name_left, y),
            egui::Align2::LEFT_TOP,
            shown,
            font.clone(),
            weak,
        );
        painter.text(
            egui::pos2(card.right() - 12.0, y),
            egui::Align2::RIGHT_TOP,
            &entry.value,
            mono.clone(),
            strong,
        );
        y += line;
    }
    if let Some(hint) = hint {
        painter.text(
            egui::pos2(left, y + 6.0),
            egui::Align2::LEFT_TOP,
            hint,
            egui::FontId::proportional(11.5),
            weak,
        );
    }
}

/// A line for each sample of the frame, valued by `value` of its counts.
fn sample_lines(
    frame: &SplicingFrame,
    value: impl Fn(&super::counts::SpliceCounts) -> u32,
) -> Vec<CardLine> {
    frame
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.hidden)
        .map(|(index, row)| CardLine {
            swatch: Some(sample_color(frame, row.track_id, index)),
            name: row.name.clone(),
            value: match &row.state {
                CountsState::Ready(counts) => grouped(u64::from(value(counts))),
                CountsState::Loading => "counting".to_owned(),
                CountsState::Failed(_) => "no counts".to_owned(),
            },
        })
        .collect()
}

/// The junction under the pointer, and its reads in every sample.
fn junction_card(
    ui: &egui::Ui,
    pointer: egui::Pos2,
    within: egui::Rect,
    frame: &SplicingFrame,
    start: u64,
    end: u64,
    motif: Option<&str>,
    widened: Option<u64>,
) {
    // The first and last bases of the intron, and the two bases at each end of it, which
    // tell a real splice site (GT–AG, nearly always) from an alignment's guess.
    let place = format!(
        "{}:{}-{}",
        frame.view.contig,
        grouped(start + 1),
        grouped(end)
    );
    let place = match motif {
        Some(motif) if usual_splice_motif(motif) => format!("{place} · {motif}"),
        Some(motif) => format!("{place} · {motif}, not a usual splice motif"),
        None => place,
    };
    card(
        ui,
        pointer,
        within,
        &match super::scene::reach_beyond(frame.shown, start, end) {
            Some((_, beyond)) => format!(
                "Junction · {} bp skipped · one end {} past what is shown",
                grouped(end - start),
                super::scene::length_text(beyond)
            ),
            None => format!("Junction · {} bp skipped", grouped(end - start)),
        },
        &place,
        &sample_lines(frame, |counts| {
            counts
                .junctions
                .iter()
                .find(|junction| junction.start == start && junction.end == end)
                .map_or(0, |junction| junction.depth)
        }),
        Some(&match widened {
            Some(flank) => format!(
                "Click to widen the flank to {} and show all of it",
                super::scene::length_text(flank)
            ),
            None => "Click to see its reads in a tab of tracks".to_owned(),
        }),
    );
}

/// The depth under the pointer in every sample: at one base where the axis is to scale, the
/// greatest over the bases one point covers where it is squeezed.
fn depth_card(
    ui: &egui::Ui,
    pointer: egui::Pos2,
    within: egui::Rect,
    frame: &SplicingFrame,
    start: u64,
    end: u64,
    piece: super::axis::AxisPiece,
) {
    let one_base = end - start <= 1;
    card(
        ui,
        pointer,
        within,
        if one_base {
            "Depth"
        } else if piece.squeezed && (piece.end <= frame.view.start || piece.start >= frame.view.end)
        {
            "Greatest depth · squeezed flank"
        } else if piece.squeezed {
            "Greatest depth · squeezed intron"
        } else {
            "Greatest depth"
        },
        &if one_base {
            format!("{}:{}", frame.view.contig, grouped(start + 1))
        } else {
            format!(
                "{}:{}-{}",
                frame.view.contig,
                grouped(start + 1),
                grouped(end)
            )
        },
        &sample_lines(frame, |counts| counts.depth_over(start, end)),
        None,
    );
}

/// The feature of an annotation row under the pointer.
fn feature_card(
    ui: &egui::Ui,
    pointer: egui::Pos2,
    within: egui::Rect,
    frame: &SplicingFrame,
    track: &str,
    feature: &super::annotations::Feature,
) {
    let mut lines = vec![
        CardLine {
            swatch: None,
            name: "Track".to_owned(),
            value: track.to_owned(),
        },
        CardLine {
            swatch: None,
            name: "Length".to_owned(),
            value: format!("{} bp", grouped(feature.end - feature.start)),
        },
        CardLine {
            swatch: None,
            name: "Strand".to_owned(),
            value: match feature.forward {
                Some(true) => "Forward",
                Some(false) => "Reverse",
                None => "Not given",
            }
            .to_owned(),
        },
    ];
    if feature.records > 1 {
        lines.push(CardLine {
            swatch: None,
            name: "Transcripts merged".to_owned(),
            value: grouped(feature.records as u64),
        });
    }
    if !feature.blocks.is_empty() {
        lines.push(CardLine {
            swatch: None,
            name: "Exons or blocks".to_owned(),
            value: grouped(feature.blocks.len() as u64),
        });
    }
    card(
        ui,
        pointer,
        within,
        feature.name.as_deref().unwrap_or("Unnamed feature"),
        &format!(
            "{}:{}-{}",
            frame.view.contig,
            grouped(feature.start + 1),
            grouped(feature.end)
        ),
        &lines,
        None,
    );
}

/// The exon or intron of the gene model under the pointer.
fn model_card(
    ui: &egui::Ui,
    pointer: egui::Pos2,
    within: egui::Rect,
    frame: &SplicingFrame,
    piece: super::axis::AxisPiece,
    exon_number: Option<(usize, usize)>,
) {
    // A piece outside the gene is its flank, named by where it lies along the transcript.
    let flank = if piece.end <= frame.view.start {
        Some(frame.view.forward != Some(false))
    } else if piece.start >= frame.view.end {
        Some(frame.view.forward == Some(false))
    } else {
        None
    };
    let heading = match (exon_number, flank) {
        (Some((number, total)), _) => format!("Exon {number} of {total} · {}", frame.view.gene),
        (None, Some(upstream)) => format!(
            "{} of {}{}",
            match (frame.view.forward, upstream) {
                (None, true) => "Before the start",
                (None, false) => "After the end",
                (_, true) => "Upstream",
                (_, false) => "Downstream",
            },
            frame.view.gene,
            if piece.squeezed { " · squeezed" } else { "" }
        ),
        (None, None) if piece.squeezed => format!("Intron · squeezed · {}", frame.view.gene),
        (None, None) => format!("Intron · {}", frame.view.gene),
    };
    card(
        ui,
        pointer,
        within,
        &heading,
        &format!(
            "{}:{}-{}",
            frame.view.contig,
            grouped(piece.start + 1),
            grouped(piece.end)
        ),
        &[CardLine {
            swatch: None,
            name: "Length".to_owned(),
            value: format!("{} bp", grouped(piece.bases())),
        }],
        None,
    );
}

#[cfg(test)]
mod camera_and_motif_tests {
    use super::{
        Camera, PLOT_MARGIN, camera_showing, junction_surroundings, splice_motif,
        usual_splice_motif,
    };

    #[test]
    fn the_flank_that_holds_a_junction_is_round_and_has_room_past_its_far_end() {
        let view = |flank: u64| rgv_core::SplicingView {
            gene: "GENE".to_owned(),
            contig: "chr1".to_owned(),
            start: 100_000,
            end: 110_000,
            forward: Some(true),
            exons: vec![(100_000, 110_000)],
            coding: None,
            tracks: Vec::new(),
            minimum_reads: 10,
            shared_scale: true,
            squeeze: true,
            flank,
            annotations: Vec::new(),
            rows: None,
            row_heights: Vec::new(),
        };
        // 1,900 bases past the end: 1,900 and a little room, rounded up to 500s.
        assert_eq!(
            super::flank_holding(&view(0), 105_000, 111_900),
            Some(2_500)
        );
        // 12,400 before the start: rounded up to 5,000s.
        assert_eq!(
            super::flank_holding(&view(1_000), 87_600, 104_000),
            Some(15_000)
        );
        // Already shown, and too far for any flank.
        assert_eq!(super::flank_holding(&view(5_000), 96_000, 104_000), None);
        assert_eq!(super::flank_holding(&view(0), 105_000, 9_000_000), None);
        assert_eq!(view(5_000).shown_span(), (95_000, 115_000));
        assert_eq!(view(200_000).shown_span().0, 0);
    }

    #[test]
    fn a_junction_is_shown_with_the_exons_either_side_of_it() {
        use crate::splicing::axis::AxisPiece;
        let piece = |start, end, exon| AxisPiece {
            start,
            end,
            left: 0.0,
            right: 0.0,
            exon,
            squeezed: false,
        };
        // Exons 1000-1100 and 2000-3000, with introns round them.
        let pieces = [
            piece(0, 1_000, false),
            piece(1_000, 1_100, true),
            piece(1_100, 2_000, false),
            piece(2_000, 3_000, true),
            piece(3_000, 9_000, false),
        ];
        // The short exon is shown whole, the long one for its first 300 bases.
        assert_eq!(junction_surroundings(&pieces, 1_100, 2_000), (1_000, 2_300));
        // An end in no exon gets a quarter of the junction's length beside it.
        assert_eq!(junction_surroundings(&pieces, 1_100, 1_500), (1_000, 1_600));
        assert_eq!(junction_surroundings(&pieces, 3_200, 3_240), (3_180, 3_260));
    }

    #[test]
    fn the_view_moved_to_a_junction_holds_it_however_the_axis_stretches() {
        // An axis whose first half does not grow with the zoom, as a squeezed intron does
        // not: the stretch from 100 to 300 points is 200 wide at any zoom up to its left end
        // and grows only past 200 points.
        let across = |zoom: f32| (100.0, 200.0 + 100.0 * zoom);
        let camera = camera_showing(across, 1_000.0, 1_000.0, 50.0);
        let (left, right) = across(camera.zoom);
        assert!(((right - left) - 800.0).abs() < 1.0, "{camera:?}");
        // The stretch is in the middle of the plot.
        let middle = 0.5 * (left + right) + PLOT_MARGIN - camera.pan;
        assert!((middle - 500.0).abs() < 1.0, "{camera:?}");
        // A stretch already wider than the plot is shown at the whole gene's zoom, and one
        // that cannot be made wide enough at the closest zoom.
        assert!((camera_showing(|_| (0.0, 900.0), 1_000.0, 1_000.0, 50.0).zoom - 1.0).abs() < 1e-6);
        assert!(
            (camera_showing(|zoom| (0.0, zoom), 1_000.0, 1_000.0, 50.0).zoom - 50.0).abs() < 1e-6
        );
    }

    #[test]
    fn a_change_of_plot_width_keeps_the_place_at_the_left_edge() {
        // Zoomed 10 times on an axis 1000 points wide, looking from 40% of the way along.
        let pan = PLOT_MARGIN + 0.4 * 1_000.0 * 10.0;
        // The panel beside the plot is dragged and the axis is 800 points wide.
        let after = super::rescaled_pan(pan, 1_000.0, 800.0);
        assert!((after - (PLOT_MARGIN + 0.4 * 800.0 * 10.0)).abs() < 1.0e-2);
        // Not moved at all, the view is where it was.
        assert!((super::rescaled_pan(pan, 1_000.0, 1_000.0) - pan).abs() < 1.0e-3);
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer_where_it_is() {
        let (axis, view, maximum) = (1_000.0, 1_056.0, 50.0);
        let before = Camera::WHOLE_GENE;
        // The place 400 points into the plot is 372 points along the axis.
        let after = before.zoomed(2.0, 400.0, axis, view, maximum);
        assert!((after.zoom - 2.0).abs() < 1e-6);
        let along_before = (before.pan + 400.0 - PLOT_MARGIN) / (axis * before.zoom);
        let along_after = (after.pan + 400.0 - PLOT_MARGIN) / (axis * after.zoom);
        assert!((along_before - along_after).abs() < 1e-4);
    }

    #[test]
    fn the_view_never_leaves_the_gene_or_zooms_out_past_it() {
        let (axis, view, maximum) = (1_000.0, 1_056.0, 8.0);
        let far = Camera {
            zoom: 100.0,
            pan: 1.0e9,
        }
        .clamped(axis, view, maximum);
        assert!((far.zoom - 8.0).abs() < 1e-6);
        assert!((far.pan - (2.0 * PLOT_MARGIN + axis * 8.0 - view)).abs() < 1e-2);
        let out = Camera::WHOLE_GENE.zoomed(0.1, 500.0, axis, view, maximum);
        assert_eq!(out, Camera::WHOLE_GENE);
    }

    #[test]
    fn a_genes_reference_is_read_by_contig_name_and_a_missing_one_says_so() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/data/variants.fa");
        let options = rgv_hts::FastaOpenOptions::default();
        let bases = super::read_gene_reference(&path, &options, "chrVariants", 100, 160).unwrap();
        assert_eq!(bases.len(), 60);
        assert!(bases.iter().all(|base| b"ACGTNacgtn".contains(base)));
        // The same stretch read again is the same bases.
        assert_eq!(
            super::read_gene_reference(&path, &options, "chrVariants", 100, 160).unwrap(),
            bases
        );
        let missing = super::read_gene_reference(&path, &options, "chrAbsent", 0, 10);
        assert!(missing.unwrap_err().contains("chrAbsent"));
    }

    #[test]
    fn the_motif_is_the_introns_first_and_last_two_bases_along_the_transcript() {
        //            0123456789
        let bases = b"AAGTCCCCAGTT";
        // Intron 2..10 on the forward strand: GT ... AG.
        assert_eq!(
            splice_motif(bases, 100, 102, 110, Some(true)).as_deref(),
            Some("GT–AG")
        );
        assert!(usual_splice_motif("GT–AG"));
        // The same span read from the reverse strand is CT ... AC: not a splice site.
        let reverse = splice_motif(bases, 100, 102, 110, Some(false)).unwrap();
        assert_eq!(reverse, "CT–AC");
        assert!(!usual_splice_motif(&reverse));
        // Outside what was read, or too short to have two ends.
        assert_eq!(splice_motif(bases, 100, 90, 110, Some(true)), None);
        assert_eq!(splice_motif(bases, 100, 102, 104, Some(true)), None);
    }
}
