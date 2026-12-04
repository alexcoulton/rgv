//! The whole-genome view from the desktop's side: the projection of the open genome, and what
//! a panel on the genome axis is looking at.

use rgv_core::{GenomeProjection, PanelId};

use crate::Viewer;

/// The chromosome view that shows what a view `start..end` of the genome axis is looking at:
/// the chromosome at the middle of the view, and the part of the view that lies on it.
pub(crate) fn chromosome_view_of(
    projection: &GenomeProjection,
    start: u64,
    end: u64,
) -> Option<(String, u64, u64)> {
    let (contig, _) = projection.locate(start + end.saturating_sub(start) / 2)?;
    let local_start = start.max(contig.offset) - contig.offset;
    let local_end = end.min(contig.end()).saturating_sub(contig.offset);
    (local_start < local_end).then(|| (contig.name.clone(), local_start, local_end))
}

impl Viewer {
    /// The main chromosomes of the open genome end to end; `None` when it has fewer than two.
    pub(crate) fn genome_projection(&self) -> Option<GenomeProjection> {
        GenomeProjection::of(
            &self.session.assembly.dictionary,
            &self.session.assembly.chromosome_order,
        )
    }

    /// Takes a panel on the genome axis into the chromosome at the middle of its view, at
    /// the place it is looking at.
    pub(crate) fn enter_chromosome_at_view(&mut self, panel_id: PanelId) {
        let Some(projection) = self.panel_genome_projection(panel_id) else {
            return;
        };
        let view = self.session.panels.panel(panel_id).viewport.interval();
        let Some((contig, start, end)) = chromosome_view_of(&projection, view.start(), view.end())
        else {
            return;
        };
        let locus = format!("{contig}:{}-{end}", start + 1);
        if let Err(error) = self.navigate_to_locus(panel_id, &locus) {
            self.report_error(error.to_string());
        }
    }

    /// The projection, when `panel_id` is on the genome axis.
    pub(crate) fn panel_genome_projection(&self, panel_id: PanelId) -> Option<GenomeProjection> {
        let panel = self.session.panels.get(panel_id)?;
        if !rgv_core::is_whole_genome_contig(&panel.contig_name)
            || self
                .session
                .assembly
                .dictionary
                .id_by_name(&panel.contig_name)
                .is_some()
        {
            return None;
        }
        self.genome_projection()
    }

    /// Draws each chromosome's boundary through the tracks of every panel on the genome axis.
    pub(crate) fn paint_genome_boundaries(&self, ui: &egui::Ui, genomic: egui::Rect) {
        for (index, panel) in self.session.panels.iter().enumerate() {
            let Some(projection) = self.panel_genome_projection(panel.id) else {
                continue;
            };
            let column = self.panel_column_rect_at(index);
            let painter = ui.painter().with_clip_rect(genomic.intersect(column));
            let color = ui.visuals().text_color().gamma_multiply(0.22);
            for mark in crate::ui::genome_axis::chromosome_marks(
                &projection,
                panel.viewport,
                column.width(),
            ) {
                if mark.starts_in_view {
                    painter.vline(
                        (column.left() + mark.left).round() + 0.5,
                        genomic.y_range(),
                        egui::Stroke::new(1.0, color),
                    );
                }
            }
        }
    }

    /// Draws, in each alignment track's coverage lane of every panel on the genome axis, how
    /// densely the file's index places alignments along each chromosome. It is an estimate
    /// from the index (which says where data lies in the file, not how deep it is), read
    /// when the file was opened: no alignment is decoded for it. A file without such an
    /// index overview (CRAM, SAM) draws nothing.
    pub(crate) fn paint_genome_alignment_density(&self, ui: &egui::Ui, genomic: egui::Rect) {
        for (index, panel) in self.session.panels.iter().enumerate() {
            let Some(projection) = self.panel_genome_projection(panel.id) else {
                continue;
            };
            let column = self.panel_column_rect_at(index);
            let clip = genomic.intersect(column);
            for item in &panel.pane_layout.annotation.items {
                let crate::ui::TrackFrameKey::Alignment(track_id) = item.frame.key else {
                    continue;
                };
                let Some(lane) = item.frame.subtracks.iter().find(|subtrack| {
                    subtrack.alignment_subtrack == Some(crate::ui::AlignmentSubtrack::Coverage)
                        && !subtrack.collapsed
                }) else {
                    continue;
                };
                let Some(track) = self
                    .session
                    .alignment_tracks
                    .iter()
                    .find(|track| track.config.id == track_id)
                else {
                    continue;
                };
                let (Some(overview), Some(dictionary)) =
                    (track.index_overview.as_ref(), track.dictionary.as_ref())
                else {
                    continue;
                };
                // The lane on screen: its place in the pane's content, moved by the scroll.
                let offset = item.row_rect.top() - item.frame.top;
                let lane_rect = egui::Rect::from_min_max(
                    egui::pos2(column.left(), lane.top + offset + 14.0),
                    egui::pos2(column.right(), lane.bottom + offset - 2.0),
                )
                // The row's clip is taken for its height only: across, it spans the gutter and
                // the first panel's width, which cut the estimate short of the panel's right
                // edge by the gutter's width (the last chromosomes drew nothing).
                .intersect(egui::Rect::from_x_y_ranges(
                    column.x_range(),
                    item.clip_rect.y_range(),
                ));
                if lane_rect.height() < 4.0 {
                    continue;
                }
                let bins_of = |name: &str| {
                    rgv_core::contig_spellings(name)
                        .into_iter()
                        .find_map(|spelling| dictionary.id_by_name(&spelling))
                        .and_then(|id| overview.contig_bins(id))
                        .filter(|bins| !bins.is_empty())
                };
                let maximum = projection
                    .contigs()
                    .iter()
                    .filter_map(|contig| bins_of(&contig.name))
                    .flat_map(|bins| bins.iter().copied())
                    .max()
                    .unwrap_or(0);
                if maximum == 0 {
                    continue;
                }
                let painter = ui.painter().with_clip_rect(clip.intersect(lane_rect));
                let color = ui.visuals().text_color().gamma_multiply(0.5);
                let view = panel.viewport.interval();
                for contig in projection.contigs() {
                    if contig.offset >= view.end() || contig.end() <= view.start() {
                        continue;
                    }
                    let Some(bins) = bins_of(&contig.name) else {
                        continue;
                    };
                    let width = contig.length as f64 / bins.len() as f64;
                    for (bin, &density) in bins.iter().enumerate() {
                        if density == 0 {
                            continue;
                        }
                        let start = contig.offset as f64 + bin as f64 * width;
                        let end = start + width;
                        if end <= view.start() as f64 || start >= view.end() as f64 {
                            continue;
                        }
                        let x_of = |position: f64| {
                            column.left()
                                + ((position - panel.viewport.interval().start() as f64)
                                    / panel.viewport.bases_per_pixel())
                                    as f32
                        };
                        // The square root keeps sparse chromosomes visible beside dense ones.
                        let height = lane_rect.height()
                            * ((density as f64 / maximum as f64).sqrt() as f32).max(0.04);
                        painter.rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(x_of(start), lane_rect.bottom() - height),
                                egui::pos2(x_of(end).max(x_of(start) + 1.0), lane_rect.bottom()),
                            ),
                            0.0,
                            color,
                        );
                    }
                }
                ui.painter().with_clip_rect(clip).text(
                    egui::pos2(column.left() + 6.0, lane.top + offset + 2.0),
                    egui::Align2::LEFT_TOP,
                    "Where the index places alignments (an estimate, not depth)",
                    egui::FontId::proportional(10.0),
                    ui.visuals().weak_text_color(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_core::ReferenceDictionary;

    #[test]
    fn a_view_of_the_axis_goes_into_the_chromosome_at_its_middle() {
        let dictionary = ReferenceDictionary::from_contigs(
            [("chr1", 300_u64), ("chr2", 200), ("chrX", 100)]
                .map(|(name, length)| (name.to_owned(), length)),
        );
        let projection = GenomeProjection::of(&dictionary, &[]).unwrap();
        // A view inside chr2 is the same place on chr2.
        assert_eq!(
            chromosome_view_of(&projection, 350, 400),
            Some(("chr2".to_owned(), 50, 100))
        );
        // A view across the chr1/chr2 boundary with its middle on chr2 is cut to chr2.
        assert_eq!(
            chromosome_view_of(&projection, 280, 400),
            Some(("chr2".to_owned(), 0, 100))
        );
        // The whole genome goes into the whole of the chromosome at its middle: base 300 is
        // the first of chr2.
        assert_eq!(
            chromosome_view_of(&projection, 0, 600),
            Some(("chr2".to_owned(), 0, 200))
        );
    }
}
