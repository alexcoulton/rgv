//! What the pointer is on within an annotation lane, beyond the lane's records themselves.
//!
//! - **Interactions** are picked by what is drawn under the pointer: the arc whose curve the
//!   pointer is on, or one of the two ends, which is a target of its own. (The pointer in the
//!   empty space under an arc is on nothing.)
//! - **Copy number**: the frequency band above the rows, and a mutation of another track
//!   marked on a row.
//! - **Features beyond their visibility window**: a column of the density view.
//!
//! Each is found from the lane's own layout or its own geometry, so it is where it is drawn.

use rgv_core::{TrackId, TrackKind};
use rgv_engine::TrackSnapshotData;
use rgv_layout::RectShape;
use rgv_session::selection::{InteractionSelection, MutationSelection};

use super::annotation_hover::AnnotationHoverTarget;
use crate::Viewer;
use crate::ui::TrackFrameKey;

/// One of the two ends of an interaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InteractionEnd {
    Source,
    Target,
}

impl InteractionEnd {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Source => "Source end",
            Self::Target => "Target end",
        }
    }

    /// This end of `record`, and the other.
    pub(crate) fn of(
        self,
        record: &rgv_hts::InteractionRecord,
    ) -> (&rgv_hts::InteractionEndpoint, &rgv_hts::InteractionEndpoint) {
        match self {
            Self::Source => (&record.source, &record.target),
            Self::Target => (&record.target, &record.source),
        }
    }
}

/// How near, in points, the pointer must be to an arc's curve or a mark's edge to be on it.
pub(crate) const POINTER_MARGIN: f32 = 4.0;

/// Where the pointer is within the annotation lane of one track of the active panel.
pub(crate) struct LanePointer {
    pub(crate) track_id: TrackId,
    pub(crate) frame_top: f32,
    pub(crate) frame_bottom: f32,
    /// Across, in points from the panel's left edge.
    pub(crate) local_x: f32,
    /// Down, in the panel's content coordinates (as lanes are laid out).
    pub(crate) content_y: f32,
}

/// The height of an arc's curve at `fraction` of the way across its rectangle, as the
/// rectangle shader draws it (`rectangle_shapes.wgsl`).
pub(crate) fn arc_curve_y(top: f32, height: f32, down: bool, fraction: f32) -> f32 {
    let stroke = super::annotation_hover::arc_stroke(height);
    let inner = (height - stroke).max(0.0);
    let parabola = 4.0 * (fraction - 0.5) * (fraction - 0.5);
    if down {
        top + height - stroke * 0.5 - inner * parabola
    } else {
        top + stroke * 0.5 + inner * parabola
    }
}

impl Viewer {
    /// The pointer within the lane of a track of one of `kinds`, when it is over one.
    pub(crate) fn annotation_lane_pointer(&self, kinds: &[TrackKind]) -> Option<LanePointer> {
        let scale = self.window.scale_factor();
        let x = (self.cursor.x / scale) as f32;
        let y = (self.cursor.y / scale) as f32;
        let panel_rect = self.active_panel_rect();
        if x < panel_rect.left() || x >= panel_rect.right() {
            return None;
        }
        let (frame, content_y) =
            self.visible_track_frame_at_screen_y(y, |frame| kinds.contains(&frame.kind))?;
        let TrackFrameKey::Auxiliary(track_id) = frame.key else {
            return None;
        };
        Some(LanePointer {
            track_id,
            frame_top: frame.top,
            frame_bottom: frame.bottom,
            local_x: x - panel_rect.left(),
            content_y,
        })
    }

    /// The interaction under the pointer and, when the pointer is on one of its ends, which:
    /// what is drawn there, not merely what spans that position.
    pub(crate) fn interaction_hit_at_cursor(
        &self,
    ) -> Option<(InteractionSelection, Option<InteractionEnd>)> {
        let pointer = self.annotation_lane_pointer(&[TrackKind::Interaction])?;
        let panel = self.session.panels.active();
        let (display, base, _, laid_out) = self.auxiliary_lane_hover_display(pointer.track_id)?;
        let records = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == pointer.track_id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::Interactions(query) => Some(query.records.as_slice()),
                _ => None,
            })?;
        // The lane is laid out over a wider interval than the view; the pointer in its terms.
        let x = pointer.local_x
            + ((panel.viewport.exact_start() - laid_out.exact_start()) / laid_out.bases_per_pixel())
                as f32;
        let y = pointer.content_y;
        let on_end = |endpoint: &rgv_hts::InteractionEndpoint| {
            rgv_core::contig_names_match(&endpoint.contig, &panel.contig_name)
                && x >= laid_out.pixel_at_genomic(endpoint.start) as f32 - POINTER_MARGIN
                && x <= laid_out.pixel_at_genomic(endpoint.end) as f32 + POINTER_MARGIN
        };
        display
            .rectangles
            .iter()
            .filter_map(|primitive| {
                let index = primitive
                    .object_id
                    .checked_sub(base)
                    .filter(|_| primitive.object_id != rgv_layout::NO_OBJECT_ID)
                    .and_then(|offset| usize::try_from(offset).ok())
                    .filter(|index| *index < records.len())?;
                let right = primitive.x + primitive.width;
                let arc = match primitive.shape {
                    RectShape::JunctionArcUp => Some(false),
                    RectShape::JunctionArcDown => Some(true),
                    _ => None,
                };
                if let Some(down) = arc {
                    // On the arc: near its curve, not anywhere in the box around it.
                    if x < primitive.x - POINTER_MARGIN || x > right + POINTER_MARGIN {
                        return None;
                    }
                    let fraction = ((x - primitive.x) / primitive.width.max(1.0)).clamp(0.0, 1.0);
                    let distance =
                        (y - arc_curve_y(primitive.y, primitive.height, down, fraction)).abs();
                    let reach = super::annotation_hover::arc_stroke(primitive.height) * 0.5
                        + POINTER_MARGIN;
                    // An end under the pointer is preferred to an arc passing over it.
                    (distance <= reach).then_some((distance + 1.0, index, None))
                } else {
                    let inside = x >= primitive.x - POINTER_MARGIN
                        && x <= right + POINTER_MARGIN
                        && y >= primitive.y - POINTER_MARGIN
                        && y <= primitive.y + primitive.height + POINTER_MARGIN;
                    let record = &records[index];
                    let end = if on_end(&record.source) {
                        Some(InteractionEnd::Source)
                    } else if on_end(&record.target) {
                        Some(InteractionEnd::Target)
                    } else {
                        None
                    };
                    inside.then_some((0.0, index, end))
                }
            })
            .min_by(|left, right| left.0.total_cmp(&right.0).then(left.1.cmp(&right.1)))
            .map(|(_, record_index, end)| {
                (
                    InteractionSelection {
                        track_id: pointer.track_id,
                        record_index,
                    },
                    end,
                )
            })
    }

    /// What the pointer is on in a copy-number lane other than a segment: the frequency band,
    /// or a mutation of the overlaid track marked on a sample's row.
    pub(crate) fn copy_number_extra_at_cursor(&self) -> Option<AnnotationHoverTarget> {
        let pointer = self.annotation_lane_pointer(&[TrackKind::CopyNumber])?;
        let panel = self.session.panels.active();
        let settings = &self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == pointer.track_id)?
            .copy_number;
        let query = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == pointer.track_id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::CopyNumber(query) => Some(query.as_ref()),
                _ => None,
            })?;
        let position = panel
            .viewport
            .genomic_at_pixel(f64::from(pointer.local_x))
            .max(0.0) as u64;
        let local = pointer.content_y - pointer.frame_top;
        let rows_offset = rgv_layout::copy_number_rows_offset(settings);
        if settings.frequency_summary
            && local >= rgv_layout::COPY_NUMBER_HEADER_HEIGHT
            && local < rows_offset
        {
            return Some(AnnotationHoverTarget::CopyNumberFrequency {
                track_id: pointer.track_id,
                position,
            });
        }
        // A mutation mark on the row under the pointer.
        let mutation_track = settings.overlay_mutation_track?;
        let mutations = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == mutation_track)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::Mutations(query) => Some(query.as_ref()),
                _ => None,
            })?;
        let sample_metadata = self.session.sample_metadata.as_ref();
        let order = rgv_layout::copy_number_rows(query, settings, sample_metadata).order;
        let row_height = rgv_layout::cohort_row_height(
            true,
            pointer.frame_bottom - pointer.frame_top,
            rows_offset,
            order.len(),
            settings.row_height.clamp(6.0, 40.0),
        )
        .max(f32::MIN_POSITIVE);
        let row = ((local - rows_offset) / row_height).floor();
        if row < 0.0 {
            return None;
        }
        let sample = query.samples.get(*order.get(row as usize)?)?;
        let mutation_sample = mutations
            .samples
            .iter()
            .position(|candidate| candidate == sample)?;
        let tolerance =
            (panel.viewport.bases_per_pixel() * f64::from(POINTER_MARGIN)).ceil() as u64;
        crate::display::auxiliary::mutation_record_index_at_position(
            &mutations.records,
            mutation_sample,
            position,
            tolerance,
        )
        .map(|record_index| AnnotationHoverTarget::OverlayMutation {
            lane: pointer.track_id,
            mutation: MutationSelection {
                track_id: mutation_track,
                record_index,
            },
        })
    }

    /// The column of a feature lane's density view under the pointer, when the lane is
    /// beyond its visibility window.
    pub(crate) fn feature_density_at_cursor(&self) -> Option<AnnotationHoverTarget> {
        let pointer = self.annotation_lane_pointer(&[TrackKind::Feature, TrackKind::GeneModel])?;
        let panel = self.session.panels.active();
        let track = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == pointer.track_id)?;
        if !track.feature.draws_density(panel.viewport.interval().len())
            && self.panel_genome_projection(panel.id).is_none()
        {
            return None;
        }
        Some(AnnotationHoverTarget::FeatureDensity {
            track_id: pointer.track_id,
            position: panel
                .viewport
                .genomic_at_pixel(f64::from(pointer.local_x))
                .max(0.0) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arc_is_highest_in_the_middle_and_down_at_its_feet() {
        // An arc 60 points tall from y 40: its curve runs through the middle of its stroke.
        let stroke = super::super::annotation_hover::arc_stroke(60.0);
        let apex = arc_curve_y(40.0, 60.0, false, 0.5);
        assert!((apex - (40.0 + stroke * 0.5)).abs() < 0.01);
        let foot = arc_curve_y(40.0, 60.0, false, 0.0);
        assert!((foot - (100.0 - stroke * 0.5)).abs() < 0.01);
        assert!((arc_curve_y(40.0, 60.0, false, 1.0) - foot).abs() < 0.01);
        // Hanging down, the apex is at the bottom.
        assert!(arc_curve_y(40.0, 60.0, true, 0.5) > arc_curve_y(40.0, 60.0, true, 0.0));
    }
}
