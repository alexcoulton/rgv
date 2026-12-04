//! Hover over an annotation lane: the same highlight and tooltip as a hovered read.
//!
//! A feature, a GWAS point, a quantitative bar, a copy-number segment, a mutation or an
//! interaction under the pointer is ringed by [`crate::ui::read_hover::highlight_shapes`] and,
//! once the pointer rests, named by a tooltip card, on the timing of
//! [`crate::ui::read_hover::HoverAnimator`]: the fades, the delay and the warm-up are the
//! reads' own. (Variant markers and genotype cells have their own target with a sample row;
//! see `paint_variant_hover`.)
//!
//! The ring follows what the lane draws. The hovered record's primitives are taken from the
//! lane's own layout, by the object identity the layout gives them, so the ring fits a spliced
//! transcript, a scaled GWAS point or a nested arc without a second description of any of
//! them. An arc is ringed along its curve.

use std::time::Instant;

use rgv_engine::TrackSnapshotData;
use rgv_layout::{RectPrimitive, RectShape};
use rgv_session::selection::{
    CopyNumberSelection, FeatureSelection, GwasSelection, InteractionSelection, MutationSelection,
    QuantitativeSelection,
};

use super::annotation_parts::InteractionEnd;
use crate::Viewer;
use crate::ui::TrackFrameKey;
use crate::ui::read_hover::{TooltipCard, TooltipLine};

/// What the pointer is over in an annotation lane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnnotationHoverTarget {
    Feature(FeatureSelection),
    /// One part of a feature: an exon, a region of one, an intron or a codon.
    FeaturePart(FeatureSelection, rgv_layout::FeaturePart),
    Gwas(GwasSelection),
    Quantitative(QuantitativeSelection),
    CopyNumber(CopyNumberSelection),
    Mutation(MutationSelection),
    Interaction(InteractionSelection),
    /// One end of an interaction.
    InteractionEnd(InteractionSelection, InteractionEnd),
    /// The amplification and deletion frequency band of a copy-number lane, at a position.
    CopyNumberFrequency {
        track_id: rgv_core::TrackId,
        position: u64,
    },
    /// A mutation of another track, marked on a sample's row of copy-number lane `lane`.
    OverlayMutation {
        lane: rgv_core::TrackId,
        mutation: MutationSelection,
    },
    /// A column of a feature lane's density view, at a position.
    FeatureDensity {
        track_id: rgv_core::TrackId,
        position: u64,
    },
}

impl AnnotationHoverTarget {
    const fn track_id(self) -> rgv_core::TrackId {
        match self {
            Self::Feature(selection) | Self::FeaturePart(selection, _) => selection.track_id,
            Self::Gwas(selection) => selection.track_id,
            Self::Quantitative(selection) => selection.track_id,
            Self::CopyNumber(selection) => selection.track_id,
            Self::Mutation(selection) => selection.track_id,
            Self::Interaction(selection) | Self::InteractionEnd(selection, _) => selection.track_id,
            Self::CopyNumberFrequency { track_id, .. } | Self::FeatureDensity { track_id, .. } => {
                track_id
            }
            Self::OverlayMutation { lane, .. } => lane,
        }
    }

    /// The index of the record within its lane's snapshot.
    const fn record_index(self) -> usize {
        match self {
            Self::Feature(selection) | Self::FeaturePart(selection, _) => selection.record_index,
            Self::Gwas(selection) => selection.record_index,
            Self::Quantitative(selection) => selection.record_index,
            Self::CopyNumber(selection) => selection.segment_index,
            Self::Mutation(selection) => selection.record_index,
            Self::Interaction(selection) | Self::InteractionEnd(selection, _) => {
                selection.record_index
            }
            Self::OverlayMutation { mutation, .. } => mutation.record_index,
            Self::CopyNumberFrequency { .. } | Self::FeatureDensity { .. } => 0,
        }
    }
}

/// The shape a highlight rings, in screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HoverOutline {
    Rect(egui::Rect),
    /// An arc within `rect`: its feet on the bottom edge and its apex at the top, or hanging
    /// from the top edge when `down`.
    Arc {
        rect: egui::Rect,
        down: bool,
    },
}

/// Where a target is ringed: one outline, or one for each piece of a part that an intron
/// divides, and the feature a part belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TargetOutlines {
    pub(crate) rings: Vec<HoverOutline>,
    /// The whole feature, drawn faintly behind the ring of one of its parts.
    pub(crate) parent: Option<HoverOutline>,
}

/// Points along each side of an arc's outline.
const ARC_OUTLINE_STEPS: usize = 28;

/// The stroke the rectangle shader gives an arc of this height (`rectangle_shapes.wgsl`).
pub(super) fn arc_stroke(height: f32) -> f32 {
    height.mul_add(0.075, 1.0).clamp(1.25, 4.5)
}

impl HoverOutline {
    fn bounds(self) -> egui::Rect {
        match self {
            Self::Rect(rect) | Self::Arc { rect, .. } => rect,
        }
    }

    /// The closed outline `gap` points clear of the shape.
    pub(crate) fn outline_at(self, gap: f64) -> Vec<[f64; 2]> {
        let gap = gap as f32;
        match self {
            Self::Rect(rect) => {
                let rect = rect.expand(gap);
                [
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ]
                .map(|corner| [f64::from(corner.x), f64::from(corner.y)])
                .to_vec()
            }
            Self::Arc { rect, down } => {
                // The curve the shader draws: a parabola through the middle of the stroke.
                let stroke = arc_stroke(rect.height());
                let inner = (rect.height() - stroke).max(0.0);
                let reach = stroke * 0.5 + gap;
                let curve = |fraction: f32| {
                    let parabola = 4.0 * (fraction - 0.5) * (fraction - 0.5);
                    if down {
                        rect.bottom() - stroke * 0.5 - inner * parabola
                    } else {
                        rect.top() + stroke * 0.5 + inner * parabola
                    }
                };
                let side = |offset: f32| {
                    (0..=ARC_OUTLINE_STEPS).map(move |step| {
                        let fraction = step as f32 / ARC_OUTLINE_STEPS as f32;
                        // The outline widens by the gap at the feet as well.
                        let x = rect.left() - gap + (rect.width() + 2.0 * gap) * fraction;
                        [f64::from(x), f64::from(curve(fraction) + offset)]
                    })
                };
                side(-reach)
                    .chain(side(reach).collect::<Vec<_>>().into_iter().rev())
                    .collect()
            }
        }
    }
}

/// The outline of the primitives a lane draws for one record: along its arc when it has one,
/// else the box around them all.
pub(crate) fn outline_of(primitives: &[RectPrimitive]) -> Option<(egui::Rect, Option<bool>)> {
    let rect_of = |primitive: &RectPrimitive| {
        egui::Rect::from_min_size(
            egui::pos2(primitive.x, primitive.y),
            egui::vec2(primitive.width, primitive.height),
        )
    };
    if let Some(arc) = primitives.iter().find(|primitive| {
        matches!(
            primitive.shape,
            RectShape::JunctionArcUp | RectShape::JunctionArcDown
        )
    }) {
        return Some((rect_of(arc), Some(arc.shape == RectShape::JunctionArcDown)));
    }
    primitives
        .iter()
        .map(rect_of)
        .reduce(egui::Rect::union)
        .map(|rect| (rect, None))
}

/// What a mutation's tooltip says: its gene, class and sample, where it lies and its alleles.
/// Where several calls sit on the same spot in the sample, each is listed.
fn mutation_tooltip_lines(
    query: &rgv_hts::MutationQuery,
    record_index: usize,
    contig: &str,
) -> Vec<TooltipLine> {
    let Some(record) = query.records.get(record_index) else {
        return Vec::new();
    };
    let sample = query
        .samples
        .get(record.sample_index)
        .map_or("sample", String::as_str);
    let class = |record: &rgv_hts::MutationRecord| {
        if record.classification.is_empty() {
            "mutation".to_owned()
        } else {
            record.classification.clone()
        }
    };
    let alleles = |record: &rgv_hts::MutationRecord| {
        let alternate = if record.tumor_allele_two.is_empty() {
            record.tumor_allele_one.as_str()
        } else {
            record.tumor_allele_two.as_str()
        };
        (!record.reference.is_empty() || !alternate.is_empty())
            .then(|| format!("{}>{alternate}", record.reference))
    };
    let mut lines = vec![line(if record.gene.is_empty() {
        format!("{} · {sample}", class(record))
    } else {
        format!("{} · {} · {sample}", record.gene, class(record))
    })];
    lines.push(line(locus(contig, record.start, record.end)));
    let stack = crate::display::auxiliary::mutation_stack(&query.records, record_index);
    if stack.len() > 1 {
        // Several calls on one spot: this one's place among them, then each.
        let place = stack
            .iter()
            .position(|index| *index == record_index)
            .map_or(1, |place| place + 1);
        lines.push(line(format!(
            "Call {place} of {} here; click again for the next",
            stack.len()
        )));
        for index in stack.iter().take(6) {
            let call = &query.records[*index];
            lines.push(line(match alleles(call) {
                Some(alleles) => format!("{} {alleles}", class(call)),
                None => class(call),
            }));
        }
    } else if let Some(alleles) = alleles(record) {
        lines.push(TooltipLine {
            text: alleles,
            monospace: true,
        });
    }
    lines
}

fn line(text: String) -> TooltipLine {
    TooltipLine {
        text,
        monospace: false,
    }
}

/// A count with thousands separators.
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

thread_local! {
    /// The genome axis of the panel whose tooltip is being written, when it is on one: places
    /// on the axis are then written as the chromosome coordinates they stand for.
    static GENOME_AXIS: std::cell::RefCell<Option<rgv_core::GenomeProjection>> =
        const { std::cell::RefCell::new(None) };
}

/// Sets the genome axis that [`locus`] reads places against, for the tooltip being written.
pub(crate) fn set_tooltip_genome_axis(projection: Option<rgv_core::GenomeProjection>) {
    GENOME_AXIS.with(|axis| *axis.borrow_mut() = projection);
}

/// `start..end` of the genome axis as a chromosome and positions within it. A span across a
/// boundary is cut to the chromosome it begins on.
pub(crate) fn genome_axis_locus(
    projection: &rgv_core::GenomeProjection,
    start: u64,
    end: u64,
) -> Option<(String, u64, u64)> {
    let (contig, within) = projection.locate(start)?;
    let length = end.saturating_sub(start);
    Some((
        contig.name.clone(),
        within,
        within.saturating_add(length).min(contig.length).max(within),
    ))
}

/// A zero-based half-open interval as a one-based locus.
fn locus(contig: &str, start: u64, end: u64) -> String {
    if let Some((contig, start, end)) = GENOME_AXIS.with(|axis| {
        axis.borrow()
            .as_ref()
            .and_then(|projection| genome_axis_locus(projection, start, end))
    }) {
        return plain_locus(&contig, start, end);
    }
    plain_locus(contig, start, end)
}

/// Whether `rect` lies on the row `row_rect` is the extent of. Only the row's height is
/// asked: across, a row's rectangle is the first panel's width from the window's left, so a
/// feature in a second panel never met it and its ring was never drawn.
fn within_row(rect: egui::Rect, row_rect: egui::Rect) -> bool {
    rect.bottom() > row_rect.top() && rect.top() < row_rect.bottom()
}

/// The part of the lanes that lies in one panel's column.
fn within_column(genomic: egui::Rect, column: egui::Rect) -> egui::Rect {
    genomic.intersect(egui::Rect::from_x_y_ranges(
        column.x_range(),
        genomic.y_range(),
    ))
}

fn plain_locus(contig: &str, start: u64, end: u64) -> String {
    if end <= start + 1 {
        format!("{contig}:{}", grouped(start + 1))
    } else {
        format!("{contig}:{}-{}", grouped(start + 1), grouped(end))
    }
}

impl Viewer {
    /// The annotation record under the pointer, when the pointer is somewhere that can have
    /// one. Only the lane under the pointer is asked.
    fn hovered_annotation_target(
        &self,
        ui: &egui::Ui,
        genomic: egui::Rect,
    ) -> Option<(AnnotationHoverTarget, egui::Pos2)> {
        use rgv_core::TrackKind as Kind;
        if self.dragging || !self.cursor_over_unobstructed_genomic_canvas() {
            return None;
        }
        let pointer = ui
            .ctx()
            .input(|input| input.pointer.hover_pos())
            .filter(|pointer| genomic.contains(*pointer))?;
        let (frame, _) = self.visible_track_frame_at_screen_y(pointer.y, |frame| {
            matches!(
                frame.kind,
                Kind::Feature
                    | Kind::GeneModel
                    | Kind::Gwas
                    | Kind::Quantitative
                    | Kind::CopyNumber
                    | Kind::Mutation
                    | Kind::Interaction
            )
        })?;
        let target = match frame.kind {
            Kind::Feature | Kind::GeneModel => {
                // Beyond its visibility window the lane draws density, not features.
                if let Some(density) = self.feature_density_at_cursor() {
                    return Some((density, pointer));
                }
                let hit = self.feature_hit_at_cursor()?;
                match hit.part {
                    Some(part) => AnnotationHoverTarget::FeaturePart(hit.selection, part),
                    None => AnnotationHoverTarget::Feature(hit.selection),
                }
            }
            Kind::Gwas => AnnotationHoverTarget::Gwas(self.gwas_at_cursor()?),
            Kind::Quantitative => {
                AnnotationHoverTarget::Quantitative(self.quantitative_at_cursor()?)
            }
            // The frequency band and a mutation marked on a row come before the segment
            // under them.
            Kind::CopyNumber => match self.copy_number_extra_at_cursor() {
                Some(extra) => extra,
                None => AnnotationHoverTarget::CopyNumber(self.copy_number_at_cursor()?),
            },
            Kind::Mutation => AnnotationHoverTarget::Mutation(self.mutation_at_cursor()?),
            Kind::Interaction => match self.interaction_hit_at_cursor()? {
                (selection, Some(end)) => AnnotationHoverTarget::InteractionEnd(selection, end),
                (selection, None) => AnnotationHoverTarget::Interaction(selection),
            },
            _ => return None,
        };
        Some((target, pointer))
    }

    /// Where the lane draws `target`, on screen. `None` when it is not presented, or scrolled
    /// or panned out of its lane.
    /// The outline of a target that is not a record of its lane: the frequency band at a
    /// position, a mutation marked on a copy-number row, a density column. `None` for any
    /// other target; `Some(None)` when such a target is not on screen.
    fn derived_target_outline(
        &self,
        target: &AnnotationHoverTarget,
    ) -> Option<Option<TargetOutlines>> {
        let panel = self.session.panels.active();
        let left = self.active_panel_rect().left();
        let scroll = self.session.panels.annotation_scroll_points;
        let item_of = |track_id: rgv_core::TrackId| {
            panel
                .pane_layout
                .annotation
                .items
                .iter()
                .find(|item| item.frame.key == TrackFrameKey::Auxiliary(track_id))
        };
        let single = |rect: egui::Rect, row_rect: egui::Rect| {
            within_row(rect, row_rect).then(|| TargetOutlines {
                rings: vec![HoverOutline::Rect(rect)],
                parent: None,
            })
        };
        match target {
            AnnotationHoverTarget::CopyNumberFrequency { track_id, position } => Some((|| {
                let item = item_of(*track_id)?;
                let x = left + panel.viewport.pixel_at_genomic(*position) as f32;
                let top = item.frame.top + rgv_layout::COPY_NUMBER_HEADER_HEIGHT - scroll;
                single(
                    egui::Rect::from_min_max(
                        egui::pos2(x - 1.5, top + 1.0),
                        egui::pos2(
                            x + 1.5,
                            top + rgv_layout::COPY_NUMBER_FREQUENCY_BAND_HEIGHT - 1.0,
                        ),
                    ),
                    item.row_rect,
                )
            })(
            )),
            AnnotationHoverTarget::OverlayMutation { lane, mutation } => Some((|| {
                let item = item_of(*lane)?;
                let settings = &self
                    .session
                    .tracks
                    .tracks()
                    .iter()
                    .find(|track| track.id == *lane)?
                    .copy_number;
                let snapshot = |track_id: rgv_core::TrackId| {
                    panel
                        .track_snapshots
                        .iter()
                        .find(|snapshot| snapshot.id == track_id)
                        .map(|snapshot| &snapshot.data)
                };
                let TrackSnapshotData::CopyNumber(query) = snapshot(*lane)? else {
                    return None;
                };
                let TrackSnapshotData::Mutations(mutations) = snapshot(mutation.track_id)? else {
                    return None;
                };
                let record = mutations.records.get(mutation.record_index)?;
                let sample = mutations.samples.get(record.sample_index)?;
                let sample_index = query.samples.iter().position(|name| name == sample)?;
                let order = rgv_layout::copy_number_rows(
                    query,
                    settings,
                    self.session.sample_metadata.as_ref(),
                )
                .order;
                let row = order.iter().position(|index| *index == sample_index)?;
                let rows_offset = rgv_layout::copy_number_rows_offset(settings);
                let row_height = rgv_layout::cohort_row_height(
                    true,
                    item.frame.bottom - item.frame.top,
                    rows_offset,
                    order.len(),
                    settings.row_height.clamp(6.0, 40.0),
                );
                let top = item.frame.top + rows_offset + row as f32 * row_height - scroll;
                let start = left + panel.viewport.pixel_at_genomic(record.start) as f32;
                let end = left + panel.viewport.pixel_at_genomic(record.end) as f32;
                single(
                    egui::Rect::from_min_max(
                        egui::pos2(start - 1.0, top),
                        egui::pos2(end.max(start + 3.0) + 1.0, top + row_height),
                    ),
                    item.row_rect,
                )
            })()),
            AnnotationHoverTarget::FeatureDensity { track_id, position } => Some((|| {
                let item = item_of(*track_id)?;
                let (display, _, _, laid_out) = self.auxiliary_lane_hover_display(*track_id)?;
                let x = laid_out.pixel_at_genomic(*position) as f32;
                let column = display
                    .rectangles
                    .iter()
                    .find(|primitive| primitive.x <= x && x < primitive.x + primitive.width)?;
                let view_start = ((panel.viewport.exact_start() - laid_out.exact_start())
                    / laid_out.bases_per_pixel()) as f32;
                single(
                    egui::Rect::from_min_size(
                        egui::pos2(column.x + left - view_start, column.y - scroll),
                        egui::vec2(column.width, column.height),
                    ),
                    item.row_rect,
                )
            })()),
            _ => None,
        }
    }

    fn annotation_target_outline(&self, target: &AnnotationHoverTarget) -> Option<TargetOutlines> {
        if let Some(derived) = self.derived_target_outline(target) {
            return derived;
        }
        let panel = self.session.panels.active();
        // The layout the lane was drawn from, and the viewport it was laid out over.
        let (display, base, frame_key, laid_out) = match target {
            AnnotationHoverTarget::Feature(selection)
            | AnnotationHoverTarget::FeaturePart(selection, _) => {
                let frame = panel
                    .pane_layout
                    .annotation
                    .items
                    .iter()
                    .map(|item| &item.frame)
                    .find(|frame| frame.key == TrackFrameKey::Auxiliary(selection.track_id))?;
                let (display, object_ids, _) =
                    self.feature_lane_display(selection.track_id, frame.top, frame.bottom)?;
                (display, object_ids.base(), frame.key, panel.viewport)
            }
            _ => self.auxiliary_lane_hover_display(target.track_id())?,
        };
        let item = panel
            .pane_layout
            .annotation
            .items
            .iter()
            .find(|item| item.frame.key == frame_key)?;
        let primitives = match target {
            // A quantitative lane names its windows, not its records: the window drawn over
            // the hovered base is the target.
            AnnotationHoverTarget::Quantitative(selection) => {
                let x = laid_out.pixel_at_genomic(selection.position) as f32;
                display
                    .rectangles
                    .iter()
                    .filter(|primitive| {
                        primitive.object_id != rgv_layout::NO_OBJECT_ID
                            && primitive.x <= x + 0.5
                            && x - 0.5 < primitive.x + primitive.width
                    })
                    .copied()
                    .collect::<Vec<_>>()
            }
            _ => {
                let id = rgv_layout::offset_object_id(base, target.record_index());
                display
                    .rectangles
                    .iter()
                    .filter(|primitive| primitive.object_id == id)
                    .copied()
                    .collect::<Vec<_>>()
            }
        };
        let (rect, arc) = outline_of(&primitives)?;
        // Lane coordinates are the panel's content: to the screen by the panel's left edge
        // and the annotation scroll.
        // (and, across, from the laid-out viewport to the view on screen).
        let view_start = ((panel.viewport.exact_start() - laid_out.exact_start())
            / laid_out.bases_per_pixel()) as f32;
        let rect = rect.translate(egui::vec2(
            self.active_panel_rect().left() - view_start,
            -self.session.panels.annotation_scroll_points,
        ));
        // A point or a one-pixel bar still gets a ring that can be seen.
        let visible = |rect: egui::Rect| {
            if rect.width() < 3.0 {
                egui::Rect::from_center_size(rect.center(), egui::vec2(3.0, rect.height()))
            } else {
                rect
            }
        };
        let rect = visible(rect);
        if !within_row(rect, item.row_rect) {
            return None;
        }
        let whole = match arc {
            Some(down) => HoverOutline::Arc { rect, down },
            None => HoverOutline::Rect(rect),
        };
        if let AnnotationHoverTarget::InteractionEnd(selection, end) = target {
            // The end's own block, as tall as it is drawn; the interaction outlined behind.
            let TrackSnapshotData::Interactions(query) = panel
                .track_snapshots
                .iter()
                .find(|snapshot| snapshot.id == selection.track_id)
                .map(|snapshot| &snapshot.data)?
            else {
                return None;
            };
            let (endpoint, _) = end.of(query.records.get(selection.record_index)?);
            let start = laid_out.pixel_at_genomic(endpoint.start) as f32;
            let finish = (laid_out.pixel_at_genomic(endpoint.end) as f32).max(start + 3.0);
            let block = primitives
                .iter()
                .filter(|primitive| {
                    !matches!(
                        primitive.shape,
                        RectShape::JunctionArcUp | RectShape::JunctionArcDown
                    ) && primitive.x < finish + 1.0
                        && primitive.x + primitive.width > start - 1.0
                })
                .map(|primitive| (primitive.y, primitive.y + primitive.height))
                .reduce(|left, right| (left.0.min(right.0), left.1.max(right.1)))?;
            let ring =
                egui::Rect::from_min_max(egui::pos2(start, block.0), egui::pos2(finish, block.1))
                    .translate(egui::vec2(
                        self.active_panel_rect().left() - view_start,
                        -self.session.panels.annotation_scroll_points,
                    ));
            return Some(TargetOutlines {
                rings: vec![HoverOutline::Rect(ring)],
                parent: Some(whole),
            });
        }
        let AnnotationHoverTarget::FeaturePart(selection, part) = target else {
            return Some(TargetOutlines {
                rings: vec![whole],
                parent: None,
            });
        };
        // A part is ringed over its own bases, as tall as the feature is drawn; the feature
        // it belongs to is outlined behind it.
        let record = self
            .feature_lane_records(selection.track_id)?
            .get(selection.record_index)?;
        let left = self.active_panel_rect().left();
        let rings = part
            .segments(record)
            .into_iter()
            .map(|(start, end)| {
                visible(egui::Rect::from_min_max(
                    egui::pos2(
                        left + panel.viewport.pixel_at_genomic(start) as f32,
                        rect.top(),
                    ),
                    egui::pos2(
                        left + panel.viewport.pixel_at_genomic(end) as f32,
                        rect.bottom(),
                    ),
                ))
            })
            .map(HoverOutline::Rect)
            .collect::<Vec<_>>();
        (!rings.is_empty()).then_some(TargetOutlines {
            rings,
            parent: Some(whole),
        })
    }

    /// The tooltip of a part of a feature: which part, of what, where, and how long; for a
    /// codon, its residue and bases.
    fn feature_part_tooltip_lines(
        &self,
        selection: &FeatureSelection,
        part: rgv_layout::FeaturePart,
    ) -> Vec<TooltipLine> {
        let Some(record) = self
            .feature_lane_records(selection.track_id)
            .and_then(|records| records.get(selection.record_index))
        else {
            return Vec::new();
        };
        let name = record
            .display_label()
            .or(record.name.as_deref())
            .unwrap_or("feature");
        let segments = part.segments(record);
        let mut lines = vec![line(format!("{} · {name}", part.describe(record)))];
        lines.push(line(format!(
            "{} ({} bp)",
            segments
                .iter()
                .map(|(start, end)| locus(&record.contig, *start, *end))
                .collect::<Vec<_>>()
                .join(", "),
            grouped(part.length(record))
        )));
        match part {
            // An exon that is all of one kind says which.
            rgv_layout::FeaturePart::Exon(exon) => {
                if let [(region, _)] = rgv_layout::exon_regions(record, exon).as_slice() {
                    lines.push(line(region.label().to_owned()));
                }
            }
            rgv_layout::FeaturePart::Codon(_) => {
                if let Some((reference, genetic_code)) =
                    self.feature_coding_reference(self.session.panels.active().id)
                    && let (Some(first), Some(last)) = (segments.first(), segments.last())
                    && let Some(piece) = rgv_layout::feature_codon_pieces(
                        record,
                        rgv_layout::CodingSequenceContext {
                            reference: &reference,
                            genetic_code,
                        },
                        (first.0, last.1),
                    )
                    .into_iter()
                    .find(|piece| piece.residue.is_some())
                    && let Some(residue) = piece.residue
                    && let Some(bases) = rgv_layout::feature_sequence(
                        record,
                        rgv_layout::FeatureSequencePart::Part(part),
                        |position| reference.base_at(position),
                    )
                {
                    lines.push(line(match residue {
                        b'*' => "Stop".to_owned(),
                        residue => format!("Residue {}", char::from(residue)),
                    }));
                    lines.push(TooltipLine {
                        text: bases.to_ascii_uppercase(),
                        monospace: true,
                    });
                }
            }
            rgv_layout::FeaturePart::ExonRegion { .. } | rgv_layout::FeaturePart::Intron(_) => {}
        }
        lines.push(line(crate::ui::read_hover::CLICK_HINT.to_owned()));
        lines
    }

    /// The tooltip of `target`: what it is, where it lies, and its value.
    #[allow(clippy::too_many_lines)]
    /// The tooltip of a target that is not a record of its lane.
    fn derived_tooltip_lines(&self, target: &AnnotationHoverTarget) -> Option<Vec<TooltipLine>> {
        let panel = self.session.panels.active();
        let contig = panel.contig_name.as_str();
        let snapshot = |track_id: rgv_core::TrackId| {
            panel
                .track_snapshots
                .iter()
                .find(|snapshot| snapshot.id == track_id)
                .map(|snapshot| &snapshot.data)
        };
        let track = |track_id: rgv_core::TrackId| {
            self.session
                .tracks
                .tracks()
                .iter()
                .find(|track| track.id == track_id)
        };
        match target {
            AnnotationHoverTarget::CopyNumberFrequency { track_id, position } => {
                let TrackSnapshotData::CopyNumber(query) = snapshot(*track_id)? else {
                    return None;
                };
                let settings = &track(*track_id)?.copy_number;
                let (amplified, deleted, samples) = rgv_layout::copy_number_frequency_at(
                    query,
                    settings,
                    self.session.sample_metadata.as_ref(),
                    *position,
                );
                let share = |count: usize| {
                    if samples == 0 {
                        0.0
                    } else {
                        count as f64 * 100.0 / samples as f64
                    }
                };
                Some(vec![
                    line(format!(
                        "Frequency · {}",
                        locus(contig, *position, *position + 1)
                    )),
                    line(format!(
                        "Amplified in {amplified} of {samples} samples ({:.0}%)",
                        share(amplified)
                    )),
                    line(format!(
                        "Deleted in {deleted} of {samples} samples ({:.0}%)",
                        share(deleted)
                    )),
                ])
            }
            AnnotationHoverTarget::OverlayMutation { mutation, .. } => {
                let TrackSnapshotData::Mutations(query) = snapshot(mutation.track_id)? else {
                    return None;
                };
                let mut lines = mutation_tooltip_lines(query, mutation.record_index, contig);
                if let Some(source) = track(mutation.track_id) {
                    lines.push(line(format!("From {}", source.name)));
                }
                lines.push(line(crate::ui::read_hover::CLICK_HINT.to_owned()));
                Some(lines)
            }
            AnnotationHoverTarget::FeatureDensity { track_id, position } => {
                let TrackSnapshotData::Features(records) = snapshot(*track_id)? else {
                    return None;
                };
                let config = track(*track_id)?;
                // The column under the pointer: as many bases as its few pixels cover.
                let span = (panel.viewport.bases_per_pixel() * 4.0).ceil().max(1.0) as u64;
                let (start, end) = (*position, position.saturating_add(span));
                // The genome axis holds a sample of the features, so it has no count to give.
                if self.panel_genome_projection(panel.id).is_some() {
                    return Some(vec![
                        line(format!("Feature density · {}", config.name)),
                        line(locus(contig, start, end)),
                        line(
                            "Sampled across the genome: go into the chromosome for counts"
                                .to_owned(),
                        ),
                    ]);
                }
                let presentation = crate::display::auxiliary::feature_presentation(config, records);
                let count = records
                    .iter()
                    .enumerate()
                    .filter(|(index, record)| {
                        record.end > start
                            && record.start < end
                            && !presentation
                                .as_ref()
                                .is_some_and(|presentation| presentation.is_hidden(*index))
                    })
                    .count();
                Some(vec![
                    line(format!(
                        "{} feature{} · {}",
                        grouped(count as u64),
                        if count == 1 { "" } else { "s" },
                        config.name
                    )),
                    line(locus(contig, start, end)),
                    line(match config.feature.visibility_window {
                        Some(window) => {
                            format!("Zoom in to {} bp to see them", grouped(window))
                        }
                        None => "Zoom in to see them".to_owned(),
                    }),
                ])
            }
            AnnotationHoverTarget::InteractionEnd(selection, end) => {
                let TrackSnapshotData::Interactions(query) = snapshot(selection.track_id)? else {
                    return None;
                };
                let record = query.records.get(selection.record_index)?;
                let (endpoint, other) = end.of(record);
                let place = |endpoint: &rgv_hts::InteractionEndpoint| {
                    locus(&endpoint.contig, endpoint.start, endpoint.end)
                };
                let mut lines = vec![line(match &record.name {
                    Some(name) => format!("{} · {name}", end.label()),
                    None => end.label().to_owned(),
                })];
                lines.push(line(format!(
                    "{} ({} bp)",
                    place(endpoint),
                    grouped(endpoint.end.saturating_sub(endpoint.start))
                )));
                if let Some(name) = endpoint.name.as_deref().filter(|name| !name.is_empty()) {
                    lines.push(line(name.to_owned()));
                }
                lines.push(line(format!("Other end {}", place(other))));
                lines.push(line(crate::ui::read_hover::CLICK_HINT.to_owned()));
                Some(lines)
            }
            _ => None,
        }
    }

    fn annotation_tooltip_lines(&self, target: &AnnotationHoverTarget) -> Vec<TooltipLine> {
        if let AnnotationHoverTarget::FeaturePart(selection, part) = target {
            return self.feature_part_tooltip_lines(selection, *part);
        }
        if let Some(lines) = self.derived_tooltip_lines(target) {
            return lines;
        }
        let panel = self.session.panels.active();
        let contig = panel.contig_name.as_str();
        let Some(data) = panel
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == target.track_id())
            .map(|snapshot| &snapshot.data)
        else {
            return Vec::new();
        };
        let track_name = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == target.track_id())
            .map_or("", |track| track.name.as_str());
        let mut lines = Vec::new();
        match (target, data) {
            (AnnotationHoverTarget::Feature(selection), TrackSnapshotData::Features(records)) => {
                let Some(record) = records.get(selection.record_index) else {
                    return lines;
                };
                let name = record
                    .display_label()
                    .or(record.name.as_deref())
                    .unwrap_or("Feature");
                let strand = match record.strand {
                    rgv_hts::Strand::Forward => "+ strand",
                    rgv_hts::Strand::Reverse => "- strand",
                    rgv_hts::Strand::Unstranded => "unstranded",
                };
                lines.push(line(format!(
                    "{name} · {} · {strand}",
                    record.feature_type.as_deref().unwrap_or("feature")
                )));
                lines.push(line(format!(
                    "{} ({} bp)",
                    locus(&record.contig, record.start, record.end),
                    grouped(record.end.saturating_sub(record.start))
                )));
                if record.blocks.len() > 1 {
                    lines.push(line(format!("{} exons", record.blocks.len())));
                }
                if let Some(score) = record.score {
                    lines.push(line(format!("Score {score}")));
                }
            }
            (AnnotationHoverTarget::Gwas(selection), TrackSnapshotData::Gwas(query)) => {
                let Some(record) = query.records.get(selection.record_index) else {
                    return lines;
                };
                lines.push(line(format!(
                    "{} · {}",
                    record.identifier,
                    locus(&record.contig, record.position, record.position + 1)
                )));
                lines.push(line(format!("p = {:.3e}", record.p_value)));
                lines.push(line(if record.minus_log10_p.is_finite() {
                    format!("-log10(p) {:.2}", record.minus_log10_p)
                } else {
                    "-log10(p) beyond the scale (p is zero)".to_owned()
                }));
            }
            (
                AnnotationHoverTarget::Quantitative(selection),
                TrackSnapshotData::Quantitative(query),
            ) => {
                // What the bar shows: the value plotted over the hovered base, which with a
                // window function is not any one record's.
                let Some((start, end, value)) =
                    self.quantitative_hover_window(selection.track_id, selection.position)
                else {
                    return lines;
                };
                let _ = query;
                lines.push(line(format!("{track_name} · {value}")));
                lines.push(line(locus(contig, start, end)));
                if end > start + 1 {
                    let function = self
                        .session
                        .tracks
                        .tracks()
                        .iter()
                        .find(|track| track.id == selection.track_id)
                        .map_or("value", |track| track.quantitative.window_function.label());
                    lines.push(line(format!(
                        "{} over {} bp",
                        function.to_lowercase(),
                        grouped(end - start)
                    )));
                }
            }
            (
                AnnotationHoverTarget::CopyNumber(selection),
                TrackSnapshotData::CopyNumber(query),
            ) => {
                let Some(segment) = query.segments.get(selection.segment_index) else {
                    return lines;
                };
                let sample = query
                    .samples
                    .get(segment.sample_index)
                    .map_or("sample", String::as_str);
                lines.push(line(format!("{sample} · {}", segment.value)));
                lines.push(line(format!(
                    "{} ({} bp)",
                    locus(contig, segment.start, segment.end),
                    grouped(segment.end.saturating_sub(segment.start))
                )));
                if let Some(markers) = segment.marker_count {
                    lines.push(line(format!("{} markers", grouped(markers))));
                }
            }
            (AnnotationHoverTarget::Mutation(selection), TrackSnapshotData::Mutations(query)) => {
                lines.extend(mutation_tooltip_lines(
                    query,
                    selection.record_index,
                    contig,
                ));
            }
            (
                AnnotationHoverTarget::Interaction(selection),
                TrackSnapshotData::Interactions(query),
            ) => {
                let Some(record) = query.records.get(selection.record_index) else {
                    return lines;
                };
                let end = |endpoint: &rgv_hts::InteractionEndpoint| {
                    locus(&endpoint.contig, endpoint.start, endpoint.end)
                };
                lines.push(line(match (&record.name, record.score) {
                    (Some(name), Some(score)) => format!("{name} · score {score}"),
                    (Some(name), None) => name.clone(),
                    (None, Some(score)) => format!("Interaction · score {score}"),
                    (None, None) => "Interaction".to_owned(),
                }));
                lines.push(line(end(&record.source)));
                lines.push(line(end(&record.target)));
            }
            _ => {}
        }
        if !lines.is_empty() {
            lines.push(line(crate::ui::read_hover::CLICK_HINT.to_owned()));
        }
        lines
    }

    /// Rings the annotation record under the pointer and, once the pointer has rested, shows
    /// its tooltip: the highlight, fades and delays of a hovered read, from the same animator.
    pub(super) fn paint_annotation_hover(&self, ui: &egui::Ui, genomic: egui::Rect) {
        set_tooltip_genome_axis(self.panel_genome_projection(self.session.panels.active().id));
        let now = Instant::now();
        let reduced_motion = self.session.settings.reduced_motion;
        let hovered = self.hovered_annotation_target(ui, genomic);
        // Rings are drawn for the active panel and stay inside its column: a feature running
        // off the panel's edge must not be ringed on across the panel beside it.
        let genomic = within_column(genomic, self.active_panel_rect());
        let mut animator = self.annotation_hover.borrow_mut();
        if self.dragging {
            // A gesture ends every highlight at once, as it does for reads.
            animator.suspend();
        } else {
            animator.set(now, hovered.map(|(target, _)| target), None, reduced_motion);
        }
        if let Some(delay) = animator.next_repaint(now, reduced_motion) {
            ui.ctx().request_repaint_after(delay);
        }
        let highlights = animator.highlights(now, reduced_motion);
        let mut outlines = self.annotation_hover_outlines.borrow_mut();
        // The hovered target follows the view; one fading out stays where it was last drawn.
        if let Some((target, _)) = hovered {
            outlines.retain(|(known, _)| *known != target);
            if let Some(outline) = self.annotation_target_outline(&target) {
                outlines.push((target, outline));
            }
        }
        outlines.retain(|(known, _)| highlights.iter().any(|(target, _)| target == known));
        let color = crate::ui::read_hover::palette_color32(
            crate::theme::active()
                .palette()
                .color(rgv_render::palette::PaletteToken::INTERACTION_HOVERED),
        );
        // The selected part of a feature keeps a ring of its own, in the selection colour.
        if let Some(selection) = self.session.panels.active().selected_feature
            && let Some(part) = self.selected_feature_part()
            && let Some(selected) =
                self.annotation_target_outline(&AnnotationHoverTarget::FeaturePart(selection, part))
        {
            let selected_color = crate::ui::read_hover::palette_color32(
                crate::theme::active()
                    .palette()
                    .color(rgv_render::palette::PaletteToken::INTERACTION_SELECTED),
            );
            for outline in &selected.rings {
                let clip = genomic.intersect(outline.bounds().expand(12.0));
                for shape in crate::ui::read_hover::highlight_shapes(
                    |gap| outline.outline_at(gap),
                    1.0,
                    clip,
                    selected_color,
                ) {
                    ui.painter()
                        .with_clip_rect(shape.clip_rect)
                        .add(shape.shape);
                }
            }
        }
        for (target, alpha) in &highlights {
            let Some((_, target_outlines)) = outlines.iter().find(|(known, _)| known == target)
            else {
                continue;
            };
            // The feature a hovered part belongs to, faintly, so the part is seen in place.
            if let Some(parent) = &target_outlines.parent {
                let points = parent
                    .outline_at(crate::ui::read_hover::HIGHLIGHT_RING_GAP + 2.0)
                    .into_iter()
                    .map(|[x, y]| egui::pos2(x as f32, y as f32))
                    .collect::<Vec<_>>();
                ui.painter()
                    .with_clip_rect(genomic)
                    .add(egui::Shape::closed_line(
                        points,
                        egui::Stroke::new(1.0, color.gamma_multiply(0.35 * alpha)),
                    ));
            }
            for outline in &target_outlines.rings {
                let clip = genomic.intersect(outline.bounds().expand(12.0));
                for shape in crate::ui::read_hover::highlight_shapes(
                    |gap| outline.outline_at(gap),
                    *alpha,
                    clip,
                    color,
                ) {
                    ui.painter()
                        .with_clip_rect(shape.clip_rect)
                        .add(shape.shape);
                }
            }
        }
        let Some((target, pointer)) = animator
            .tooltip(now)
            .zip(hovered)
            .filter(|(shown, (hovered, _))| shown == hovered)
            .map(|(_, hovered)| hovered)
        else {
            return;
        };
        let mut lines = self.annotation_tooltip_lines(&target);
        // On the genome axis a click selects nothing, so the tooltip does not offer one.
        if self
            .panel_genome_projection(self.session.panels.active().id)
            .is_some()
        {
            lines.retain(|line| line.text != crate::ui::read_hover::CLICK_HINT);
        }
        if let Some(card) = TooltipCard::new(&lines) {
            super::read_hover_overlay::paint_tooltip_card(ui.ctx(), pointer, &card, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primitive(x: f32, y: f32, width: f32, height: f32, shape: RectShape) -> RectPrimitive {
        RectPrimitive {
            x,
            y,
            width,
            height,
            color: rgv_layout::Rgba::new(0.0, 0.0, 0.0, 1.0),
            object_id: 7,
            shape,
        }
    }

    #[test]
    fn a_record_is_ringed_around_all_it_draws_and_an_arc_along_its_curve() {
        // A transcript: a connector and two exons. The ring holds them all.
        let transcript = [
            primitive(10.0, 24.0, 90.0, 2.0, RectShape::Rectangle),
            primitive(10.0, 20.0, 20.0, 10.0, RectShape::Rectangle),
            primitive(80.0, 20.0, 20.0, 10.0, RectShape::Rectangle),
        ];
        let (rect, arc) = outline_of(&transcript).unwrap();
        assert_eq!(
            rect,
            egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(100.0, 30.0))
        );
        assert_eq!(arc, None);
        assert!(outline_of(&[]).is_none());

        // An interaction: its endpoint blocks and its arc. The ring follows the arc.
        let interaction = [
            primitive(0.0, 95.0, 6.0, 6.0, RectShape::Rectangle),
            primitive(0.0, 40.0, 100.0, 60.0, RectShape::JunctionArcUp),
        ];
        let (rect, arc) = outline_of(&interaction).unwrap();
        assert_eq!(arc, Some(false));
        let outline = HoverOutline::Arc { rect, down: false }.outline_at(2.0);
        assert_eq!(outline.len(), 2 * (ARC_OUTLINE_STEPS + 1));
        // The outer side is highest over the middle and comes down to the feet.
        let outer = &outline[..=ARC_OUTLINE_STEPS];
        let apex = outer[ARC_OUTLINE_STEPS / 2][1];
        assert!(apex < outer[0][1] && apex < outer[ARC_OUTLINE_STEPS][1]);
        assert!((apex - (40.0 - 2.0)).abs() < 0.01);
        // The feet reach the gap beyond the arc on either side.
        assert!((outer[0][0] + 2.0).abs() < 0.01);
        assert!((outer[ARC_OUTLINE_STEPS][0] - 102.0).abs() < 0.01);
        // The inner side runs back under it, one stroke and two gaps below.
        let inner_apex = outline[ARC_OUTLINE_STEPS + 1 + ARC_OUTLINE_STEPS / 2][1];
        assert!((inner_apex - apex - f64::from(arc_stroke(60.0) + 4.0)).abs() < 0.01);

        // Hanging down, the apex is at the bottom.
        let down = HoverOutline::Arc { rect, down: true }.outline_at(0.0);
        assert!(down[ARC_OUTLINE_STEPS / 2][1] > down[0][1]);
    }

    #[test]
    fn a_feature_in_a_second_panel_is_on_its_row() {
        // The row's rectangle spans the first panel only; the feature is in the second.
        let row = egui::Rect::from_min_max(egui::pos2(0.0, 300.0), egui::pos2(640.0, 340.0));
        let feature =
            egui::Rect::from_min_max(egui::pos2(900.0, 310.0), egui::pos2(1_100.0, 330.0));
        assert!(!feature.intersects(row));
        assert!(super::within_row(feature, row));
        // Scrolled off the row, it is not.
        assert!(!super::within_row(
            feature.translate(egui::vec2(0.0, 60.0)),
            row
        ));
    }

    #[test]
    fn rings_stay_inside_their_panel_column() {
        let genomic =
            egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(1_400.0, 900.0));
        let column = egui::Rect::from_min_max(egui::pos2(200.0, 0.0), egui::pos2(800.0, 2_000.0));
        assert_eq!(
            super::within_column(genomic, column),
            egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(800.0, 900.0))
        );
    }

    #[test]
    fn loci_are_written_one_based_with_separators() {
        assert_eq!(locus("chr1", 999, 1_000), "chr1:1,000");
        assert_eq!(locus("chr1", 999, 2_500_000), "chr1:1,000-2,500,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(12), "12");
    }
}
