//! Features that read the bases or tags of every read of a stretch, drawn or not: an export of
//! whole reads, a search over them, marking the reads that carry a base.
//!
//! A downsampled view holds the payload of the reads it draws and only the placement of the
//! rest. Such a feature therefore asks the panel to hold every read, waits for the view to come
//! to rest, does its work, and lets go again. At a place too deep to hold every read the view
//! says so as it always does, and the feature reports that the reads are not available.

use std::time::{Duration, Instant};

use rgv_core::{PanelId, TrackId};

use crate::Viewer;

/// How long a feature waits for every read to be held before giving up.
pub(crate) const EVERY_READ_TIMEOUT: Duration = Duration::from_secs(120);

/// Work waiting for every read of a panel to be held.
#[derive(Default)]
pub(crate) struct EveryReadRequests {
    /// A "mark the reads with this base" asked of a view that held only its drawn reads.
    pub(crate) pending_mark: Option<PendingMark>,
    /// The automation command being run again now that every read is held. It must not ask
    /// for them a second time if they are still not all there.
    pub(crate) automation_retry: bool,
}

/// A "mark the reads with this base" waiting for every read.
#[derive(Clone, Copy)]
pub(crate) struct PendingMark {
    pub(crate) panel_id: PanelId,
    pub(crate) track_id: TrackId,
    pub(crate) position: u64,
    pub(crate) base: u8,
    pub(crate) deadline: Instant,
}

impl Viewer {
    /// Whether the scene `panel_id` presents for `track_id` holds payload for its drawn reads
    /// only.
    pub(crate) fn reads_are_thinned(&self, panel_id: PanelId, track_id: TrackId) -> bool {
        self.alignment_scene_snapshot_for_panel_track(panel_id, track_id)
            .is_some_and(|snapshot| {
                snapshot
                    .reads()
                    .evidence()
                    .payload()
                    .scope()
                    .is_drawn_reads()
            })
    }

    /// Whether any alignment track of `panel_id` presents such a scene.
    pub(crate) fn panel_reads_are_thinned(&self, panel_id: PanelId) -> bool {
        self.session
            .alignment_tracks
            .iter()
            .any(|track| self.reads_are_thinned(panel_id, track.config.id))
    }

    /// Asks every alignment track of `panel_id` to hold every read's payload (`wanted`), or
    /// lets them go back to holding that of the reads they draw. A track whose answer changes
    /// is asked for its view again.
    pub(crate) fn hold_every_read(&mut self, panel_id: PanelId, wanted: bool) {
        let changed = self
            .session
            .alignment_tracks
            .iter_mut()
            .filter_map(|track| {
                let track_id = track.config.id;
                let projection = track.projection_mut(panel_id);
                if projection.every_read_wanted == wanted {
                    return None;
                }
                projection.every_read_wanted = wanted;
                Some(track_id)
            })
            .collect::<Vec<_>>();
        for track_id in changed {
            self.request_alignment_scene_camera_update(panel_id, track_id);
        }
    }

    /// Carries out a pending "mark the reads with this base" once every read is held, or gives
    /// it up when they cannot be (the place is too deep, or the wait ran out).
    pub(crate) fn advance_pending_mark(&mut self, now: Instant) {
        // Taken while asking whether the view has come to rest: the pending mark itself counts
        // as unsettled work.
        let Some(pending) = self.every_read.pending_mark.take() else {
            return;
        };
        let settled = self.automation_data_is_settled();
        let held = settled && !self.reads_are_thinned(pending.panel_id, pending.track_id);
        // Settled and still without every read: they were refused (the place is too deep).
        let refused = settled
            && self
                .alignment_scene_snapshot_for_panel_track(pending.panel_id, pending.track_id)
                .is_none();
        if !held && !refused && now < pending.deadline {
            self.every_read.pending_mark = Some(pending);
            return;
        }
        let outcome = if held {
            self.mark_reads_with_base_now(
                pending.panel_id,
                pending.track_id,
                pending.position,
                pending.base,
            )
            .map(drop)
        } else {
            Err(anyhow::anyhow!(
                "every read could not be loaded here: there are too many for the cache budget, \
                 or loading them took too long"
            ))
        };
        self.hold_every_read(pending.panel_id, false);
        if let Err(error) = outcome {
            self.session.data_status = format!("No reads marked: {error}");
        }
        self.mark_display_dirty("explicit display invalidation");
    }
}
