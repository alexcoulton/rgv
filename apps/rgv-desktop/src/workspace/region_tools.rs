//! Making and using regions of interest from the view itself: drawing one across the tracks,
//! adding the view (or its centre base) with a key, copying a region's sequence, and sorting
//! the samples of copy-number tracks by a region.
//!
//! Drawing is a mode entered from **Regions > Draw a region**: the next drag across the tracks
//! marks the region and the mode ends. Outside the mode a drag pans exactly as it always has,
//! so no gesture of the view changes meaning.

use rgv_core::{CopyNumberSortLocus, CopyNumberSortMode, PanelId, RegionOfInterest, SessionLocus};

use crate::Viewer;

/// The colour a new region takes, as **Add current view as region** gives it.
pub(crate) const NEW_REGION_COLOR: [u8; 4] = [45, 92, 175, 48];

/// A region being drawn: the mode is on; `anchor` is set once the button is down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RegionDraw {
    /// The panel the drag began in and the base it began on.
    pub(crate) anchor: Option<(PanelId, u64)>,
}

/// A region waiting to be added to the workspace's list at the next frame's commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegionToAdd {
    pub(crate) locus: SessionLocus,
    pub(crate) name: Option<String>,
}

/// A change to how a lane's samples are ordered, asked for while a frame was being shown. It
/// is applied after the frame has committed its own track settings, which would otherwise
/// write the settings it began with over the change.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeferredSampleSort {
    /// One lane's samples by a sample-table column.
    Attribute(rgv_core::TrackId, String),
    /// Every copy-number track's samples by their value over a region.
    Region(RegionOfInterest, CopyNumberSortMode),
    /// A variant lane's edge was dragged to this height: its sample rows are resized to fill
    /// it.
    VariantRows(rgv_core::TrackId, f32),
}

impl Viewer {
    /// Whether dragging this lane's edge resizes sample rows: a variant track showing
    /// genotypes, whose height is that of its rows.
    pub(crate) fn lane_height_is_its_variant_rows(&self, track_id: rgv_core::TrackId) -> bool {
        self.session.tracks.tracks().iter().any(|track| {
            track.id == track_id
                && track.kind == rgv_core::TrackKind::Variant
                && track.variant.show_genotypes
        })
    }

    /// Gives a variant lane the row height at which its sample rows fill `height`.
    pub(crate) fn fit_variant_rows_to_height(&mut self, track_id: rgv_core::TrackId, height: f32) {
        let panel = self.session.panels.active();
        let Some(query) = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == track_id)
            .and_then(|snapshot| match &snapshot.data {
                rgv_engine::TrackSnapshotData::Variants(query) => Some(query.as_ref()),
                _ => None,
            })
        else {
            return;
        };
        let mut tracks = self.session.tracks.tracks().to_vec();
        let Some(track) = tracks.iter_mut().find(|track| track.id == track_id) else {
            return;
        };
        let interval = panel.viewport.interval();
        let samples = rgv_layout::variant_sample_order(
            query,
            &track.variant,
            self.session.sample_metadata.as_ref(),
            self.selected_auxiliary_record(panel.id, track_id),
            Some((interval.start(), interval.end())),
        )
        .rows
        .len();
        let Some(row_height) =
            rgv_layout::variant_row_height_for_track_height(samples, &track.variant, height)
        else {
            return;
        };
        if track.variant.display_mode == rgv_core::FeatureDisplayMode::Expanded
            && (track.variant.genotype_row_height - row_height).abs() < 0.01
        {
            return;
        }
        // The dragged height is the row height itself, so the presets step aside.
        track.variant.display_mode = rgv_core::FeatureDisplayMode::Expanded;
        track.variant.genotype_row_height = row_height;
        self.set_changed_track_configs(tracks);
        self.mark_display_dirty("variant rows resized");
    }

    /// Applies the sample sorts asked for during the frame just committed.
    pub(crate) fn apply_deferred_sample_sorts(&mut self) {
        for sort in std::mem::take(&mut self.deferred_sample_sorts) {
            match sort {
                DeferredSampleSort::Attribute(track_id, column) => {
                    self.sort_lane_samples_by_attribute(track_id, &column);
                }
                DeferredSampleSort::Region(region, mode) => {
                    self.sort_samples_by_region(&region, mode);
                }
                DeferredSampleSort::VariantRows(track_id, height) => {
                    self.fit_variant_rows_to_height(track_id, height);
                }
            }
        }
    }
}

/// What a row of the regions window asks to be done with its region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegionCommand {
    CopySequence,
    SortSamples(CopyNumberSortMode),
}

/// The half-open span between the base a drag began on and the base it is on now, whichever
/// way it went: both bases are inside it.
pub(crate) fn drawn_span(anchor: u64, current: u64) -> (u64, u64) {
    (anchor.min(current), anchor.max(current).saturating_add(1))
}

/// The base under `x` (points from the panel's left edge) in `viewport`, held within it.
pub(crate) fn base_at_panel_x(viewport: &rgv_core::Viewport, x: f32) -> u64 {
    let interval = viewport.interval();
    (viewport.genomic_at_pixel(f64::from(x)).floor().max(0.0) as u64)
        .clamp(interval.start(), interval.end().saturating_sub(1))
}

impl Viewer {
    /// Queues a region for the workspace's list; it is added (as an undoable edit) when the
    /// frame commits.
    pub(crate) fn queue_region(&mut self, locus: SessionLocus, name: Option<String>) {
        // A region made on the genome axis is kept as the chromosome coordinates it stands
        // for; one that crosses a boundary is cut to the chromosome it begins on.
        let locus = match self
            .genome_projection()
            .filter(|_| {
                rgv_core::is_whole_genome_contig(&locus.contig)
                    && self
                        .session
                        .assembly
                        .dictionary
                        .id_by_name(&locus.contig)
                        .is_none()
            })
            .and_then(|projection| {
                crate::ui::frame::annotation_hover::genome_axis_locus(
                    &projection,
                    locus.start,
                    locus.end,
                )
            }) {
            Some((contig, start, end)) => SessionLocus {
                contig,
                start,
                end: end.max(start + 1),
            },
            None => locus,
        };
        self.session.data_status = format!(
            "Added region {}:{}-{}",
            locus.contig,
            locus.start.saturating_add(1),
            locus.end
        );
        self.regions_to_add.push(RegionToAdd { locus, name });
        self.window.request_redraw();
    }

    /// Ctrl-R adds the focused panel's view as a region; with Shift, its centre base.
    pub(crate) fn add_view_region(&mut self, centre_only: bool) {
        let panel = self.session.panels.active();
        let interval = panel.viewport.interval();
        let (start, end) = if centre_only {
            let centre = interval.start() + interval.len() / 2;
            (centre, centre + 1)
        } else {
            (interval.start(), interval.end())
        };
        let contig = panel.contig_name.clone();
        self.queue_region(SessionLocus { contig, start, end }, None);
    }

    /// Enters the draw mode: the next drag across the tracks marks a region.
    pub(crate) fn begin_region_draw(&mut self) {
        self.region_draw = Some(RegionDraw::default());
        "Drag across the tracks to draw a region; Esc cancels"
            .clone_into(&mut self.session.data_status);
        self.window.request_redraw();
    }

    /// Leaves the draw mode without a region. Returns whether it was on.
    pub(crate) fn cancel_region_draw(&mut self) -> bool {
        let was_drawing = self.region_draw.take().is_some();
        if was_drawing {
            "Region drawing cancelled".clone_into(&mut self.session.data_status);
            self.window.request_redraw();
        }
        was_drawing
    }

    /// The base under the pointer in `panel_id`, held within the panel's view.
    fn base_under_pointer_in(&self, panel_id: PanelId) -> Option<u64> {
        let column = self.panel_column_rect(panel_id)?;
        let x = (self.cursor.x / self.window.scale_factor()) as f32;
        Some(base_at_panel_x(
            &self.session.panels.get(panel_id)?.viewport,
            x.clamp(column.left(), column.right()) - column.left(),
        ))
    }

    /// The region whose bar, along the top of the tracks, is under the pointer.
    pub(crate) fn region_bar_at_cursor(&self) -> Option<u64> {
        let scale = self.window.scale_factor();
        let (x, y) = (
            (self.cursor.x / scale) as f32,
            (self.cursor.y / scale) as f32,
        );
        let top = self.canvas_geometry().viewport.top();
        // A little below the bar as well: it is thin.
        if y < top || y > top + crate::display::REGION_BAR_HEIGHT + 4.0 {
            return None;
        }
        let panel_id = self.panel_at_cursor()?;
        self.region_spans(panel_id)
            .into_iter()
            .filter(|(_, left, right)| {
                let (left, right) = crate::display::region_bar_span(*left, *right);
                (left..=right).contains(&x)
            })
            // The narrowest under the pointer: a region inside another stays reachable.
            .min_by(|(_, left_a, right_a), (_, left_b, right_b)| {
                (right_a - left_a).total_cmp(&(right_b - left_b))
            })
            .map(|(region, _, _)| region.id)
    }

    /// A press on a region's bar selects the region; returns whether the press was taken.
    pub(crate) fn region_bar_press(&mut self) -> bool {
        let Some(id) = self.region_bar_at_cursor() else {
            return false;
        };
        self.selected_region = Some(id);
        if let Some(region) = self
            .session
            .regions_of_interest
            .iter()
            .find(|region| region.id == id)
        {
            self.session.data_status = format!(
                "Selected region {} · {}:{}-{} · Delete removes it",
                region.name,
                region.locus.contig,
                region.locus.start + 1,
                region.locus.end
            );
        }
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("region selected");
        self.window.request_redraw();
        true
    }

    /// Clears the region selection; returns whether there was one.
    pub(crate) fn clear_selected_region(&mut self) -> bool {
        if self.selected_region.take().is_none() {
            return false;
        }
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("region deselected");
        self.window.request_redraw();
        true
    }

    /// Delete on a selected region: removes it, as one step Undo brings back. Returns whether
    /// a region was selected.
    pub(crate) fn remove_selected_region(&mut self) -> bool {
        let Some(id) = self.selected_region.take() else {
            return false;
        };
        let Some(name) = self
            .session
            .regions_of_interest
            .iter()
            .find(|region| region.id == id)
            .map(|region| region.name.clone())
        else {
            return false;
        };
        let regions = self
            .session
            .regions_of_interest
            .iter()
            .filter(|region| region.id != id)
            .cloned()
            .collect();
        match self.apply_action(crate::action::Action::SetWorkspaceLists {
            regions,
            review_items: self.session.review_items.clone(),
        }) {
            Ok(_) => {
                self.session.data_status = format!("Removed region {name}; Undo brings it back");
                self.rebuild_all_panel_displays();
                self.mark_display_dirty("region removed with Delete");
            }
            Err(error) => self.report_error(error.to_string()),
        }
        true
    }

    /// The primary button went down over the tracks. In the draw mode this anchors the
    /// region and the press is not a pan; returns whether it was taken.
    pub(crate) fn region_draw_press(&mut self) -> bool {
        if self.region_draw.is_none() {
            return false;
        }
        let Some(panel_id) = self.panel_at_cursor() else {
            return false;
        };
        let Some(base) = self.base_under_pointer_in(panel_id) else {
            return false;
        };
        self.region_draw = Some(RegionDraw {
            anchor: Some((panel_id, base)),
        });
        self.window.request_redraw();
        true
    }

    /// The span the drag in progress covers, in its panel.
    pub(crate) fn region_draw_span(&self) -> Option<(PanelId, u64, u64)> {
        let (panel_id, anchor) = self.region_draw?.anchor?;
        let (start, end) = drawn_span(anchor, self.base_under_pointer_in(panel_id)?);
        Some((panel_id, start, end))
    }

    /// The primary button came up. In the draw mode with a drag under way this adds the
    /// region and ends the mode; returns whether the release was taken.
    pub(crate) fn region_draw_release(&mut self) -> bool {
        let Some(draw) = self.region_draw else {
            return false;
        };
        if draw.anchor.is_none() {
            return false;
        }
        let span = self.region_draw_span();
        self.region_draw = None;
        if let Some((panel_id, start, end)) = span
            && let Some(panel) = self.session.panels.get(panel_id)
        {
            let contig = panel.contig_name.clone();
            self.queue_region(SessionLocus { contig, start, end }, None);
        }
        self.window.request_redraw();
        true
    }

    /// The bases of `locus` from what the focused panel holds, when it holds them all.
    fn loaded_region_sequence(&self, locus: &SessionLocus) -> Option<String> {
        let panel = self.session.panels.active();
        if !rgv_core::contig_names_match(&panel.contig_name, &locus.contig) {
            return None;
        }
        let (reference, _) = self.feature_coding_reference(panel.id)?;
        (locus.start..locus.end)
            .map(|position| reference.base_at(position).map(char::from))
            .collect()
    }

    /// Copies the reference sequence of `region`. Bases are held for what a panel shows, so a
    /// region the focused panel does not hold is gone to first and copied when it has loaded.
    pub(crate) fn copy_region_sequence(&mut self, region: &RegionOfInterest) {
        let length = region.locus.end.saturating_sub(region.locus.start);
        if length == 0 {
            return;
        }
        if length > rgv_engine::MAX_REFERENCE_QUERY_BASES {
            self.report_error(format!(
                "{} is {length} bases; sequence can be copied for regions of up to {} bases",
                region.name,
                rgv_engine::MAX_REFERENCE_QUERY_BASES
            ));
            return;
        }
        if self.session.reference_source.is_none() {
            self.report_error("No reference sequence is loaded to copy from");
            return;
        }
        if let Some(sequence) = self.loaded_region_sequence(&region.locus) {
            self.finish_region_copy(&region.name, sequence);
            return;
        }
        let locus = format!(
            "{}:{}-{}",
            region.locus.contig,
            region.locus.start.saturating_add(1),
            region.locus.end
        );
        match self.navigate_to_locus(self.session.panels.active().id, &locus) {
            Ok(()) => {
                self.session.data_status = format!("Loading the sequence of {}…", region.name);
                self.pending_region_copy = Some(region.clone());
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }

    fn finish_region_copy(&mut self, name: &str, sequence: String) {
        self.session.data_status = format!(
            "Copied the {} bases of {name} (forward strand)",
            sequence.len()
        );
        self.egui_context.copy_text(sequence);
        self.window.request_redraw();
    }

    /// Copies a region's sequence once the panel that went to it holds its bases. Dropped if
    /// the panel moves off the region first.
    pub(crate) fn check_pending_region_copy(&mut self) {
        let Some(region) = &self.pending_region_copy else {
            return;
        };
        let panel = self.session.panels.active();
        let view = panel.viewport.interval();
        if !rgv_core::contig_names_match(&panel.contig_name, &region.locus.contig)
            || view.end() <= region.locus.start
            || region.locus.end <= view.start()
        {
            self.pending_region_copy = None;
            return;
        }
        if let Some(sequence) = self.loaded_region_sequence(&region.locus) {
            let name = region.name.clone();
            self.pending_region_copy = None;
            self.finish_region_copy(&name, sequence);
        }
    }

    /// Sorts the samples of every copy-number track by their value over `region`, as one
    /// undoable edit. Returns how many tracks were sorted.
    pub(crate) fn sort_samples_by_region(
        &mut self,
        region: &RegionOfInterest,
        mode: CopyNumberSortMode,
    ) -> usize {
        let sort_locus = (mode != CopyNumberSortMode::FileOrder).then(|| CopyNumberSortLocus {
            contig: region.locus.contig.clone(),
            start: region.locus.start,
            end: region.locus.end,
        });
        let tracks = self
            .session
            .tracks
            .tracks()
            .iter()
            .filter(|track| track.kind == rgv_core::TrackKind::CopyNumber)
            .filter_map(|track| {
                let mut config = track.clone();
                config.copy_number.sort_mode = mode;
                config.copy_number.sort_locus.clone_from(&sort_locus);
                (config != *track && config.copy_number.is_valid()).then_some(config)
            })
            .collect::<Vec<_>>();
        let count = tracks.len();
        if count == 0 {
            self.session.data_status = if self
                .session
                .tracks
                .tracks()
                .iter()
                .any(|track| track.kind == rgv_core::TrackKind::CopyNumber)
            {
                format!("Samples are already sorted by {}", region.name)
            } else {
                "No copy-number track is open to sort the samples of".to_owned()
            };
            return 0;
        }
        match self.apply_action(crate::action::Action::SetTrackConfigs { tracks }) {
            Ok(_) => {
                self.session.data_status = format!(
                    "Sorted the samples of {count} copy-number track{} by {} over {}",
                    if count == 1 { "" } else { "s" },
                    match mode {
                        CopyNumberSortMode::Amplification => "amplification",
                        CopyNumberSortMode::Deletion => "deletion",
                        CopyNumberSortMode::FileOrder => "file order",
                    },
                    region.name
                );
                self.rebuild_all_panel_displays();
                count
            }
            Err(error) => {
                self.report_error(error.to_string());
                0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_span_holds_both_ends_whichever_way_the_drag_went() {
        assert_eq!(drawn_span(100, 140), (100, 141));
        assert_eq!(drawn_span(140, 100), (100, 141));
        // A press and release on one base is that base.
        assert_eq!(drawn_span(100, 100), (100, 101));
    }

    #[test]
    fn the_base_under_the_pointer_stays_within_the_view() {
        let interval =
            rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 1_000, 2_000).unwrap();
        let viewport = rgv_core::Viewport::new(interval, 1_000.0).unwrap();
        assert_eq!(base_at_panel_x(&viewport, 0.0), 1_000);
        assert_eq!(base_at_panel_x(&viewport, 250.4), 1_250);
        // Dragged past either edge of the panel, the region ends at the view's edge.
        assert_eq!(base_at_panel_x(&viewport, -40.0), 1_000);
        assert_eq!(base_at_panel_x(&viewport, 5_000.0), 1_999);
    }
}
