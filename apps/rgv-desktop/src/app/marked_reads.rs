//! Marked reads: a set of read names per alignment track that stays emphasised alongside the
//! one selected read.
//!
//! IGV selects several reads with a modifier-click and colours each. Here the selected read
//! keeps its inspector and its own emphasis, and any number of other reads can be marked: by
//! modifier-click, by name, or by the base they carry at a position (reads matching the
//! reference there included, which a mismatch filter cannot pick). A mark is a read name, so
//! every alignment of that name is marked and the mark survives reloading the region.

use crate::Viewer;
use anyhow::{Context as _, Result};
use rgv_alignment_scene::{AlignmentHandle, SceneRevision};
use rgv_core::{PanelId, TrackId};
use rgv_hts::{AlignmentRecord, CigarOpKind, SequenceData};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Most read names one track may have marked.
pub(crate) const MAXIMUM_MARKED_READS: usize = 10_000;

/// The marks, and the handles they resolve to in each presented scene.
#[derive(Default)]
pub(crate) struct MarkedReads {
    names: BTreeMap<TrackId, BTreeSet<Vec<u8>>>,
    /// Changes whenever `names` does.
    revision: u64,
    resolved: HashMap<(PanelId, TrackId), ResolvedMarks>,
}

/// The handles the marks resolved to in one scene, under one revision of the marks.
struct ResolvedMarks {
    scene: SceneRevision,
    marks: u64,
    handles: Arc<[(AlignmentHandle, u8)]>,
}

impl MarkedReads {
    #[cfg(test)]
    pub(crate) fn names(&self, track_id: TrackId) -> impl Iterator<Item = &[u8]> {
        self.names
            .get(&track_id)
            .into_iter()
            .flatten()
            .map(Vec::as_slice)
    }

    pub(crate) fn count(&self, track_id: TrackId) -> usize {
        self.names.get(&track_id).map_or(0, BTreeSet::len)
    }

    /// Every marked name of `track_id` with its mark colour (from 1): the names take the
    /// colours in turn, in name order.
    pub(crate) fn colors(&self, track_id: TrackId) -> HashMap<&[u8], u8> {
        self.names
            .get(&track_id)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(place, name)| {
                (
                    name.as_slice(),
                    (place % usize::from(rgv_alignment_scene::MARK_COLORS)) as u8 + 1,
                )
            })
            .collect()
    }

    pub(crate) fn contains(&self, track_id: TrackId, name: &[u8]) -> bool {
        self.names
            .get(&track_id)
            .is_some_and(|names| names.contains(name))
    }

    /// Replaces the marks of `track_id`. Returns how many names are marked.
    pub(crate) fn set(
        &mut self,
        track_id: TrackId,
        names: impl IntoIterator<Item = Vec<u8>>,
    ) -> usize {
        let names = names
            .into_iter()
            .filter(|name| !name.is_empty())
            .take(MAXIMUM_MARKED_READS)
            .collect::<BTreeSet<_>>();
        let count = names.len();
        if names.is_empty() {
            self.names.remove(&track_id);
        } else {
            self.names.insert(track_id, names);
        }
        self.revision = self.revision.wrapping_add(1);
        count
    }

    /// Takes the marks a track's saved settings hold, when they differ from what is held here:
    /// after a session is opened, or the track's settings are replaced.
    pub(crate) fn adopt(&mut self, track_id: TrackId, saved: &[String]) {
        let same = self.count(track_id) == saved.len()
            && self
                .names
                .get(&track_id)
                .into_iter()
                .flatten()
                .map(Vec::as_slice)
                .eq(saved.iter().map(String::as_bytes));
        if !same {
            self.set(track_id, saved.iter().map(|name| name.as_bytes().to_vec()));
        }
    }

    /// The marks of `track_id` as saved with its settings: names in order.
    pub(crate) fn saved(&self, track_id: TrackId) -> Vec<String> {
        self.names
            .get(&track_id)
            .into_iter()
            .flatten()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()
    }

    /// Marks `name` if it is not marked, and unmarks it if it is. Returns whether it is now
    /// marked.
    pub(crate) fn toggle(&mut self, track_id: TrackId, name: &[u8]) -> bool {
        let names = self.names.entry(track_id).or_default();
        let marked = if names.remove(name) {
            false
        } else if names.len() < MAXIMUM_MARKED_READS && !name.is_empty() {
            names.insert(name.to_vec())
        } else {
            false
        };
        if names.is_empty() {
            self.names.remove(&track_id);
        }
        self.revision = self.revision.wrapping_add(1);
        marked
    }
}

/// Splits a list of read names written with commas or whitespace between them.
pub(crate) fn parse_read_names(text: &str) -> Vec<Vec<u8>> {
    text.split(|character: char| character == ',' || character.is_whitespace())
        .filter(|name| !name.is_empty())
        .map(|name| name.as_bytes().to_vec())
        .collect()
}

/// The base `record` carries at reference `position`: `None` where the read does not cover it,
/// has it deleted or skipped, or holds no sequence.
pub(crate) fn read_base_at(record: &AlignmentRecord, position: u64) -> Option<u8> {
    let SequenceData::Present { bases, .. } = &record.sequence else {
        return None;
    };
    if position < record.start || position >= record.end {
        return None;
    }
    let (mut reference, mut read) = (record.start, 0_usize);
    for operation in &record.cigar {
        let length = u64::from(operation.len);
        match operation.kind {
            CigarOpKind::Match | CigarOpKind::SequenceMatch | CigarOpKind::SequenceMismatch => {
                if position < reference + length {
                    let offset = usize::try_from(position - reference).ok()?;
                    return bases.get(read + offset).map(u8::to_ascii_uppercase);
                }
                reference += length;
                read += operation.len as usize;
            }
            CigarOpKind::Insertion | CigarOpKind::SoftClip => read += operation.len as usize,
            CigarOpKind::Deletion | CigarOpKind::ReferenceSkip => {
                if position < reference + length {
                    return None;
                }
                reference += length;
            }
            CigarOpKind::HardClip | CigarOpKind::Padding => {}
        }
    }
    None
}

impl Viewer {
    /// The handles of the marked reads of `track_id` in the scene `panel_id` presents, each
    /// with its mark colour: names take the colours in turn in name order, and every alignment
    /// of a name shares its colour.
    pub(crate) fn marked_read_handles(
        &mut self,
        panel_id: PanelId,
        track_id: TrackId,
    ) -> Arc<[(AlignmentHandle, u8)]> {
        // The track's settings hold the marks, so a session that is opened brings its own.
        if let Some(track) = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == track_id)
        {
            self.marked_reads
                .adopt(track_id, &track.config.marked_reads);
        }
        if self.marked_reads.count(track_id) == 0 {
            return Arc::from([]);
        }
        let Some(snapshot) = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == track_id)
            .and_then(|track| track.projection(panel_id))
            .and_then(|projection| projection.scene_frame.as_ref())
            .and_then(|frame| frame.snapshot.as_ref())
            .cloned()
        else {
            return Arc::from([]);
        };
        let key = (snapshot.revision(), self.marked_reads.revision);
        if let Some(resolved) = self.marked_reads.resolved.get(&(panel_id, track_id))
            && (resolved.scene, resolved.marks) == key
        {
            return Arc::clone(&resolved.handles);
        }
        let mut handles = Vec::new();
        let colors = self.marked_reads.colors(track_id);
        // Names only: no sequence, quality or tag is materialised.
        let _ =
            snapshot
                .reads()
                .for_each_identity(snapshot.prepared_interval(), |handle, name, _| {
                    if let Some(color) = colors.get(name) {
                        handles.push((handle, *color));
                    }
                });
        let handles: Arc<[(AlignmentHandle, u8)]> = handles.into();
        self.marked_reads.resolved.insert(
            (panel_id, track_id),
            ResolvedMarks {
                scene: key.0,
                marks: key.1,
                handles: Arc::clone(&handles),
            },
        );
        handles
    }

    /// Writes the marks of `track_id` into its settings, where a session saves them.
    fn store_marked_reads(&mut self, track_id: TrackId) {
        let saved = self.marked_reads.saved(track_id);
        if let Some(track) = self
            .session
            .alignment_tracks
            .iter_mut()
            .find(|track| track.config.id == track_id)
            && track.config.marked_reads != saved
        {
            track.config.marked_reads = saved;
            let regroup =
                track.config.filters.alignment_group_mode == rgv_core::AlignmentGroupMode::Marked;
            self.bump_workspace_revision();
            // A stack grouped by marked reads is laid out from the marks.
            if regroup {
                self.refresh_alignment_context_track(track_id, "marked reads changed");
            }
        }
    }

    fn marked_reads_changed(&mut self) {
        let panel_ids = self
            .session
            .panels
            .iter()
            .map(|panel| panel.id)
            .collect::<Vec<_>>();
        for panel_id in panel_ids {
            self.synchronize_alignment_scene_interactions(panel_id);
        }
        self.prepare_alignment_scene_frame();
        self.mark_display_dirty("marked reads changed");
    }

    /// Replaces the marked reads of `track_id` with `names`.
    pub(crate) fn set_marked_reads(&mut self, track_id: TrackId, names: Vec<Vec<u8>>) {
        let count = self.marked_reads.set(track_id, names);
        self.store_marked_reads(track_id);
        self.session.data_status = match count {
            0 => "No reads are marked".to_owned(),
            1 => "1 read name is marked".to_owned(),
            count => format!("{count} read names are marked"),
        };
        self.marked_reads_changed();
    }

    /// Marks or unmarks one read name.
    pub(crate) fn toggle_marked_read(&mut self, track_id: TrackId, name: &[u8]) {
        let marked = self.marked_reads.toggle(track_id, name);
        self.store_marked_reads(track_id);
        self.session.data_status = format!(
            "{} {} ({} marked)",
            if marked { "Marked" } else { "Unmarked" },
            String::from_utf8_lossy(name),
            self.marked_reads.count(track_id)
        );
        self.marked_reads_changed();
    }

    /// Marks every read of `track_id` in the scene `panel_id` presents that carries `base` at
    /// `position`, whether or not that is the reference base. `base` of `None` takes the base
    /// of `like`. Returns how many read names were marked, or `None` when the view holds the
    /// bases of only the reads it draws: every read is then loaded first and the marking done
    /// when they are there (see [`crate::workspace::every_read`]).
    pub(crate) fn mark_reads_with_base(
        &mut self,
        panel_id: PanelId,
        track_id: TrackId,
        position: u64,
        base: Option<u8>,
    ) -> Result<Option<usize>> {
        let base = base
            .map(|base| base.to_ascii_uppercase())
            .context("a base (A, C, G, T or N) is needed")?;
        if self.reads_are_thinned(panel_id, track_id) {
            self.every_read.pending_mark = Some(crate::workspace::every_read::PendingMark {
                panel_id,
                track_id,
                position,
                base,
                deadline: std::time::Instant::now()
                    + crate::workspace::every_read::EVERY_READ_TIMEOUT,
            });
            self.hold_every_read(panel_id, true);
            self.session.data_status = "Loading every read here to mark them".to_owned();
            return Ok(None);
        }
        self.mark_reads_with_base_now(panel_id, track_id, position, base)
            .map(Some)
    }

    /// As [`Self::mark_reads_with_base`], over a scene that holds every read's bases.
    pub(crate) fn mark_reads_with_base_now(
        &mut self,
        panel_id: PanelId,
        track_id: TrackId,
        position: u64,
        base: u8,
    ) -> Result<usize> {
        let snapshot = self
            .alignment_scene_snapshot_for_panel_track(panel_id, track_id)
            .cloned()
            .context("individual reads are not available at this zoom")?;
        let interval = snapshot.prepared_interval();
        anyhow::ensure!(
            interval.contains(position),
            "the position is outside the loaded region"
        );
        let mut names = Vec::new();
        snapshot.reads().for_each_full(interval, |exported| {
            if read_base_at(&exported.record, position) == Some(base) {
                names.push(exported.record.read_name);
            }
            names.len() < MAXIMUM_MARKED_READS
        })?;
        let count = self.marked_reads.set(track_id, names);
        self.store_marked_reads(track_id);
        self.session.data_status = format!(
            "{count} read name{} marked with {} at {}",
            if count == 1 { "" } else { "s" },
            char::from(base),
            crate::inspection::inspector_controller::grouped_position(position + 1)
        );
        self.marked_reads_changed();
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_a_set_of_names_per_track() {
        let track = TrackId::new(1);
        let mut marks = MarkedReads::default();
        assert_eq!(marks.set(track, parse_read_names("a, b\tc,,a")), 3);
        assert!(marks.contains(track, b"b"));
        // Names take the colours in name order.
        let colors = marks.colors(track);
        assert_eq!(
            [&b"a"[..], b"b", b"c", b"z"].map(|name| colors.get(name).copied()),
            [Some(1), Some(2), Some(3), None]
        );
        assert!(!marks.contains(TrackId::new(2), b"b"));
        assert!(!marks.toggle(track, b"b"));
        assert!(marks.toggle(track, b"d"));
        assert_eq!(
            marks.names(track).collect::<Vec<_>>(),
            [&b"a"[..], b"c", b"d"]
        );
        // What a session saves, and what it restores.
        assert_eq!(marks.saved(track), ["a", "c", "d"]);
        let mut restored = MarkedReads::default();
        restored.adopt(track, &marks.saved(track));
        assert!(restored.contains(track, b"c"));
        let revision = restored.revision;
        restored.adopt(track, &marks.saved(track));
        assert_eq!(
            restored.revision, revision,
            "unchanged marks are not replaced"
        );
        restored.adopt(track, &[]);
        assert_eq!(restored.count(track), 0);
        assert_eq!(marks.set(track, Vec::new()), 0);
        assert_eq!(marks.count(track), 0);
    }
}
