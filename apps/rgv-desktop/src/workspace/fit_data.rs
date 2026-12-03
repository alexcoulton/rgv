//! "Zoom to data": the active panel's view is tightened to the data it shows.
//!
//! The data is what the panel has loaded for its view: the reads of every read track and the
//! records of every other track that lie in it. The view never widens: a gene that runs far
//! beyond both edges already fills it, and is left where it is.

use rgv_engine::TrackSnapshotData;

use crate::Viewer;

/// Room left on each side of the data, as a share of its span.
const MARGIN: f64 = 0.04;

/// The view that shows `data` (0-based, half-open) with a margin, inside `view`. `None` when
/// that is the view already, to within a base or a hundredth of it.
pub(crate) fn fitted_view(view: (u64, u64), data: (u64, u64)) -> Option<(u64, u64)> {
    let (start, end) = (data.0.max(view.0), data.1.min(view.1));
    if end <= start {
        return None;
    }
    let margin = (((end - start) as f64 * MARGIN).ceil() as u64).max(1);
    let fitted = (
        start.saturating_sub(margin).max(view.0),
        end.saturating_add(margin).min(view.1),
    );
    let slack = ((view.1 - view.0) / 100).max(1);
    (fitted.0 - view.0 > slack || view.1 - fitted.1 > slack).then_some(fitted)
}

impl Viewer {
    /// The first and last base (0-based, half-open) of the data the active panel shows, or
    /// `None` when it shows none.
    pub(crate) fn data_extent_in_view(&self) -> Option<(u64, u64)> {
        let panel = self.session.panels.active();
        let view = panel.viewport.interval();
        let (view_start, view_end) = (view.start(), view.end());
        let mut extent: Option<(u64, u64)> = None;
        let mut include = |start: u64, end: u64| {
            if start < view_end && end > view_start {
                extent = Some(
                    extent.map_or((start, end), |(low, high)| (low.min(start), high.max(end))),
                );
            }
        };
        for track in &self.session.alignment_tracks {
            let Some(scene) = self
                .presented_alignment_lane(panel.id, track.config.id)
                .and_then(|presented| presented.lane.snapshot.as_ref())
            else {
                continue;
            };
            // What the scene holds of the view; a view it has not prepared has no reads yet.
            let prepared = scene.prepared_interval();
            let (start, end) = (
                view_start.max(prepared.start()),
                view_end.min(prepared.end()),
            );
            let Some(interval) = (start < end)
                .then(|| rgv_core::GenomicInterval::new(prepared.contig(), start, end).ok())
                .flatten()
            else {
                continue;
            };
            let _ = scene.reads().for_each_placement(interval, |record| {
                include(record.start(), record.end());
            });
        }
        for snapshot in &panel.track_snapshots {
            match &snapshot.data {
                TrackSnapshotData::Features(records) => {
                    for record in records {
                        include(record.start, record.end);
                    }
                }
                TrackSnapshotData::Variants(query) => {
                    for record in &query.records {
                        include(record.start, record.end);
                    }
                }
                TrackSnapshotData::Quantitative(query) => {
                    for record in &query.records {
                        include(record.start, record.end);
                    }
                }
                TrackSnapshotData::CopyNumber(query) => {
                    for segment in &query.segments {
                        include(segment.start, segment.end);
                    }
                }
                TrackSnapshotData::Mutations(query) => {
                    for record in &query.records {
                        include(record.start, record.end);
                    }
                }
                TrackSnapshotData::Interactions(query) => {
                    for record in &query.records {
                        include(record.source.start, record.source.end);
                        include(record.target.start, record.target.end);
                    }
                }
                TrackSnapshotData::Gwas(query) => {
                    for record in &query.records {
                        include(record.position, record.position + 1);
                    }
                }
            }
        }
        extent
    }

    /// Tightens the active panel's view to the data it shows, and says what happened.
    pub(crate) fn fit_view_to_data(&mut self) -> String {
        let panel = self.session.panels.active();
        let view = panel.viewport.interval();
        let Some(data) = self.data_extent_in_view() else {
            return "Nothing in view to zoom to".to_owned();
        };
        let Some((start, end)) = fitted_view((view.start(), view.end()), data) else {
            return "The data already fills the view".to_owned();
        };
        let locus = format!("{}:{}-{}", panel.contig_name, start + 1, end);
        let id = panel.id;
        match self.navigate_to_locus(id, &locus) {
            Ok(()) => format!("Zoomed to the data in view: {locus}"),
            Err(error) => error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fitted_view;

    #[test]
    fn the_view_tightens_to_its_data_and_never_widens() {
        // Data in the middle: the view closes in on it, with a margin.
        assert_eq!(
            fitted_view((0, 10_000), (4_000, 5_000)),
            Some((3_960, 5_040))
        );
        // Data running past both edges already fills the view.
        assert_eq!(fitted_view((1_000, 2_000), (0, 9_000)), None);
        // Past one edge: that edge stays, the other closes in.
        assert_eq!(
            fitted_view((1_000, 2_000), (500, 1_500)),
            Some((1_000, 1_520))
        );
        // Already fitted, to within the margin.
        assert_eq!(fitted_view((3_960, 5_040), (4_000, 5_000)), None);
        // Outside the view altogether.
        assert_eq!(fitted_view((0, 100), (200, 300)), None);
    }
}
