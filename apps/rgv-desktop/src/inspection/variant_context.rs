use crate::Viewer;
use crate::action::Action;
use rgv_core::{
    FeatureDisplayMode, TrackId, TrackKind, VariantGenotypeGrouping, VariantSampleSort,
    VariantSampleSortLocus, VariantSampleSortMode, VariantSortDirection,
};
use rgv_engine::TrackSnapshotData;
use rgv_session::selection::VariantSelection;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VariantContextMenuState {
    pub(crate) track_id: TrackId,
    pub(crate) record_index: usize,
    pub(crate) sample_index: Option<usize>,
    pub(crate) variant_label: String,
    pub(crate) sample_name: Option<String>,
    pub(crate) contig: String,
    pub(crate) position: u64,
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
    pub(crate) screen_position: egui::Pos2,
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
    },
}

impl Viewer {
    /// Opens the right-click menu of the variant site or genotype cell under the cursor.
    pub(crate) fn open_variant_context_menu_at_cursor(&mut self) -> bool {
        if !self.cursor_over_unobstructed_genomic_canvas() {
            return false;
        }
        let Some(selection) = self.variant_at_cursor() else {
            return false;
        };
        let Some(track) = self
            .session
            .tracks
            .tracks()
            .iter()
            .find(|track| track.id == selection.track_id && track.kind == TrackKind::Variant)
        else {
            return false;
        };
        let Some(query) = self
            .session
            .panels
            .active()
            .track_snapshots
            .iter()
            .find(|snapshot| snapshot.id == selection.track_id)
            .and_then(|snapshot| match &snapshot.data {
                TrackSnapshotData::Variants(query) => Some(query.as_ref()),
                _ => None,
            })
        else {
            return false;
        };
        let Some(record) = query.records.get(selection.record_index) else {
            return false;
        };
        let variant_label = record.id.clone().unwrap_or_else(|| {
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
        });
        let sample_name = selection
            .sample_index
            .and_then(|index| query.header.samples.get(index).cloned());
        let has_dp = query.header.formats.iter().any(|f| f.id == "DP")
            || record
                .genotypes
                .iter()
                .any(|gt| gt.fields.iter().any(|f| f.key == "DP"));
        let has_gq = query.header.formats.iter().any(|f| f.id == "GQ")
            || record
                .genotypes
                .iter()
                .any(|gt| gt.fields.iter().any(|f| f.key == "GQ"));
        let attribute_columns = self
            .session
            .sample_metadata
            .as_ref()
            .map_or_else(Vec::new, |table| table.columns.clone());
        let scale = self.window.scale_factor().max(f64::EPSILON);
        self.variant_context_menu = Some(VariantContextMenuState {
            track_id: selection.track_id,
            record_index: selection.record_index,
            sample_index: selection.sample_index,
            variant_label,
            sample_name,
            contig: record.contig.clone(),
            position: record.start,
            display_mode: track.variant.display_mode,
            show_genotypes: track.variant.show_genotypes,
            has_samples: !query.header.samples.is_empty(),
            has_dp,
            has_gq,
            current_sort_mode: track.variant.sample_sort.mode.clone(),
            current_sort_direction: track.variant.sample_sort.direction,
            current_grouping: track.variant.genotype_grouping,
            current_group_attribute: track.variant.sample_group_attribute.clone(),
            attribute_columns,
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
            VariantContextAction::SortSamples { track_id, sort } => {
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
            } => {
                self.edit_variant_track_settings(track_id, |settings| {
                    settings.genotype_grouping = grouping;
                    if grouping == VariantGenotypeGrouping::SampleAttribute {
                        settings.sample_group_attribute = attribute_column;
                    }
                    if !settings.show_genotypes {
                        settings.show_genotypes = true;
                    }
                });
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
    .open_bool(&mut open)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .width(268.0)
    .show(|ui| {
        ui.set_min_width(268.0);
        ui.label(egui::RichText::new(&menu.variant_label).strong());
        if let Some(sample) = &menu.sample_name {
            ui.small(format!("Sample: {sample}"));
        }
        ui.separator();
        if ui.button("Inspect variant in Properties").clicked() {
            *action = Some(VariantContextAction::InspectVariant(VariantSelection {
                track_id: menu.track_id,
                record_index: menu.record_index,
                sample_index: menu.sample_index,
            }));
            ui.close();
        }
        ui.separator();
        let next_show = !menu.show_genotypes;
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
                show_genotypes: next_show,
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
        if menu.has_samples {
            ui.separator();
            let locus = VariantSampleSortLocus {
                contig: menu.contig.clone(),
                position: menu.position,
            };
            let next_direction =
                |mode: &VariantSampleSortMode, default_dir: VariantSortDirection| {
                    if menu.current_sort_mode == *mode {
                        match menu.current_sort_direction {
                            VariantSortDirection::Ascending => VariantSortDirection::Descending,
                            VariantSortDirection::Descending => VariantSortDirection::Ascending,
                        }
                    } else {
                        default_dir
                    }
                };
            if ui
                .button("Sort samples by genotype at this variant")
                .clicked()
            {
                let mode = VariantSampleSortMode::GenotypeAtLocus;
                let direction = next_direction(&mode, VariantSortDirection::Ascending);
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort {
                        mode,
                        direction,
                        locus: Some(locus.clone()),
                    },
                });
                ui.close();
            }
            if ui
                .add_enabled(
                    menu.has_dp,
                    egui::Button::new("Sort samples by depth (DP) at this variant"),
                )
                .clicked()
            {
                let mode = VariantSampleSortMode::DepthAtLocus;
                let direction = next_direction(&mode, VariantSortDirection::Descending);
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort {
                        mode,
                        direction,
                        locus: Some(locus.clone()),
                    },
                });
                ui.close();
            }
            if ui
                .add_enabled(
                    menu.has_gq,
                    egui::Button::new("Sort samples by quality (GQ) at this variant"),
                )
                .clicked()
            {
                let mode = VariantSampleSortMode::QualityAtLocus;
                let direction = next_direction(&mode, VariantSortDirection::Descending);
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort {
                        mode,
                        direction,
                        locus: Some(locus),
                    },
                });
                ui.close();
            }
            if ui.button("Sort samples by name").clicked() {
                let mode = VariantSampleSortMode::SampleName;
                let direction = next_direction(&mode, VariantSortDirection::Ascending);
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort {
                        mode,
                        direction,
                        locus: None,
                    },
                });
                ui.close();
            }
            if !menu.attribute_columns.is_empty() {
                ui.menu_button("Sort samples by attribute", |ui| {
                    for column in &menu.attribute_columns {
                        let mode = VariantSampleSortMode::SampleAttribute {
                            column: column.clone(),
                        };
                        let active = menu.current_sort_mode == mode;
                        if ui.selectable_label(active, column).clicked() {
                            let direction = next_direction(&mode, VariantSortDirection::Ascending);
                            *action = Some(VariantContextAction::SortSamples {
                                track_id: menu.track_id,
                                sort: VariantSampleSort {
                                    mode,
                                    direction,
                                    locus: None,
                                },
                            });
                            ui.close();
                        }
                    }
                });
            }
            ui.menu_button("Group samples by", |ui| {
                if ui
                    .selectable_label(
                        menu.current_grouping == VariantGenotypeGrouping::SampleOrder,
                        "None (sort order)",
                    )
                    .clicked()
                {
                    *action = Some(VariantContextAction::SetGrouping {
                        track_id: menu.track_id,
                        grouping: VariantGenotypeGrouping::SampleOrder,
                        attribute_column: None,
                    });
                    ui.close();
                }
                if ui
                    .selectable_label(
                        menu.current_grouping == VariantGenotypeGrouping::Genotype,
                        "Genotype at anchor",
                    )
                    .clicked()
                {
                    *action = Some(VariantContextAction::SetGrouping {
                        track_id: menu.track_id,
                        grouping: VariantGenotypeGrouping::Genotype,
                        attribute_column: None,
                    });
                    ui.close();
                }
                if ui
                    .selectable_label(
                        menu.current_grouping == VariantGenotypeGrouping::Pedigree,
                        "Pedigree",
                    )
                    .clicked()
                {
                    *action = Some(VariantContextAction::SetGrouping {
                        track_id: menu.track_id,
                        grouping: VariantGenotypeGrouping::Pedigree,
                        attribute_column: None,
                    });
                    ui.close();
                }
                if !menu.attribute_columns.is_empty() {
                    ui.separator();
                    for column in &menu.attribute_columns {
                        let active = menu.current_grouping
                            == VariantGenotypeGrouping::SampleAttribute
                            && menu.current_group_attribute.as_deref() == Some(column.as_str());
                        if ui
                            .selectable_label(active, format!("Attribute: {column}"))
                            .clicked()
                        {
                            *action = Some(VariantContextAction::SetGrouping {
                                track_id: menu.track_id,
                                grouping: VariantGenotypeGrouping::SampleAttribute,
                                attribute_column: Some(column.clone()),
                            });
                            ui.close();
                        }
                    }
                }
            });
            if ui.button("Reset sample order (file order)").clicked() {
                *action = Some(VariantContextAction::SortSamples {
                    track_id: menu.track_id,
                    sort: VariantSampleSort::default(),
                });
                ui.close();
            }
        }
    });
    if action.is_some() || !open || shown.is_none() {
        *state = None;
        context.request_repaint();
    }
}
