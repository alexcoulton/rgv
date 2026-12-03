//! Hover over the coverage lane: the column under the pointer is lit and ringed, and once the
//! pointer rests a card gives the depth and the bases counted there. The Modifications lane
//! beneath it answers the same way, its card giving the share of reads modified there.
//!
//! The highlight, its fades and the tooltip's delay are a hovered read's own
//! ([`crate::ui::read_hover::HoverAnimator`]), so the coverage lane answers the pointer the
//! way every other lane does. What the card says comes from the scene the lane is drawn
//! from, as a click's inspector does.

use std::time::Instant;

use rgv_core::TrackId;

use super::read_hover_overlay::paint_tooltip_card;
use crate::Viewer;
use crate::ui::TrackFrameKey;
use crate::ui::read_hover::{CLICK_HINT, TooltipCard, TooltipLine};

/// The narrowest a lit column is drawn: a base is thinner than this at most zooms.
const MINIMUM_COLUMN_WIDTH: f32 = 3.0;

/// Which of an alignment track's summary lanes a column is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HoverLane {
    Coverage,
    Modifications,
}

impl HoverLane {
    fn label(self) -> &'static str {
        match self {
            Self::Coverage => "Coverage",
            Self::Modifications => "Modifications",
        }
    }
}

/// A column of a summary lane: the track, the base and the lane.
pub(crate) type CoverageHoverTarget = (TrackId, u64, HoverLane);

fn line(text: String) -> TooltipLine {
    TooltipLine {
        text,
        monospace: false,
    }
}

/// The card's lines for a column: depth and place, then the bases counted there.
pub(crate) fn coverage_tooltip_lines(
    contig: &str,
    position: u64,
    depth: u32,
    reference_base: Option<u8>,
    alleles: Option<([u32; 5], u32)>,
) -> Vec<TooltipLine> {
    let mut lines = vec![line(format!(
        "Depth {depth} · {contig}:{}",
        crate::inspection::inspector_controller::grouped_position(position + 1)
    ))];
    if let Some(reference) = reference_base.filter(u8::is_ascii_alphabetic) {
        lines.push(line(format!(
            "Reference {}",
            char::from(reference.to_ascii_uppercase())
        )));
    }
    if let Some((bases, deletions)) = alleles {
        let total: u32 = bases.iter().sum();
        let counted = ["A", "C", "G", "T", "N"]
            .iter()
            .zip(bases)
            .filter(|(_, count)| *count > 0)
            .map(|(base, count)| {
                if total > 0 {
                    format!(
                        "{base} {count} ({:.0}%)",
                        f64::from(count) * 100.0 / f64::from(total)
                    )
                } else {
                    format!("{base} {count}")
                }
            })
            .collect::<Vec<_>>();
        if !counted.is_empty() {
            lines.push(line(counted.join(" · ")));
        }
        if deletions > 0 {
            lines.push(line(format!(
                "{deletions} read{} with a deletion here",
                if deletions == 1 { "" } else { "s" }
            )));
        }
    }
    lines.push(line(CLICK_HINT.to_owned()));
    lines
}

impl Viewer {
    /// The top and bottom, on screen, of one of an alignment track's summary lanes in the
    /// active panel.
    fn coverage_lane_span(&self, track_id: TrackId, lane: HoverLane) -> Option<(f32, f32)> {
        let layout = &self.session.panels.active().pane_layout.annotation;
        layout.items.iter().find_map(|item| {
            if item.frame.key != TrackFrameKey::Alignment(track_id) {
                return None;
            }
            item.frame.subtracks.iter().find_map(|subtrack| {
                let names_lane = subtrack
                    .alignment_subtrack
                    .map_or(subtrack.label == lane.label(), |kind| {
                        kind.label() == lane.label()
                    });
                if !names_lane || subtrack.collapsed {
                    return None;
                }
                let top = (subtrack.top - layout.scroll_points).max(item.clip_rect.top());
                let bottom = (subtrack.bottom - layout.scroll_points).min(item.clip_rect.bottom());
                (bottom > top).then_some((top, bottom))
            })
        })
    }

    /// The rectangle of a coverage column: the base's width (or the least that shows), the
    /// lane's height.
    fn coverage_column_rect(
        &self,
        (track_id, position, lane): CoverageHoverTarget,
    ) -> Option<egui::Rect> {
        let (top, bottom) = self.coverage_lane_span(track_id, lane)?;
        let panel = self.active_panel_rect();
        let viewport = self.session.panels.active().viewport;
        let left = panel.left() + viewport.pixel_at_genomic(position) as f32;
        let right = panel.left() + viewport.pixel_at_genomic(position + 1) as f32;
        let (left, right) = if right - left < MINIMUM_COLUMN_WIDTH {
            let centre = f32::midpoint(left, right);
            (
                centre - MINIMUM_COLUMN_WIDTH / 2.0,
                centre + MINIMUM_COLUMN_WIDTH / 2.0,
            )
        } else {
            (left, right)
        };
        Some(egui::Rect::from_min_max(
            egui::pos2(left.max(panel.left()), top),
            egui::pos2(right.min(panel.right()), bottom),
        ))
    }

    /// The card for a coverage column, from the scene the lane is drawn from.
    fn coverage_tooltip_card(
        &self,
        (track_id, position, lane): CoverageHoverTarget,
    ) -> Option<TooltipCard> {
        let panel = self.session.panels.active();
        let scene = self
            .presented_alignment_lane(panel.id, track_id)
            .and_then(|presented| presented.lane.snapshot.as_ref())?;
        if lane == HoverLane::Modifications {
            // What the lane plots there, in the words a click's panel uses.
            let (interval, summary) = scene.summaries().modification_summary_at(position)?;
            let text = self.modification_lane_text(track_id, interval, summary, position)?;
            return TooltipCard::new(&[line(text), line(CLICK_HINT.to_owned())]);
        }
        let site = scene.pileup_site_at(position)?;
        let bin = site.evidence.bin;
        let alleles = site.evidence.allele_observations_available.then_some((
            [
                bin.alleles.a,
                bin.alleles.c,
                bin.alleles.g,
                bin.alleles.t,
                bin.alleles.n,
            ],
            bin.alleles.deletion,
        ));
        TooltipCard::new(&coverage_tooltip_lines(
            &panel.contig_name,
            position,
            bin.depth,
            site.reference_base,
            alleles,
        ))
    }

    /// Lights and rings the coverage column under the pointer and, once the pointer has
    /// rested, shows its card.
    pub(super) fn paint_coverage_hover(&self, ui: &egui::Ui, genomic: egui::Rect) {
        let now = Instant::now();
        let reduced_motion = self.session.settings.reduced_motion;
        let pointer = ui
            .ctx()
            .input(|input| input.pointer.hover_pos())
            .filter(|pointer| genomic.contains(*pointer));
        let hovered = pointer
            .filter(|_| {
                !self.dragging
                    && self.cursor_over_unobstructed_genomic_canvas()
                    // The genome axis draws an estimate, which has no columns to name.
                    && self
                        .panel_genome_projection(self.session.panels.active().id)
                        .is_none()
            })
            .and_then(|_| {
                self.pileup_position_at_cursor()
                    .map(|(track, position)| (track, position, HoverLane::Coverage))
                    .or_else(|| {
                        self.modification_position_at_cursor()
                            .map(|(track, position)| (track, position, HoverLane::Modifications))
                    })
            });
        let mut animator = self.coverage_hover.borrow_mut();
        if self.dragging {
            animator.suspend();
        } else {
            animator.set(now, hovered, None, reduced_motion);
        }
        if let Some(delay) = animator.next_repaint(now, reduced_motion) {
            ui.ctx().request_repaint_after(delay);
        }
        let highlights = animator.highlights(now, reduced_motion);
        let mut rects = self.coverage_hover_rects.borrow_mut();
        // The hovered column follows the view; one fading out stays where it was last drawn.
        if let Some(target) = hovered {
            rects.retain(|(known, _)| *known != target);
            if let Some(rect) = self.coverage_column_rect(target) {
                rects.push((target, rect));
            }
        }
        rects.retain(|(known, _)| highlights.iter().any(|(target, _)| target == known));
        let color = crate::ui::read_hover::palette_color32(
            crate::theme::active()
                .palette()
                .color(rgv_render::palette::PaletteToken::INTERACTION_HOVERED),
        );
        for (target, alpha) in &highlights {
            let Some((_, rect)) = rects.iter().find(|(known, _)| known == target) else {
                continue;
            };
            // The column is lit as well as ringed: a ring alone is lost on a column a few
            // points wide.
            ui.painter().with_clip_rect(genomic).rect_filled(
                *rect,
                0.0,
                color.gamma_multiply(0.22 * alpha.clamp(0.0, 1.0)),
            );
            let outline = |gap: f64| {
                let rect = rect.expand(gap as f32);
                [
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ]
                .map(|corner| [f64::from(corner.x), f64::from(corner.y)])
                .to_vec()
            };
            for shape in crate::ui::read_hover::highlight_shapes(outline, *alpha, genomic, color) {
                ui.painter()
                    .with_clip_rect(shape.clip_rect)
                    .add(shape.shape);
            }
        }
        let Some((target, pointer)) = animator
            .tooltip(now)
            .zip(hovered.zip(pointer))
            .filter(|(shown, (hovered, _))| shown == hovered)
            .map(|(_, hovered)| hovered)
        else {
            return;
        };
        if let Some(card) = self.coverage_tooltip_card(target) {
            paint_tooltip_card(ui.ctx(), pointer, &card, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_gives_depth_place_and_the_bases_counted() {
        let lines =
            coverage_tooltip_lines("chr1", 1_233, 40, Some(b'g'), Some(([10, 0, 30, 0, 0], 2)))
                .into_iter()
                .map(|line| line.text)
                .collect::<Vec<_>>();
        assert_eq!(
            lines,
            [
                "Depth 40 · chr1:1,234",
                "Reference G",
                "A 10 (25%) · G 30 (75%)",
                "2 reads with a deletion here",
                CLICK_HINT,
            ]
        );
        // Without sequence detail the depth still stands.
        let lines = coverage_tooltip_lines("chr1", 0, 7, None, None);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Depth 7 · chr1:1");
    }
}
