use crate::ui::{TrackFrameKey, TrackSubtrack};
use crate::{MAX_OVERLAY_GUTTER_MEMBERS, Viewer};
use rgv_core::PanelId;

#[cfg(test)]
use rgv_core::FeatureDisplayMode;
use rgv_core::{
    CopyNumberValueMode, GwasTrackSettings, QuantitativeArithmetic, QuantitativeScaleMode,
    QuantitativeScaleTransform, QuantitativeTrackSettings, TrackConfig, TrackId, TrackKind,
    Viewport,
};
use rgv_engine::{TrackSnapshot, TrackSnapshotData};
use rgv_layout::{
    DisplayList, FeaturePresentation, ObjectIdAllocator, ObjectIdRange, QuantitativeRange,
    TrackLayoutOptions, compose_quantitative_records, gwas_point_y, quantitative_data_range,
};
use std::borrow::Cow;

/// Contextual tracks take object ids from here upwards; lower ids stay with
/// the other users of the display-list id space.
pub(crate) const FIRST_CONTEXT_TRACK_OBJECT_ID: u32 = 1_000_000;

pub(crate) fn snapshot_record_count(snapshot: &TrackSnapshot) -> usize {
    snapshot_data_record_count(&snapshot.data)
}

/// Object ids a quantitative lane can emit: one per record when drawn raw, or
/// one per pixel-wide window when reduced.
pub(crate) fn quantitative_object_id_span(record_count: usize, viewport: Viewport) -> usize {
    record_count.max(viewport.pixel_width().ceil().max(1.0) as usize)
}

/// Reserves a block of object ids sized to the track and points `options` at
/// it. When the id space is exhausted the range is `None` and the caller must
/// [`strip_object_ids`] from the resulting display, leaving the track drawn
/// but unpickable rather than aliasing another track.
pub(crate) fn track_options_with_object_ids(
    allocator: &mut ObjectIdAllocator,
    record_count: usize,
    mut options: TrackLayoutOptions,
) -> (TrackLayoutOptions, Option<ObjectIdRange>) {
    let range = allocator.allocate(record_count);
    options.object_id_base = range.map_or(rgv_layout::NO_OBJECT_ID, ObjectIdRange::base);
    (options, range)
}

pub(crate) fn strip_object_ids(display: &mut DisplayList) {
    for rectangle in &mut display.rectangles {
        rectangle.object_id = rgv_layout::NO_OBJECT_ID;
    }
}

pub(crate) fn snapshot_data_record_count(data: &TrackSnapshotData) -> usize {
    match data {
        TrackSnapshotData::Features(records) => records.len(),
        TrackSnapshotData::Variants(query) => query.records.len(),
        TrackSnapshotData::Quantitative(query) => query.records.len(),
        TrackSnapshotData::CopyNumber(query) => query.segments.len(),
        TrackSnapshotData::Mutations(query) => query.records.len(),
        TrackSnapshotData::Interactions(query) => query.records.len(),
        TrackSnapshotData::Gwas(query) => query.records.len(),
    }
}

/// One feature lane's rows: the row at its top, how many rows its features last packed into,
/// and how many it shows at once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FeatureRowScroll {
    pub(crate) first: usize,
    pub(crate) rows: usize,
    pub(crate) shown: usize,
    /// Wheel travel not yet turned into a whole row.
    pending_points: f32,
}

/// Wheel travel, in points, that moves a feature lane by one row.
const FEATURE_ROW_SCROLL_POINTS: f32 = 18.0;

/// The label-column note of a feature lane showing only some of its rows.
pub(crate) fn feature_rows_note(scroll: FeatureRowScroll) -> Option<(String, String)> {
    (scroll.rows > scroll.shown).then(|| {
        (
            format!(
                "Rows {}-{} of {}",
                scroll.first + 1,
                (scroll.first + scroll.shown).min(scroll.rows),
                scroll.rows
            ),
            "scroll".to_owned(),
        )
    })
}

impl Viewer {
    /// The reference bases a panel holds and the genetic code of its contig: what drawing
    /// amino acids in coding exons needs. `None` until the panel's bases are loaded.
    pub(crate) fn feature_coding_reference(
        &self,
        panel_id: PanelId,
    ) -> Option<(
        std::sync::Arc<rgv_hts::ReferenceSlice>,
        rgv_core::GeneticCode,
    )> {
        let panel = self.session.panels.panel(panel_id);
        if panel.reference_slice_revision != self.session.reference_revision {
            return None;
        }
        Some((
            panel.reference_slice.clone()?,
            self.reference_genetic_code.for_contig(&panel.contig_name),
        ))
    }

    /// The row at the top of a feature lane.
    pub(crate) fn feature_first_row(&self, panel_id: PanelId, track_id: TrackId) -> usize {
        self.feature_row_scroll
            .borrow()
            .get(&(panel_id, track_id))
            .map_or(0, |scroll| scroll.first)
    }

    /// Records what a feature lane's layout found: its rows, and the top row it settled on.
    pub(crate) fn note_feature_rows(
        &self,
        panel_id: PanelId,
        track_id: TrackId,
        stats: &rgv_layout::TrackLayoutStats,
        shown: usize,
    ) -> FeatureRowScroll {
        let mut scrolls = self.feature_row_scroll.borrow_mut();
        let scroll = scrolls.entry((panel_id, track_id)).or_default();
        scroll.rows = stats.feature_rows;
        scroll.shown = shown;
        scroll.first = stats.first_feature_row;
        *scroll
    }

    /// Sets the top row of a feature lane; the layout brings it back within the rows there are.
    pub(crate) fn set_feature_first_row(
        &mut self,
        panel_id: PanelId,
        track_id: TrackId,
        row: usize,
    ) {
        self.feature_row_scroll
            .borrow_mut()
            .entry((panel_id, track_id))
            .or_default()
            .first = row;
        self.rebuild_all_panel_displays();
        self.mark_display_dirty("feature lane rows scrolled");
        self.window.request_redraw();
    }

    /// Scrolls a feature lane by wheel travel (positive is down). False when the lane has no
    /// further rows that way, so the travel belongs to the pane.
    pub(crate) fn scroll_feature_lane_rows(
        &mut self,
        panel_id: PanelId,
        track_id: TrackId,
        points: f32,
    ) -> bool {
        let next = {
            let mut scrolls = self.feature_row_scroll.borrow_mut();
            let Some(scroll) = scrolls.get_mut(&(panel_id, track_id)) else {
                return false;
            };
            let last = scroll.rows.saturating_sub(scroll.shown);
            if scroll.rows <= scroll.shown
                || (points > 0.0 && scroll.first >= last)
                || (points < 0.0 && scroll.first == 0)
            {
                scroll.pending_points = 0.0;
                return false;
            }
            scroll.pending_points += points;
            let rows = (scroll.pending_points / FEATURE_ROW_SCROLL_POINTS).trunc();
            if rows == 0.0 {
                return true;
            }
            scroll.pending_points -= rows * FEATURE_ROW_SCROLL_POINTS;
            let next = if rows > 0.0 {
                scroll.first.saturating_add(rows as usize).min(last)
            } else {
                scroll.first.saturating_sub((-rows) as usize)
            };
            if next == scroll.first {
                return true;
            }
            next
        };
        self.set_feature_first_row(panel_id, track_id, next);
        true
    }

    /// The feature or gene-model track whose lane lies at `screen_y` in the active panel.
    pub(crate) fn feature_lane_at_screen_y(&self, screen_y: f32) -> Option<TrackId> {
        let (frame, _) = self.visible_track_frame_at_screen_y(screen_y, |frame| {
            matches!(frame.kind, TrackKind::Feature | TrackKind::GeneModel)
        })?;
        match frame.key {
            TrackFrameKey::Auxiliary(track_id) => Some(track_id),
            TrackFrameKey::Reference
            | TrackFrameKey::Group { .. }
            | TrackFrameKey::Alignment(_) => None,
        }
    }
}

pub(crate) fn pinned_gene_layout_maximum_rows(height: f32) -> usize {
    ((height / 20.0).floor() as usize).clamp(1, TrackLayoutOptions::default().maximum_rows)
}

/// How a feature track's records are presented: for a gene-model track, one transcript per
/// gene (or all), the protein-coding filter and the genes expanded to every transcript; `None`
/// for any other track, whose records are drawn as they are.
pub(crate) fn feature_presentation(
    config: &TrackConfig,
    records: &[rgv_hts::FeatureRecord],
) -> Option<FeaturePresentation> {
    FeaturePresentation::for_track(
        records,
        &config.feature,
        config.kind == TrackKind::GeneModel,
    )
}

/// The drawn width of each record's label, as `presentation` labels it, at `font_size` (the
/// size `rgv_layout` emits the track's labels at).
pub(crate) fn measured_feature_label_widths(
    context: &egui::Context,
    records: &[rgv_hts::FeatureRecord],
    presentation: Option<&FeaturePresentation>,
    font_size: f32,
) -> Vec<f32> {
    context.fonts_mut(|fonts| {
        (0..records.len())
            .map(|index| {
                let label = FeaturePresentation::label_text(presentation, records, index);
                // Measured in the font `paint_genomic_text` draws labels with, so the layout's
                // collision gap holds on screen.
                fonts
                    .layout_no_wrap(
                        label,
                        egui::FontId::monospace(font_size),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
            })
            .collect()
    })
}

#[cfg(test)]
pub(crate) fn feature_layout_row_count(
    maximum_rows: usize,
    display_mode: FeatureDisplayMode,
) -> usize {
    match display_mode {
        FeatureDisplayMode::Collapsed => 1,
        FeatureDisplayMode::Squished => maximum_rows.saturating_mul(2).max(1),
        FeatureDisplayMode::Expanded => maximum_rows.max(1),
    }
}

pub(crate) fn quantitative_overlay_members<'a>(
    anchor: &'a TrackConfig,
    tracks: &[&'a TrackConfig],
) -> Vec<&'a TrackConfig> {
    let Some(group) = anchor.quantitative.overlay_group else {
        return vec![anchor];
    };
    tracks
        .iter()
        .copied()
        .filter(|track| {
            track.kind == TrackKind::Quantitative && track.quantitative.overlay_group == Some(group)
        })
        .collect()
}

pub(crate) fn quantitative_overlay_subtracks(
    members: &[&TrackConfig],
    top: f32,
    height: f32,
) -> Vec<TrackSubtrack> {
    if members.len() < 2 {
        return Vec::new();
    }
    let available_rows =
        (((height - 22.0).max(0.0) / 14.0).floor() as usize).clamp(1, MAX_OVERLAY_GUTTER_MEMBERS);
    let truncated = members.len() > available_rows;
    let show_omitted_summary = truncated && available_rows > 1;
    let member_rows = if show_omitted_summary {
        available_rows.saturating_sub(1)
    } else {
        members.len().min(available_rows)
    };
    let mut subtracks = members
        .iter()
        .take(member_rows)
        .enumerate()
        .map(|(index, member)| TrackSubtrack {
            alignment_subtrack: None,
            label: member.name.clone(),
            detail: member
                .quantitative
                .overlay_group
                .map(|group| format!("overlay {group}")),
            top: top + 22.0 + index as f32 * 14.0,
            bottom: top + 36.0 + index as f32 * 14.0,
            collapsed: !member.visible || member.collapsed,
            composite_member: Some(member.id),
        })
        .collect::<Vec<_>>();
    if show_omitted_summary {
        let omitted = members.len().saturating_sub(member_rows);
        let index = subtracks.len();
        subtracks.push(TrackSubtrack {
            alignment_subtrack: None,
            label: format!("+{omitted} more tracks"),
            detail: Some("Open the Tracks menu to inspect every overlay member".to_owned()),
            top: top + 22.0 + index as f32 * 14.0,
            bottom: top + 36.0 + index as f32 * 14.0,
            collapsed: false,
            composite_member: None,
        });
    }
    subtracks
}

pub(crate) fn normalize_quantitative_overlay_settings(
    controls: &mut [(TrackId, QuantitativeTrackSettings)],
    edited_track: Option<TrackId>,
) {
    let edited_group_transform = edited_track.and_then(|edited_track| {
        controls
            .iter()
            .find(|(track_id, _)| *track_id == edited_track)
            .and_then(|(_, settings)| {
                settings
                    .overlay_group
                    .map(|group| (group, settings.scale_transform))
            })
    });
    for (_, settings) in controls {
        let Some(group) = settings.overlay_group else {
            continue;
        };
        settings.scale_mode = QuantitativeScaleMode::Shared;
        settings.scale_group = Some(group);
        if let Some((edited_group, transform)) = edited_group_transform
            && edited_group == group
        {
            settings.scale_transform = transform;
        }
    }
}

pub(crate) fn shared_copy_number_range(
    target: &TrackConfig,
    tracks: &[TrackConfig],
    snapshots: &[TrackSnapshot],
) -> Option<QuantitativeRange> {
    let target_query = snapshots
        .iter()
        .find(|snapshot| snapshot.id == target.id)
        .and_then(|snapshot| match &snapshot.data {
            TrackSnapshotData::CopyNumber(query) => Some(query.as_ref()),
            TrackSnapshotData::Features(_)
            | TrackSnapshotData::Variants(_)
            | TrackSnapshotData::Quantitative(_)
            | TrackSnapshotData::Mutations(_)
            | TrackSnapshotData::Interactions(_)
            | TrackSnapshotData::Gwas(_) => None,
        })?;
    let target_semantics = effective_copy_number_semantics(target, target_query);
    let baseline = match target_semantics {
        rgv_hts::CopyNumberValueSemantics::LogRatio => 0.0,
        rgv_hts::CopyNumberValueSemantics::Absolute => 2.0,
    };
    let mut minimum: f32 = baseline;
    let mut maximum: f32 = baseline;
    let mut found = false;
    for track in tracks.iter().filter(|track| {
        track.visible
            && track.kind == TrackKind::CopyNumber
            && track.quantitative.scale_mode == QuantitativeScaleMode::Shared
            && track.quantitative.scale_transform == target.quantitative.scale_transform
            && track.quantitative.scale_group == target.quantitative.scale_group
    }) {
        let Some(query) = snapshots
            .iter()
            .find(|snapshot| snapshot.id == track.id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::CopyNumber(query) => Some(query.as_ref()),
                TrackSnapshotData::Features(_)
                | TrackSnapshotData::Variants(_)
                | TrackSnapshotData::Quantitative(_)
                | TrackSnapshotData::Mutations(_)
                | TrackSnapshotData::Interactions(_)
                | TrackSnapshotData::Gwas(_) => None,
            })
        else {
            continue;
        };
        if effective_copy_number_semantics(track, query) != target_semantics {
            continue;
        }
        for value in query
            .segments
            .iter()
            .map(|segment| segment.value)
            .filter(|value| value.is_finite())
        {
            minimum = minimum.min(value);
            maximum = maximum.max(value);
            found = true;
        }
    }
    found.then(|| {
        if minimum < maximum {
            QuantitativeRange { minimum, maximum }
        } else {
            let padding = minimum.abs().max(1.0) * 0.05;
            QuantitativeRange {
                minimum: minimum - padding,
                maximum: maximum + padding,
            }
        }
    })
}

pub(crate) fn effective_copy_number_semantics(
    track: &TrackConfig,
    query: &rgv_hts::CopyNumberQuery,
) -> rgv_hts::CopyNumberValueSemantics {
    match track.copy_number.value_mode {
        CopyNumberValueMode::Automatic => query.inferred_value_semantics,
        CopyNumberValueMode::LogRatio => rgv_hts::CopyNumberValueSemantics::LogRatio,
        CopyNumberValueMode::Absolute => rgv_hts::CopyNumberValueSemantics::Absolute,
    }
}

pub(crate) fn shared_quantitative_range(
    tracks: &[TrackConfig],
    snapshots: &[TrackSnapshot],
    viewport: Viewport,
    transform: QuantitativeScaleTransform,
    scale_group: Option<u32>,
) -> Option<QuantitativeRange> {
    tracks
        .iter()
        .filter(|track| {
            track.visible
                && track.kind == TrackKind::Quantitative
                && track.quantitative.scale_mode == QuantitativeScaleMode::Shared
                && track.quantitative.scale_transform == transform
                && track.quantitative.scale_group == scale_group
        })
        .filter_map(|track| {
            quantitative_display_records(track, snapshots, viewport).and_then(|records| {
                quantitative_data_range(&records, viewport, &track.quantitative)
            })
        })
        .reduce(QuantitativeRange::merge)
}

pub(crate) fn quantitative_track_y_at_position(
    track: &TrackConfig,
    tracks: &[TrackConfig],
    snapshots: &[TrackSnapshot],
    viewport: Viewport,
    position: u64,
    top: f32,
    height: f32,
) -> Option<f32> {
    let records = quantitative_display_records(track, snapshots, viewport)?;
    let value = quantitative_record_index_at_position(&records, position)
        .and_then(|index| records.get(index))?
        .value;
    let range = match track.quantitative.scale_mode {
        QuantitativeScaleMode::Automatic => {
            quantitative_data_range(&records, viewport, &track.quantitative)
        }
        QuantitativeScaleMode::Fixed => Some(QuantitativeRange {
            minimum: track.quantitative.fixed_minimum,
            maximum: track.quantitative.fixed_maximum,
        }),
        QuantitativeScaleMode::Shared => shared_quantitative_range(
            tracks,
            snapshots,
            viewport,
            track.quantitative.scale_transform,
            track.quantitative.scale_group,
        ),
    }
    .or_else(|| quantitative_data_range(&records, viewport, &track.quantitative))?;
    let transform = |value: f32| match track.quantitative.scale_transform {
        QuantitativeScaleTransform::Linear => value,
        QuantitativeScaleTransform::SignedLog10 => value.signum() * (1.0 + value.abs()).log10(),
    };
    let minimum = transform(range.minimum);
    let maximum = transform(range.maximum);
    let value = transform(value.clamp(range.minimum, range.maximum));
    Some(top + (maximum - value) / (maximum - minimum).max(f32::EPSILON) * height)
}

/// What a TDF coverage track's values are multiplied by when the track normalises coverage:
/// a million over the archive's total count, giving counts per million. `None` when the
/// track does not normalise or the source has no total.
pub(crate) fn coverage_normalization_factor(
    track: &TrackConfig,
    query: &rgv_hts::QuantitativeQuery,
) -> Option<f32> {
    if !track.quantitative.normalize_coverage {
        return None;
    }
    match query.source_metadata.as_ref()? {
        rgv_hts::QuantitativeSourceMetadata::Tdf(metadata) => metadata
            .total_count
            .filter(|total| *total > 0)
            .map(|total| (1.0e6 / total as f64) as f32),
    }
}

pub(crate) fn quantitative_display_records<'a>(
    track: &TrackConfig,
    snapshots: &'a [TrackSnapshot],
    viewport: Viewport,
) -> Option<Cow<'a, [rgv_hts::QuantitativeRecord]>> {
    let source = snapshots
        .iter()
        .find(|snapshot| snapshot.id == track.id)
        .and_then(|snapshot| match &snapshot.data {
            TrackSnapshotData::Quantitative(query) => Some(query.as_ref()),
            TrackSnapshotData::Features(_)
            | TrackSnapshotData::Variants(_)
            | TrackSnapshotData::CopyNumber(_)
            | TrackSnapshotData::Mutations(_)
            | TrackSnapshotData::Interactions(_)
            | TrackSnapshotData::Gwas(_) => None,
        })?;
    if track.quantitative.arithmetic == QuantitativeArithmetic::None {
        return Some(match coverage_normalization_factor(track, source) {
            Some(factor) => Cow::Owned(
                source
                    .records
                    .iter()
                    .map(|record| rgv_hts::QuantitativeRecord {
                        value: record.value * factor,
                        ..*record
                    })
                    .collect(),
            ),
            None => Cow::Borrowed(&source.records),
        });
    }
    let operand_id = track.quantitative.operand_track?;
    let operand = snapshots
        .iter()
        .find(|snapshot| snapshot.id == operand_id)
        .and_then(|snapshot| match &snapshot.data {
            TrackSnapshotData::Quantitative(query) => Some(query.as_ref()),
            TrackSnapshotData::Features(_)
            | TrackSnapshotData::Variants(_)
            | TrackSnapshotData::CopyNumber(_)
            | TrackSnapshotData::Mutations(_)
            | TrackSnapshotData::Interactions(_)
            | TrackSnapshotData::Gwas(_) => None,
        })?;
    let interval = viewport.interval();
    Some(Cow::Owned(
        compose_quantitative_records(
            &source.records,
            &operand.records,
            track.quantitative.arithmetic,
            interval.start(),
            interval.end(),
            rgv_hts::MAX_QUANTITATIVE_RECORDS_PER_QUERY,
        )
        .records,
    ))
}

#[cfg(test)]
pub(crate) fn feature_record_index_at_position_and_row(
    records: &[rgv_hts::FeatureRecord],
    viewport: Viewport,
    position: u64,
    selected_row: usize,
    maximum_rows: usize,
    display_mode: FeatureDisplayMode,
) -> Option<usize> {
    let mut row_ends = vec![0_u64; maximum_rows.max(1)];
    records
        .iter()
        .enumerate()
        .filter_map(|(record_index, record)| {
            if record.end <= viewport.interval().start()
                || record.start >= viewport.interval().end()
            {
                return None;
            }
            let row = if display_mode == FeatureDisplayMode::Collapsed {
                0
            } else {
                row_ends.iter().position(|end| *end <= record.start)?
            };
            row_ends[row] = row_ends[row].max(record.end);
            (row == selected_row && record.start <= position && position < record.end)
                .then_some((record.end.saturating_sub(record.start), record_index))
        })
        .min()
        .map(|(_, record_index)| record_index)
}

pub(crate) fn feature_record_index_at_display_point(
    display: &DisplayList,
    records: &[rgv_hts::FeatureRecord],
    x: f32,
    y: f32,
    object_ids: ObjectIdRange,
) -> Option<usize> {
    let contains = |left: f32, top: f32, right: f32, bottom: f32| {
        x >= left && x < right && y >= top && y < bottom
    };
    let shortest = |candidates: &mut dyn Iterator<Item = usize>| {
        candidates
            .filter_map(|record_index| {
                let record = records.get(record_index)?;
                Some((record.end.saturating_sub(record.start), record_index))
            })
            .min()
            .map(|(_, record_index)| record_index)
    };
    // What is drawn under the point, first.
    let drawn = shortest(&mut display.rectangles.iter().filter_map(|rectangle| {
        contains(
            rectangle.x,
            rectangle.y,
            rectangle.x + rectangle.width,
            rectangle.y + rectangle.height,
        )
        .then(|| object_ids.record_index(rectangle.object_id))
        .flatten()
    }));
    if drawn.is_some() {
        return drawn;
    }
    // Else the feature whose whole drawn extent holds the point: between the exons of a
    // spliced feature the pointer is still on that feature, though only a thin connector is
    // drawn there.
    let mut extents = std::collections::BTreeMap::<usize, (f32, f32, f32, f32)>::new();
    for rectangle in &display.rectangles {
        let Some(record_index) = object_ids.record_index(rectangle.object_id) else {
            continue;
        };
        let (right, bottom) = (
            rectangle.x + rectangle.width,
            rectangle.y + rectangle.height,
        );
        extents
            .entry(record_index)
            .and_modify(|extent| {
                *extent = (
                    extent.0.min(rectangle.x),
                    extent.1.min(rectangle.y),
                    extent.2.max(right),
                    extent.3.max(bottom),
                );
            })
            .or_insert((rectangle.x, rectangle.y, right, bottom));
    }
    shortest(
        &mut extents
            .into_iter()
            .filter(|(_, (left, top, right, bottom))| contains(*left, *top, *right, *bottom))
            .map(|(record_index, _)| record_index),
    )
}

pub(crate) fn quantitative_record_index_at_position(
    records: &[rgv_hts::QuantitativeRecord],
    position: u64,
) -> Option<usize> {
    records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.start <= position && position < record.end)
        .min_by(|(_, left), (_, right)| {
            left.end
                .saturating_sub(left.start)
                .cmp(&right.end.saturating_sub(right.start))
                .then_with(|| left.start.cmp(&right.start))
        })
        .map(|(index, _)| index)
}

pub(crate) fn interaction_record_index_at_position(
    records: &[rgv_hts::InteractionRecord],
    contig: &str,
    position: u64,
    tolerance: u64,
) -> Option<usize> {
    records
        .iter()
        .enumerate()
        .filter_map(|(index, record)| {
            let endpoint_distance = [&record.source, &record.target]
                .into_iter()
                .filter(|endpoint| rgv_core::contig_names_match(&endpoint.contig, contig))
                .map(|endpoint| {
                    genomic_distance_to_interval(position, endpoint.start, endpoint.end)
                })
                .min();
            let (distance_class, distance) =
                if endpoint_distance.is_some_and(|value| value <= tolerance) {
                    (0_u8, endpoint_distance.unwrap_or_default())
                } else if rgv_core::contig_names_match(&record.source.contig, contig)
                    && rgv_core::contig_names_match(&record.target.contig, contig)
                {
                    let source = record
                        .source
                        .start
                        .saturating_add(record.source.end.saturating_sub(record.source.start) / 2);
                    let target = record
                        .target
                        .start
                        .saturating_add(record.target.end.saturating_sub(record.target.start) / 2);
                    if position < source.min(target) || position > source.max(target) {
                        return None;
                    }
                    (1, 0)
                } else {
                    return None;
                };
            let span = record
                .source
                .start
                .min(record.target.start)
                .abs_diff(record.source.end.max(record.target.end));
            Some((
                index,
                distance_class,
                distance,
                span,
                record.score.unwrap_or_default(),
            ))
        })
        .min_by(|left, right| {
            left.1
                .cmp(&right.1)
                .then_with(|| left.2.cmp(&right.2))
                .then_with(|| left.3.cmp(&right.3))
                .then_with(|| right.4.total_cmp(&left.4))
                .then_with(|| left.0.cmp(&right.0))
        })
        .map(|(index, _, _, _, _)| index)
}

pub(crate) use rgv_session::alignment::track::alignment_sort_position;

pub(crate) fn mutation_record_index_at_position(
    records: &[rgv_hts::MutationRecord],
    sample_index: usize,
    position: u64,
) -> Option<usize> {
    records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            record.sample_index == sample_index && record.start <= position && position < record.end
        })
        .min_by_key(|(index, record)| (record.end.saturating_sub(record.start), *index))
        .map(|(index, _)| index)
}

pub(crate) fn genomic_distance_to_interval(position: u64, start: u64, end: u64) -> u64 {
    if position < start {
        start - position
    } else if position >= end {
        position.saturating_sub(end.saturating_sub(1))
    } else {
        0
    }
}

pub(crate) fn gwas_record_index_at_point(
    records: &[rgv_hts::GwasRecord],
    viewport: Viewport,
    local_x: f32,
    content_y: f32,
    top: f32,
    height: f32,
    settings: &GwasTrackSettings,
) -> Option<usize> {
    // The scale and the point sizes as the lane draws them.
    let maximum_score = rgv_layout::gwas_display_maximum(records, settings);
    records
        .iter()
        .enumerate()
        .filter_map(|(record_index, record)| {
            let point_x = viewport.pixel_at_genomic(record.position) as f32;
            let point_y = gwas_point_y(record.minus_log10_p, top, height, maximum_score);
            let tolerance =
                rgv_layout::gwas_point_size(record.minus_log10_p, maximum_score, settings) * 0.5
                    + 6.0;
            let distance_squared = (local_x - point_x).powi(2) + (content_y - point_y).powi(2);
            (distance_squared <= tolerance * tolerance).then_some((distance_squared, record_index))
        })
        .min_by(|left, right| {
            left.0
                .total_cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
        })
        .map(|(_, record_index)| record_index)
}

#[cfg(test)]
mod label_width_tests {
    use super::*;

    /// Labels are painted in monospace (`paint_genomic_text`); measuring them in the narrower
    /// proportional font let neighbouring labels touch ("FBXL2 +1LINC01811 +1").
    #[test]
    fn label_widths_are_measured_in_the_font_labels_are_painted_with() {
        let context = egui::Context::default();
        context.begin_pass(egui::RawInput::default());
        let record = rgv_hts::FeatureRecord {
            contig: "chr1".to_owned(),
            start: 0,
            end: 100,
            name: Some("LINC01811".to_owned()),
            feature_type: None,
            score: None,
            strand: rgv_hts::Strand::Unstranded,
            blocks: Vec::new(),
            coding_interval: None,
            peak: None,
            attributes: Vec::new(),
        };
        let widths =
            measured_feature_label_widths(&context, std::slice::from_ref(&record), None, 9.0);
        let painted = context.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(
                    "LINC01811".to_owned(),
                    egui::FontId::monospace(9.0),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        });
        assert!(
            (widths[0] - painted).abs() < 0.01,
            "{} vs {painted}",
            widths[0]
        );
        let _ = context.end_pass();
    }
}

#[cfg(test)]
mod feature_row_tests {
    use super::*;

    #[test]
    fn a_lane_showing_only_some_rows_says_which() {
        let scroll = FeatureRowScroll {
            first: 28,
            rows: 40,
            shown: 12,
            ..FeatureRowScroll::default()
        };
        assert_eq!(
            feature_rows_note(scroll).unwrap().0,
            "Rows 29-40 of 40".to_owned()
        );
        let all = FeatureRowScroll {
            rows: 12,
            shown: 12,
            ..FeatureRowScroll::default()
        };
        assert!(feature_rows_note(all).is_none());
    }
}

#[cfg(test)]
mod feature_pick_tests {
    use super::*;

    #[test]
    fn a_spliced_feature_is_picked_between_its_exons_and_a_drawn_one_wins() {
        let record = |start: u64, end: u64| rgv_hts::FeatureRecord {
            contig: "chr1".to_owned(),
            start,
            end,
            name: None,
            feature_type: None,
            score: None,
            strand: rgv_hts::Strand::Forward,
            blocks: Vec::new(),
            coding_interval: None,
            peak: None,
            attributes: Vec::new(),
        };
        let records = [record(0, 1_000), record(400, 500)];
        let object_ids = ObjectIdAllocator::new().allocate(2).unwrap();
        let rectangle = |index: usize, x: f32, width: f32| rgv_layout::RectPrimitive {
            x,
            y: 10.0,
            width,
            height: 8.0,
            color: rgv_layout::Rgba::new(0.0, 0.0, 0.0, 1.0),
            object_id: object_ids.object_id(index).unwrap(),
            shape: rgv_layout::RectShape::Rectangle,
        };
        let mut display = DisplayList::default();
        // Record 0: two exons with an intron between them, nothing drawn in the gap here.
        display.rectangles.push(rectangle(0, 0.0, 20.0));
        display.rectangles.push(rectangle(0, 80.0, 20.0));
        let pick = |display: &DisplayList, x: f32, y: f32| {
            feature_record_index_at_display_point(display, &records, x, y, object_ids)
        };
        assert_eq!(pick(&display, 10.0, 12.0), Some(0));
        assert_eq!(pick(&display, 50.0, 12.0), Some(0));
        assert_eq!(pick(&display, 50.0, 30.0), None);
        assert_eq!(pick(&display, 120.0, 12.0), None);
        // A feature drawn in the gap is what the pointer is on.
        display.rectangles.push(rectangle(1, 45.0, 10.0));
        assert_eq!(pick(&display, 50.0, 12.0), Some(1));
    }
}
