//! The axis of a splicing comparison: a gene's exons to scale, its long introns squeezed.
//!
//! The axis maps genome positions within one gene to points across the plot and back. Every
//! exon is drawn at one scale. A stretch between exons that would be wider than the squeeze
//! width at that scale is drawn at the squeeze width instead, so the exons and the junctions
//! between them fill the picture. A stretch already narrower than that stays to scale: nothing
//! is ever stretched.

/// One run of the axis: an exon, or a stretch between exons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AxisPiece {
    /// Half-open genome span, zero-based.
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Extent across the plot, in points from its left edge.
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) exon: bool,
    /// Drawn narrower than its bases at the exons' scale.
    pub(crate) squeezed: bool,
}

impl AxisPiece {
    pub(crate) const fn bases(&self) -> u64 {
        self.end - self.start
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqueezedAxis {
    pieces: Vec<AxisPiece>,
    width: f32,
}

/// Sorted, merged exons clipped to `span`; touching exons become one.
pub(crate) fn merged_exons(span: (u64, u64), exons: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut clipped = exons
        .iter()
        .map(|&(start, end)| (start.max(span.0), end.min(span.1)))
        .filter(|(start, end)| start < end)
        .collect::<Vec<_>>();
    clipped.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(clipped.len());
    for (start, end) in clipped {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

impl SqueezedAxis {
    /// The axis of `span` over `width` points. `exons` need not be sorted or merged. With
    /// `squeeze` off, or with no exon, the axis is linear.
    pub(crate) fn new(
        span: (u64, u64),
        exons: &[(u64, u64)],
        width: f32,
        squeeze_width: f32,
        squeeze: bool,
    ) -> Self {
        let width = width.max(1.0);
        let span = (span.0, span.1.max(span.0 + 1));
        let exons = merged_exons(span, exons);
        // The runs in order: gaps and exons alternating, covering the span exactly.
        let mut runs: Vec<(u64, u64, bool)> = Vec::with_capacity(exons.len() * 2 + 1);
        let mut cursor = span.0;
        for &(start, end) in &exons {
            if start > cursor {
                runs.push((cursor, start, false));
            }
            runs.push((start, end, true));
            cursor = end;
        }
        if cursor < span.1 {
            runs.push((cursor, span.1, false));
        }
        // Which gaps are squeezed is settled by the scale, and the scale by which are
        // squeezed; squeezing only ever widens the scale, so this reaches a fixed point.
        let mut squeezed = vec![false; runs.len()];
        let can_squeeze = squeeze && !exons.is_empty() && squeeze_width > 0.0;
        let scale = loop {
            let fixed =
                squeezed.iter().filter(|squeezed| **squeezed).count() as f32 * squeeze_width;
            let bases = runs
                .iter()
                .zip(&squeezed)
                .filter(|(_, squeezed)| !**squeezed)
                .map(|((start, end, _), _)| end - start)
                .sum::<u64>();
            let scale = if bases == 0 {
                0.0
            } else {
                (width - fixed).max(1.0) / bases as f32
            };
            let mut changed = false;
            if can_squeeze {
                for (index, (start, end, exon)) in runs.iter().enumerate() {
                    if !exon && !squeezed[index] && (end - start) as f32 * scale > squeeze_width {
                        squeezed[index] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break scale;
            }
        };
        let mut left = 0.0_f32;
        let pieces = runs
            .iter()
            .zip(&squeezed)
            .map(|(&(start, end, exon), &squeezed)| {
                let extent = if squeezed {
                    squeeze_width
                } else {
                    (end - start) as f32 * scale
                };
                let piece = AxisPiece {
                    start,
                    end,
                    left,
                    right: left + extent,
                    exon,
                    squeezed,
                };
                left += extent;
                piece
            })
            .collect();
        Self { pieces, width }
    }

    pub(crate) fn pieces(&self) -> &[AxisPiece] {
        &self.pieces
    }

    pub(crate) const fn width(&self) -> f32 {
        self.width
    }

    /// Where `position` stands across the plot. Positions outside the span stand at its ends.
    pub(crate) fn x(&self, position: u64) -> f32 {
        let Some(first) = self.pieces.first() else {
            return 0.0;
        };
        if position <= first.start {
            return first.left;
        }
        for piece in &self.pieces {
            if position < piece.end {
                let fraction = (position - piece.start) as f32 / piece.bases().max(1) as f32;
                return piece.left + (piece.right - piece.left) * fraction;
            }
        }
        self.pieces.last().map_or(0.0, |piece| piece.right)
    }

    /// The position drawn at `x`, and the piece it is in.
    pub(crate) fn position(&self, x: f32) -> Option<(u64, AxisPiece)> {
        let piece = self
            .pieces
            .iter()
            .find(|piece| x < piece.right)
            .or(self.pieces.last())?;
        let fraction =
            ((x - piece.left) / (piece.right - piece.left).max(f32::EPSILON)).clamp(0.0, 1.0);
        let offset =
            ((piece.bases() as f32 * fraction) as u64).min(piece.bases().saturating_sub(1));
        Some((piece.start + offset, *piece))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exons_are_merged_sorted_and_clipped() {
        assert_eq!(
            merged_exons(
                (100, 1_000),
                &[(600, 700), (50, 150), (140, 200), (950, 1_200)]
            ),
            vec![(100, 200), (600, 700), (950, 1_000)]
        );
    }

    #[test]
    fn long_introns_take_the_squeeze_width_and_exons_share_one_scale() {
        // Two exons of 100 bases with 10,000 between them, over 500 points.
        let axis = SqueezedAxis::new(
            (0, 10_200),
            &[(0, 100), (10_100, 10_200)],
            500.0,
            100.0,
            true,
        );
        let pieces = axis.pieces();
        assert_eq!(pieces.len(), 3);
        assert!(pieces[1].squeezed);
        assert_eq!(pieces[1].right - pieces[1].left, 100.0);
        // The 400 points left are shared by 200 exon bases: two points a base.
        assert_eq!(pieces[0].right - pieces[0].left, 200.0);
        assert_eq!(pieces[2].right, 500.0);
        assert_eq!(axis.x(50), 100.0);
        assert_eq!(axis.x(10_150), 400.0);
        // The middle of the intron is the middle of its squeezed run.
        assert_eq!(axis.x(5_100), 250.0);
    }

    #[test]
    fn a_short_intron_stays_to_scale() {
        // A 20-base intron between exons, and a long one after.
        let axis = SqueezedAxis::new(
            (0, 5_220),
            &[(0, 100), (120, 220), (5_120, 5_220)],
            700.0,
            90.0,
            true,
        );
        let pieces = axis.pieces();
        assert!(
            !pieces[1].squeezed,
            "20 bases are narrower than the squeeze width"
        );
        assert!(pieces[3].squeezed);
        let scale = (pieces[0].right - pieces[0].left) / 100.0;
        assert!(((pieces[1].right - pieces[1].left) - 20.0 * scale).abs() < 1.0e-3);
    }

    #[test]
    fn positions_and_points_agree_both_ways() {
        let axis = SqueezedAxis::new(
            (1_000, 9_000),
            &[(1_000, 1_400), (8_500, 9_000)],
            600.0,
            80.0,
            true,
        );
        for position in [1_000_u64, 1_200, 1_399, 5_000, 8_500, 8_999] {
            let (back, _) = axis
                .position(axis.x(position) + 1.0e-3)
                .expect("on the axis");
            let tolerance = if (1_400..8_500).contains(&position) {
                100
            } else {
                2
            };
            assert!(
                back.abs_diff(position) <= tolerance,
                "{position} came back as {back}"
            );
        }
        assert_eq!(axis.x(0), 0.0);
        assert_eq!(axis.x(20_000), 600.0);
    }

    #[test]
    fn without_squeezing_the_axis_is_linear() {
        let axis = SqueezedAxis::new((0, 1_000), &[(0, 100), (900, 1_000)], 500.0, 50.0, false);
        assert!(axis.pieces().iter().all(|piece| !piece.squeezed));
        assert_eq!(axis.x(500), 250.0);
    }
}
