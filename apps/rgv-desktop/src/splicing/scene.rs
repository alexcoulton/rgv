//! The picture of a splicing comparison, as shapes.
//!
//! The window paints these shapes and the SVG export writes the same ones, so the exported
//! figure is what was on screen. The shapes know nothing of egui: a rectangle, an area under a
//! line, a line, an arc, a piece of text.

use super::{annotations::Feature, axis::SqueezedAxis, counts::SpliceCounts};
use rgv_model::junction::JunctionEvidence;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Rgb(pub(crate) u8, pub(crate) u8, pub(crate) u8);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    Rect {
        min: [f32; 2],
        size: [f32; 2],
        radius: f32,
        fill: Option<Rgb>,
        stroke: Option<Rgb>,
        opacity: f32,
    },
    /// The area between `top`, left to right, and the level `baseline`.
    Area {
        top: Vec<[f32; 2]>,
        baseline: f32,
        fill: Rgb,
        opacity: f32,
    },
    Line {
        from: [f32; 2],
        to: [f32; 2],
        color: Rgb,
        width: f32,
    },
    /// A quadratic curve from `from` to `to` drawn toward `control`.
    Arc {
        from: [f32; 2],
        control: [f32; 2],
        to: [f32; 2],
        color: Rgb,
        width: f32,
        /// The junction it is of, so one junction can be picked out in every row.
        junction: (u64, u64),
    },
    Text {
        at: [f32; 2],
        text: String,
        size: f32,
        anchor: Anchor,
        color: Rgb,
        mono: bool,
        bold: bool,
    },
}

/// A junction as drawn in one row: what the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ArcTarget {
    pub(crate) row: usize,
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) depth: u32,
    pub(crate) from: [f32; 2],
    pub(crate) control: [f32; 2],
    pub(crate) to: [f32; 2],
    pub(crate) width: f32,
    /// Where its count is written, when there was room: corner and size.
    pub(crate) chip: Option<([f32; 2], [f32; 2])>,
    /// Set when one end lies outside what is shown: the arc then runs off that edge.
    pub(crate) leaves: Option<Leaves>,
}

/// Which side of the span shown a junction's far end lies on, in genome order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Leaves {
    Before,
    After,
}

/// How far past the edge of `shown` the junction `start..end` reaches, when one end of it
/// lies inside and the other outside.
pub(crate) fn reach_beyond(shown: (u64, u64), start: u64, end: u64) -> Option<(Leaves, u64)> {
    let inside = |position: u64| position >= shown.0 && position <= shown.1;
    match (inside(start), inside(end)) {
        (true, false) => Some((Leaves::After, end - shown.1)),
        (false, true) => Some((Leaves::Before, shown.0 - start)),
        _ => None,
    }
}

/// A length in bases as it is said: `850 bp`, `12.4 kb`, `1.2 Mb`.
pub(crate) fn length_text(bases: u64) -> String {
    if bases < 1_000 {
        format!("{bases} bp")
    } else if bases < 1_000_000 {
        format!("{:.1} kb", bases as f64 / 1.0e3)
    } else {
        format!("{:.1} Mb", bases as f64 / 1.0e6)
    }
}

impl ArcTarget {
    /// The point of the curve at `t` in 0..=1.
    pub(crate) fn point(&self, t: f32) -> [f32; 2] {
        let u = 1.0 - t;
        [
            u * u * self.from[0] + 2.0 * u * t * self.control[0] + t * t * self.to[0],
            u * u * self.from[1] + 2.0 * u * t * self.control[1] + t * t * self.to[1],
        ]
    }

    /// How far `point` is from the curve: from the nearest of the short straight pieces it is
    /// measured as. An arc magnified to thousands of points across is cut into more pieces, so
    /// the pointer finds it anywhere along its length and not only near the cuts.
    pub(crate) fn distance(&self, point: [f32; 2]) -> f32 {
        let reach = (self.to[0] - self.from[0])
            .abs()
            .max((self.control[1] - self.from[1]).abs());
        let pieces = ((reach / 24.0).ceil() as usize).clamp(32, 1_024);
        let mut nearest = f32::INFINITY;
        let mut from = self.point(0.0);
        for step in 1..=pieces {
            let to = self.point(step as f32 / pieces as f32);
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let t = if length > 0.0 {
                (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let on = [from[0] + along[0] * t, from[1] + along[1] * t];
            nearest = nearest.min((on[0] - point[0]).hypot(on[1] - point[1]));
            from = to;
        }
        nearest
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SplicingScene {
    pub(crate) size: [f32; 2],
    pub(crate) shapes: Vec<Shape>,
    pub(crate) arcs: Vec<ArcTarget>,
    /// The axis, and where its left end is across the scene.
    pub(crate) axis: SqueezedAxis,
    pub(crate) plot_left: f32,
    /// Top and bottom of each sample's row, and of the gene model under them.
    pub(crate) rows: Vec<[f32; 2]>,
    pub(crate) model: [f32; 2],
    /// Top and bottom of each annotation row under the gene model.
    pub(crate) annotation_rows: Vec<[f32; 2]>,
    /// Every feature drawn in the annotation rows under the gene model.
    pub(crate) features: Vec<FeatureTarget>,
}

/// A feature as drawn in an annotation row: what the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FeatureTarget {
    /// Which annotation row, and which of its features.
    pub(crate) row: usize,
    pub(crate) index: usize,
    pub(crate) min: [f32; 2],
    pub(crate) size: [f32; 2],
}

/// What of the scene a point is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SceneTarget {
    Junction(ArcTarget),
    /// A place along a sample's row: the position under the point, and the row.
    Depth {
        row: usize,
        position: u64,
        piece: super::axis::AxisPiece,
    },
    /// A piece of the gene model; an exon carries its number, counted along the transcript.
    Model {
        piece: super::axis::AxisPiece,
        exon_number: Option<(usize, usize)>,
    },
    /// A feature of an annotation row.
    Feature(FeatureTarget),
}

impl SplicingScene {
    /// The junction under `point`: on its arc or on its count, the narrowest when several are.
    pub(crate) fn arc_at(&self, point: [f32; 2]) -> Option<&ArcTarget> {
        self.arcs
            .iter()
            .filter(|arc| {
                arc.chip.is_some_and(|(min, size)| {
                    point[0] >= min[0]
                        && point[0] <= min[0] + size[0]
                        && point[1] >= min[1]
                        && point[1] <= min[1] + size[1]
                }) || arc.distance(point) <= (arc.width * 0.5 + 4.0).max(7.0)
            })
            .min_by_key(|arc| arc.end - arc.start)
    }

    /// What `point` is on: a junction first, then a place along a row or the gene model.
    pub(crate) fn target_at(&self, point: [f32; 2], forward: Option<bool>) -> Option<SceneTarget> {
        if let Some(arc) = self.arc_at(point) {
            return Some(SceneTarget::Junction(*arc));
        }
        if let Some(feature) = self.features.iter().rev().find(|feature| {
            point[0] >= feature.min[0] - 2.0
                && point[0] <= feature.min[0] + feature.size[0] + 2.0
                && point[1] >= feature.min[1] - 3.0
                && point[1] <= feature.min[1] + feature.size[1] + 3.0
        }) {
            return Some(SceneTarget::Feature(*feature));
        }
        let x = point[0] - self.plot_left;
        if x < 0.0 || x > self.axis.width() {
            return None;
        }
        let (position, piece) = self.axis.position(x)?;
        if let Some(row) = self
            .rows
            .iter()
            .position(|[top, bottom]| point[1] >= *top && point[1] < *bottom)
        {
            return Some(SceneTarget::Depth {
                row,
                position,
                piece,
            });
        }
        if point[1] >= self.model[0] && point[1] < self.model[1] {
            let exons = self
                .axis
                .pieces()
                .iter()
                .filter(|piece| piece.exon)
                .collect::<Vec<_>>();
            let exon_number = piece.exon.then(|| {
                let index = exons
                    .iter()
                    .position(|exon| exon.start == piece.start)
                    .unwrap_or(0);
                let number = match forward {
                    Some(false) => exons.len() - index,
                    _ => index + 1,
                };
                (number, exons.len())
            });
            return Some(SceneTarget::Model { piece, exon_number });
        }
        None
    }
}

/// The gene the comparison is of, as one model: every transcript's exons merged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GeneModel {
    pub(crate) name: String,
    pub(crate) contig: String,
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// The span drawn: the gene, with any flank either side of it.
    pub(crate) shown: (u64, u64),
    /// `Some(true)` forward, `Some(false)` reverse.
    pub(crate) forward: Option<bool>,
    pub(crate) exons: Vec<(u64, u64)>,
    pub(crate) coding: Option<(u64, u64)>,
}

pub(crate) enum RowData<'a> {
    /// The row is hidden: only a strip with its name is drawn, to bring it back from.
    Hidden,
    Loading,
    Failed(&'a str),
    Ready(&'a SpliceCounts),
}

/// What one feature or gene track holds in the span shown, drawn under the gene model.
pub(crate) enum AnnotationData<'a> {
    /// The row is hidden: only a strip with its name is drawn, to bring it back from.
    Hidden,
    Loading,
    Failed(&'a str),
    Ready {
        features: &'a [Feature],
        /// The span held more features than are drawn.
        truncated: bool,
    },
}

pub(crate) struct AnnotationRow<'a> {
    pub(crate) name: &'a str,
    pub(crate) data: AnnotationData<'a>,
}

/// Most lanes one annotation row stacks overlapping features in; more share the last.
const ANNOTATION_LANES: usize = 4;
const ANNOTATION_LANE_HEIGHT: f32 = 28.0;
const ANNOTATION_ROW_PADDING: f32 = 14.0;

/// How tall the strip left of a hidden row is: its name and its eye.
pub(crate) const HIDDEN_ROW_HEIGHT: f32 = 26.0;

/// The least and most a sample's row may be dragged to.
pub(crate) const ROW_HEIGHT_RANGE: (f32, f32) = (80.0, 600.0);

pub(crate) struct Row<'a> {
    /// The height the row was dragged to; without one it shares the room with the others.
    pub(crate) height: Option<f32>,
    pub(crate) name: &'a str,
    pub(crate) color: Rgb,
    pub(crate) data: RowData<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SceneOptions {
    pub(crate) minimum_reads: u32,
    pub(crate) shared_scale: bool,
    pub(crate) squeeze: bool,
    /// Most characters of a sample's name written before it is cut short: fewer where
    /// something stands beside the names.
    pub(crate) name_characters: usize,
}

/// The characters of a sample's name written when nothing stands beside the names.
pub(crate) const NAME_CHARACTERS: usize = 20;

/// The colours of everything that is not a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Palette {
    pub(crate) text: Rgb,
    pub(crate) weak: Rgb,
    pub(crate) line: Rgb,
    pub(crate) background: Rgb,
    pub(crate) gutter: Rgb,
    pub(crate) exon: Rgb,
}

impl Palette {
    pub(crate) const LIGHT: Self = Self {
        text: Rgb(28, 33, 40),
        weak: Rgb(74, 83, 96),
        line: Rgb(201, 205, 212),
        background: Rgb(255, 255, 255),
        gutter: Rgb(247, 248, 249),
        exon: Rgb(58, 166, 224),
    };
    pub(crate) const DARK: Self = Self {
        text: Rgb(230, 233, 238),
        weak: Rgb(168, 176, 188),
        line: Rgb(72, 78, 88),
        background: Rgb(24, 27, 32),
        gutter: Rgb(32, 36, 42),
        exon: Rgb(74, 160, 214),
    };
}

/// Sample colours, told apart by lightness as well as hue.
pub(crate) const SAMPLE_COLORS: [Rgb; 6] = [
    Rgb(47, 102, 200),
    Rgb(184, 92, 10),
    Rgb(28, 111, 102),
    Rgb(140, 62, 150),
    Rgb(176, 54, 72),
    Rgb(92, 104, 30),
];

pub(crate) const GUTTER_WIDTH: f32 = 220.0;
pub(crate) const PLOT_MARGIN: f32 = 28.0;
pub(crate) const GENE_ROW_HEIGHT: f32 = 118.0;
pub(crate) const MINIMUM_ROW_HEIGHT: f32 = 120.0;
/// Tallest a row is drawn: a few samples do not stretch to fill a tall window.
pub(crate) const MAXIMUM_ROW_HEIGHT: f32 = 260.0;
/// How far below the top of the gene model's row its line runs.
pub(crate) const MODEL_LINE: f32 = 46.0;
/// Width a squeezed intron is drawn at.
pub(crate) const SQUEEZE_WIDTH: f32 = 72.0;
/// How much of a flank, nearest the gene, is drawn to scale when introns are squeezed; the
/// rest of a longer flank is squeezed as a long intron is.
pub(crate) const FLANK_TO_SCALE: u64 = 10_000;

/// A number with thousands separators.
pub(crate) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The top of a depth scale: the least of 1, 2, 2.5 or 5 times a power of ten at or above
/// `maximum`.
pub(crate) fn scale_top(maximum: u32) -> u32 {
    if maximum <= 10 {
        return 10;
    }
    let magnitude = 10_f64.powf(f64::from(maximum).log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|step| (step * magnitude) as u32)
        .find(|top| *top >= maximum)
        .unwrap_or(maximum)
}

/// The axis the scene of this width draws on.
pub(crate) fn scene_axis(gene: &GeneModel, width: f32, options: SceneOptions) -> SqueezedAxis {
    let shown = (gene.shown.0.min(gene.start), gene.shown.1.max(gene.end));
    SqueezedAxis::with_kept(
        shown,
        &gene.exons,
        &[
            (
                gene.start.saturating_sub(FLANK_TO_SCALE).max(shown.0),
                gene.start,
            ),
            (gene.end, (gene.end + FLANK_TO_SCALE).min(shown.1)),
        ],
        (width - GUTTER_WIDTH - 2.0 * PLOT_MARGIN).max(100.0),
        SQUEEZE_WIDTH,
        options.squeeze,
    )
}

/// Junctions of `counts` with at least the asked reads that are drawn: those within the span
/// shown, and those with one end in it, which say which side the other end is on.
fn shown_junctions<'a>(
    counts: &'a SpliceCounts,
    gene: &GeneModel,
    minimum_reads: u32,
) -> impl Iterator<Item = (&'a JunctionEvidence, Option<Leaves>)> {
    let shown = (gene.shown.0.min(gene.start), gene.shown.1.max(gene.end));
    counts.junctions.iter().filter_map(move |junction| {
        if junction.depth < minimum_reads.max(1) {
            return None;
        }
        if junction.start >= shown.0 && junction.end <= shown.1 {
            return Some((junction, None));
        }
        reach_beyond(shown, junction.start, junction.end)
            .map(|(leaves, _)| (junction, Some(leaves)))
    })
}

#[cfg(test)]
pub(crate) fn build_scene(
    gene: &GeneModel,
    rows: &[Row<'_>],
    size: [f32; 2],
    options: SceneOptions,
    palette: Palette,
) -> SplicingScene {
    build_scene_with(gene, rows, &[], size, options, palette)
}

/// Where each feature of an annotation row is drawn: its lane, its extent across the scene,
/// and its name when there is room to write it under the feature.
fn annotation_layout(
    features: &[Feature],
    x_of: &impl Fn(u64) -> f32,
) -> (usize, Vec<(usize, f32, f32, bool)>) {
    let mut lane_right = [f32::NEG_INFINITY; ANNOTATION_LANES];
    let mut lanes_used = 1;
    let placed = features
        .iter()
        .map(|feature| {
            let (left, right) = (x_of(feature.start), x_of(feature.end));
            let right = right.max(left + 2.0);
            let label = feature
                .name
                .as_deref()
                .map_or(0.0, |name| elided(name, 22).chars().count() as f32 * 6.4);
            // A feature takes the room of its name as well, centred under it.
            let centre = (left + right) * 0.5;
            let (wide_left, wide_right) = (
                left.min(centre - label * 0.5) - 4.0,
                right.max(centre + label * 0.5) + 4.0,
            );
            let free = (0..ANNOTATION_LANES).find(|lane| lane_right[*lane] <= wide_left);
            let (lane, named) = match free {
                Some(lane) => (lane, label > 0.0),
                // Nowhere clear: it shares the lane that is clear soonest, unnamed.
                None => (
                    (0..ANNOTATION_LANES)
                        .min_by(|a, b| lane_right[*a].total_cmp(&lane_right[*b]))
                        .unwrap_or(0),
                    false,
                ),
            };
            lane_right[lane] = lane_right[lane].max(if named { wide_right } else { right + 2.0 });
            lanes_used = lanes_used.max(lane + 1);
            (lane, left, right, named)
        })
        .collect();
    (lanes_used, placed)
}

#[allow(clippy::too_many_lines)]
pub(crate) fn build_scene_with(
    gene: &GeneModel,
    rows: &[Row<'_>],
    annotations: &[AnnotationRow<'_>],
    size: [f32; 2],
    options: SceneOptions,
    palette: Palette,
) -> SplicingScene {
    let width = size[0].max(GUTTER_WIDTH + 2.0 * PLOT_MARGIN + 100.0);
    let axis = scene_axis(gene, width, options);
    let plot_left = GUTTER_WIDTH + PLOT_MARGIN;
    let annotation_layouts = annotations
        .iter()
        .map(|row| match row.data {
            AnnotationData::Ready { features, .. } => {
                annotation_layout(features, &|position| plot_left + axis.x(position))
            }
            _ => (1, Vec::new()),
        })
        .collect::<Vec<_>>();
    let annotation_heights = annotation_layouts
        .iter()
        .zip(annotations)
        .map(|((lanes, _), row)| {
            if matches!(row.data, AnnotationData::Hidden) {
                HIDDEN_ROW_HEIGHT
            } else {
                ANNOTATION_ROW_PADDING + *lanes as f32 * ANNOTATION_LANE_HEIGHT
            }
        })
        .collect::<Vec<_>>();
    let annotations_height = annotation_heights.iter().sum::<f32>();
    // Rows dragged to a height keep it; the rest share what room is left.
    // A hidden row is a strip; of the rest, those dragged to a height keep it.
    let set_height = |row: &Row<'_>| {
        if matches!(row.data, RowData::Hidden) {
            Some(HIDDEN_ROW_HEIGHT)
        } else {
            row.height
                .map(|height| height.clamp(ROW_HEIGHT_RANGE.0, ROW_HEIGHT_RANGE.1))
        }
    };
    let fixed = rows.iter().filter_map(set_height).sum::<f32>();
    let sharing = rows.iter().filter(|row| set_height(row).is_none()).count();
    let shared_height = ((size[1] - GENE_ROW_HEIGHT - annotations_height - fixed)
        / sharing.max(1) as f32)
        .clamp(MINIMUM_ROW_HEIGHT, MAXIMUM_ROW_HEIGHT);
    let row_heights = rows
        .iter()
        .map(|row| set_height(row).unwrap_or(shared_height))
        .collect::<Vec<_>>();
    let row_tops = row_heights
        .iter()
        .scan(0.0_f32, |top, height| {
            let this = *top;
            *top += height;
            Some(this)
        })
        .collect::<Vec<_>>();
    let rows_bottom = row_heights.iter().sum::<f32>();
    let height = rows_bottom + GENE_ROW_HEIGHT + annotations_height;
    let mut shapes = Vec::new();
    let mut arcs = Vec::new();
    let x_of = |position: u64| plot_left + axis.x(position);

    shapes.push(Shape::Rect {
        min: [0.0, 0.0],
        size: [width, height],
        radius: 0.0,
        fill: Some(palette.background),
        stroke: None,
        opacity: 1.0,
    });
    shapes.push(Shape::Rect {
        min: [0.0, 0.0],
        size: [GUTTER_WIDTH, height],
        radius: 0.0,
        fill: Some(palette.gutter),
        stroke: None,
        opacity: 1.0,
    });
    shapes.push(Shape::Line {
        from: [GUTTER_WIDTH, 0.0],
        to: [GUTTER_WIDTH, height],
        color: palette.line,
        width: 1.0,
    });

    let shared_depth = rows
        .iter()
        .filter_map(|row| match row.data {
            RowData::Ready(counts) => Some(counts.maximum_depth()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let shared_junction = rows
        .iter()
        .filter_map(|row| match row.data {
            RowData::Ready(counts) => shown_junctions(counts, gene, options.minimum_reads)
                .map(|(junction, _)| junction.depth)
                .max(),
            _ => None,
        })
        .max()
        .unwrap_or(0);

    for (index, row) in rows.iter().enumerate() {
        let (top, row_height) = (row_tops[index], row_heights[index]);
        let baseline = top + row_height - 16.0;
        let coverage_height = row_height * 0.40;
        shapes.push(Shape::Line {
            from: [0.0, top + row_height],
            to: [width, top + row_height],
            color: palette.line,
            width: 1.0,
        });
        if matches!(row.data, RowData::Hidden) {
            // Its colour and name, faintly, beside the eye that brings it back.
            shapes.push(Shape::Rect {
                min: [14.0, top + 8.0],
                size: [10.0, 10.0],
                radius: 2.0,
                fill: Some(row.color),
                stroke: None,
                opacity: 0.45,
            });
            shapes.push(Shape::Text {
                at: [32.0, top + 17.0],
                text: elided(row.name, options.name_characters),
                size: 12.0,
                anchor: Anchor::Start,
                color: palette.weak,
                mono: false,
                bold: false,
            });
            continue;
        }
        shapes.push(Shape::Rect {
            min: [14.0, top + 18.0],
            size: [10.0, 10.0],
            radius: 2.0,
            fill: Some(row.color),
            stroke: None,
            opacity: 1.0,
        });
        shapes.push(Shape::Text {
            at: [32.0, top + 27.0],
            text: elided(row.name, options.name_characters),
            size: 13.0,
            anchor: Anchor::Start,
            color: palette.text,
            mono: false,
            bold: true,
        });
        let counts = match row.data {
            RowData::Ready(counts) => counts,
            RowData::Hidden => continue,
            RowData::Loading => {
                shapes.push(Shape::Text {
                    at: [14.0, top + 48.0],
                    text: "Counting reads…".to_owned(),
                    size: 12.0,
                    anchor: Anchor::Start,
                    color: palette.weak,
                    mono: false,
                    bold: false,
                });
                continue;
            }
            RowData::Failed(message) => {
                shapes.push(Shape::Text {
                    at: [14.0, top + 48.0],
                    text: "Could not count reads".to_owned(),
                    size: 12.0,
                    anchor: Anchor::Start,
                    color: palette.weak,
                    mono: false,
                    bold: false,
                });
                shapes.push(Shape::Text {
                    at: [plot_left, top + row_height * 0.5],
                    text: elided(message, 120),
                    size: 12.0,
                    anchor: Anchor::Start,
                    color: palette.weak,
                    mono: false,
                    bold: false,
                });
                continue;
            }
        };
        let depth_top = scale_top(if options.shared_scale {
            shared_depth
        } else {
            counts.maximum_depth()
        });
        let junction_top = if options.shared_scale {
            shared_junction
        } else {
            shown_junctions(counts, gene, options.minimum_reads)
                .map(|(junction, _)| junction.depth)
                .max()
                .unwrap_or(0)
        }
        .max(1);
        shapes.push(Shape::Text {
            at: [14.0, top + 48.0],
            text: format!("Depth 0 to {}", grouped(u64::from(depth_top))),
            size: 12.0,
            anchor: Anchor::Start,
            color: palette.weak,
            mono: false,
            bold: false,
        });
        shapes.push(Shape::Text {
            at: [14.0, top + 66.0],
            text: format!("{} reads counted", grouped(counts.reads)),
            size: 12.0,
            anchor: Anchor::Start,
            color: palette.weak,
            mono: false,
            bold: false,
        });
        shapes.push(Shape::Line {
            from: [plot_left, baseline],
            to: [plot_left + axis.width(), baseline],
            color: palette.line,
            width: 1.0,
        });
        // Coverage: the greatest depth under each point across the plot.
        let level = |depth: u32| {
            baseline - coverage_height * (depth as f32 / depth_top.max(1) as f32).min(1.0)
        };
        let steps = axis.width().ceil() as usize;
        let mut top_line = Vec::with_capacity(steps + 1);
        for step in 0..steps {
            let x = step as f32;
            let (Some((from, _)), Some((to, _))) = (axis.position(x), axis.position(x + 1.0))
            else {
                continue;
            };
            let depth = counts.depth_over(from, to.max(from + 1));
            top_line.push([plot_left + x, level(depth)]);
        }
        if let Some(last) = top_line.last().copied() {
            top_line.push([plot_left + axis.width(), last[1]]);
        }
        shapes.push(Shape::Area {
            top: top_line,
            baseline,
            fill: row.color,
            opacity: 0.85,
        });
        // Junctions, widest span first so the short ones are drawn over the long.
        let mut junctions =
            shown_junctions(counts, gene, options.minimum_reads).collect::<Vec<_>>();
        junctions.sort_by_key(|(junction, _)| std::cmp::Reverse(junction.end - junction.start));
        let highest = top + 12.0;
        let shown = (gene.shown.0.min(gene.start), gene.shown.1.max(gene.end));
        // Counts are written after every arc of the row, the strongest junctions first, so
        // each takes the apex of its arc unless a stronger one's count is already there.
        let mut labels: Vec<usize> = Vec::new();
        for (junction, leaves) in junctions {
            if let Some(leaves) = leaves {
                // One end is outside what is shown: the arc rises from the end that is here
                // and runs level off that edge, with how far away the other end is.
                let weight = (junction.depth as f32 / junction_top as f32).sqrt();
                let (inner, edge_x, outward) = match leaves {
                    Leaves::After => (junction.start, plot_left + axis.width(), 1.0),
                    Leaves::Before => (junction.end, plot_left, -1.0),
                };
                let inner_x = x_of(inner);
                let inner_y = match leaves {
                    Leaves::After => level(counts.depth_over(inner.saturating_sub(3), inner)),
                    Leaves::Before => level(counts.depth_over(inner, inner + 3)),
                }
                .min(baseline - 4.0);
                let reach = (edge_x - inner_x).abs();
                let rise = (reach * 0.6).clamp(26.0, row_height * 0.5);
                let level_y = (inner_y - rise).max(highest);
                let end_x = edge_x + outward * (PLOT_MARGIN - 12.0);
                let arc = ArcTarget {
                    row: index,
                    start: junction.start,
                    end: junction.end,
                    depth: junction.depth,
                    from: [inner_x, inner_y],
                    control: [inner_x, level_y],
                    to: [end_x, level_y],
                    width: 1.5 + 5.0 * weight,
                    chip: None,
                    leaves: Some(leaves),
                };
                shapes.push(Shape::Arc {
                    from: arc.from,
                    control: arc.control,
                    to: arc.to,
                    color: row.color,
                    width: arc.width,
                    junction: (arc.start, arc.end),
                });
                // A chevron past the edge: the junction goes on that way.
                for dy in [-5.0, 5.0] {
                    shapes.push(Shape::Line {
                        from: [end_x - outward * 2.0, level_y + dy],
                        to: [end_x + outward * 5.0, level_y],
                        color: row.color,
                        width: 2.0,
                    });
                }
                labels.push(arcs.len());
                arcs.push(arc);
                continue;
            }
            let (from_x, to_x) = (x_of(junction.start), x_of(junction.end));
            // An arc leaves the top of the coverage beside each of its ends.
            let from_y = level(counts.depth_over(junction.start.saturating_sub(3), junction.start))
                .min(baseline - 4.0);
            let to_y = level(counts.depth_over(junction.end, junction.end + 3)).min(baseline - 4.0);
            let span = (to_x - from_x).abs();
            let rise = (span * 0.42).clamp(22.0, row_height * 0.5);
            let apex = (from_y.min(to_y) - rise).max(highest);
            // The control point of a quadratic sits twice as far out as the curve's apex.
            let control_y = 2.0 * apex - 0.5 * (from_y + to_y);
            let weight = (junction.depth as f32 / junction_top as f32).sqrt();
            let arc = ArcTarget {
                row: index,
                start: junction.start,
                end: junction.end,
                depth: junction.depth,
                from: [from_x, from_y],
                control: [(from_x + to_x) * 0.5, control_y],
                to: [to_x, to_y],
                width: 1.5 + 5.0 * weight,
                chip: None,
                leaves: None,
            };
            shapes.push(Shape::Arc {
                from: arc.from,
                control: arc.control,
                to: arc.to,
                color: row.color,
                width: arc.width,
                junction: (arc.start, arc.end),
            });
            labels.push(arcs.len());
            arcs.push(arc);
        }
        labels.sort_by_key(|index| std::cmp::Reverse(arcs[*index].depth));
        let mut placed: Vec<([f32; 2], [f32; 2])> = Vec::new();
        for arc_index in labels {
            let arc = arcs[arc_index];
            // A junction that runs off the edge says how far on its other end is.
            let label = match reach_beyond(shown, arc.start, arc.end) {
                Some((_, beyond)) => format!(
                    "{} · +{}",
                    grouped(u64::from(arc.depth)),
                    length_text(beyond)
                ),
                None => grouped(u64::from(arc.depth)),
            };
            let size = [label.chars().count() as f32 * 7.2 + 10.0, 18.0];
            // Counts stay within the plot and its margins, where the edge arcs end.
            let (least, most) = (
                plot_left - PLOT_MARGIN + 2.0,
                (plot_left + axis.width() + PLOT_MARGIN - 2.0 - size[0])
                    .max(plot_left - PLOT_MARGIN + 2.0),
            );
            // The apex first, then further along the arc either way. A junction that runs off
            // the edge is short and easily crowded, and its count is what says something lies
            // beyond: it may also be written above its arc.
            let lifts: &[f32] = if arc.leaves.is_some() {
                &[0.0, 22.0, 44.0, 66.0]
            } else {
                &[0.0]
            };
            let spots = lifts
                .iter()
                .flat_map(|lift| [0.5_f32, 0.36, 0.64, 0.24, 0.76].map(|t| (t, *lift)));
            let row_top = row_tops[arc.row] + 2.0;
            let spot = spots.into_iter().find_map(|(t, lift)| {
                let point = arc.point(t);
                let point = [point[0], (point[1] - lift).max(row_top + 9.0)];
                let min = [
                    (point[0] - size[0] * 0.5).clamp(least, most),
                    point[1] - 9.0,
                ];
                let point = [min[0] + size[0] * 0.5, point[1]];
                let clear = placed.iter().all(|(other_min, other_size)| {
                    min[0] + size[0] + 2.0 <= other_min[0]
                        || other_min[0] + other_size[0] + 2.0 <= min[0]
                        || min[1] + size[1] + 2.0 <= other_min[1]
                        || other_min[1] + other_size[1] + 2.0 <= min[1]
                });
                clear.then_some((min, point))
            });
            // A count with nowhere clear to go is left to the hover card.
            let Some((min, point)) = spot else {
                continue;
            };
            placed.push((min, size));
            arcs[arc_index].chip = Some((min, size));
            shapes.push(Shape::Rect {
                min,
                size,
                radius: 4.0,
                fill: Some(palette.background),
                stroke: Some(palette.line),
                opacity: 1.0,
            });
            shapes.push(Shape::Text {
                at: [point[0], point[1] + 4.0],
                text: label,
                size: 12.0,
                anchor: Anchor::Middle,
                color: palette.text,
                mono: true,
                bold: false,
            });
        }
    }

    // The gene model.
    let top = rows_bottom;
    shapes.push(Shape::Text {
        at: [14.0, top + 27.0],
        text: elided(&gene.name, 24),
        size: 13.0,
        anchor: Anchor::Start,
        color: palette.text,
        mono: false,
        bold: true,
    });
    shapes.push(Shape::Text {
        at: [14.0, top + 48.0],
        text: match gene.forward {
            Some(true) => "Forward strand".to_owned(),
            Some(false) => "Reverse strand".to_owned(),
            None => "Strand unknown".to_owned(),
        },
        size: 12.0,
        anchor: Anchor::Start,
        color: palette.weak,
        mono: false,
        bold: false,
    });
    shapes.push(Shape::Text {
        at: [14.0, top + 66.0],
        text: if options.squeeze {
            "Exons to scale, introns squeezed".to_owned()
        } else {
            "To scale".to_owned()
        },
        size: 12.0,
        anchor: Anchor::Start,
        color: palette.weak,
        mono: false,
        bold: false,
    });
    let model_y = top + MODEL_LINE;
    // The gene's own line is drawn strongly; the flank either side of it faintly, and named
    // by where it lies along the transcript.
    let (gene_left, gene_right) = (x_of(gene.start), x_of(gene.end));
    shapes.push(Shape::Line {
        from: [plot_left, model_y],
        to: [plot_left + axis.width(), model_y],
        color: palette.line,
        width: 1.0,
    });
    shapes.push(Shape::Line {
        from: [gene_left, model_y],
        to: [gene_right, model_y],
        color: palette.weak,
        width: 1.5,
    });
    for (left, right, before) in [
        (plot_left, gene_left, true),
        (gene_right, plot_left + axis.width(), false),
    ] {
        if right - left < 70.0 {
            continue;
        }
        shapes.push(Shape::Line {
            from: [if before { right } else { left }, model_y - 9.0],
            to: [if before { right } else { left }, model_y + 9.0],
            color: palette.weak,
            width: 1.0,
        });
        shapes.push(Shape::Text {
            at: [(left + right) * 0.5, model_y + 30.0],
            text: match (gene.forward, before) {
                (Some(true), true) | (Some(false), false) => "Upstream",
                (Some(true), false) | (Some(false), true) => "Downstream",
                (None, true) => "Before the gene",
                (None, false) => "After the gene",
            }
            .to_owned(),
            size: 11.5,
            anchor: Anchor::Middle,
            color: palette.weak,
            mono: false,
            bold: false,
        });
    }
    let mut exon_number = 0;
    let exon_total = axis.pieces().iter().filter(|piece| piece.exon).count();
    let mut last_label_right = f32::NEG_INFINITY;
    for piece in axis.pieces() {
        let (left, right) = (plot_left + piece.left, plot_left + piece.right);
        if piece.exon {
            exon_number += 1;
            // Coding stretches full height; untranslated ones thinner.
            let coding = gene
                .coding
                .map_or((piece.start, piece.end), |(start, end)| {
                    (piece.start.max(start), piece.end.min(end))
                });
            shapes.push(Shape::Rect {
                min: [left, model_y - 7.0],
                size: [(right - left).max(1.0), 14.0],
                radius: 0.0,
                fill: Some(palette.exon),
                stroke: None,
                opacity: 1.0,
            });
            if coding.0 < coding.1 {
                let (coding_left, coding_right) = (x_of(coding.0), x_of(coding.1));
                shapes.push(Shape::Rect {
                    min: [coding_left, model_y - 12.0],
                    size: [(coding_right - coding_left).max(1.0), 24.0],
                    radius: 0.0,
                    fill: Some(palette.exon),
                    stroke: None,
                    opacity: 1.0,
                });
            }
            let number = match gene.forward {
                Some(false) => exon_total + 1 - exon_number,
                _ => exon_number,
            };
            let label = number.to_string();
            let centre = (left + right) * 0.5;
            if centre - 8.0 > last_label_right {
                shapes.push(Shape::Text {
                    at: [centre, model_y + 30.0],
                    text: label,
                    size: 11.5,
                    anchor: Anchor::Middle,
                    color: palette.weak,
                    mono: false,
                    bold: false,
                });
                last_label_right = centre + 8.0;
            }
        } else if piece.squeezed {
            let centre = (left + right) * 0.5;
            // A break: the line is cut and two strokes say so.
            shapes.push(Shape::Rect {
                min: [centre - 7.0, model_y - 6.0],
                size: [14.0, 12.0],
                radius: 0.0,
                fill: Some(palette.background),
                stroke: None,
                opacity: 1.0,
            });
            for offset in [-4.0, 3.0] {
                shapes.push(Shape::Line {
                    from: [centre + offset - 2.0, model_y + 7.0],
                    to: [centre + offset + 3.0, model_y - 7.0],
                    color: palette.weak,
                    width: 1.5,
                });
            }
            shapes.push(Shape::Text {
                at: [centre, model_y - 18.0],
                text: format!("{} bp", grouped(piece.bases())),
                size: 11.0,
                anchor: Anchor::Middle,
                color: palette.weak,
                mono: true,
                bold: false,
            });
        }
    }
    // The ruler: true coordinates at the ends, one-based.
    let ruler_y = top + 92.0;
    shapes.push(Shape::Line {
        from: [plot_left, ruler_y],
        to: [plot_left + axis.width(), ruler_y],
        color: palette.line,
        width: 1.0,
    });
    let shown = (gene.shown.0.min(gene.start), gene.shown.1.max(gene.end));
    for (position, anchor) in [(shown.0, Anchor::Start), (shown.1, Anchor::End)] {
        let x = x_of(position);
        shapes.push(Shape::Line {
            from: [x, ruler_y],
            to: [x, ruler_y + 5.0],
            color: palette.weak,
            width: 1.0,
        });
        shapes.push(Shape::Text {
            at: [x, ruler_y + 18.0],
            text: format!(
                "{}:{}",
                gene.contig,
                grouped(if anchor == Anchor::Start {
                    position + 1
                } else {
                    position
                })
            ),
            size: 11.0,
            anchor,
            color: palette.weak,
            mono: true,
            bold: false,
        });
    }

    // What else lies in the span shown: a row for each feature or gene track, its features
    // on the same axis as everything above.
    let mut features = Vec::new();
    let mut annotation_rows = Vec::with_capacity(annotations.len());
    let mut row_top = top + GENE_ROW_HEIGHT;
    for (row_index, (row, (_, placed))) in annotations.iter().zip(&annotation_layouts).enumerate() {
        let row_height = annotation_heights[row_index];
        shapes.push(Shape::Line {
            from: [0.0, row_top],
            to: [width, row_top],
            color: palette.line,
            width: 1.0,
        });
        let hidden = matches!(row.data, AnnotationData::Hidden);
        shapes.push(Shape::Text {
            at: [14.0, row_top + if hidden { 17.0 } else { 24.0 }],
            text: elided(row.name, 22),
            size: 12.0,
            anchor: Anchor::Start,
            color: if hidden { palette.weak } else { palette.text },
            mono: false,
            bold: false,
        });
        let note = match row.data {
            AnnotationData::Hidden => None,
            AnnotationData::Loading => Some("Reading…".to_owned()),
            AnnotationData::Failed(message) => Some(elided(message, 120)),
            AnnotationData::Ready { features: [], .. } => Some("Nothing here".to_owned()),
            AnnotationData::Ready {
                features,
                truncated: true,
            } => {
                shapes.push(Shape::Text {
                    at: [14.0, row_top + 40.0],
                    text: format!("First {} shown", grouped(features.len() as u64)),
                    size: 11.0,
                    anchor: Anchor::Start,
                    color: palette.weak,
                    mono: false,
                    bold: false,
                });
                None
            }
            AnnotationData::Ready { .. } => None,
        };
        if let Some(note) = note {
            shapes.push(Shape::Text {
                at: [plot_left, row_top + 24.0],
                text: note,
                size: 12.0,
                anchor: Anchor::Start,
                color: palette.weak,
                mono: false,
                bold: false,
            });
        }
        if let AnnotationData::Ready {
            features: found, ..
        } = row.data
        {
            for (index, (feature, &(lane, left, right, named))) in
                found.iter().zip(placed).enumerate()
            {
                let lane_top = row_top + 8.0 + lane as f32 * ANNOTATION_LANE_HEIGHT;
                let bar = [left, lane_top];
                let bar_size = [right - left, 10.0];
                if feature.blocks.is_empty() {
                    shapes.push(Shape::Rect {
                        min: bar,
                        size: bar_size,
                        radius: 0.0,
                        fill: Some(palette.weak),
                        stroke: None,
                        opacity: 0.85,
                    });
                } else {
                    shapes.push(Shape::Line {
                        from: [left, lane_top + 5.0],
                        to: [right, lane_top + 5.0],
                        color: palette.weak,
                        width: 1.0,
                    });
                    for &(start, end) in &feature.blocks {
                        let (block_left, block_right) = (x_of(start), x_of(end));
                        shapes.push(Shape::Rect {
                            min: [block_left, lane_top],
                            size: [(block_right - block_left).max(1.0), 10.0],
                            radius: 0.0,
                            fill: Some(palette.weak),
                            stroke: None,
                            opacity: 0.85,
                        });
                    }
                }
                if named && let Some(name) = feature.name.as_deref() {
                    shapes.push(Shape::Text {
                        at: [(left + right) * 0.5, lane_top + 23.0],
                        text: elided(name, 22),
                        size: 11.0,
                        anchor: Anchor::Middle,
                        color: palette.weak,
                        mono: false,
                        bold: false,
                    });
                }
                features.push(FeatureTarget {
                    row: row_index,
                    index,
                    min: bar,
                    size: bar_size,
                });
            }
        }
        annotation_rows.push([row_top, row_top + row_height]);
        row_top += row_height;
    }

    SplicingScene {
        size: [width, height],
        shapes,
        arcs,
        plot_left,
        rows: row_tops
            .iter()
            .zip(&row_heights)
            .map(|(top, height)| [*top, top + height])
            .collect(),
        annotation_rows,
        model: [top, top + GENE_ROW_HEIGHT],
        axis,
        features,
    }
}

fn elided(text: &str, maximum: usize) -> String {
    if text.chars().count() <= maximum {
        return text.to_owned();
    }
    let mut out = text
        .chars()
        .take(maximum.saturating_sub(1))
        .collect::<String>();
    out.push('…');
    out
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl SplicingScene {
    /// The scene as a standalone SVG document.
    pub(crate) fn to_svg(&self) -> String {
        use std::fmt::Write as _;
        let rgb = |color: Rgb| format!("rgb({},{},{})", color.0, color.1, color.2);
        let mut out = String::new();
        let _ = writeln!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">",
            w = self.size[0],
            h = self.size[1]
        );
        for shape in &self.shapes {
            match shape {
                Shape::Rect {
                    min,
                    size,
                    radius,
                    fill,
                    stroke,
                    opacity,
                } => {
                    let _ = writeln!(
                        out,
                        "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"{radius}\" fill=\"{}\" stroke=\"{}\" opacity=\"{opacity}\"/>",
                        min[0],
                        min[1],
                        size[0],
                        size[1],
                        fill.map_or_else(|| "none".to_owned(), rgb),
                        stroke.map_or_else(|| "none".to_owned(), rgb),
                    );
                }
                Shape::Area {
                    top,
                    baseline,
                    fill,
                    opacity,
                } => {
                    let (Some(first), Some(last)) = (top.first(), top.last()) else {
                        continue;
                    };
                    let mut points = format!("{:.2},{baseline:.2}", first[0]);
                    for point in top {
                        let _ = write!(points, " {:.2},{:.2}", point[0], point[1]);
                    }
                    let _ = write!(points, " {:.2},{baseline:.2}", last[0]);
                    let _ = writeln!(
                        out,
                        "<polygon points=\"{points}\" fill=\"{}\" opacity=\"{opacity}\"/>",
                        rgb(*fill)
                    );
                }
                Shape::Line {
                    from,
                    to,
                    color,
                    width,
                } => {
                    let _ = writeln!(
                        out,
                        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"{width}\"/>",
                        from[0],
                        from[1],
                        to[0],
                        to[1],
                        rgb(*color)
                    );
                }
                Shape::Arc {
                    from,
                    control,
                    to,
                    color,
                    width,
                    junction: _,
                } => {
                    let _ = writeln!(
                        out,
                        "<path d=\"M{:.2} {:.2} Q{:.2} {:.2} {:.2} {:.2}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{width:.2}\" stroke-linecap=\"round\"/>",
                        from[0],
                        from[1],
                        control[0],
                        control[1],
                        to[0],
                        to[1],
                        rgb(*color)
                    );
                }
                Shape::Text {
                    at,
                    text,
                    size,
                    anchor,
                    color,
                    mono,
                    bold,
                } => {
                    let _ = writeln!(
                        out,
                        "<text x=\"{:.2}\" y=\"{:.2}\" font-family=\"{}\" font-size=\"{size}\" font-weight=\"{}\" text-anchor=\"{}\" fill=\"{}\">{}</text>",
                        at[0],
                        at[1],
                        if *mono {
                            "ui-monospace, Menlo, Consolas, monospace"
                        } else {
                            "Inter, system-ui, sans-serif"
                        },
                        if *bold { 600 } else { 400 },
                        match anchor {
                            Anchor::Start => "start",
                            Anchor::Middle => "middle",
                            Anchor::End => "end",
                        },
                        rgb(*color),
                        escaped(text)
                    );
                }
            }
        }
        out.push_str("</svg>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gene() -> GeneModel {
        GeneModel {
            name: "GENE".to_owned(),
            contig: "chr1".to_owned(),
            start: 1_000,
            end: 9_000,
            shown: (1_000, 9_000),
            forward: Some(true),
            exons: vec![(1_000, 1_400), (4_000, 4_300), (8_500, 9_000)],
            coding: None,
        }
    }

    fn junction(start: u64, end: u64, depth: u32) -> JunctionEvidence {
        JunctionEvidence {
            start,
            end,
            depth,
            ..JunctionEvidence::default()
        }
    }

    fn counts(junctions: Vec<JunctionEvidence>) -> SpliceCounts {
        SpliceCounts {
            start: 1_000,
            end: 9_000,
            depths: (0..800).map(|bin| if bin < 40 { 90 } else { 0 }).collect(),
            junctions,
            reads: 1_234,
            chains: crate::splicing::isoforms::ReadChains::default(),
        }
    }

    const OPTIONS: SceneOptions = SceneOptions {
        minimum_reads: 10,
        shared_scale: true,
        squeeze: true,
        name_characters: NAME_CHARACTERS,
    };

    #[test]
    fn numbers_are_grouped_and_scales_are_round() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(13_172), "13,172");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(scale_top(7), 10);
        assert_eq!(scale_top(90), 100);
        assert_eq!(scale_top(101), 200);
        assert_eq!(scale_top(4_100), 5_000);
        assert_eq!(scale_top(10_433), 20_000);
    }

    #[test]
    fn junctions_below_the_minimum_or_wholly_outside_are_not_drawn() {
        let counts = counts(vec![
            junction(1_400, 4_000, 500),
            junction(4_300, 8_500, 9),
            junction(200, 600, 800),
            junction(500, 9_500, 800),
        ]);
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        assert_eq!(scene.arcs.len(), 1);
        assert_eq!((scene.arcs[0].start, scene.arcs[0].end), (1_400, 4_000));
        assert_eq!(scene.arcs[0].leaves, None);
    }

    #[test]
    fn a_junction_with_one_end_outside_runs_off_that_edge_and_says_how_far() {
        let counts = counts(vec![
            junction(1_400, 4_000, 500),
            // From 12,400 bases before the gene into its second exon, and out past its end.
            junction(500, 4_000, 800),
            junction(8_700, 21_400, 60),
        ]);
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let before = scene.arcs.iter().find(|arc| arc.start == 500).unwrap();
        let after = scene.arcs.iter().find(|arc| arc.start == 8_700).unwrap();
        assert_eq!(before.leaves, Some(Leaves::Before));
        assert_eq!(after.leaves, Some(Leaves::After));
        // Each starts at the end that is shown and ends past the plot's edge on its side.
        assert!((before.from[0] - (scene.plot_left + scene.axis.x(4_000))).abs() < 1.0e-3);
        assert!(before.to[0] < scene.plot_left);
        assert!((after.from[0] - (scene.plot_left + scene.axis.x(8_700))).abs() < 1.0e-3);
        assert!(after.to[0] > scene.plot_left + scene.axis.width());
        let texts = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(texts.contains(&"800 · +500 bp"), "{texts:?}");
        assert!(texts.contains(&"60 · +12.4 kb"), "{texts:?}");
        assert_eq!(
            reach_beyond((1_000, 9_000), 500, 4_000),
            Some((Leaves::Before, 500))
        );
        assert_eq!(reach_beyond((1_000, 9_000), 1_400, 4_000), None);
        assert_eq!(reach_beyond((1_000, 9_000), 500, 9_500), None);
    }

    #[test]
    fn a_hidden_row_is_a_strip_with_its_name_and_no_data() {
        let counts = counts(vec![junction(1_400, 4_000, 500)]);
        let features = [Feature {
            name: Some("LTR5".to_owned()),
            start: 1_050,
            end: 1_300,
            forward: None,
            blocks: Vec::new(),
            records: 1,
        }];
        let rows = [
            Row {
                height: Some(300.0),
                name: "hidden sample",
                color: SAMPLE_COLORS[0],
                data: RowData::Hidden,
            },
            Row {
                height: None,
                name: "sample",
                color: SAMPLE_COLORS[1],
                data: RowData::Ready(&counts),
            },
        ];
        let annotations = [
            AnnotationRow {
                name: "hidden.bed",
                data: AnnotationData::Hidden,
            },
            AnnotationRow {
                name: "shown.bed",
                data: AnnotationData::Ready {
                    features: &features,
                    truncated: false,
                },
            },
        ];
        let scene = build_scene_with(
            &gene(),
            &rows,
            &annotations,
            [1_200.0, 700.0],
            OPTIONS,
            Palette::LIGHT,
        );
        assert!((scene.rows[0][1] - scene.rows[0][0] - HIDDEN_ROW_HEIGHT).abs() < 1.0e-3);
        assert!(scene.rows[1][1] - scene.rows[1][0] >= MINIMUM_ROW_HEIGHT);
        let hidden_annotation = scene.annotation_rows[0];
        assert!((hidden_annotation[1] - hidden_annotation[0] - HIDDEN_ROW_HEIGHT).abs() < 1.0e-3);
        // Only the shown rows draw: one arc, one feature, and both names are written.
        assert_eq!(scene.arcs.len(), 1);
        assert_eq!(scene.arcs[0].row, 1);
        assert_eq!(scene.features.len(), 1);
        assert_eq!(scene.features[0].row, 1);
        let texts = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            texts.contains(&"hidden sample") && texts.contains(&"hidden.bed"),
            "{texts:?}"
        );
    }

    #[test]
    fn a_row_dragged_to_a_height_keeps_it_and_the_others_share_the_rest() {
        let counts = counts(Vec::new());
        let row = |height| Row {
            height,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        };
        let rows = [row(None), row(Some(300.0)), row(Some(10.0))];
        let scene = build_scene(&gene(), &rows, [1_200.0, 900.0], OPTIONS, Palette::LIGHT);
        let heights = scene
            .rows
            .iter()
            .map(|[top, bottom]| bottom - top)
            .collect::<Vec<_>>();
        assert!((heights[1] - 300.0).abs() < 1.0e-3);
        // A height below the least a row may have is held to it.
        assert!((heights[2] - ROW_HEIGHT_RANGE.0).abs() < 1.0e-3);
        // The one row left shares what is over, up to the most a shared row takes.
        assert!((heights[0] - MAXIMUM_ROW_HEIGHT).abs() < 1.0e-3);
        // Rows follow one another, and the gene model follows the last.
        assert!((scene.rows[1][0] - scene.rows[0][1]).abs() < 1.0e-3);
        assert!((scene.model[0] - scene.rows[2][1]).abs() < 1.0e-3);
    }

    #[test]
    fn annotation_rows_draw_their_features_under_the_gene_and_stack_those_that_overlap() {
        let feature = |name: &str, start: u64, end: u64, blocks: &[(u64, u64)]| Feature {
            name: Some(name.to_owned()),
            start,
            end,
            forward: Some(true),
            blocks: blocks.to_vec(),
            records: 1,
        };
        let found = [
            feature("LTR5_Hs", 1_050, 1_300, &[]),
            feature("NEIGHBOUR", 1_100, 4_200, &[(1_100, 1_200), (4_100, 4_200)]),
            feature("MER4", 8_600, 8_700, &[]),
        ];
        let annotations = [
            AnnotationRow {
                name: "repeats.bed",
                data: AnnotationData::Ready {
                    features: &found,
                    truncated: false,
                },
            },
            AnnotationRow {
                name: "genes.gtf",
                data: AnnotationData::Loading,
            },
        ];
        let counts = counts(Vec::new());
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let plain = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let scene = build_scene_with(
            &gene(),
            &rows,
            &annotations,
            [1_200.0, 400.0],
            OPTIONS,
            Palette::LIGHT,
        );
        assert!(scene.size[1] > plain.size[1], "the rows add to the height");
        assert_eq!(scene.features.len(), 3);
        // Each stands where the axis puts it, below the gene model.
        let first = scene.features[0];
        assert!((first.min[0] - (scene.plot_left + scene.axis.x(1_050))).abs() < 1.0e-3);
        assert!(first.min[1] >= scene.model[1]);
        // The second overlaps the first and is put in the lane below; the third is clear.
        assert!(scene.features[1].min[1] > first.min[1]);
        assert!((scene.features[2].min[1] - first.min[1]).abs() < 1.0e-3);
        let texts = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        for expected in [
            "repeats.bed",
            "genes.gtf",
            "LTR5_Hs",
            "NEIGHBOUR",
            "MER4",
            "Reading…",
        ] {
            assert!(texts.contains(&expected), "{expected} in {texts:?}");
        }
        let on = [first.min[0] + 1.0, first.min[1] + 5.0];
        assert_eq!(
            scene.target_at(on, Some(true)),
            Some(SceneTarget::Feature(first))
        );
    }

    #[test]
    fn a_flank_is_drawn_and_named_and_a_junction_inside_it_is_a_whole_arc() {
        let mut gene = gene();
        gene.shown = (0, 12_000);
        let mut counts = counts(vec![junction(500, 4_000, 800)]);
        counts.start = 0;
        counts.end = 12_000;
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene, &rows, [1_600.0, 400.0], OPTIONS, Palette::LIGHT);
        assert_eq!(scene.arcs.len(), 1);
        assert_eq!(scene.arcs[0].leaves, None);
        let pieces = scene.axis.pieces();
        assert_eq!((pieces[0].start, pieces[0].end), (0, 1_000));
        assert!(
            !pieces[0].exon && !pieces[0].squeezed,
            "a short flank is to scale"
        );
        assert_eq!(pieces.last().unwrap().end, 12_000);
        let texts = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            texts.contains(&"Upstream") && texts.contains(&"Downstream"),
            "{texts:?}"
        );
        assert!(
            texts.contains(&"chr1:1") && texts.contains(&"chr1:12,000"),
            "{texts:?}"
        );
    }

    #[test]
    fn a_shared_scale_makes_the_same_count_the_same_width_in_every_row() {
        let strong = counts(vec![junction(1_400, 4_000, 1_000)]);
        let weak = counts(vec![junction(1_400, 4_000, 250)]);
        let both = [
            Row {
                height: None,
                name: "a",
                color: SAMPLE_COLORS[0],
                data: RowData::Ready(&strong),
            },
            Row {
                height: None,
                name: "b",
                color: SAMPLE_COLORS[1],
                data: RowData::Ready(&weak),
            },
        ];
        let shared = build_scene(&gene(), &both, [1_200.0, 500.0], OPTIONS, Palette::LIGHT);
        assert!(shared.arcs[0].width > shared.arcs[1].width);
        let own = build_scene(
            &gene(),
            &both,
            [1_200.0, 500.0],
            SceneOptions {
                shared_scale: false,
                ..OPTIONS
            },
            Palette::LIGHT,
        );
        assert_eq!(own.arcs[0].width, own.arcs[1].width);
    }

    #[test]
    fn counts_of_junctions_that_share_an_apex_do_not_overlap() {
        // Two junctions into the same exon from nearby donors: their arcs peak together.
        let counts = counts(vec![
            junction(1_390, 4_000, 900),
            junction(1_400, 4_000, 40),
        ]);
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let chips = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect {
                    min,
                    size,
                    stroke: Some(_),
                    ..
                } => Some((*min, *size)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(chips.len(), 2);
        let (a, b) = (chips[0], chips[1]);
        let apart = a.0[0] + a.1[0] <= b.0[0]
            || b.0[0] + b.1[0] <= a.0[0]
            || a.0[1] + a.1[1] <= b.0[1]
            || b.0[1] + b.1[1] <= a.0[1];
        assert!(apart, "{a:?} overlaps {b:?}");
    }

    #[test]
    fn every_part_of_the_scene_says_what_it_is_under_the_pointer() {
        let counts = counts(vec![junction(1_400, 4_000, 500)]);
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let arc = scene.arcs[0];
        // On the arc, and on its count.
        let (chip_min, chip_size) = arc.chip.expect("the count has room");
        for point in [
            arc.point(0.2),
            [chip_min[0] + 1.0, chip_min[1] + chip_size[1] - 1.0],
        ] {
            assert!(matches!(
                scene.target_at(point, Some(true)),
                Some(SceneTarget::Junction(found)) if found.depth == 500
            ));
        }
        // Low in the row over the first exon: a place along the row.
        let low = [scene.plot_left + 20.0, scene.rows[0][1] - 20.0];
        assert!(matches!(
            scene.target_at(low, Some(true)),
            Some(SceneTarget::Depth { row: 0, piece, .. }) if piece.exon
        ));
        // On the gene model: the first exon forward, the last on the reverse strand.
        let model = [scene.plot_left + 20.0, scene.model[0] + 46.0];
        assert!(matches!(
            scene.target_at(model, Some(true)),
            Some(SceneTarget::Model {
                exon_number: Some((1, 3)),
                ..
            })
        ));
        assert!(matches!(
            scene.target_at(model, Some(false)),
            Some(SceneTarget::Model {
                exon_number: Some((3, 3)),
                ..
            })
        ));
        // In the gutter: nothing.
        assert_eq!(scene.target_at([40.0, 60.0], Some(true)), None);
    }

    #[test]
    fn the_pointer_finds_a_magnified_arc_anywhere_along_it() {
        // An arc eight thousand points across, as when zoomed far in.
        let arc = ArcTarget {
            row: 0,
            start: 100,
            end: 900,
            depth: 12,
            from: [0.0, 300.0],
            control: [4_000.0, -300.0],
            to: [8_000.0, 300.0],
            width: 3.0,
            chip: None,
            leaves: None,
        };
        // Every place on the curve is on it, between the pieces it is measured as too.
        for step in 0..=997 {
            let on = arc.point(step as f32 / 997.0);
            assert!(arc.distance(on) < 1.0, "{step}: {}", arc.distance(on));
        }
        // And a place well off it is not.
        assert!(arc.distance([4_000.0, 250.0]) > 100.0);
    }

    #[test]
    fn the_pointer_finds_the_arc_it_is_on() {
        let counts = counts(vec![junction(1_400, 4_000, 500)]);
        let rows = [Row {
            height: None,
            name: "sample",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let apex = scene.arcs[0].point(0.5);
        assert_eq!(scene.arc_at(apex).map(|arc| arc.depth), Some(500));
        assert!(scene.arc_at([apex[0], apex[1] + 80.0]).is_none());
        // A little off a thin arc still finds it.
        let near = scene.arcs[0].point(0.2);
        assert!(scene.arc_at([near[0], near[1] - 5.0]).is_some());
    }

    #[test]
    fn the_export_is_the_scene_and_escapes_what_it_writes() {
        let counts = counts(vec![junction(1_400, 4_000, 500)]);
        let rows = [Row {
            height: None,
            name: "a<b>&c",
            color: SAMPLE_COLORS[0],
            data: RowData::Ready(&counts),
        }];
        let scene = build_scene(&gene(), &rows, [1_200.0, 400.0], OPTIONS, Palette::LIGHT);
        let svg = scene.to_svg();
        assert!(svg.starts_with("<svg xmlns"));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("a&lt;b&gt;&amp;c"));
        assert_eq!(svg.matches("<path ").count(), scene.arcs.len());
        assert!(svg.contains(">500</text>"));
    }

    #[test]
    fn a_row_still_counting_or_failed_says_so_and_draws_no_arcs() {
        let rows = [
            Row {
                height: None,
                name: "waiting",
                color: SAMPLE_COLORS[0],
                data: RowData::Loading,
            },
            Row {
                height: None,
                name: "broken",
                color: SAMPLE_COLORS[1],
                data: RowData::Failed("no such file"),
            },
        ];
        let scene = build_scene(&gene(), &rows, [1_200.0, 500.0], OPTIONS, Palette::LIGHT);
        assert!(scene.arcs.is_empty());
        let texts = scene
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(texts.contains(&"Counting reads…"));
        assert!(texts.contains(&"no such file"));
    }
}
