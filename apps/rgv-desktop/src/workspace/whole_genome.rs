//! The whole-genome view from the desktop's side: the projection of the open genome, and what
//! a panel on the genome axis is looking at.

use rgv_core::{GenomeProjection, PanelId};

use crate::Viewer;

impl Viewer {
    /// The main chromosomes of the open genome end to end; `None` when it has fewer than two.
    pub(crate) fn genome_projection(&self) -> Option<GenomeProjection> {
        GenomeProjection::of(
            &self.session.assembly.dictionary,
            &self.session.assembly.chromosome_order,
        )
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
}
