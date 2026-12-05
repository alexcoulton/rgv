//! "Zoom to data": the active panel's view is tightened to the data it shows.
//!
//! The data is what the panel has loaded for its view: the reads of every read track and the
//! records of every other track that lie in it. The view never widens: a gene that runs far
//! beyond both edges already fills it, and is left where it is.
//!
//! The reads are fitted up and down as well: their rows take the height that fills the reads
//! area, taller for a few reads and thinner for many, within what a row may be.

use rgv_engine::TrackSnapshotData;

use crate::Viewer;

/// Room left on each side of the data, as a share of its span.
const MARGIN: f64 = 0.04;

/// The tallest a fitted read row is: a handful of reads do not become slabs.
const TALLEST_FITTED_ROW: f32 = 28.0;

/// Room kept clear under the last fitted row.
const ROWS_MARGIN: f32 = 12.0;

/// The read density at which `rows` rows fill `height` points. A row is seven points at a
/// density of one.
pub(crate) fn fitted_density(height: f32, rows: usize) -> f32 {
    let row = ((height - ROWS_MARGIN).max(1.0) / rows.max(1) as f32).min(TALLEST_FITTED_ROW);
    (row / 7.0).clamp(crate::MIN_VERTICAL_DENSITY, crate::MAX_VERTICAL_DENSITY)
}

/// `view` (0-based, half-open) narrowed about its centre to `fraction` of its width, and to no
/// fewer than forty bases.
pub(crate) fn narrowed_view(view: (u64, u64), fraction: f64) -> (u64, u64) {
    let width = view.1.saturating_sub(view.0);
    let narrowed = ((width as f64 * fraction.clamp(0.0, 1.0)).round() as u64)
        .max(40)
        .min(width.max(1));
    let start = view.0 + (width - narrowed.min(width)) / 2;
    (start, start + narrowed)
}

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

    /// Gives every read track of the active panel the row height at which its reads fill its
    /// area, from the top. Returns whether any changed.
    fn fit_reads_to_their_area(&mut self) -> bool {
        let panel = self.session.panels.active();
        let id = panel.id;
        let fits = panel
            .scroll_display_cache
            .as_ref()
            .map(|cache| {
                cache
                    .read_panels
                    .iter()
                    .filter_map(|reads| {
                        let rows = reads.total_rows.filter(|rows| *rows > 0)?;
                        let area = panel.live_read_panel_rect(reads.track_id)?;
                        Some((reads.track_id, fitted_density(area.height(), rows)))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut changed = false;
        for (track, density) in fits {
            changed |= self.set_read_panel_density(id, track, density);
            if let Some(scroll) = self
                .session
                .panels
                .get_mut(id)
                .and_then(|panel| panel.read_panel_scrolls.get_mut(&track))
            {
                // From the first row: a fitted stack has nothing above the view.
                scroll.scroll_points = scroll.content_origin_points;
                scroll.latent_scroll_fraction = None;
                scroll.stable_row_anchor = None;
            }
        }
        if changed {
            self.mark_display_dirty("reads fitted to their area");
        }
        changed
    }

    /// What each colour mode would draw each read of `track` in the active panel as, as a table:
    /// read name, SAM flag, first base (one-based), last base, the pair class, pair orientation
    /// and template length the pair modes draw from, the expected template-length bounds in
    /// force (empty when unset), then one column per colour mode. A column names a class or a
    /// group, not a colour: two reads share a value exactly when that mode colours them alike.
    /// For checking read colouring against another program's.
    pub(crate) fn read_pair_classes_table(
        &self,
        track: rgv_core::TrackId,
    ) -> anyhow::Result<String> {
        use anyhow::Context as _;
        use rgv_layout::AlignmentColorMode as Mode;
        use std::fmt::Write as _;
        const MODES: [(&str, Mode); 11] = [
            ("unexpected_pair", Mode::UnexpectedPair),
            ("template_length", Mode::TemplateLength),
            ("pair_orientation", Mode::PairOrientation),
            ("strand", Mode::Strand),
            ("first_of_pair_strand", Mode::FirstOfPairStrand),
            ("read_order", Mode::ReadOrder),
            ("sample", Mode::Sample),
            ("read_group", Mode::ReadGroup),
            ("library", Mode::Library),
            ("movie", Mode::Movie),
            ("zmw", Mode::Zmw),
        ];
        let panel = self.session.panels.active();
        let scene = self
            .presented_alignment_lane(panel.id, track)
            .and_then(|presented| presented.lane.snapshot.as_ref())
            .context("the track shows no reads yet")?;
        let reads = scene.reads();
        let bounds = reads.atlas().layout_contract().pair_length_bounds;
        let view = panel.viewport.interval();
        let modes = MODES.map(|(_, mode)| mode);
        let mut lines = Vec::new();
        reads
            .for_each_body_color_label(&modes, |record, labels| {
                let pair = rgv_hts::pair_evidence_view(record, view, bounds);
                lines.push((
                    record.start(),
                    record.end(),
                    String::from_utf8_lossy(record.read_name()).into_owned(),
                    record.flags().bits(),
                    format!(
                        "{:?}\t{:?}\t{}",
                        pair.classification, pair.orientation, pair.absolute_template_length
                    ),
                    labels.join("\t"),
                ));
            })
            .context("the reads could not be listed")?;
        lines.sort();
        let bound = |value: Option<u64>| value.map_or_else(String::new, |value| value.to_string());
        let mut table = String::from(
            "name\tflag\tstart\tend\tpair_class\torientation\ttemplate_length\tminimum\tmaximum",
        );
        for (name, _) in MODES {
            let _ = write!(table, "\t{name}");
        }
        table.push('\n');
        for (start, end, name, flag, pair, labels) in lines {
            let _ = writeln!(
                table,
                "{name}\t{flag}\t{}\t{end}\t{pair}\t{}\t{}\t{labels}",
                start + 1,
                bound(bounds.minimum),
                bound(bounds.maximum),
            );
        }
        Ok(table)
    }

    /// The rows of the reads of `track` in the active panel, as a table: read name, SAM flag,
    /// first base (one-based), last base and row (from 0), one read to a line, in row then
    /// position order. Every read with a row over all that is prepared, not only those in
    /// view, since a row is decided by all of them. For checking the layout against another
    /// program's.
    pub(crate) fn read_rows_table(&self, track: rgv_core::TrackId) -> anyhow::Result<String> {
        use anyhow::Context as _;
        let panel = self.session.panels.active();
        let scene = self
            .presented_alignment_lane(panel.id, track)
            .and_then(|presented| presented.lane.snapshot.as_ref())
            .context("the track shows no reads yet")?;
        let mut rows = Vec::new();
        scene
            .reads()
            .for_each_row_assignment(|record, row| {
                rows.push((
                    row,
                    record.start(),
                    record.end(),
                    String::from_utf8_lossy(record.read_name()).into_owned(),
                    record.flags().bits(),
                ));
            })
            .context("the reads could not be listed")?;
        rows.sort();
        let mut table = String::from("name\tflag\tstart\tend\trow\n");
        for (row, start, end, name, flag) in rows {
            use std::fmt::Write as _;
            let _ = writeln!(table, "{name}\t{flag}\t{}\t{end}\t{row}", start + 1);
        }
        Ok(table)
    }

    /// Takes a way out offered on a "too many reads" notice.
    pub(crate) fn apply_read_notice_action(
        &mut self,
        panel_id: rgv_core::PanelId,
        track_id: rgv_core::TrackId,
        action: crate::ui::frame::read_notices::ReadNoticeAction,
    ) -> anyhow::Result<()> {
        use crate::ui::frame::read_notices::ReadNoticeAction;
        use anyhow::Context as _;
        match action {
            ReadNoticeAction::Retry => {
                self.request_alignment_scene_camera_update(panel_id, track_id);
            }
            ReadNoticeAction::RaiseCache(mib) => {
                let mut preferences = crate::action::Preferences::of(&self.session.settings);
                preferences.cache_budget_mib = mib;
                self.apply_action(crate::action::Action::SetPreferences(preferences))?;
                self.session.data_status = format!("Cache budget raised to {mib} MiB");
            }
            ReadNoticeAction::ZoomToFit(fraction) => {
                let panel = self
                    .session
                    .panels
                    .get(panel_id)
                    .context("the panel has closed")?;
                let view = panel.viewport.interval();
                let (start, end) = narrowed_view((view.start(), view.end()), fraction);
                let locus = format!("{}:{}-{}", panel.contig_name, start + 1, end);
                self.navigate_to_locus(panel_id, &locus)?;
                self.session.data_status = format!("Zoomed in to {locus}");
            }
            ReadNoticeAction::Downsample => {
                let mut settings = self
                    .session
                    .alignment_settings(track_id)
                    .context("the alignment track was not found")?;
                settings.filters.read_sampling =
                    rgv_core::AlignmentReadSampling::downsampled_default();
                self.set_alignment_settings(vec![(track_id, settings)])?;
                self.session.data_status = "Set to Downsampled: a sample of the reads is shown; \
                                            coverage still counts every read"
                    .to_owned();
            }
            ReadNoticeAction::ShowEveryRead => {
                let mut settings = self
                    .session
                    .alignment_settings(track_id)
                    .context("the alignment track was not found")?;
                settings.filters.read_sampling = rgv_core::AlignmentReadSampling::Complete;
                self.set_alignment_settings(vec![(track_id, settings)])?;
                self.session.data_status = "Set to Complete: every read is shown".to_owned();
            }
            ReadNoticeAction::ReadsPerWindow(reads) => {
                let mut settings = self
                    .session
                    .alignment_settings(track_id)
                    .context("the alignment track was not found")?;
                let window_bases = match settings.filters.read_sampling {
                    rgv_core::AlignmentReadSampling::Downsampled { window_bases, .. } => {
                        window_bases
                    }
                    rgv_core::AlignmentReadSampling::Complete => {
                        match rgv_core::AlignmentReadSampling::downsampled_default() {
                            rgv_core::AlignmentReadSampling::Downsampled {
                                window_bases, ..
                            } => window_bases,
                            rgv_core::AlignmentReadSampling::Complete => 50,
                        }
                    }
                };
                settings.filters.read_sampling = rgv_core::AlignmentReadSampling::Downsampled {
                    window_bases,
                    maximum_reads: reads
                        .clamp(1, rgv_core::AlignmentReadSampling::MAXIMUM_READS_PER_WINDOW),
                };
                self.set_alignment_settings(vec![(track_id, settings)])?;
                self.session.data_status =
                    format!("Downsampled to {reads} reads per {window_bases} bp");
            }
        }
        self.mark_display_dirty("read notice action");
        Ok(())
    }

    /// Tightens the active panel's view to the data it shows and fits the reads to their
    /// area, and says what happened.
    pub(crate) fn fit_view_to_data(&mut self) -> String {
        let rows_fitted = self.fit_reads_to_their_area();
        let panel = self.session.panels.active();
        let view = panel.viewport.interval();
        let unchanged = |nothing: &str| {
            if rows_fitted {
                "Fitted the reads to their area".to_owned()
            } else {
                nothing.to_owned()
            }
        };
        let Some(data) = self.data_extent_in_view() else {
            return unchanged("Nothing in view to zoom to");
        };
        let Some((start, end)) = fitted_view((view.start(), view.end()), data) else {
            return unchanged("The data already fills the view");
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
    use super::{fitted_density, fitted_view, narrowed_view};

    #[test]
    fn a_view_narrows_about_its_centre() {
        assert_eq!(narrowed_view((1_000, 2_000), 0.5), (1_250, 1_750));
        // Never to fewer than forty bases, nor wider than it was.
        assert_eq!(narrowed_view((1_000, 2_000), 0.001), (1_480, 1_520));
        assert_eq!(narrowed_view((1_000, 1_020), 0.5), (1_000, 1_020));
    }

    #[test]
    fn rows_fill_their_area_within_what_a_row_may_be() {
        // Forty rows in 292 points: seven points each, a density of one.
        assert!((fitted_density(292.0, 40) - 1.0).abs() < 1e-4);
        // A few reads grow, but not into slabs.
        assert!((fitted_density(600.0, 8) - 4.0).abs() < 1e-4);
        // More rows than can be told apart: as thin as a row goes.
        assert!((fitted_density(300.0, 5_000) - crate::MIN_VERTICAL_DENSITY).abs() < 1e-4);
    }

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
