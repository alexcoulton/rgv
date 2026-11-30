//! **Show supplementary alignments diagram** (FEATURE_PLAN step 3b): a split read drawn along
//! its own length, each part coloured by where it aligns, and the same parts in genome order.
//! Hover a part for its details; click it to go there, or right-click to open it in a new
//! panel.

use rgv_core::TrackId;

use crate::inspection::{
    model::SelectedSupplementaryChain,
    rna::{segment_read_coordinates, supplementary_chain_diagram},
};

/// Colours for the parts, distinguishable in light and dark themes and for common colour
/// blindness (Okabe-Ito).
const PART_COLOURS: [egui::Color32; 8] = [
    egui::Color32::from_rgb(0, 114, 178),
    egui::Color32::from_rgb(230, 159, 0),
    egui::Color32::from_rgb(0, 158, 115),
    egui::Color32::from_rgb(204, 121, 167),
    egui::Color32::from_rgb(86, 180, 233),
    egui::Color32::from_rgb(213, 94, 0),
    egui::Color32::from_rgb(240, 228, 66),
    egui::Color32::from_rgb(120, 120, 120),
];

/// The view of the diagram.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum DiagramView {
    #[default]
    ReadOrder,
    GenomeOrder,
}

/// One part of the read, described for the diagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiagramPart {
    pub(crate) segment: usize,
    pub(crate) contig: String,
    /// 0-based start and exclusive end on the reference.
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) reverse: bool,
    pub(crate) mapping_quality: Option<u8>,
    /// Bases of the read this part covers, 0-based and exclusive, in sequencing order.
    pub(crate) read_start: u64,
    pub(crate) read_end: u64,
    /// Clipped bases before and after the aligned part, as the CIGAR lists them.
    pub(crate) clipped_before: u64,
    pub(crate) clipped_after: u64,
}

impl DiagramPart {
    pub(crate) fn label(&self) -> String {
        format!(
            "{}:{}-{} {} · read bases {}-{}",
            self.contig,
            group(self.start + 1),
            group(self.end),
            if self.reverse { "(−)" } else { "(+)" },
            self.read_start + 1,
            self.read_end
        )
    }

    fn details(&self) -> String {
        format!(
            "{}\nMAPQ {}\nClipped: {} bases before, {} after",
            self.label(),
            self.mapping_quality
                .map_or_else(|| "unknown".to_owned(), |quality| quality.to_string()),
            self.clipped_before,
            self.clipped_after
        )
    }
}

/// The parts of `chain` (in chain order), their read length, the read order and the genome
/// order.
pub(crate) fn diagram_parts(
    chain: &SelectedSupplementaryChain,
) -> (Vec<DiagramPart>, u64, Vec<usize>, Vec<usize>) {
    let diagram = supplementary_chain_diagram(chain);
    let parts = chain
        .segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let (read_start, read_end, _) =
                segment_read_coordinates(&segment.cigar, segment.reverse);
            let clip = |op: &rgv_hts::CigarOp| {
                matches!(
                    op.kind,
                    rgv_hts::CigarOpKind::SoftClip | rgv_hts::CigarOpKind::HardClip
                )
                .then_some(u64::from(op.len))
            };
            DiagramPart {
                segment: index,
                contig: segment.reference_name.clone(),
                start: segment.start,
                end: segment.end,
                reverse: segment.reverse,
                mapping_quality: segment.mapping_quality,
                read_start,
                read_end,
                clipped_before: segment.cigar.first().and_then(clip).unwrap_or(0),
                clipped_after: if segment.cigar.len() > 1 {
                    segment.cigar.last().and_then(clip).unwrap_or(0)
                } else {
                    0
                },
            }
        })
        .collect();
    (
        parts,
        diagram.read_length,
        diagram.read_order,
        diagram.alignment_order,
    )
}

/// What the diagram asks the viewer to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiagramRequest {
    pub(crate) track: TrackId,
    pub(crate) chain: SelectedSupplementaryChain,
    pub(crate) segment: usize,
    pub(crate) new_panel: bool,
}

#[derive(Default)]
pub(crate) struct SupplementaryDiagramWindow {
    open: bool,
    view: DiagramView,
    shown: Option<(TrackId, SelectedSupplementaryChain)>,
}

impl SupplementaryDiagramWindow {
    pub(crate) fn open(&mut self, track: TrackId, chain: SelectedSupplementaryChain) {
        self.open = true;
        self.shown = Some((track, chain));
    }

    pub(crate) fn show(&mut self, context: &egui::Context) -> Option<DiagramRequest> {
        if !self.open {
            return None;
        }
        let (track, chain) = self.shown.clone()?;
        let name = String::from_utf8_lossy(&chain.read_name).into_owned();
        let mut open = self.open;
        let mut request = None;
        egui::Window::new("Supplementary alignments")
            .open(&mut open)
            .default_width(640.0)
            .resizable(true)
            .show(context, |ui| {
                ui.label(egui::RichText::new(&name).monospace());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.view, DiagramView::ReadOrder, "Read order");
                    ui.selectable_value(&mut self.view, DiagramView::GenomeOrder, "Genome order");
                });
                if chain.truncated || chain.malformed_entries > 0 || chain.invalid_tag_type {
                    ui.weak("The SA tag was incomplete or partly unreadable; some parts may be missing.");
                }
                let (parts, read_length, read_order, genome_order) = diagram_parts(&chain);
                let clicked = match self.view {
                    DiagramView::ReadOrder => read_order_view(ui, &parts, read_length, &read_order),
                    DiagramView::GenomeOrder => genome_order_view(ui, &parts, &genome_order),
                };
                if let Some((segment, new_panel)) = clicked {
                    request = Some(DiagramRequest {
                        track,
                        chain: chain.clone(),
                        segment,
                        new_panel,
                    });
                }
                ui.weak("Click a part to go there; right-click to open it in a new panel.");
            });
        self.open = open;
        request
    }
}

/// Returns the clicked part and whether it should open in a new panel.
fn part_response(response: &egui::Response, part: &DiagramPart) -> Option<(usize, bool)> {
    let response = response.clone().on_hover_text(part.details());
    if response.clicked() {
        return Some((part.segment, false));
    }
    if response.secondary_clicked() {
        return Some((part.segment, true));
    }
    None
}

fn colour(segment: usize) -> egui::Color32 {
    PART_COLOURS[segment % PART_COLOURS.len()]
}

fn read_order_view(
    ui: &mut egui::Ui,
    parts: &[DiagramPart],
    read_length: u64,
    order: &[usize],
) -> Option<(usize, bool)> {
    let mut clicked = None;
    let width = ui.available_width().max(200.0);
    let (bar, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::hover());
    let painter = ui.painter_at(bar);
    painter.rect_filled(bar, 2.0, ui.visuals().faint_bg_color);
    let x = |base: u64| bar.left() + bar.width() * base as f32 / read_length.max(1) as f32;
    for &index in order {
        let part = &parts[index];
        let rect = egui::Rect::from_min_max(
            egui::pos2(x(part.read_start), bar.top() + 3.0),
            egui::pos2(
                x(part.read_end).max(x(part.read_start) + 2.0),
                bar.bottom() - 3.0,
            ),
        );
        painter.rect_filled(rect, 2.0, colour(part.segment));
        let response = ui.interact(
            rect,
            ui.id().with(("supplementary-read-part", part.segment)),
            egui::Sense::click(),
        );
        clicked = clicked.or_else(|| part_response(&response, part));
    }
    ui.horizontal(|ui| {
        ui.weak("1");
        ui.add_space(ui.available_width() - 60.0);
        ui.weak(format!("{} bases", group(read_length)));
    });
    ui.separator();
    for (place, &index) in order.iter().enumerate() {
        let part = &parts[index];
        ui.horizontal(|ui| {
            swatch(ui, part.segment);
            let response = ui.add(
                egui::Label::new(format!(
                    "{}. {}  MAPQ {}",
                    place + 1,
                    part.label(),
                    part.mapping_quality
                        .map_or_else(|| "?".to_owned(), |quality| quality.to_string())
                ))
                .sense(egui::Sense::click()),
            );
            clicked = clicked.or_else(|| part_response(&response, part));
        });
    }
    clicked
}

fn genome_order_view(
    ui: &mut egui::Ui,
    parts: &[DiagramPart],
    order: &[usize],
) -> Option<(usize, bool)> {
    let mut clicked = None;
    let mut previous_contig = None::<&str>;
    for &index in order {
        let part = &parts[index];
        if previous_contig != Some(part.contig.as_str()) {
            ui.strong(&part.contig);
            previous_contig = Some(&part.contig);
        }
        ui.horizontal(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(64.0, 16.0), egui::Sense::click());
            arrow(ui.painter(), rect, part.reverse, colour(part.segment));
            clicked = clicked.or_else(|| part_response(&response, part));
            let label = ui.add(
                egui::Label::new(format!(
                    "{}-{}  read bases {}-{}",
                    group(part.start + 1),
                    group(part.end),
                    part.read_start + 1,
                    part.read_end
                ))
                .sense(egui::Sense::click()),
            );
            clicked = clicked.or_else(|| part_response(&label, part));
        });
    }
    clicked
}

fn swatch(ui: &mut egui::Ui, segment: usize) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, colour(segment));
}

/// A block arrow pointing in the part's direction on the reference.
fn arrow(painter: &egui::Painter, rect: egui::Rect, reverse: bool, fill: egui::Color32) {
    let middle = rect.center().y;
    let head = 8.0;
    let (tip, base) = if reverse {
        (rect.left(), rect.left() + head)
    } else {
        (rect.right(), rect.right() - head)
    };
    let body = if reverse {
        egui::Rect::from_min_max(
            egui::pos2(base, rect.top() + 4.0),
            egui::pos2(rect.right(), rect.bottom() - 4.0),
        )
    } else {
        egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + 4.0),
            egui::pos2(base, rect.bottom() - 4.0),
        )
    };
    painter.rect_filled(body, 0.0, fill);
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(base, rect.top()),
            egui::pos2(tip, middle),
            egui::pos2(base, rect.bottom()),
        ],
        fill,
        egui::Stroke::NONE,
    ));
}

fn group(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_hts::{CigarOp, CigarOpKind, SupplementarySegment};

    fn op(kind: CigarOpKind, len: u32) -> CigarOp {
        CigarOp { kind, len }
    }

    #[test]
    fn parts_report_read_bases_clipping_and_both_orders() {
        use CigarOpKind::{HardClip, Match, SoftClip};
        let chain = SelectedSupplementaryChain {
            read_name: b"r".to_vec(),
            segments: vec![
                SupplementarySegment {
                    reference_name: "chr9".to_owned(),
                    start: 5_000,
                    end: 5_100,
                    reverse: false,
                    cigar: vec![op(SoftClip, 100), op(Match, 100)],
                    mapping_quality: Some(60),
                    edit_distance: 0,
                },
                SupplementarySegment {
                    reference_name: "chr2".to_owned(),
                    start: 1_000,
                    end: 1_100,
                    reverse: false,
                    cigar: vec![op(Match, 100), op(HardClip, 100)],
                    mapping_quality: Some(20),
                    edit_distance: 1,
                },
            ],
            active_segment: 0,
            malformed_entries: 0,
            truncated: false,
            invalid_tag_type: false,
        };
        let (parts, read_length, read_order, genome_order) = diagram_parts(&chain);
        assert_eq!(read_length, 200);
        assert_eq!(read_order, [1, 0]);
        assert_eq!(genome_order, [1, 0]);
        assert_eq!((parts[0].read_start, parts[0].read_end), (100, 200));
        assert_eq!((parts[0].clipped_before, parts[0].clipped_after), (100, 0));
        assert_eq!((parts[1].clipped_before, parts[1].clipped_after), (0, 100));
        assert_eq!(parts[1].label(), "chr2:1,001-1,100 (+) · read bases 1-100");
    }
}
