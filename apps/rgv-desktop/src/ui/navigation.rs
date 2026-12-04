use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use rgv_core::{CytobandStain, GenomeAssembly, Viewport};
use rgv_layout::{
    ContigAxis, CoordinateRulerOptions, IdeogramCentromere, IdeogramLayout, IdeogramSegment,
    format_genomic_position, layout_coordinate_ruler, layout_ideogram,
};

use super::{
    CytobandAvailability, RULER_BASELINE_BOTTOM_INSET, RULER_LABEL_BASELINE_GAP,
    WorkspacePanelLayout,
};

pub const GENOME_OVERVIEW_BINS: usize = 256;

/// Where the pointer stands on a ruler, and the frame it was seen there.
#[derive(Clone, Copy)]
struct RulerHover {
    x: f32,
    frame: u64,
}

fn ruler_hover_id() -> egui::Id {
    egui::Id::new("ruler-hover-through-lanes")
}

fn note_ruler_hover(ctx: &egui::Context, x: f32) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(ruler_hover_id(), RulerHover { x, frame }));
}

/// Where the pointer stands on a ruler now, in points across; `None` once it has left.
pub(crate) fn ruler_hover_x(ctx: &egui::Context) -> Option<f32> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|data| data.get_temp::<RulerHover>(ruler_hover_id()))
        .filter(|hover| frame.saturating_sub(hover.frame) <= 1)
        .map(|hover| hover.x)
}

fn ruler_tick_label_rect(ruler: Rect, x: f32, size: egui::Vec2) -> Rect {
    let baseline_y = ruler.bottom() - RULER_BASELINE_BOTTOM_INSET;
    Rect::from_min_size(
        pos2(x + 3.0, baseline_y - RULER_LABEL_BASELINE_GAP - size.y),
        size,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenomeOverviewData {
    /// Exact depth loaded from alignment records.
    pub bins: Vec<f32>,
    /// Bins for which record-derived depth is authoritative, including zero.
    pub observed: Vec<bool>,
    /// Coarse occupancy inferred from BAM/CRAM index chunks. Index bins locate
    /// candidate file chunks, not the exact span of the records in them.
    pub estimated_bins: Vec<f32>,
}

impl Default for GenomeOverviewData {
    fn default() -> Self {
        Self {
            bins: vec![0.0; GENOME_OVERVIEW_BINS],
            observed: vec![false; GENOME_OVERVIEW_BINS],
            estimated_bins: vec![0.0; GENOME_OVERVIEW_BINS],
        }
    }
}

impl GenomeOverviewData {
    /// Adds a stable whole-contig occupancy estimate. Each source is
    /// logarithmically normalized before merging so file compression and track
    /// size do not allow one alignment track to erase the shape of another.
    pub fn add_index_density(&mut self, densities: &[u64]) {
        if densities.is_empty() || self.bins.is_empty() {
            return;
        }
        let maximum = densities.iter().copied().max().unwrap_or_default().max(1) as f32;
        let denominator = maximum.ln_1p();
        for target in 0..self.bins.len() {
            let source_start = target * densities.len() / self.bins.len();
            let source_end = ((target + 1) * densities.len())
                .div_ceil(self.bins.len())
                .min(densities.len());
            let density = densities[source_start..source_end]
                .iter()
                .copied()
                .max()
                .unwrap_or_default() as f32;
            self.estimated_bins[target] =
                self.estimated_bins[target].max(density.ln_1p() / denominator);
        }
    }

    pub fn merge_max(&mut self, other: &Self) {
        for ((density, observed), (other_density, other_observed)) in self
            .bins
            .iter_mut()
            .zip(&mut self.observed)
            .zip(other.bins.iter().zip(&other.observed))
        {
            *density = density.max(*other_density);
            *observed |= *other_observed;
        }
        for (estimate, other_estimate) in self.estimated_bins.iter_mut().zip(&other.estimated_bins)
        {
            *estimate = estimate.max(*other_estimate);
        }
    }

    pub fn add_depths(
        &mut self,
        contig_length: u64,
        interval: rgv_core::GenomicInterval,
        depths: impl ExactSizeIterator<Item = u32>,
    ) {
        if contig_length == 0 || interval.is_empty() || depths.len() == 0 {
            return;
        }
        let observed_start = overview_bin(interval.start(), contig_length, self.bins.len());
        let observed_end = overview_bin(
            interval.end().saturating_sub(1),
            contig_length,
            self.bins.len(),
        );
        for observed in &mut self.observed[observed_start..=observed_end] {
            *observed = true;
        }
        let depth_count = depths.len();
        for (index, depth) in depths.enumerate() {
            let numerator = (index as u128 * 2 + 1) * u128::from(interval.len());
            let denominator = depth_count as u128 * 2;
            let position = interval
                .start()
                .saturating_add(u64::try_from(numerator / denominator).unwrap_or(u64::MAX));
            let bin = overview_bin(position, contig_length, self.bins.len());
            self.bins[bin] = self.bins[bin].max(depth as f32);
        }
    }

    pub fn normalize_logarithmically(&mut self) {
        let maximum = self.bins.iter().copied().fold(0.0_f32, f32::max).ln_1p();
        if maximum <= f32::EPSILON {
            return;
        }
        for bin in &mut self.bins {
            *bin = bin.ln_1p() / maximum;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct OverviewInteraction {
    pub activate_requested: bool,
    pub clicked_position: Option<u64>,
    pub pointer_position: Option<u64>,
    pub pointer_x: Option<f64>,
    pub pointer_y: Option<f64>,
    pub press_position: Option<u64>,
    pub press_x: Option<f64>,
    pub press_y: Option<f64>,
    pub press_handle_fraction: Option<f64>,
    pub pointer_down: bool,
    pub drag_started: bool,
    pub dragging: bool,
    pub drag_stopped: bool,
    pub show_all: bool,
    pub keyboard_pan_fraction: Option<f64>,
    pub keyboard_zoom_factor: Option<f64>,
    /// A chromosome's name on the whole-genome axis was clicked: its place in the projection.
    pub chromosome_requested: Option<usize>,
    /// The ruler was dragged this frame: how far to pan, in points (positive moves the view
    /// right along the genome).
    pub ruler_pan_points: Option<f64>,
    /// The ruler was dragged up or down this frame: the factor to scale the span by (below one
    /// zooms in) and the point across the panel, in points, that stays where it is.
    pub ruler_zoom: Option<(f64, f64)>,
}

fn elided_text(painter: &egui::Painter, value: &str, font: &FontId, maximum_width: f32) -> String {
    if painter
        .layout_no_wrap(
            value.to_owned(),
            font.clone(),
            crate::theme::adapt(Color32::WHITE),
        )
        .size()
        .x
        <= maximum_width
    {
        return value.to_owned();
    }
    let mut characters = value.chars().collect::<Vec<_>>();
    while !characters.is_empty() {
        characters.pop();
        let candidate = format!("{}…", characters.iter().collect::<String>());
        if painter
            .layout_no_wrap(
                candidate.clone(),
                font.clone(),
                crate::theme::adapt(Color32::WHITE),
            )
            .size()
            .x
            <= maximum_width
        {
            return candidate;
        }
    }
    String::new()
}

#[derive(Clone, Debug)]
struct MetadataTextLayout {
    name: String,
    name_rect: Rect,
    length: Option<String>,
    length_rect: Option<Rect>,
}

fn layout_metadata_text(
    painter: &egui::Painter,
    row: Rect,
    contig_name: &str,
    contig_length: u64,
    font: &FontId,
) -> MetadataTextLayout {
    let left = row.left() + 8.0_f32.min(row.width() * 0.5);
    let right = row.right() - 8.0_f32.min(row.width() * 0.5);
    let length_label = format!("{} bp", format_genomic_position(contig_length));
    let length_size = painter
        .layout_no_wrap(
            length_label.clone(),
            font.clone(),
            crate::theme::adapt(Color32::from_gray(90)),
        )
        .size();
    let complete_name_width = painter
        .layout_no_wrap(
            contig_name.to_owned(),
            font.clone(),
            crate::theme::adapt(Color32::from_gray(55)),
        )
        .size()
        .x;
    let available_width = (right - left).max(0.0);
    // The contig identity is the primary label. Suppress the total length
    // before forcing the name through elision merely to retain a lower-priority
    // value.
    let show_length = complete_name_width + length_size.x + 12.0 <= available_width;
    let name_available = if show_length {
        available_width - length_size.x - 12.0
    } else {
        available_width
    }
    .max(0.0);
    let name = elided_text(painter, contig_name, font, name_available);
    let name_size = painter
        .layout_no_wrap(
            name.clone(),
            font.clone(),
            crate::theme::adapt(Color32::from_gray(55)),
        )
        .size();
    let name_rect = Rect::from_min_size(pos2(left, row.center().y - name_size.y * 0.5), name_size);
    let (length, length_rect) = if show_length {
        (
            Some(length_label),
            Some(Rect::from_min_size(
                pos2(right - length_size.x, row.center().y - length_size.y * 0.5),
                length_size,
            )),
        )
    } else {
        (None, None)
    };
    MetadataTextLayout {
        name,
        name_rect,
        length,
        length_rect,
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[cfg(test)]
pub fn paint_genome_context(
    ui: &mut Ui,
    assembly: &GenomeAssembly,
    contig_name: &str,
    contig_length: u64,
    viewport: Viewport,
    overview_data: &GenomeOverviewData,
    id_salt: u64,
    layout: &WorkspacePanelLayout,
) -> OverviewInteraction {
    paint_named_genome_context(
        ui,
        assembly,
        contig_name,
        contig_length,
        viewport,
        overview_data,
        id_salt,
        layout,
        None,
        None,
    )
}

/// The longest panel name drawn in a panel's header; a longer one is cut short there.
pub const MAXIMUM_DRAWN_PANEL_NAME_CHARACTERS: usize = 24;

/// What a panel's header calls it: the name the user gave it, cut to what the header has room
/// for, or `Panel N`.
pub fn panel_header_label(id: u64, name: Option<&str>) -> String {
    match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) if name.chars().count() > MAXIMUM_DRAWN_PANEL_NAME_CHARACTERS => format!(
            "{}…",
            name.chars()
                .take(MAXIMUM_DRAWN_PANEL_NAME_CHARACTERS - 1)
                .collect::<String>()
        ),
        Some(name) => name.to_owned(),
        None => format!("Panel {id}"),
    }
}

/// [`paint_genome_context`] for a panel the user may have named.
#[allow(clippy::too_many_arguments)]
pub fn paint_named_genome_context(
    ui: &mut Ui,
    assembly: &GenomeAssembly,
    contig_name: &str,
    contig_length: u64,
    viewport: Viewport,
    overview_data: &GenomeOverviewData,
    id_salt: u64,
    layout: &WorkspacePanelLayout,
    panel_name: Option<&str>,
    genome: Option<&rgv_core::GenomeProjection>,
) -> OverviewInteraction {
    let rect = layout.header_genomic;
    let rows = layout.context_rows;
    let contig = viewport.interval().contig();
    let has_cytobands = assembly.cytobands_for(contig).next().is_some();
    debug_assert_eq!(
        has_cytobands,
        layout.cytobands == CytobandAvailability::Present
    );
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, crate::theme::adapt(Color32::from_gray(250)));
    let metadata_font = FontId::proportional(11.0);
    let panel_label = panel_header_label(id_salt, panel_name);
    let panel_font = FontId::proportional(10.0);
    let panel_size = painter
        .layout_no_wrap(
            panel_label.clone(),
            panel_font.clone(),
            crate::theme::adapt(Color32::WHITE),
        )
        .size();
    let panel_label_rect = Rect::from_min_size(
        pos2(
            rows.metadata.left(),
            rows.metadata.center().y - panel_size.y * 0.5,
        ),
        panel_size,
    );
    painter.text(
        panel_label_rect.left_center(),
        Align2::LEFT_CENTER,
        &panel_label,
        panel_font,
        crate::theme::adapt(Color32::from_rgb(45, 92, 175)),
    );
    let metadata_text_row = Rect::from_min_max(
        pos2(
            (panel_label_rect.right() + 9.0).min(rows.metadata.right()),
            rows.metadata.top(),
        ),
        rows.metadata.max,
    );
    let length_label = format!("{} bp", format_genomic_position(contig_length));
    let metadata = layout_metadata_text(
        &painter,
        metadata_text_row,
        contig_name,
        contig_length,
        &metadata_font,
    );
    if !metadata.name.is_empty() {
        painter.text(
            metadata.name_rect.left_center(),
            Align2::LEFT_CENTER,
            &metadata.name,
            metadata_font.clone(),
            crate::theme::adapt(Color32::from_gray(55)),
        );
    }
    if let (Some(length), Some(rect)) = (&metadata.length, metadata.length_rect) {
        painter.text(
            rect.right_center(),
            Align2::RIGHT_CENTER,
            length,
            metadata_font.clone(),
            crate::theme::adapt(Color32::from_gray(90)),
        );
    }
    let metadata_id = egui::Id::new(("genome-context-metadata", id_salt));
    let metadata_accessibility_label =
        format!("{panel_label}; Contig {contig_name}; total length {length_label}");
    let metadata_response = ui.interact(rows.metadata, metadata_id, egui::Sense::click());
    metadata_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            &metadata_accessibility_label,
        )
    });
    ui.ctx().accesskit_node_builder(metadata_id, |node| {
        node.set_role(egui::accesskit::Role::Button);
        node.set_label(metadata_accessibility_label.clone());
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rows.metadata.left()),
            y0: f64::from(rows.metadata.top()),
            x1: f64::from(rows.metadata.right()),
            y1: f64::from(rows.metadata.bottom()),
        });
    });
    let activate_requested = metadata_response.clicked();
    metadata_response.on_hover_text(format!(
        "Activate {panel_label} · {contig_name} · {length_label}"
    ));

    let overview_rect = rows.overview;
    let contig_axis = ContigAxis::new(contig_length, overview_rect.left(), overview_rect.width());
    if let Some(cytoband_rect) = rows.cytoband {
        debug_assert!((cytoband_rect.left() - contig_axis.left()).abs() < f32::EPSILON);
        debug_assert!((cytoband_rect.right() - contig_axis.right()).abs() < f32::EPSILON);
    }
    let ideogram = layout_ideogram(assembly, contig, viewport.interval(), contig_axis);
    debug_assert_eq!(ideogram.has_cytobands, has_cytobands);
    let overview_response = ui
        .interact(
            overview_rect,
            egui::Id::new(("genome-context-overview", id_salt)),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::AllScroll)
        .on_hover_text(
            "Read overview: blue is exact loaded coverage; grey ticks are coarse index estimates · drag left/right to pan · drag down/up to zoom in/out · double-click to show all",
        );
    let visible_interval = viewport.interval();
    overview_response.widget_info(|| {
        egui::WidgetInfo::slider(
            true,
            visible_interval.start() as f64,
            format!(
                "Coverage overview for {contig_name}; visible bases {} through {}. Arrow left and right pan, arrow down and up zoom in and out, Home shows the full contig",
                visible_interval.start().saturating_add(1),
                visible_interval.end()
            ),
        )
    });
    let mut keyboard_pan_fraction = None;
    let mut keyboard_zoom_factor = None;
    let mut keyboard_show_all = false;
    let mut ideogram_clicked_position = None;
    if overview_response.has_focus() {
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                keyboard_pan_fraction = Some(-0.1);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                keyboard_pan_fraction = Some(0.1);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                keyboard_zoom_factor = Some(0.8);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                keyboard_zoom_factor = Some(1.25);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                keyboard_show_all = true;
            }
        });
    }
    if layout.cytobands == CytobandAvailability::Present
        && let Some(ideogram_rect) = rows.cytoband
    {
        let ideogram_response = ui
            .interact(
                ideogram_rect,
                egui::Id::new(("genome-context-ideogram", id_salt)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        // A click on the ideogram centres the view there, like a click on the overview below.
        ideogram_clicked_position = ideogram_click_position(
            ideogram_response.clicked(),
            ideogram_response
                .interact_pointer_pos()
                .map(|pointer| pointer.x),
            |x| contig_axis.position_at_x(x),
        );
        let hovered_segment = ideogram_response
            .hover_pos()
            .map(|pointer| contig_axis.position_at_x(pointer.x))
            .and_then(|position| ideogram_segment_at_position(&ideogram, position));
        let centromere_summary = ideogram.centromere.map_or_else(
            || "centromere unavailable".to_owned(),
            |centromere| {
                format!(
                    "centromere bases {} through {}",
                    format_genomic_position(centromere.start.saturating_add(1)),
                    format_genomic_position(centromere.end)
                )
            },
        );
        ideogram_response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Image,
                true,
                format!("Chromosome ideogram for {contig_name}; {centromere_summary}"),
            )
        });
        if let Some(segment) = hovered_segment {
            ideogram_response.clone().on_hover_ui(|ui| {
                ui.label(egui::RichText::new(cytoband_hover_text(contig_name, segment)).strong());
            });
        } else {
            ideogram_response.on_hover_text(format!(
                "Chromosome ideogram for {contig_name} · {centromere_summary}"
            ));
        }

        let end_rounding = (ideogram_rect.height() * 0.5).round().clamp(0.0, 255.0) as u8;
        let last_segment = ideogram.segments.len().saturating_sub(1);
        for (index, segment) in ideogram.segments.iter().enumerate() {
            let segment_rect = Rect::from_min_size(
                pos2(segment.x, ideogram_rect.top()),
                vec2(segment.width, ideogram_rect.height()),
            );
            let rounding = CornerRadius {
                nw: if index == 0 { end_rounding } else { 0 },
                sw: if index == 0 { end_rounding } else { 0 },
                ne: if index == last_segment {
                    end_rounding
                } else {
                    0
                },
                se: if index == last_segment {
                    end_rounding
                } else {
                    0
                },
            };
            painter.rect_filled(segment_rect, rounding, stain_color(segment.stain));
            painter.rect_stroke(
                segment_rect,
                rounding,
                Stroke::new(0.75, crate::theme::adapt(Color32::from_gray(95))),
                StrokeKind::Inside,
            );
        }
        if let Some(centromere) = ideogram.centromere {
            paint_centromere_waist(&painter, ideogram_rect, centromere);
        }
        for segment in &ideogram.segments {
            let segment_rect = Rect::from_min_size(
                pos2(segment.x, ideogram_rect.top()),
                vec2(segment.width, ideogram_rect.height()),
            );
            if segment.width >= 38.0 && !segment.name.is_empty() {
                painter.text(
                    segment_rect.center(),
                    Align2::CENTER_CENTER,
                    &segment.name,
                    FontId::proportional(9.0),
                    crate::theme::adapt(Color32::from_gray(35)),
                );
            }
        }
        if let Some(segment) = hovered_segment {
            let segment_rect = Rect::from_min_size(
                pos2(segment.x, ideogram_rect.top()),
                vec2(segment.width, ideogram_rect.height()),
            );
            painter.rect_stroke(
                segment_rect,
                1.0,
                Stroke::new(2.0, crate::theme::adapt(Color32::from_rgb(45, 92, 175))),
                StrokeKind::Outside,
            );
        }
    } else if layout.cytobands == CytobandAvailability::Loading
        && let Some(cytoband_rect) = rows.cytoband
    {
        painter.text(
            cytoband_rect.left_center(),
            Align2::LEFT_CENTER,
            "Loading cytobands…",
            FontId::proportional(9.0),
            crate::theme::adapt(Color32::from_gray(105)),
        );
    }
    painter.rect_filled(
        overview_rect,
        1.0,
        crate::theme::adapt(Color32::from_gray(238)),
    );
    painter.rect_stroke(
        overview_rect,
        1.0,
        Stroke::new(0.75, crate::theme::adapt(Color32::from_gray(130))),
        StrokeKind::Inside,
    );
    paint_genome_overview_data(&painter, overview_rect, contig_axis, overview_data);
    let visible = Rect::from_min_size(
        pos2(ideogram.visible_x, overview_rect.top() - 1.0),
        vec2(ideogram.visible_width, overview_rect.height() + 2.0),
    );
    painter.rect_stroke(
        visible,
        1.0,
        Stroke::new(2.0, crate::theme::adapt(Color32::from_rgb(45, 92, 175))),
        StrokeKind::Outside,
    );
    if overview_response.has_focus() {
        painter.rect_stroke(
            overview_rect.expand(3.0),
            2.0,
            Stroke::new(2.0, crate::theme::adapt(Color32::BLACK)),
            StrokeKind::Outside,
        );
    }

    let ruler_viewport = viewport
        .resized(rows.ruler.width().max(1.0) as f64)
        .unwrap_or(viewport);
    let largest_tick_label = format_genomic_position(viewport.interval().end().max(contig_length));
    let ruler_font = FontId::proportional(10.0);
    let tick_label_width = painter
        .layout_no_wrap(
            largest_tick_label,
            ruler_font.clone(),
            crate::theme::adapt(Color32::from_gray(55)),
        )
        .size()
        .x;
    let ruler = layout_coordinate_ruler(
        ruler_viewport,
        CoordinateRulerOptions {
            minimum_major_spacing: f64::from((tick_label_width + 12.0).max(48.0)),
            ..CoordinateRulerOptions::default()
        },
    );
    let ruler_left = rows.ruler.left();
    let baseline_y = rows.ruler.bottom() - RULER_BASELINE_BOTTOM_INSET;
    painter.line_segment(
        [
            pos2(ruler_left, baseline_y),
            pos2(rows.ruler.right(), baseline_y),
        ],
        Stroke::new(1.0, crate::theme::adapt(Color32::from_gray(200))),
    );
    painter.text(
        rows.span.center(),
        Align2::CENTER_CENTER,
        &ruler.span_label,
        FontId::proportional(11.0),
        crate::theme::adapt(Color32::from_gray(45)),
    );
    let mut chromosome_requested = None;
    if let Some(projection) = genome {
        // The genome axis is read by chromosome: a boundary where each begins and its name
        // across its extent, which is clicked to go into it.
        for mark in
            super::genome_axis::chromosome_marks(projection, ruler_viewport, rows.ruler.width())
        {
            let (left, right) = (ruler_left + mark.left, ruler_left + mark.right);
            if mark.starts_in_view {
                painter.line_segment(
                    [pos2(left, baseline_y), pos2(left, rows.ruler.top() + 2.0)],
                    Stroke::new(1.0, crate::theme::adapt(Color32::from_gray(160))),
                );
            }
            let color = crate::theme::adapt(Color32::from_gray(40));
            let fits = |text: &str| {
                let galley = painter.layout_no_wrap(text.to_owned(), ruler_font.clone(), color);
                (galley.size().x + 6.0 <= right - left).then_some(galley)
            };
            let Some(galley) = fits(&mark.name)
                .or_else(|| fits(super::genome_axis::short_chromosome_name(&mark.name)))
            else {
                continue;
            };
            // A chromosome with room for it also carries its own coordinates; its name then
            // stands at its left, clear of them.
            let roomy = right - left >= 320.0;
            let label_y = baseline_y - RULER_LABEL_BASELINE_GAP - galley.size().y * 0.5;
            let label_rect = Rect::from_center_size(
                pos2(
                    if roomy {
                        left + 6.0 + galley.size().x * 0.5
                    } else {
                        (left + right) * 0.5
                    },
                    label_y,
                ),
                galley.size(),
            );
            if roomy
                && let Some(contig) = projection.contigs().get(mark.index)
                && let Ok(within) = rgv_core::GenomicInterval::new(
                    rgv_core::ContigId::new(0),
                    ruler_viewport
                        .interval()
                        .start()
                        .saturating_sub(contig.offset),
                    ruler_viewport.interval().end().min(contig.end()) - contig.offset,
                )
                && let Ok(chromosome_view) = Viewport::new(within, f64::from(right - left))
            {
                let ticks = layout_coordinate_ruler(
                    chromosome_view,
                    CoordinateRulerOptions {
                        minimum_major_spacing: f64::from((tick_label_width + 12.0).max(64.0)),
                        ..CoordinateRulerOptions::default()
                    },
                )
                .ticks;
                let mut previous_right = label_rect.right() + 8.0;
                for tick in ticks {
                    let x = left + tick.x;
                    let height = if tick.major { 8.0 } else { 4.0 };
                    painter.line_segment(
                        [pos2(x, baseline_y), pos2(x, baseline_y - height)],
                        Stroke::new(1.0, crate::theme::adapt(Color32::from_gray(160))),
                    );
                    if let Some(text) = tick.label {
                        let tick_galley = painter.layout_no_wrap(
                            text,
                            ruler_font.clone(),
                            crate::theme::adapt(Color32::from_gray(55)),
                        );
                        let tick_rect = ruler_tick_label_rect(rows.ruler, x, tick_galley.size());
                        if tick_rect.left() >= previous_right && tick_rect.right() <= right - 4.0 {
                            painter.galley(
                                tick_rect.min,
                                tick_galley,
                                crate::theme::adapt(Color32::from_gray(55)),
                            );
                            previous_right = tick_rect.right() + 6.0;
                        }
                    }
                }
            }
            let response = ui
                .interact(
                    label_rect.expand2(vec2(3.0, 2.0)),
                    egui::Id::new(("genome-axis-chromosome", id_salt, mark.index)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Go to {}", mark.name));
            if response.clicked() {
                chromosome_requested = Some(mark.index);
            }
            painter.galley(label_rect.min, galley, color);
        }
        // The same boundaries along the overview, so the zoom box is read against them.
        let total = projection.total_length().max(1) as f32;
        for contig in projection.contigs().iter().skip(1) {
            let x = overview_rect.left() + overview_rect.width() * (contig.offset as f32 / total);
            painter.line_segment(
                [
                    pos2(x, overview_rect.top()),
                    pos2(x, overview_rect.bottom()),
                ],
                Stroke::new(1.0, crate::theme::adapt(Color32::from_gray(120))),
            );
        }
    }
    let mut previous_label_right = f32::NEG_INFINITY;
    for tick in ruler.ticks.into_iter().filter(|_| genome.is_none()) {
        let x = ruler_left + tick.x;
        let height = if tick.major { 8.0 } else { 4.0 };
        painter.line_segment(
            [pos2(x, baseline_y), pos2(x, baseline_y - height)],
            Stroke::new(1.0, crate::theme::adapt(Color32::from_gray(160))),
        );
        if let Some(label) = tick.label {
            let galley = painter.layout_no_wrap(
                label,
                ruler_font.clone(),
                crate::theme::adapt(Color32::from_gray(55)),
            );
            let label_rect = ruler_tick_label_rect(rows.ruler, x, galley.size());
            if label_rect.left() >= previous_label_right + 6.0
                && label_rect.right() <= rows.ruler.right()
                && rows.ruler.contains_rect(label_rect)
            {
                painter.galley(
                    label_rect.min,
                    galley,
                    crate::theme::adapt(Color32::from_gray(55)),
                );
                previous_label_right = label_rect.right();
            }
        }
    }

    // The base under the pointer: a line on the ruler and the position beside it, which
    // come and go with the pointer.
    let mut ruler_clicked_position = None;
    let mut ruler_pan_points = None;
    let mut ruler_zoom = None;
    {
        let zone = Rect::from_min_max(
            pos2(ruler_left, rows.ruler.top()),
            pos2(rows.ruler.right(), rows.ruler.bottom()),
        );
        let hovered_x = ui
            .ctx()
            .input(|input| input.pointer.hover_pos())
            .filter(|pointer| zone.contains(*pointer))
            .map(|pointer| pointer.x);
        // A click on the ruler centres the view on that base, and a drag pans it: the ruler
        // is taken hold of and the genome moves with the pointer. On the genome axis the
        // ruler's names are what is clicked, to go into a chromosome.
        if genome.is_none() {
            let response = ui
                .interact(
                    zone,
                    egui::Id::new(("ruler-centre", id_salt)),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab);
            // A drag goes one way for as long as it lasts: across pans, up or down zooms about
            // the base that was taken hold of. Which is settled by the way it first moves, so a
            // pan does not zoom by a wobble, and a zoom does not slide.
            let axis_id = egui::Id::new(("ruler-drag-axis", id_salt));
            if response.drag_started() || response.drag_stopped() {
                ui.ctx()
                    .data_mut(|data| data.remove::<RulerDragAxis>(axis_id));
            }
            if response.dragged() {
                let axis = ui
                    .ctx()
                    .data(|data| data.get_temp::<RulerDragAxis>(axis_id))
                    .or_else(|| {
                        let axis = ruler_drag_axis(response.total_drag_delta()?)?;
                        ui.ctx().data_mut(|data| data.insert_temp(axis_id, axis));
                        Some(axis)
                    });
                let delta = response.drag_delta();
                match axis {
                    Some(RulerDragAxis::Pan) => {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        if delta.x != 0.0 {
                            ruler_pan_points = Some(-f64::from(delta.x));
                        }
                    }
                    Some(RulerDragAxis::Zoom) => {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                        if delta.y != 0.0
                            && let Some(origin) =
                                ui.ctx().input(|input| input.pointer.press_origin())
                        {
                            ruler_zoom = Some((
                                ruler_zoom_factor(delta.y),
                                f64::from(origin.x - ruler_left),
                            ));
                        }
                    }
                    None => ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing),
                }
            }
            if response.clicked()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                ruler_clicked_position = Some(
                    ruler_viewport
                        .genomic_at_pixel(f64::from(pointer.x - ruler_left))
                        .floor()
                        .max(0.0) as u64,
                );
            }
        }
        let remembered = egui::Id::new(("ruler-hover-x", id_salt));
        if let Some(x) = hovered_x {
            ui.ctx().data_mut(|data| data.insert_temp(remembered, x));
            // The lanes below carry this line on down through every track.
            note_ruler_hover(ui.ctx(), x);
        }
        let strength = ui
            .ctx()
            .animate_bool(egui::Id::new(("ruler-hover", id_salt)), hovered_x.is_some());
        let x = hovered_x.or_else(|| ui.ctx().data(|data| data.get_temp::<f32>(remembered)));
        if let Some(x) = x.filter(|_| strength > 0.0) {
            let position = ruler_viewport
                .genomic_at_pixel(f64::from(x - ruler_left))
                .floor()
                .max(0.0) as u64;
            // On the genome axis a position is its chromosome's own.
            let label = match genome.and_then(|projection| projection.locate(position)) {
                Some((chromosome, _)) => format!(
                    "{}:{}",
                    chromosome.name,
                    format_genomic_position(position.saturating_sub(chromosome.offset) + 1)
                ),
                None if genome.is_some() => String::new(),
                None => format!("{contig_name}:{}", format_genomic_position(position + 1)),
            };
            let accent = crate::theme::adapt(Color32::from_rgb(47, 95, 208));
            painter.line_segment(
                [pos2(x, rows.ruler.top() + 1.0), pos2(x, baseline_y)],
                Stroke::new(1.25, accent.gamma_multiply(strength)),
            );
            if !label.is_empty() {
                let galley = painter.layout_no_wrap(
                    label,
                    crate::theme::medium_font(ui.ctx(), 10.5),
                    Color32::WHITE,
                );
                let size = galley.size() + vec2(10.0, 4.0);
                // Beside the line, on whichever side has the room.
                let left = if x + 5.0 + size.x <= rows.ruler.right() {
                    x + 5.0
                } else {
                    x - 5.0 - size.x
                };
                let chip = Rect::from_min_size(pos2(left, rows.ruler.top()), size);
                painter.rect_filled(chip, 4.0, accent.gamma_multiply(strength));
                painter.galley(
                    chip.min + vec2(5.0, 2.0),
                    galley,
                    Color32::WHITE.gamma_multiply(strength),
                );
            }
        }
    }

    let pointer_position = overview_response.interact_pointer_pos();
    let drag_delta = overview_response.drag_delta();
    let press_point = pointer_position.map(|value| value - drag_delta);
    let handle_hit_rect = visible.expand2(vec2(6.0, 3.0));
    let press_handle_fraction = press_point
        .filter(|point| handle_hit_rect.contains(*point))
        .map(|point| {
            if visible.contains(point) {
                f64::from(
                    ((point.x - visible.left()) / visible.width().max(f32::EPSILON))
                        .clamp(0.0, 1.0),
                )
            } else {
                0.5
            }
        });
    let clicked_on_handle = overview_response.clicked()
        && pointer_position.is_some_and(|pointer| handle_hit_rect.contains(pointer));
    OverviewInteraction {
        activate_requested,
        clicked_position: (overview_response.clicked()
            && !overview_response.double_clicked()
            && !clicked_on_handle)
            .then_some(pointer_position)
            .flatten()
            .map(|value| contig_axis.position_at_x(value.x))
            .or(ideogram_clicked_position)
            .or(ruler_clicked_position),
        pointer_position: pointer_position.map(|value| contig_axis.position_at_x(value.x)),
        pointer_x: pointer_position.map(|value| f64::from(value.x)),
        pointer_y: pointer_position.map(|value| f64::from(value.y)),
        press_position: press_point.map(|value| contig_axis.position_at_x(value.x)),
        press_x: press_point.map(|value| f64::from(value.x)),
        press_y: press_point.map(|value| f64::from(value.y)),
        press_handle_fraction,
        pointer_down: overview_response.is_pointer_button_down_on(),
        drag_started: overview_response.drag_started(),
        dragging: overview_response.dragged(),
        drag_stopped: overview_response.drag_stopped(),
        show_all: overview_response.double_clicked() || keyboard_show_all,
        keyboard_pan_fraction,
        keyboard_zoom_factor,
        chromosome_requested,
        ruler_pan_points,
        ruler_zoom,
    }
}

/// Which way a drag on the ruler goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RulerDragAxis {
    Pan,
    Zoom,
}

/// The way a ruler drag goes, once it has moved far enough to tell; `None` until then.
pub(crate) fn ruler_drag_axis(moved: egui::Vec2) -> Option<RulerDragAxis> {
    const SETTLED_AFTER: f32 = 4.0;
    if moved.x.abs().max(moved.y.abs()) < SETTLED_AFTER {
        return None;
    }
    Some(if moved.y.abs() > moved.x.abs() {
        RulerDragAxis::Zoom
    } else {
        RulerDragAxis::Pan
    })
}

/// The factor the span is scaled by for `points` of drag: down zooms in, up zooms out, at the
/// overview bar's own rate.
pub(crate) fn ruler_zoom_factor(points: f32) -> f64 {
    (-f64::from(points) * 0.012).exp()
}

#[cfg(test)]
mod ruler_drag_tests {
    use super::{RulerDragAxis, ruler_drag_axis, ruler_zoom_factor};

    #[test]
    fn a_drag_is_a_pan_or_a_zoom_by_the_way_it_first_moves() {
        assert_eq!(ruler_drag_axis(egui::vec2(2.0, 3.0)), None);
        assert_eq!(
            ruler_drag_axis(egui::vec2(6.0, 2.0)),
            Some(RulerDragAxis::Pan)
        );
        assert_eq!(
            ruler_drag_axis(egui::vec2(-1.0, -5.0)),
            Some(RulerDragAxis::Zoom)
        );
        assert_eq!(
            ruler_drag_axis(egui::vec2(1.0, 5.0)),
            Some(RulerDragAxis::Zoom)
        );
    }

    #[test]
    fn down_zooms_in_and_up_undoes_it() {
        assert!(ruler_zoom_factor(10.0) < 1.0);
        assert!(ruler_zoom_factor(-10.0) > 1.0);
        assert!((ruler_zoom_factor(10.0) * ruler_zoom_factor(-10.0) - 1.0).abs() < 1.0e-12);
    }
}

fn paint_genome_overview_data(
    painter: &egui::Painter,
    rect: Rect,
    axis: ContigAxis,
    overview: &GenomeOverviewData,
) {
    if overview.bins.is_empty()
        || overview.bins.len() != overview.observed.len()
        || overview.bins.len() != overview.estimated_bins.len()
    {
        return;
    }
    // Keep index-only occupancy visibly distinct and deliberately slight. A
    // BAI bin can cover 16 kb even when its reads occupy only a few bases, so
    // painting it as full-height coverage materially exaggerates data extent.
    for (index, estimate) in overview.estimated_bins.iter().copied().enumerate() {
        if estimate <= f32::EPSILON || overview.observed[index] {
            continue;
        }
        let height = 1.0 + estimate.clamp(0.0, 1.0) * 2.0;
        painter.rect_filled(
            Rect::from_min_max(
                pos2(
                    axis.x_at_fraction(index, overview.bins.len()),
                    rect.bottom() - height,
                ),
                pos2(
                    axis.x_at_fraction(index + 1, overview.bins.len()) + 0.5,
                    rect.bottom(),
                ),
            ),
            0.0,
            crate::theme::adapt(Color32::from_rgba_unmultiplied(85, 101, 108, 105)),
        );
    }
    for (index, density) in overview.bins.iter().copied().enumerate() {
        if density <= f32::EPSILON {
            continue;
        }
        let height = (2.0 + density.clamp(0.0, 1.0) * (rect.height() - 2.0)).min(rect.height());
        painter.rect_filled(
            Rect::from_min_max(
                pos2(
                    axis.x_at_fraction(index, overview.bins.len()),
                    rect.bottom() - height,
                ),
                pos2(
                    axis.x_at_fraction(index + 1, overview.bins.len()) + 0.5,
                    rect.bottom(),
                ),
            ),
            0.0,
            crate::theme::adapt(Color32::from_rgba_unmultiplied(16, 105, 145, 190)),
        );
    }
}

fn overview_bin(position: u64, contig_length: u64, bins: usize) -> usize {
    if bins == 0 || contig_length == 0 {
        return 0;
    }
    usize::try_from(
        u128::from(position.min(contig_length.saturating_sub(1))) * bins as u128
            / u128::from(contig_length),
    )
    .unwrap_or(usize::MAX)
    .min(bins - 1)
}

fn ideogram_segment_at_position(
    ideogram: &IdeogramLayout,
    position: u64,
) -> Option<&IdeogramSegment> {
    ideogram
        .segments
        .iter()
        .find(|segment| segment.start <= position && position < segment.end)
}

/// Genomic position a click on the chromosome ideogram navigates to.
fn ideogram_click_position(
    clicked: bool,
    pointer_x: Option<f32>,
    position_at_x: impl FnOnce(f32) -> u64,
) -> Option<u64> {
    if clicked {
        pointer_x.map(position_at_x)
    } else {
        None
    }
}

fn cytoband_hover_text(contig_name: &str, segment: &IdeogramSegment) -> String {
    format!(
        "{contig_name} · {} · {}–{} · {}",
        segment.name,
        format_genomic_position(segment.start.saturating_add(1)),
        format_genomic_position(segment.end),
        cytoband_stain_name(segment.stain)
    )
}

fn paint_centromere_waist(
    painter: &egui::Painter,
    ideogram_rect: Rect,
    centromere: IdeogramCentromere,
) {
    let left = centromere.x.max(ideogram_rect.left());
    let right = (centromere.x + centromere.width).min(ideogram_rect.right());
    if left >= right {
        return;
    }
    let waist = centromere.waist_x.clamp(left, right);
    let inset = (ideogram_rect.height() * 0.34).max(1.0);
    let background = crate::theme::adapt(Color32::from_gray(250));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(left, ideogram_rect.top() - 1.0),
            pos2(right, ideogram_rect.top() - 1.0),
            pos2(waist, ideogram_rect.top() + inset),
        ],
        background,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(left, ideogram_rect.bottom() + 1.0),
            pos2(waist, ideogram_rect.bottom() - inset),
            pos2(right, ideogram_rect.bottom() + 1.0),
        ],
        background,
        Stroke::NONE,
    ));
    let outline = Stroke::new(0.9, crate::theme::adapt(Color32::from_gray(75)));
    painter.add(Shape::line(
        vec![
            pos2(ideogram_rect.left(), ideogram_rect.top()),
            pos2(left, ideogram_rect.top()),
            pos2(waist, ideogram_rect.top() + inset),
            pos2(right, ideogram_rect.top()),
            pos2(ideogram_rect.right(), ideogram_rect.top()),
        ],
        outline,
    ));
    painter.add(Shape::line(
        vec![
            pos2(ideogram_rect.left(), ideogram_rect.bottom()),
            pos2(left, ideogram_rect.bottom()),
            pos2(waist, ideogram_rect.bottom() - inset),
            pos2(right, ideogram_rect.bottom()),
            pos2(ideogram_rect.right(), ideogram_rect.bottom()),
        ],
        outline,
    ));
}

const fn cytoband_stain_name(stain: CytobandStain) -> &'static str {
    match stain {
        CytobandStain::Negative => "gneg",
        CytobandStain::Positive25 => "gpos25",
        CytobandStain::Positive33 => "gpos33",
        CytobandStain::Positive50 => "gpos50",
        CytobandStain::Positive66 => "gpos66",
        CytobandStain::Positive75 => "gpos75",
        CytobandStain::Positive100 => "gpos100",
        CytobandStain::Centromere => "acen · centromere",
        CytobandStain::Variable => "gvar",
        CytobandStain::Stalk => "stalk",
    }
}

fn stain_color(stain: CytobandStain) -> Color32 {
    match stain {
        CytobandStain::Negative => Color32::WHITE,
        CytobandStain::Positive25 => Color32::from_gray(205),
        CytobandStain::Positive33 => Color32::from_gray(190),
        CytobandStain::Positive50 => Color32::from_gray(155),
        CytobandStain::Positive66 => Color32::from_gray(120),
        CytobandStain::Positive75 => Color32::from_gray(95),
        CytobandStain::Positive100 => Color32::from_gray(30),
        CytobandStain::Centromere => Color32::from_rgb(210, 62, 55),
        CytobandStain::Variable => Color32::from_gray(190),
        CytobandStain::Stalk => Color32::from_rgb(175, 190, 205),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panel_is_called_by_its_name_or_its_number() {
        assert_eq!(super::panel_header_label(3, None), "Panel 3");
        assert_eq!(super::panel_header_label(3, Some("  ")), "Panel 3");
        assert_eq!(super::panel_header_label(3, Some(" Tumour ")), "Tumour");
        let long = super::panel_header_label(1, Some("a very long panel name that will not fit"));
        assert_eq!(
            long.chars().count(),
            super::MAXIMUM_DRAWN_PANEL_NAME_CHARACTERS
        );
        assert!(long.ends_with('…'));
    }

    use super::*;

    #[test]
    fn an_ideogram_click_navigates_to_the_clicked_position() {
        let position_at_x = |x: f32| (x * 1_000.0) as u64;
        assert_eq!(
            ideogram_click_position(true, Some(12.5), position_at_x),
            Some(12_500)
        );
        assert_eq!(
            ideogram_click_position(false, Some(12.5), position_at_x),
            None
        );
        assert_eq!(ideogram_click_position(true, None, position_at_x), None);
    }

    #[test]
    fn two_panel_contig_length_is_measured_inside_metadata_and_clear_of_the_ruler() {
        let context = egui::Context::default();
        let metrics = super::super::GenomeContextMetrics::default();
        let workspace = super::super::WorkspaceLayoutSnapshot::compute(
            super::super::WorkspaceLayoutInput::new(
                Rect::from_min_max(pos2(0.0, 62.0), pos2(940.0, 776.0)),
                Rect::from_min_max(pos2(940.0, 62.0), pos2(1_280.0, 776.0)),
                true,
                vec![
                    super::super::WorkspacePanelLayoutInput {
                        panel_id: rgv_core::PanelId::new(1),
                        contig_name: "chr1".to_owned(),
                        contig_length: 3_000_000,
                        cytobands: super::super::CytobandAvailability::Absent,
                    },
                    super::super::WorkspacePanelLayoutInput {
                        panel_id: rgv_core::PanelId::new(2),
                        contig_name: "chr2".to_owned(),
                        contig_length: 3_000_000,
                        cytobands: super::super::CytobandAvailability::Absent,
                    },
                ],
                metrics,
                2.0,
                1.0,
            ),
            1,
        );
        let rows = workspace.panels[1].context_rows;
        let mut measured = None;
        let _ = context.run_ui(Default::default(), |ui| {
            measured = Some(layout_metadata_text(
                ui.painter(),
                rows.metadata,
                "chr2",
                3_000_000,
                &FontId::proportional(11.0),
            ));
        });
        let measured = measured.expect("metadata was measured");
        let length_rect = measured
            .length_rect
            .expect("3,000,000 bp fits in the second panel metadata row");
        let ruler_baseline = rows.ruler.bottom() - RULER_BASELINE_BOTTOM_INSET;

        assert_eq!(measured.length.as_deref(), Some("3,000,000 bp"));
        assert!(rows.metadata.contains_rect(measured.name_rect));
        assert!(rows.metadata.contains_rect(length_rect));
        assert!(!measured.name_rect.intersects(length_rect));
        assert!(length_rect.bottom() <= rows.metadata.bottom());
        assert!(rows.metadata.bottom() <= rows.ruler.top());
        assert!(length_rect.bottom() < ruler_baseline);
    }

    #[test]
    fn measured_ruler_row_contains_its_tick_labels() {
        let context = egui::Context::default();
        let mut geometry = None;
        let _ = context.run_ui(Default::default(), |ui| {
            let metrics = super::super::GenomeContextMetrics::measured(ui);
            let panel =
                Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, metrics.context_height(false)));
            let ruler = metrics.rows(panel, false).ruler;
            let galley = ui.painter().layout_no_wrap(
                "1,000,000".to_owned(),
                FontId::proportional(10.0),
                crate::theme::adapt(Color32::from_gray(55)),
            );
            let label = ruler_tick_label_rect(ruler, ruler.left() + 100.0, galley.size());
            geometry = Some((ruler, label));
        });
        let (ruler, label) = geometry.expect("ruler geometry was measured");

        assert!(ruler.contains_rect(label));
    }

    #[test]
    fn constrained_metadata_suppresses_length_before_eliding_the_contig_name() {
        let context = egui::Context::default();
        let row = Rect::from_min_size(egui::Pos2::ZERO, vec2(100.0, 16.0));
        let mut measured = None;
        let _ = context.run_ui(Default::default(), |ui| {
            measured = Some(layout_metadata_text(
                ui.painter(),
                row,
                "chrVeryLongAlternateContigName",
                3_000_000,
                &FontId::proportional(11.0),
            ));
        });
        let measured = measured.expect("metadata was measured");

        assert!(measured.length.is_none());
        assert!(measured.length_rect.is_none());
        assert!(!measured.name.is_empty());
        assert!(row.contains_rect(measured.name_rect));
    }

    #[test]
    fn coverage_overview_click_uses_the_reflowed_snapshot_row() {
        let dictionary = rgv_core::ReferenceDictionary::from_contigs([
            ("chr1".to_owned(), 10_000),
            ("chr2".to_owned(), 10_000),
        ]);
        let assembly = GenomeAssembly::from_dictionary("test", dictionary);
        let interval =
            rgv_core::GenomicInterval::new(rgv_core::ContigId::new(1), 100, 200).unwrap();
        let viewport = Viewport::new(interval, 800.0).unwrap();
        let metrics = super::super::GenomeContextMetrics::default();
        let layout = |workspace_right: f32, revision| {
            super::super::WorkspaceLayoutSnapshot::compute(
                super::super::WorkspaceLayoutInput::new(
                    Rect::from_min_max(pos2(0.0, 62.0), pos2(workspace_right, 776.0)),
                    Rect::from_min_max(pos2(workspace_right, 62.0), pos2(1_280.0, 776.0)),
                    true,
                    vec![
                        super::super::WorkspacePanelLayoutInput {
                            panel_id: rgv_core::PanelId::new(1),
                            contig_name: "chr1".to_owned(),
                            contig_length: 10_000,
                            cytobands: super::super::CytobandAvailability::Absent,
                        },
                        super::super::WorkspacePanelLayoutInput {
                            panel_id: rgv_core::PanelId::new(2),
                            contig_name: "chr2".to_owned(),
                            contig_length: 10_000,
                            cytobands: super::super::CytobandAvailability::Absent,
                        },
                    ],
                    metrics,
                    2.0,
                    1.0,
                ),
                revision,
            )
        };
        let previous = layout(1_250.0, 1);
        let current = layout(760.0, 2);
        let context = egui::Context::default();
        let screen_rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(1_280.0, 800.0));
        fn paint_once(
            context: &egui::Context,
            input: egui::RawInput,
            assembly: &GenomeAssembly,
            viewport: Viewport,
            panel: &WorkspacePanelLayout,
        ) -> OverviewInteraction {
            let mut interaction = OverviewInteraction::default();
            let _ = context.run_ui(input, |ui| {
                interaction = paint_genome_context(
                    ui,
                    assembly,
                    "chr2",
                    10_000,
                    viewport,
                    &GenomeOverviewData::default(),
                    2,
                    panel,
                );
            });
            interaction
        }
        let _ = paint_once(
            &context,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            &assembly,
            viewport,
            &previous.panels[1],
        );
        let overview = current.panels[1].context_rows.overview;
        let pointer = pos2(
            overview.left() + overview.width() * 0.75,
            overview.center().y,
        );
        let _ = paint_once(
            &context,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            },
            &assembly,
            viewport,
            &current.panels[1],
        );
        let interaction = paint_once(
            &context,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                events: vec![
                    egui::Event::PointerMoved(pointer),
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            &assembly,
            viewport,
            &current.panels[1],
        );
        assert!(interaction.pointer_down);
        let interaction = paint_once(
            &context,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                events: vec![egui::Event::PointerButton {
                    pos: pointer,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            &assembly,
            viewport,
            &current.panels[1],
        );

        assert!(
            interaction
                .clicked_position
                .is_some_and(|position| { (7_450..=7_550).contains(&position) })
        );
    }

    #[test]
    fn ideogram_pointer_maps_across_the_full_contig() {
        let axis = ContigAxis::new(10_000, 100.0, 1_000.0);
        assert_eq!(axis.position_at_x(100.0), 0);
        assert_eq!(axis.position_at_x(600.0), 5_000);
        assert_eq!(axis.position_at_x(1_100.0), 9_999);
    }

    #[test]
    fn band_hit_testing_resolves_edges_and_subpixel_segments_by_genomic_position() {
        let ideogram = IdeogramLayout {
            segments: vec![
                IdeogramSegment {
                    x: 10.0,
                    width: 1.0,
                    start: 0,
                    end: 1,
                    name: "p1".to_owned(),
                    stain: CytobandStain::Negative,
                },
                IdeogramSegment {
                    x: 11.0,
                    width: 1.0,
                    start: 1,
                    end: 9_999,
                    name: "q1".to_owned(),
                    stain: CytobandStain::Positive50,
                },
                IdeogramSegment {
                    x: 999.0,
                    width: 1.0,
                    start: 9_999,
                    end: 10_000,
                    name: "q2".to_owned(),
                    stain: CytobandStain::Negative,
                },
            ],
            centromere: None,
            visible_x: 10.0,
            visible_width: 2.0,
            has_cytobands: true,
        };
        assert_eq!(
            ideogram_segment_at_position(&ideogram, 0).map(|band| band.name.as_str()),
            Some("p1")
        );
        assert_eq!(
            ideogram_segment_at_position(&ideogram, 1).map(|band| band.name.as_str()),
            Some("q1")
        );
        assert_eq!(
            ideogram_segment_at_position(&ideogram, 9_999).map(|band| band.name.as_str()),
            Some("q2")
        );
        assert_eq!(
            cytoband_hover_text("chr1", &ideogram.segments[2]),
            "chr1 · q2 · 10,000–10,000 · gneg"
        );
    }

    #[test]
    fn coverage_overview_exposes_a_named_accessibility_slider() {
        let dictionary = rgv_core::ReferenceDictionary::from_contigs([("chr1".to_owned(), 10_000)]);
        let assembly = GenomeAssembly::from_dictionary("test", dictionary);
        let interval =
            rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 100, 200).unwrap();
        let viewport = Viewport::new(interval, 800.0).unwrap();
        let context = egui::Context::default();
        context.enable_accesskit();
        let metrics = super::super::GenomeContextMetrics::default();
        let context_height = metrics.context_height(false);
        let workspace = super::super::WorkspaceLayoutSnapshot::compute(
            super::super::WorkspaceLayoutInput::new(
                Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, context_height + 400.0)),
                Rect::from_min_size(
                    egui::pos2(900.0, 0.0),
                    egui::vec2(340.0, context_height + 400.0),
                ),
                true,
                vec![super::super::WorkspacePanelLayoutInput {
                    panel_id: rgv_core::PanelId::new(1),
                    contig_name: "chr1".to_owned(),
                    contig_length: 10_000,
                    cytobands: super::super::CytobandAvailability::Absent,
                }],
                metrics,
                1.0,
                1.0,
            ),
            1,
        );
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, context_height + 400.0),
                )),
                ..egui::RawInput::default()
            },
            |ui| {
                let _ = paint_genome_context(
                    ui,
                    &assembly,
                    "chr1",
                    10_000,
                    viewport,
                    &GenomeOverviewData::default(),
                    1,
                    &workspace.panels[0],
                );
            },
        );
        let update = output.platform_output.accesskit_update.unwrap();
        let slider = update.nodes.iter().find_map(|(_, node)| {
            (node.role() == egui::accesskit::Role::Slider
                && node
                    .label()
                    .is_some_and(|label| label.contains("Coverage overview for chr1"))
                && node.numeric_value() == Some(100.0))
            .then_some(node)
        });
        let slider = slider.expect("coverage overview is present in the accessibility tree");
        let bounds = slider.bounds().expect("coverage overview has exact bounds");
        let overview = workspace.panels[0].context_rows.overview;
        assert!((bounds.x0 - f64::from(overview.left())).abs() < 0.01);
        assert!((bounds.y0 - f64::from(overview.top())).abs() < 0.01);
        assert!((bounds.x1 - f64::from(overview.right())).abs() < 0.01);
        assert!((bounds.y1 - f64::from(overview.bottom())).abs() < 0.01);
        let labels = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect::<Vec<_>>();
        assert!(
            labels
                .iter()
                .any(|label| label.contains("Contig chr1; total length 10,000 bp")),
            "accessibility labels: {labels:?}"
        );
    }

    #[test]
    fn ideogram_exposes_centromere_context_in_the_accessibility_tree() {
        let contig = rgv_core::ContigId::new(0);
        let dictionary = rgv_core::ReferenceDictionary::from_contigs([("chr1".to_owned(), 10_000)]);
        let mut assembly = GenomeAssembly::from_dictionary("test", dictionary);
        for (start, end, name, stain) in [
            (0, 4_000, "p1", CytobandStain::Negative),
            (4_000, 4_800, "p11", CytobandStain::Centromere),
            (4_800, 5_600, "q11", CytobandStain::Centromere),
            (5_600, 10_000, "q1", CytobandStain::Positive50),
        ] {
            assembly.cytobands.push(rgv_core::Cytoband {
                interval: rgv_core::GenomicInterval::new(contig, start, end).unwrap(),
                name: name.to_owned(),
                stain,
            });
        }
        let viewport = Viewport::new(
            rgv_core::GenomicInterval::new(contig, 100, 200).unwrap(),
            800.0,
        )
        .unwrap();
        let context = egui::Context::default();
        context.enable_accesskit();
        let metrics = super::super::GenomeContextMetrics::default();
        let context_height = metrics.context_height(true);
        let workspace = super::super::WorkspaceLayoutSnapshot::compute(
            super::super::WorkspaceLayoutInput::new(
                Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, context_height + 400.0)),
                Rect::from_min_size(
                    egui::pos2(900.0, 0.0),
                    egui::vec2(340.0, context_height + 400.0),
                ),
                true,
                vec![super::super::WorkspacePanelLayoutInput {
                    panel_id: rgv_core::PanelId::new(1),
                    contig_name: "chr1".to_owned(),
                    contig_length: 10_000,
                    cytobands: super::super::CytobandAvailability::Present,
                }],
                metrics,
                1.0,
                1.0,
            ),
            1,
        );
        let output = context.run_ui(egui::RawInput::default(), |ui| {
            let _ = paint_genome_context(
                ui,
                &assembly,
                "chr1",
                10_000,
                viewport,
                &GenomeOverviewData::default(),
                1,
                &workspace.panels[0],
            );
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let ideogram = update
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.role() == egui::accesskit::Role::Image
                    && node.label().is_some_and(|label| {
                        label.contains("Chromosome ideogram for chr1")
                            && label.contains("centromere bases 4,001 through 5,600")
                    }))
                .then_some(node)
            })
            .expect("ideogram is present in the accessibility tree");
        let bounds = ideogram.bounds().expect("ideogram has exact bounds");
        let cytoband = workspace.panels[0].context_rows.cytoband.unwrap();
        assert!((bounds.x0 - f64::from(cytoband.left())).abs() < 0.01);
        assert!((bounds.x1 - f64::from(cytoband.right())).abs() < 0.01);
    }

    #[test]
    fn genome_overview_maps_and_normalizes_loaded_coverage() {
        let interval =
            rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 100, 400).unwrap();
        let mut overview = GenomeOverviewData {
            bins: vec![0.0; 10],
            observed: vec![false; 10],
            estimated_bins: vec![0.0; 10],
        };
        overview.add_depths(1_000, interval, [0, 10, 100].into_iter());
        overview.normalize_logarithmically();

        assert!(overview.observed[1..4].iter().all(|observed| *observed));
        assert_eq!(overview.observed.iter().filter(|value| **value).count(), 3);
        assert!(overview.bins[1].abs() < f32::EPSILON);
        assert!(overview.bins[2] > 0.0 && overview.bins[2] < 1.0);
        assert!((overview.bins[3] - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn index_density_populates_the_complete_overview_independently_of_viewport() {
        let mut overview = GenomeOverviewData::default();
        let mut density = vec![0_u64; GENOME_OVERVIEW_BINS];
        density[16] = 10;
        density[192] = 1_000;

        overview.add_index_density(&density);

        assert!(overview.observed.iter().all(|observed| !*observed));
        assert!(overview.estimated_bins[16] > 0.0);
        assert!((overview.estimated_bins[192] - 1.0).abs() < f32::EPSILON);
        assert!(overview.estimated_bins[100].abs() < f32::EPSILON);
    }

    #[test]
    fn exact_loaded_depth_masks_a_coarse_index_estimate() {
        let interval =
            rgv_core::GenomicInterval::new(rgv_core::ContigId::new(0), 100, 400).unwrap();
        let mut overview = GenomeOverviewData {
            bins: vec![0.0; 10],
            observed: vec![false; 10],
            estimated_bins: vec![1.0; 10],
        };

        overview.add_depths(1_000, interval, [0, 10, 0].into_iter());

        assert!(overview.observed[1..4].iter().all(|observed| *observed));
        assert!(overview.bins[1].abs() < f32::EPSILON);
        assert_eq!(overview.bins[2], 10.0);
        assert!(overview.bins[3].abs() < f32::EPSILON);
        assert_eq!(overview.estimated_bins, vec![1.0; 10]);
    }
}
