//! The height that suits a lane's content, for a double-click on its edge.
//!
//! A sample lane (copy number, mutations, variant genotypes) is its samples at the row height
//! a new track has; a feature lane is the rows its features pack into in the view, at a height
//! a name and a body fit in; any other lane is the height new tracks open at.

use rgv_core::{FeatureDisplayMode, TrackId, TrackKind};
use rgv_engine::TrackSnapshotData;
use rgv_layout::{FITTED_LANE_BOTTOM_PADDING, TrackLayoutOptions};

use crate::Viewer;

/// The height of one feature row with its name above it, and of one without.
const FEATURE_ROW_HEIGHT: f32 = 24.0;
const SQUISHED_FEATURE_ROW_HEIGHT: f32 = 10.0;
/// The tallest a double-click makes a lane; a drag can go further.
const MAXIMUM_FITTED_HEIGHT: f32 = 600.0;

/// The height of `rows` rows of `row_height`, under `above` points of header.
pub(crate) fn fitted_lane_height(above: f32, rows: usize, row_height: f32) -> f32 {
    (above + rows.max(1) as f32 * row_height + FITTED_LANE_BOTTOM_PADDING)
        .clamp(40.0, MAXIMUM_FITTED_HEIGHT)
}

impl Viewer {
    /// The height that suits what an annotation track shows in the active panel now.
    pub(crate) fn lane_content_height(&self, track_id: TrackId) -> Option<f32> {
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id)?;
        let panel = self.session.panels.active();
        let default_height = f32::from(self.session.settings.default_track_height);
        let data = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == track_id)
            .map(|snapshot| &snapshot.data);
        let metadata = self.session.sample_metadata.as_ref();
        Some(match data {
            Some(TrackSnapshotData::CopyNumber(query)) => fitted_lane_height(
                rgv_layout::copy_number_rows_offset(&track.copy_number),
                rgv_layout::copy_number_rows(query, &track.copy_number, metadata)
                    .order
                    .len(),
                rgv_core::CopyNumberTrackSettings::default().row_height,
            ),
            Some(TrackSnapshotData::Mutations(query)) => fitted_lane_height(
                rgv_layout::MUTATION_HEADER_HEIGHT,
                rgv_layout::mutation_rows(query, &track.mutation, metadata)
                    .order
                    .len(),
                rgv_core::MutationTrackSettings::default().row_height,
            ),
            Some(TrackSnapshotData::Variants(query))
                if track.kind == TrackKind::Variant && track.variant.show_genotypes =>
            {
                let interval = panel.viewport.interval();
                let samples = rgv_layout::variant_sample_order(
                    query,
                    &track.variant,
                    metadata,
                    self.selected_auxiliary_record(panel.id, track_id),
                    Some((interval.start(), interval.end())),
                )
                .rows
                .len();
                let mut settings = track.variant.clone();
                settings.display_mode = FeatureDisplayMode::Expanded;
                settings.genotype_row_height =
                    rgv_core::VariantTrackSettings::default().genotype_row_height;
                rgv_layout::variant_track_height(samples, &settings)
            }
            Some(TrackSnapshotData::Features(query)) => {
                let records = query.as_slice();
                let presentation = crate::display::auxiliary::feature_presentation(track, records);
                let options = TrackLayoutOptions {
                    height: default_height,
                    fit_rows: true,
                    ..TrackLayoutOptions::default()
                }
                .with_feature_settings(&track.feature, panel.viewport.interval().len());
                if options.feature_density_view {
                    default_height
                } else {
                    let (_, stats, _) = rgv_layout::layout_feature_lane(
                        records,
                        panel.viewport,
                        options,
                        None,
                        presentation.as_ref(),
                        None,
                    );
                    let row_height = match track.feature.display_mode {
                        FeatureDisplayMode::Squished => SQUISHED_FEATURE_ROW_HEIGHT,
                        _ if track.feature.hide_names => SQUISHED_FEATURE_ROW_HEIGHT + 4.0,
                        _ => FEATURE_ROW_HEIGHT,
                    };
                    fitted_lane_height(0.0, stats.feature_rows, row_height)
                }
            }
            _ => default_height,
        })
    }

    /// A double-click on an annotation lane's edge: the lane takes the height that suits its
    /// content. Returns that height, for the presentation to take.
    pub(crate) fn fit_lane_to_content(&mut self, track_id: TrackId) -> Option<f32> {
        let height = self.lane_content_height(track_id)?;
        if self.lane_height_is_its_variant_rows(track_id) {
            self.deferred_sample_sorts.push(
                crate::workspace::region_tools::DeferredSampleSort::VariantRows(track_id, height),
            );
        }
        Some(height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fitted_lane_is_its_rows_under_its_header_within_limits() {
        assert_eq!(fitted_lane_height(24.0, 6, 14.0), 24.0 + 84.0 + 6.0);
        // One row at least, and never shorter than a lane can be.
        assert_eq!(fitted_lane_height(0.0, 0, 24.0), 40.0);
        // A cohort of thousands does not take the window.
        assert_eq!(fitted_lane_height(24.0, 5_000, 14.0), MAXIMUM_FITTED_HEIGHT);
    }
}
