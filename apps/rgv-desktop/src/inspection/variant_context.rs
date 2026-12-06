use crate::Viewer;
use crate::action::Action;
use rgv_core::{
    FeatureDisplayMode, TrackId, TrackKind, VariantGenotypeColorMode, VariantGenotypeGrouping,
    VariantSampleAttributeFilter, VariantSampleAttributeOperator, VariantSampleSort,
    VariantSampleSortLocus, VariantSampleSortMode, VariantSortDirection,
};
use rgv_engine::TrackSnapshotData;
use rgv_session::selection::VariantSelection;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VariantContextMenuState {
    pub(crate) track_id: TrackId,
    /// The variant under the cursor; `None` when the menu was opened on the track background.
    pub(crate) variant: Option<VariantContextTarget>,
    pub(crate) track_name: String,
    pub(crate) sample_index: Option<usize>,
    pub(crate) sample_name: Option<String>,
    pub(crate) display_mode: FeatureDisplayMode,
    pub(crate) show_genotypes: bool,
    pub(crate) has_samples: bool,
    pub(crate) has_dp: bool,
    pub(crate) has_gq: bool,
    pub(crate) current_sort_mode: VariantSampleSortMode,
    pub(crate) current_sort_direction: VariantSortDirection,
    pub(crate) current_grouping: VariantGenotypeGrouping,
    pub(crate) current_group_attribute: Option<String>,
    pub(crate) attribute_columns: Vec<String>,
    /// Up to [`MAX_MENU_ATTRIBUTE_VALUES`] distinct values per attribute column, for filtering.
    pub(crate) attribute_values: Vec<Vec<String>>,
    pub(crate) sample_filter_active: bool,
    pub(crate) screen_position: egui::Pos2,
}

/// Most values one attribute lists in the filter submenu; longer columns are filtered from
/// track settings, where a value can be typed.
const MAX_MENU_ATTRIBUTE_VALUES: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VariantContextTarget {
    pub(crate) record_index: usize,
    pub(crate) label: String,
    pub(crate) contig: String,
    pub(crate) position: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum VariantContextAction {
    InspectVariant(VariantSelection),
    SetDisplayMode {
        track_id: TrackId,
        display_mode: FeatureDisplayMode,
    },
    SetShowGenotypes {
        track_id: TrackId,
        show_genotypes: bool,
    },
    SortSamples {
        track_id: TrackId,
        sort: VariantSampleSort,
    },
    SetGrouping {
        track_id: TrackId,
        grouping: VariantGenotypeGrouping,
        attribute_column: Option<String>,
        /// The variant to anchor a genotype grouping at when the track has no sort anchor yet.
        anchor: Option<VariantSampleSortLocus>,
    },
    /// Replaces every sample-attribute filter clause; `None` clears the filter.
    SetSampleFilter {
        track_id: TrackId,
        filter: Option<VariantSampleAttributeFilter>,
    },
}

impl Viewer {
    /// Opens the right-click menu of the variant site or genotype cell under the cursor.
    pub(crate) fn open_variant_context_menu_at_cursor(&mut self) -> bool {
        if !self.cursor_over_unobstructed_genomic_canvas() {
            return false;
        }
        // A right-click on a variant or genotype cell targets that variant; anywhere else on a
        // variant track opens the same menu without the per-variant items.
        let selection = self.variant_at_cursor();
        let track_id = match &selection {
            Some(selection) => selection.track_id,
            None => {
                let scale = self.window.scale_factor();
                let y = (self.cursor.y / scale) as f32;
                let Some((frame, _)) = self
                    .visible_track_frame_at_screen_y(y, |frame| frame.kind == TrackKind::Variant)
                else {
                    return false;
                };
                let crate::ui::TrackFrameKey::Auxiliary(track_id) = frame.key else {
                    return false;
                };
                track_id
            }
        };
        let Some(track) = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id && track.kind == TrackKind::Variant)
        else {
            return false;
        };
        let query = self
            .session
            .panels
            .active()
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == track_id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::Variants(query) => Some(query.as_ref()),
                _ => None,
            });
        let record = selection
            .as_ref()
            .zip(query)
            .and_then(|(selection, query)| query.records.get(selection.record_index));
        if selection.is_some() && record.is_none() {
            return false;
        }
        let variant =
            selection
                .as_ref()
                .zip(record)
                .map(|(selection, record)| VariantContextTarget {
                    record_index: selection.record_index,
                    label: record.id.clone().unwrap_or_else(|| {
                        format!(
                            "{}:{} {}>{}",
                            record.contig,
                            record.start + 1,
                            String::from_utf8_lossy(&record.reference),
                            record.alternates.first().map_or_else(
                                || ".".to_owned(),
                                |alt| String::from_utf8_lossy(alt).into_owned()
                            )
                        )
                    }),
                    contig: record.contig.clone(),
                    position: record.start,
                });
        let sample_index = selection
            .as_ref()
            .and_then(|selection| selection.sample_index);
        let sample_name = sample_index
            .zip(query)
            .and_then(|(index, query)| query.header.samples.get(index).cloned());
        let has_format = |id: &str| {
            query.is_some_and(|query| query.header.formats.iter().any(|format| format.id == id))
                || record.is_some_and(|record| {
                    record
                        .genotypes
                        .iter()
                        .any(|genotype| genotype.fields.iter().any(|field| field.key == id))
                })
        };
        let (attribute_columns, attribute_values) = self
            .session
            .sample_metadata
            .as_ref()
            .map_or_else(Default::default, |table| {
                let values = (0..table.columns.len())
                    .map(|column_index| {
                        table
                            .distinct_values(column_index)
                            .into_iter()
                            .take(MAX_MENU_ATTRIBUTE_VALUES)
                            .map(str::to_owned)
                            .collect()
                    })
                    .collect();
                (table.columns.clone(), values)
            });
        let scale = self.window.scale_factor().max(f64::EPSILON);
        self.variant_context_menu = Some(VariantContextMenuState {
            track_id,
            variant,
            track_name: track.name.clone(),
            sample_index,
            sample_name,
            display_mode: track.variant.display_mode,
            show_genotypes: track.variant.show_genotypes,
            has_samples: query.is_some_and(|query| !query.header.samples.is_empty()),
            has_dp: has_format("DP"),
            has_gq: has_format("GQ"),
            current_sort_mode: track.variant.sample_sort.mode.clone(),
            current_sort_direction: track.variant.sample_sort.direction,
            current_grouping: track.variant.genotype_grouping,
            current_group_attribute: track.variant.sample_group_attribute.clone(),
            attribute_columns,
            attribute_values,
            sample_filter_active: track.variant.sample_attribute_clauses().next().is_some(),
            screen_position: egui::pos2(
                (self.cursor.x / scale) as f32,
                (self.cursor.y / scale) as f32,
            ),
        });
        self.window.request_redraw();
        true
    }

    pub(crate) fn apply_variant_context_action(&mut self, action: VariantContextAction) {
        match action {
            VariantContextAction::InspectVariant(selection) => {
                self.clear_semantic_evidence_selection();
                self.session.panels.active_mut().selected_variant = Some(selection);
                self.rebuild_all_panel_displays();
                self.mark_display_dirty("variant selected from context menu");
                self.window.request_redraw();
            }
            VariantContextAction::SetDisplayMode {
                track_id,
                display_mode,
            } => {
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.display_mode = display_mode;
                });
            }
            VariantContextAction::SetShowGenotypes {
                track_id,
                show_genotypes,
            } => {
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.show_genotypes = show_genotypes;
                });
            }
            VariantContextAction::SortSamples { track_id, mut sort } => {
                // The anchor's values are captured now, while the variant is loaded, so the
                // order holds after the view moves away from it.
                sort.anchor = self.variant_sort_anchor(track_id, sort.locus.as_ref());
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.sample_sort = sort;
                    if !settings.show_genotypes {
                        settings.show_genotypes = true;
                    }
                });
            }
            VariantContextAction::SetGrouping {
                track_id,
                grouping,
                attribute_column,
                anchor,
            } => {
                let snapshot = self.variant_sort_anchor(track_id, anchor.as_ref());
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.genotype_grouping = grouping;
                    if grouping == VariantGenotypeGrouping::SampleAttribute {
                        settings.sample_group_attribute = attribute_column;
                    }
                    if grouping == VariantGenotypeGrouping::Genotype
                        && settings.sample_sort.locus.is_none()
                        && anchor.is_some()
                    {
                        settings.sample_sort.locus = anchor;
                        settings.sample_sort.anchor = snapshot;
                    }
                    if !settings.show_genotypes {
                        settings.show_genotypes = true;
                    }
                });
            }
            VariantContextAction::SetSampleFilter { track_id, filter } => {
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.sample_attribute_filter = filter;
                    settings.sample_attribute_filters.clear();
                });
            }
        }
    }

    pub(crate) fn loaded_variant_queries(
        &self,
        track_id: TrackId,
    ) -> Vec<&rgv_model::VariantQuery> {
        self.session
            .panels
            .iter()
            .flat_map(|panel| &panel.track_snapshots)
            .filter(|snapshot| snapshot.id == track_id)
            .filter_map(|snapshot| match &snapshot.data {
                TrackSnapshotData::Variants(query) => Some(query.as_ref()),
                _ => None,
            })
            .collect()
    }

    /// The per-sample values at `locus`, if that exact variant is loaded with its genotypes.
    pub(crate) fn variant_sort_anchor(
        &self,
        track_id: TrackId,
        locus: Option<&VariantSampleSortLocus>,
    ) -> Option<rgv_core::VariantSortAnchorSnapshot> {
        sort_anchor_from_queries(&self.loaded_variant_queries(track_id), locus?)
    }

    /// Stores what a variant track's presentation derives from its data, once, so it does not
    /// change as the view moves. See [`latch_variant_settings`].
    ///
    /// These are written straight to the track rather than through an undoable action: they
    /// complete a choice the user already made instead of making a new one.
    pub(crate) fn latch_variant_track_state(&mut self) {
        let mut updates = Vec::new();
        for track in self.session.tracks.tracks() {
            if track.kind != TrackKind::Variant {
                continue;
            }
            // Most redraws have nothing to fix; decide that before copying the settings,
            // which can hold a sort anchor with one entry per sample.
            if !variant_settings_may_need_latching(&track.variant) {
                continue;
            }
            let mut settings = track.variant.clone();
            if latch_variant_settings(&mut settings, &self.loaded_variant_queries(track.id)) {
                updates.push((track.id, settings));
            }
        }
        for (track_id, settings) in updates {
            if let Some(track) = self
                .session
                .tracks
                .tracks_mut()
                .iter_mut()
                .find(|track| track.id == track_id)
            {
                track.variant = settings;
            }
        }
    }

    fn edit_variant_track_settings(
        &mut self,
        track_id: TrackId,
        update: impl FnOnce(&mut rgv_core::VariantTrackSettings),
    ) {
        let Some(mut config) = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == track_id && track.kind == TrackKind::Variant)
            .cloned()
        else {
            return;
        };
        update(&mut config.variant);
        if !config.variant.is_valid() {
            return;
        }
        if let Err(error) = self.apply_action(Action::SetTrackConfigs {
            tracks: vec![config],
        }) {
            self.report_error(error.to_string());
        }
    }
}

fn sort_anchor_from_queries(
    queries: &[&rgv_model::VariantQuery],
    locus: &VariantSampleSortLocus,
) -> Option<rgv_core::VariantSortAnchorSnapshot> {
    queries.iter().find_map(|query| {
        let index = rgv_layout::variant_record_at_sort_locus(&query.records, locus)?;
        rgv_layout::variant_sort_anchor_snapshot(&query.header, &query.records[index])
    })
}

/// Whether [`latch_variant_settings`] could still change `settings`: a sort anchor without its
/// values, a new track not yet configured, or a colour field with no stored range. A cheap
/// test, so a settled track costs nothing per redraw.
pub(crate) fn variant_settings_may_need_latching(
    settings: &rgv_core::VariantTrackSettings,
) -> bool {
    let unranged = |key: String| !settings.field_color_ranges.contains_key(&key);
    settings.auto_configure_pending
        || (settings.sample_sort.locus.is_some() && settings.sample_sort.anchor.is_none())
        || matches!(&settings.color_mode, rgv_core::VariantColorMode::InfoField { key }
            if unranged(rgv_core::variant_info_color_key(key)))
        || (settings.show_genotypes
            && matches!(&settings.genotype_color_mode, VariantGenotypeColorMode::FormatField { key }
                if unranged(rgv_core::variant_format_color_key(key))))
}

/// Completes `settings` from the track's loaded `queries` (one per panel showing it) and
/// returns whether anything changed. Three things are fixed the first time the data allows:
///
/// - the per-sample values at a sort anchor that has none yet, so the sample order stops
///   depending on whether the anchor variant is in view;
/// - the numeric range of a colour field that has none, so colours stop rescaling on pan;
/// - the header-dependent defaults of a newly added track: methylation colouring for a file
///   declaring `MR` and `GB`, and thinner rows for a large cohort.
///
/// Nothing a user or a saved session already chose is overwritten.
pub(crate) fn latch_variant_settings(
    settings: &mut rgv_core::VariantTrackSettings,
    queries: &[&rgv_model::VariantQuery],
) -> bool {
    let mut changed = false;
    if settings.sample_sort.anchor.is_none()
        && let Some(locus) = &settings.sample_sort.locus
        && let Some(anchor) = sort_anchor_from_queries(queries, locus)
    {
        settings.sample_sort.anchor = Some(anchor);
        changed = true;
    }
    let Some(query) = queries.first() else {
        return changed;
    };
    if settings.auto_configure_pending {
        settings.auto_configure_pending = false;
        changed = true;
        let declares = |id: &str| query.header.formats.iter().any(|format| format.id == id);
        if declares("MR")
            && declares("GB")
            && settings.genotype_color_mode == VariantGenotypeColorMode::Genotype
        {
            settings.genotype_color_mode = VariantGenotypeColorMode::MethylationRate;
        }
        // Genotypes show by default, so a large cohort starts with rows thin enough that the
        // track does not push every other track off screen.
        if settings.display_mode == FeatureDisplayMode::Expanded {
            settings.display_mode = new_track_display_mode(query.header.samples.len());
        }
    }
    for (key, range) in rgv_layout::variant_unstored_color_ranges(query, settings) {
        if let std::collections::btree_map::Entry::Vacant(entry) =
            settings.field_color_ranges.entry(key)
        {
            entry.insert(range);
            changed = true;
        }
    }
    changed
}

/// Most FORMAT values a genotype-cell tooltip lists; the inspector has the rest.
const MAX_TOOLTIP_FORMAT_FIELDS: usize = 6;

/// The tooltip of the variant, or the genotype cell, under the pointer. The first line is the
/// variant and, for a cell, the sample; a cell whose genotype was not loaded says so rather
/// than reading as a no-call.
pub(crate) fn variant_tooltip_lines(
    query: &rgv_model::VariantQuery,
    selection: &VariantSelection,
) -> Vec<crate::ui::read_hover::TooltipLine> {
    use crate::ui::read_hover::TooltipLine;
    let line = |text: String| TooltipLine {
        text,
        monospace: false,
    };
    let Some(record) = query.records.get(selection.record_index) else {
        return Vec::new();
    };
    let alleles = format!(
        "{}>{}",
        crate::inspection::variant::bounded_variant_allele(&record.reference),
        record
            .alternates
            .iter()
            .map(|allele| crate::inspection::variant::bounded_variant_allele(allele))
            .collect::<Vec<_>>()
            .join(",")
    );
    let variant = record.id.clone().map_or_else(
        || format!("{}:{} {alleles}", record.contig, record.start + 1),
        |id| format!("{id} {alleles}"),
    );
    let sample = selection
        .sample_index
        .and_then(|index| Some((index, query.header.samples.get(index)?)));
    let mut lines = Vec::new();
    match sample {
        Some((sample_index, name)) => {
            lines.push(line(format!("{variant} · {name}")));
            match rgv_layout::find_sample_genotype(record, sample_index) {
                Some(genotype) => {
                    // `format_genotype` already reads "GT=0/1".
                    lines.push(line(format!(
                        "{} ({})",
                        crate::inspection::variant::format_genotype(genotype),
                        crate::inspection::variant::variant_genotype_group_label(genotype)
                    )));
                    for field in genotype.fields.iter().take(MAX_TOOLTIP_FORMAT_FIELDS) {
                        lines.push(line(format!(
                            "{} {}",
                            field.key,
                            crate::inspection::variant::format_variant_field(field)
                        )));
                    }
                    if genotype.fields.len() > MAX_TOOLTIP_FORMAT_FIELDS {
                        lines.push(line(format!(
                            "{} more FORMAT fields",
                            genotype.fields.len() - MAX_TOOLTIP_FORMAT_FIELDS
                        )));
                    }
                }
                None => lines.push(line(
                    "Genotype not loaded · zoom in or select fewer samples".to_owned(),
                )),
            }
        }
        None => {
            lines.push(line(format!(
                "{variant} · {}:{}",
                record.contig,
                record.start + 1
            )));
            if let Some(frequency) = rgv_layout::variant_allele_frequency_detail(record) {
                lines.push(line(format!(
                    "Allele frequency {:.4} ({})",
                    frequency.total,
                    frequency.source.label()
                )));
            }
            lines.push(line(if record.filters.is_empty() {
                "Filter PASS".to_owned()
            } else {
                format!("Filter {}", record.filters.join(";"))
            }));
            if let Some(quality) = record.quality {
                lines.push(line(format!("QUAL {quality}")));
            }
        }
    }
    lines.push(line("Click for details".to_owned()));
    lines
}

/// The display mode a newly added variant track starts in, by cohort size.
pub(crate) const fn new_track_display_mode(samples: usize) -> FeatureDisplayMode {
    if samples > 300 {
        FeatureDisplayMode::Collapsed
    } else if samples > 40 {
        FeatureDisplayMode::Squished
    } else {
        FeatureDisplayMode::Expanded
    }
}

pub(crate) fn show_variant_context_menu(
    parent_ui: &egui::Ui,
    state: &mut Option<VariantContextMenuState>,
    action: &mut Option<VariantContextAction>,
) {
    let Some(menu) = state.clone() else {
        return;
    };
    let context = parent_ui.ctx();
    let mut open = true;
    let shown = egui::Popup::new(
        egui::Id::new("variant-canvas-context-menu"),
        context.clone(),
        menu.screen_position,
        parent_ui.layer_id(),
    )
    .kind(egui::PopupKind::Menu)
    .layout(egui::Layout::top_down_justified(egui::Align::LEFT))
    .style(crate::theme::menu_rows)
    .open_bool(&mut open)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .width(268.0)
    .show(|ui| {
        ui.set_min_width(268.0);
        variant_context_menu_contents(ui, &menu, action);
    });
    if action.is_some() || !open || shown.is_none() {
        *state = None;
        context.request_repaint();
    }
}

fn next_sort_direction(
    menu: &VariantContextMenuState,
    mode: &VariantSampleSortMode,
    default_direction: VariantSortDirection,
) -> VariantSortDirection {
    if menu.current_sort_mode != *mode {
        return default_direction;
    }
    match menu.current_sort_direction {
        VariantSortDirection::Ascending => VariantSortDirection::Descending,
        VariantSortDirection::Descending => VariantSortDirection::Ascending,
    }
}

#[allow(clippy::too_many_lines)]
fn variant_context_menu_contents(
    ui: &mut egui::Ui,
    menu: &VariantContextMenuState,
    action: &mut Option<VariantContextAction>,
) {
    let heading = menu
        .variant
        .as_ref()
        .map_or(menu.track_name.as_str(), |variant| variant.label.as_str());
    ui.label(egui::RichText::new(heading).strong());
    if let Some(sample) = &menu.sample_name {
        ui.small(format!("Sample: {sample}"));
    }
    ui.separator();
    if let Some(variant) = &menu.variant {
        if ui.button("Inspect variant in Properties").clicked() {
            *action = Some(VariantContextAction::InspectVariant(VariantSelection {
                track_id: menu.track_id,
                record_index: variant.record_index,
                sample_index: menu.sample_index,
            }));
            ui.close();
        }
        ui.separator();
    }
    let toggle_label = if menu.show_genotypes {
        "Hide genotypes"
    } else {
        "Show genotypes"
    };
    if ui
        .add_enabled(menu.has_samples, egui::Button::new(toggle_label))
        .clicked()
    {
        *action = Some(VariantContextAction::SetShowGenotypes {
            track_id: menu.track_id,
            show_genotypes: !menu.show_genotypes,
        });
        ui.close();
    }
    ui.menu_button("Display mode", |ui| {
        for (mode, label) in [
            (FeatureDisplayMode::Collapsed, "Collapsed"),
            (FeatureDisplayMode::Squished, "Squished"),
            (FeatureDisplayMode::Expanded, "Expanded"),
        ] {
            if ui
                .selectable_label(menu.display_mode == mode, label)
                .clicked()
            {
                *action = Some(VariantContextAction::SetDisplayMode {
                    track_id: menu.track_id,
                    display_mode: mode,
                });
                ui.close();
            }
        }
    });
    if !menu.has_samples {
        return;
    }
    ui.separator();
    let anchor = menu.variant.as_ref().map(|variant| VariantSampleSortLocus {
        contig: variant.contig.clone(),
        position: variant.position,
    });
    // Sorting at a variant needs one under the cursor; the other sorts work anywhere.
    if let Some(locus) = &anchor {
        for (mode, label, available, default_direction) in [
            (
                VariantSampleSortMode::GenotypeAtLocus,
                "Sort samples by genotype at this variant",
                true,
                VariantSortDirection::Ascending,
            ),
            (
                VariantSampleSortMode::DepthAtLocus,
                "Sort samples by depth (DP) at this variant",
                menu.has_dp,
                VariantSortDirection::Descending,
            ),
            (
                VariantSampleSortMode::QualityAtLocus,
                "Sort samples by quality (GQ) at this variant",
                menu.has_gq,
                VariantSortDirection::Descending,
            ),
        ] {
            if ui
                .add_enabled(available, egui::Button::new(label))
                .clicked()
            {
                let direction = next_sort_direction(menu, &mode, default_direction);
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort {
                        mode,
                        direction,
                        locus: Some(locus.clone()),
                        anchor: None,
                    },
                });
                ui.close();
            }
        }
    }
    if ui.button("Sort samples by name").clicked() {
        let mode = VariantSampleSortMode::SampleName;
        let direction = next_sort_direction(menu, &mode, VariantSortDirection::Ascending);
        *action = Some(VariantContextAction::SortSamples {
            track_id: menu.track_id,
            sort: VariantSampleSort {
                mode,
                direction,
                ..VariantSampleSort::default()
            },
        });
        ui.close();
    }
    if !menu.attribute_columns.is_empty() {
        ui.menu_button("Sort samples by attribute", |ui| {
            for column in &menu.attribute_columns {
                let active = matches!(
                    &menu.current_sort_mode,
                    VariantSampleSortMode::SampleAttribute { column: current, .. }
                        if current == column
                );
                if ui.selectable_label(active, column).clicked() {
                    // Choosing the column already sorted by flips its direction and keeps
                    // any tie-breaking columns set in track settings.
                    let (mode, direction) = if active {
                        (
                            menu.current_sort_mode.clone(),
                            next_sort_direction(
                                menu,
                                &menu.current_sort_mode,
                                VariantSortDirection::Ascending,
                            ),
                        )
                    } else {
                        (
                            VariantSampleSortMode::SampleAttribute {
                                column: column.clone(),
                                then_by: Vec::new(),
                            },
                            VariantSortDirection::Ascending,
                        )
                    };
                    *action = Some(VariantContextAction::SortSamples {
                        track_id: menu.track_id,
                        sort: VariantSampleSort {
                            mode,
                            direction,
                            ..VariantSampleSort::default()
                        },
                    });
                    ui.close();
                }
            }
        });
    }
    ui.menu_button("Group samples by", |ui| {
        for (grouping, label) in [
            (VariantGenotypeGrouping::SampleOrder, "None (sort order)"),
            (VariantGenotypeGrouping::Genotype, "Genotype at anchor"),
            (VariantGenotypeGrouping::Pedigree, "Pedigree"),
        ] {
            if ui
                .selectable_label(menu.current_grouping == grouping, label)
                .clicked()
            {
                *action = Some(VariantContextAction::SetGrouping {
                    track_id: menu.track_id,
                    grouping,
                    attribute_column: None,
                    anchor: anchor.clone(),
                });
                ui.close();
            }
        }
        if !menu.attribute_columns.is_empty() {
            ui.separator();
            for column in &menu.attribute_columns {
                let active = menu.current_grouping == VariantGenotypeGrouping::SampleAttribute
                    && menu.current_group_attribute.as_deref() == Some(column.as_str());
                if ui
                    .selectable_label(active, format!("Attribute: {column}"))
                    .clicked()
                {
                    *action = Some(VariantContextAction::SetGrouping {
                        track_id: menu.track_id,
                        grouping: VariantGenotypeGrouping::SampleAttribute,
                        attribute_column: Some(column.clone()),
                        anchor: None,
                    });
                    ui.close();
                }
            }
        }
    });
    if !menu.attribute_columns.is_empty() {
        ui.menu_button("Filter samples by attribute", |ui| {
            for (column, values) in menu.attribute_columns.iter().zip(&menu.attribute_values) {
                if values.is_empty() {
                    continue;
                }
                ui.menu_button(column, |ui| {
                    for value in values {
                        if ui.button(value).clicked() {
                            *action = Some(VariantContextAction::SetSampleFilter {
                                track_id: menu.track_id,
                                filter: Some(VariantSampleAttributeFilter {
                                    column: column.clone(),
                                    value: value.clone(),
                                    operator: VariantSampleAttributeOperator::Equals,
                                }),
                            });
                            ui.close();
                        }
                    }
                    if values.len() >= MAX_MENU_ATTRIBUTE_VALUES {
                        ui.small(
                            "More values and comparisons are in the track's Display settings.",
                        );
                    }
                });
            }
        });
    }
    if ui
        .add_enabled(
            menu.sample_filter_active,
            egui::Button::new("Clear sample filter"),
        )
        .clicked()
    {
        *action = Some(VariantContextAction::SetSampleFilter {
            track_id: menu.track_id,
            filter: None,
        });
        ui.close();
    }
    if ui.button("Reset sample order (file order)").clicked() {
        *action = Some(VariantContextAction::SortSamples {
            track_id: menu.track_id,
            sort: VariantSampleSort::default(),
        });
        ui.close();
    }
}
