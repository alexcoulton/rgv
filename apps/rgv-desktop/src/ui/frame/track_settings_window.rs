//! The Display tab of the right-hand panel: settings for reference, alignment and auxiliary
//! tracks.

use crate::app::alignment_context::{
    AlignmentQuickPredicate, alignment_predicate_label, quick_alignment_predicate,
};
use crate::display::auxiliary::alignment_sort_position;
use crate::ui::alignment_settings::{
    alignment_style_controls, modification_code_label, modified_base_color_mode_label,
    palette_color32, read_base_display_mode_label,
};
use crate::ui::frame::ShellFrame;
use crate::ui::track_settings::{
    copy_number_track_settings_ui, display_section, gwas_track_settings_ui,
    interaction_track_settings_ui, mutation_track_settings_ui, quantitative_track_settings_ui,
    variant_track_settings_ui,
};
use crate::ui::{TrackFrameKey, TrackUiAction};
use crate::workspace::lists::sample_association_ui;
use crate::{MIN_VERTICAL_DENSITY, Viewer, ui};
use rgv_core::{
    AlignmentReadSampling, CoverageScaleTransform, FeatureDisplayMode, GeneticCode,
    InspectorActivation, JunctionDisplayMode, LandmarkAssetRole, LibraryStrandedness,
    ModifiedBaseColorMode, OverlappingMatePolicy, ReadBaseDisplayMode, ReadStackingMode,
    ReferenceTranslationFrame, SashimiCountMode, SashimiLabelMode, SashimiScaleMode, TrackId,
    TranscriptDisplay,
};
use rgv_layout::{AlignmentSortMode, MAX_HIDDEN_MODIFICATION_CODES};

impl Viewer {
    /// The Display tab's content for the track it is showing.
    pub(super) fn show_track_display_settings(
        &self,
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        key: TrackFrameKey,
    ) {
        match key {
            TrackFrameKey::Group { channel, id } => {
                Self::track_group_settings_ui(ui, channel, id);
            }
            TrackFrameKey::Reference => Self::reference_track_settings_ui(ui, st),
            TrackFrameKey::Alignment(id) if id == st.align.settings_alignment_id => {
                self.alignment_track_settings_ui(ui, st);
            }
            // The draft is prepared for the track a frame after it is chosen.
            TrackFrameKey::Alignment(_) => {}
            TrackFrameKey::Auxiliary(id) => Self::auxiliary_track_settings_ui(
                ui,
                st,
                id,
                self.session.tabs.current_splicing().is_some(),
            ),
        }
    }

    pub(super) fn track_group_settings_ui(ui: &mut egui::Ui, channel: ui::TrackPane, id: u32) {
        ui.heading(format!("{channel:?} track group {id}"));
        ui.label("Use the group eye to minimize or expand it, or right-click the group header to ungroup its tracks.");
    }

    pub(super) fn reference_track_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.heading("Reference sequence");
        ui.checkbox(&mut st.align.show_reference, "Show reference track");
        ui.checkbox(
            &mut st.align.reference_reverse_complement,
            "Display reverse strand",
        );
        ui.checkbox(
            &mut st.align.reference_show_soft_masking,
            "Show soft-masked bases (lowercase)",
        );
        ui.separator();
        ui.label("Translation frames");
        ui.horizontal_wrapped(|ui| {
            for frame in ReferenceTranslationFrame::ALL {
                let mut enabled = st.align.reference_translation_frames.contains(&frame);
                if ui.checkbox(&mut enabled, frame.label()).changed() {
                    if enabled {
                        st.align.reference_translation_frames.push(frame);
                    } else {
                        st.align
                            .reference_translation_frames
                            .retain(|candidate| *candidate != frame);
                    }
                }
            }
        });
        egui::ComboBox::from_label("Genetic code")
            .selected_text(genetic_code_label(st.align.reference_genetic_code))
            .width(260.0)
            .show_ui(ui, |ui| {
                for code in GeneticCode::ALL {
                    ui.selectable_value(
                        &mut st.align.reference_genetic_code,
                        code,
                        genetic_code_label(code),
                    );
                }
            })
            .response
            .on_hover_text(
                "Used for the translation frames and for amino acids in coding exons. With \
                 the standard code, a mitochondrial contig (chrM, MT) is read with the \
                 vertebrate mitochondrial code; any other choice applies to every contig.",
            );
        ui.label(
            "The FASTA is loaded independently of alignment files and stays pinned above the scrollable read stack.",
        );
    }

    /// The Display tab for the alignment track being edited: what it is, what a change applies
    /// to, then one folding section per question a user asks of a read track. A section for
    /// something the file does not have (modifications, pairs, splicing) is left out and named
    /// at the foot, where everything can be shown.
    #[allow(clippy::too_many_lines)]
    pub(super) fn alignment_track_settings_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        // What the file has been seen to hold. A section for something it lacks is left out.
        let track = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == st.align.settings_alignment_id);
        let has_modifications = !st.align.available_modification_codes.is_empty()
            || track.is_some_and(|track| track.modification_tags_observed());
        let has_pairs = st.align.pair_summary.eligible_proper_templates > 0
            || st.align.view_as_pairs
            || st.align.override_pair_bounds;
        let has_splicing = track.is_some_and(|track| track.junctions_observed());
        let show_all_id = egui::Id::new("display-panel-show-all-sections");
        let mut show_all = ui
            .data_mut(|data| data.get_temp::<bool>(show_all_id))
            .unwrap_or(false);
        // A file sits twice in the track list: its summaries under Annotations and its reads
        // under Read data. The tab shows the settings of the one it was opened from.
        let mut side = ui
            .data(|data| data.get_temp::<ui::AlignmentDisplaySide>(ui::alignment_display_side_id()))
            .unwrap_or_default();

        ui.strong(st.align.alignment_name.clone());
        ui.weak(alignment_track_description(
            has_pairs,
            &st.align.available_modification_codes,
        ));
        ui.add_space(4.0);
        // A splicing comparison draws its own picture from counts: of this track's settings
        // only the filters, which decide what is counted, and its name mean anything there.
        if self.session.tabs.current_splicing().is_some() {
            ui.weak(
                "In a splicing comparison only the filters apply: they decide which reads \
                 are counted, and a change counts the row again. How this track is drawn in \
                 a tab of tracks is set from that tab.",
            );
            ui.separator();
            display_section(ui, "comparison-filters", "Filters", "", true, |ui| {
                self.filters_section_ui(ui, st);
            });
            display_section(ui, "comparison-track", "Track", "", false, |ui| {
                Self::track_identity_section_ui(ui, st);
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Settings for");
            ui.selectable_value(
                &mut side,
                ui::AlignmentDisplaySide::Summaries,
                "Coverage and summaries",
            )
            .on_hover_text("The file's sub-layers under Annotations");
            ui.selectable_value(&mut side, ui::AlignmentDisplaySide::Reads, "Reads")
                .on_hover_text("The file's reads under Read data, and the filters on them");
        });
        if self.session.alignment_tracks.len() > 1 {
            let linked = self.session.track_presentation.tracks_linked;
            ui.horizontal_wrapped(|ui| {
                ui.label("Changes apply to");
                if ui.selectable_label(!linked, "This track").clicked() && linked {
                    st.nav.toggle_tracks_linked_requested = true;
                }
                if ui
                    .selectable_label(
                        linked,
                        format!("All {} read tracks", self.session.alignment_tracks.len()),
                    )
                    .on_hover_text(
                        "Every read track takes this track's appearance as you change it. \
                         Each keeps its own filters.",
                    )
                    .clicked()
                    && !linked
                {
                    st.nav.toggle_tracks_linked_requested = true;
                }
            });
        }
        Self::selected_tracks_settings_ui(ui, st);
        ui.add_space(4.0);
        ui.separator();

        // Filters beyond the two every new track starts with (duplicates and reads that failed
        // quality checks are hidden). Those are the ordinary state, not something to point out.
        let view = &st.align.settings_filters.alignment_view_filter;
        let standard = usize::from(view.hides_flag(rgv_core::AlignmentFlagPredicate::Duplicate))
            + usize::from(view.hides_flag(rgv_core::AlignmentFlagPredicate::FailedQualityControl));
        let active_filters = view.all.len().saturating_sub(standard)
            + usize::from(st.align.minimum_mapq > 0)
            + usize::from(!st.align.filter_expression.trim().is_empty());
        let mut hidden = Vec::new();
        match side {
            ui::AlignmentDisplaySide::Summaries => {
                // Filters are set on the reads; what is counted here follows them.
                if active_filters > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(match active_filters {
                            1 => "1 read filter is affecting these summaries.".to_owned(),
                            count => format!("{count} read filters are affecting these summaries."),
                        });
                        if ui.link("Show filters").clicked() {
                            side = ui::AlignmentDisplaySide::Reads;
                        }
                    });
                    ui.separator();
                }
                let scale = if st.align.use_fixed_coverage_scale {
                    format!("Fixed to {}×", st.align.coverage_scale_maximum)
                } else {
                    "Automatic scale".to_owned()
                };
                display_section(ui, "coverage", "Coverage", &scale, true, |ui| {
                    ui.checkbox(&mut st.align.show_coverage, "Show coverage");
                    self.coverage_scale_settings_ui(ui, st);
                    ui.add_space(4.0);
                    Self::coverage_counting_settings_ui(ui, st);
                });
                if has_modifications || show_all {
                    let summary = if st.align.show_modification_frequency {
                        "Shown"
                    } else {
                        "Hidden"
                    };
                    display_section(
                        ui,
                        "modification-summary",
                        "Modification summary",
                        summary,
                        has_modifications,
                        |ui| {
                            ui.checkbox(
                                &mut st.align.show_modification_frequency,
                                "Show the modification summary",
                            );
                            Self::modification_summary_settings_ui(ui, st);
                            ui.weak(
                                "Which calls count (confidence, CpG sites only) is set with \
                                 the reads, under Modifications.",
                            );
                        },
                    );
                } else {
                    hidden.push("Modification summary");
                }
                if has_splicing || show_all {
                    let summary = if st.align.show_junctions {
                        "Shown"
                    } else {
                        "Hidden"
                    };
                    display_section(ui, "splicing", "Splice junctions", summary, false, |ui| {
                        ui.checkbox(&mut st.align.show_junctions, "Show splice junctions");
                        if st.align.show_junctions {
                            Self::splicing_section_ui(ui, st);
                        }
                    });
                } else {
                    hidden.push("Splice junctions");
                }
                display_section(ui, "summary-track", "Track", "", false, |ui| {
                    Self::track_identity_section_ui(ui, st);
                    ui.checkbox(&mut st.align.show_reference, "Reference sequence");
                });
            }
            ui::AlignmentDisplaySide::Reads => {
                Self::alignment_preset_settings_ui(ui, st);
                ui.separator();
                let density = if st.align.alignment_density >= 0.99 {
                    "Expanded"
                } else if st.align.alignment_density <= MIN_VERTICAL_DENSITY + 0.01 {
                    "Collapsed"
                } else {
                    "Squished"
                };
                display_section(ui, "reads", "Reads", density, false, |ui| {
                    ui.checkbox(&mut st.align.show_reads, "Show reads");
                    self.reads_section_ui(ui, st);
                });
                if has_pairs || show_all {
                    let summary = if st.align.view_as_pairs {
                        "Mates joined"
                    } else {
                        "Mates separate"
                    };
                    display_section(ui, "pairs", "Pairs", summary, false, |ui| {
                        Self::pairs_section_ui(ui, st);
                    });
                } else {
                    hidden.push("Pairs");
                }
                let bases = format!(
                    "{} · indels ≥ {} bp",
                    read_base_display_mode_label(st.align.read_base_display_mode),
                    st.align.minimum_indel_size
                );
                display_section(ui, "bases", "Bases and variants", &bases, true, |ui| {
                    Self::bases_section_ui(ui, st);
                });
                if has_modifications || show_all {
                    let summary = if st.align.show_modified_bases {
                        "Shown on reads"
                    } else {
                        "Hidden on reads"
                    };
                    display_section(
                        ui,
                        "modifications",
                        "Modifications",
                        summary,
                        has_modifications,
                        |ui| {
                            Self::modifications_section_ui(ui, st);
                        },
                    );
                } else {
                    hidden.push("Modifications");
                }
                let filters = match active_filters {
                    0 => "Standard".to_owned(),
                    count => format!("{count} added"),
                };
                display_section(ui, "filters", "Filters", &filters, false, |ui| {
                    ui.weak(
                        "Which reads count. Coverage and the other summaries follow these too.",
                    );
                    self.filters_section_ui(ui, st);
                });
                display_section(ui, "advanced", "Advanced", "", false, |ui| {
                    Self::advanced_section_ui(ui, st);
                });
            }
        }

        if !hidden.is_empty() || show_all {
            ui.add_space(6.0);
            if !show_all {
                ui.weak(format!(
                    "Not shown, because this file has none: {}.",
                    hidden.join(", ")
                ));
            }
            ui.checkbox(&mut show_all, "Show every section");
        }
        ui.data_mut(|data| {
            data.insert_temp(show_all_id, show_all);
            data.insert_temp(ui::alignment_display_side_id(), side);
        });
    }

    /// Presets: apply one to this track, save this track's settings under a name, choose the
    /// default for new tracks, delete a saved one, and move presets between machines as files.
    pub(super) fn alignment_preset_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        use super::state::PresetRequest;
        egui::CollapsingHeader::new("Presets")
            .id_salt("alignment-presets")
            .show(ui, |ui| {
                let built_in = |name: &str| rgv_core::BUILT_IN_ALIGNMENT_PRESETS.contains(&name);
                let chosen_id = ui.id().with("chosen-preset");
                let mut chosen = ui
                    .data_mut(|data| data.get_temp::<String>(chosen_id))
                    .filter(|name| st.align.preset_names.contains(name))
                    .or_else(|| st.align.preset_names.first().cloned())
                    .unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("alignment-preset-choice")
                        .selected_text(chosen.clone())
                        .show_ui(ui, |ui| {
                            for name in &st.align.preset_names {
                                ui.selectable_value(&mut chosen, name.clone(), name);
                            }
                        });
                    if ui.button("Apply to this track").clicked() {
                        st.align.preset_request = Some(PresetRequest::Apply(chosen.clone()));
                    }
                    if ui.button("Export").clicked() {
                        st.align.preset_request = Some(PresetRequest::Export(chosen.clone()));
                    }
                    if ui
                        .add_enabled(!built_in(&chosen), egui::Button::new("Delete"))
                        .clicked()
                    {
                        st.align.preset_request = Some(PresetRequest::Delete(chosen.clone()));
                    }
                });
                ui.data_mut(|data| data.insert_temp(chosen_id, chosen));
                let name_id = ui.id().with("new-preset-name");
                let mut name = ui
                    .data_mut(|data| data.get_temp::<String>(name_id))
                    .unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .hint_text("Name for a new preset")
                            .desired_width(180.0),
                    );
                    let usable = !name.trim().is_empty() && !built_in(name.trim());
                    if ui
                        .add_enabled(usable, egui::Button::new("Save this track's settings"))
                        .clicked()
                    {
                        st.align.preset_request = Some(PresetRequest::Save(name.trim().to_owned()));
                        name.clear();
                    }
                    if ui.button("Import").clicked() {
                        st.align.preset_request = Some(PresetRequest::Import);
                    }
                });
                ui.data_mut(|data| data.insert_temp(name_id, name));
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label("New tracks start with");
                    let mut default = st.align.default_preset.clone();
                    egui::ComboBox::from_id_salt("alignment-preset-default")
                        .selected_text(
                            default
                                .clone()
                                .unwrap_or_else(|| "Standard settings".to_owned()),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut default, None, "Standard settings");
                            for name in &st.align.preset_names {
                                ui.selectable_value(&mut default, Some(name.clone()), name);
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    if default != st.align.default_preset {
                        st.align.preset_request = Some(PresetRequest::SetDefault(default));
                    }
                });
            });
    }

    /// With colour by tag: the values reads are classed by (IGV's tag value list).
    pub(super) fn alignment_tag_value_list_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if !matches!(st.align.color_mode, rgv_core::AlignmentColorMode::Tag(_)) {
            return;
        }
        let mut text = st.align.settings_filters.color_tag_values.join(", ");
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Colour by which value the tag contains");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("values, separated by commas")
                        .desired_width(180.0),
                )
                .labelled_by(label.id)
                .on_hover_text(
                    "Reads are coloured by the first of these values their tag's value contains, \
                     and reads containing none share one more colour. Leave empty to colour by \
                     the whole value.",
                );
            if response.changed() {
                st.align.settings_filters.color_tag_values = text
                    .split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
        });
    }

    /// Which SAM tags the read inspector leaves out of its tag list (all tracks).
    pub(super) fn hidden_read_tags_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        use super::state::PresetRequest;
        let id = ui.id().with("hidden-read-tags");
        let mut text = ui
            .data_mut(|data| data.get_temp::<String>(id))
            .unwrap_or_else(|| st.align.hidden_read_tags.clone());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Tags hidden in read details");
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("for example SA, MD, MM, ML")
                    .desired_width(160.0),
            )
            .labelled_by(label.id)
            .on_hover_text(
                "Two-character SAM tags the read inspector does not list, for every track. \
                 Long tags such as SA, MD, MM and ML are the usual ones to hide.",
            );
            if ui
                .add_enabled(
                    text != st.align.hidden_read_tags,
                    egui::Button::new("Apply"),
                )
                .clicked()
            {
                st.align.preset_request = Some(PresetRequest::SetHiddenTags(text.clone()));
            }
        });
        ui.data_mut(|data| data.insert_temp(id, text));
    }

    /// Actions on several selected alignment tracks at once; nothing while one is selected.
    #[allow(clippy::too_many_lines)]
    fn selected_tracks_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if st.align.bulk_alignment_ids.len() > 1 {
            ui.label(format!(
                "{} alignment tracks selected",
                st.align.bulk_alignment_ids.len()
            ));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Group selected tracks").clicked()
                    && let Some(pane) = st.align.bulk_alignment_pane
                {
                    st.tracks
                        .track_ui_actions
                        .push(TrackUiAction::GroupSelectedTracks(pane));
                }
                if let Some(group) = &st.layout.bulk_alignment_group {
                    if ui
                        .button(if group.collapsed {
                            "Expand group"
                        } else {
                            "Minimize group"
                        })
                        .clicked()
                    {
                        st.tracks
                            .track_ui_actions
                            .push(TrackUiAction::ToggleTrackGroup(group.pane, group.id));
                    }
                    if ui.button("Ungroup").clicked() {
                        st.tracks
                            .track_ui_actions
                            .push(TrackUiAction::UngroupTracks(group.pane, group.id));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Show all").clicked() {
                    st.align.bulk_alignment_visibility = Some(true);
                }
                if ui.button("Hide all").clicked() {
                    st.align.bulk_alignment_visibility = Some(false);
                }
                if ui.button("Expand all").clicked() {
                    st.align.bulk_alignment_collapsed = Some(false);
                }
                if ui.button("Collapse all").clicked() {
                    st.align.bulk_alignment_collapsed = Some(true);
                }
            });
            if ui
                .button("Apply compatible appearance to selected tracks")
                .on_hover_text(
                    "Copies display, grouping, pairing, and modification appearance. Sample filters and record caps stay independent.",
                )
                .clicked()
            {
                st.align.apply_bulk_alignment_appearance = true;
            }
        }
    }

    /// The track's name, sample, height and whether its content is shown.
    fn track_identity_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Name");
            ui.text_edit_singleline(&mut st.align.alignment_name)
                .labelled_by(label.id);
        });
        sample_association_ui(
            ui,
            &mut st.align.edited_track_sample_key,
            st.lists.sample_metadata.as_ref(),
        );
        if ui
            .checkbox(&mut st.align.alignment_visible, "Show this track")
            .changed()
        {
            st.align.alignment_collapsed = !st.align.alignment_visible;
        }
        ui.add(egui::Slider::new(&mut st.align.alignment_height, 40.0..=1_200.0).text("Height"));
    }

    /// The coverage scale: automatic or fixed, and its transform.
    #[allow(clippy::too_many_lines)]
    fn coverage_scale_settings_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.checkbox(
            &mut st.align.use_fixed_coverage_scale,
            "Fixed coverage scale",
        );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Coverage transform");
            egui::ComboBox::from_id_salt("coverage-scale-transform")
                .selected_text(match st.align.coverage_scale_transform {
                    CoverageScaleTransform::Linear => "Linear",
                    CoverageScaleTransform::SquareRoot => "Square root",
                    CoverageScaleTransform::Logarithmic => "Logarithmic",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.coverage_scale_transform,
                        CoverageScaleTransform::Linear,
                        "Linear",
                    );
                    ui.selectable_value(
                        &mut st.align.coverage_scale_transform,
                        CoverageScaleTransform::SquareRoot,
                        "Square root",
                    );
                    ui.selectable_value(
                        &mut st.align.coverage_scale_transform,
                        CoverageScaleTransform::Logarithmic,
                        "Logarithmic",
                    );
                })
                .response
                .labelled_by(label.id);
        });
        if st.align.use_fixed_coverage_scale {
            ui.horizontal_wrapped(|ui| {
                ui.label("Coverage maximum");
                ui.add(
                    egui::DragValue::new(&mut st.align.coverage_scale_maximum)
                        .range(1..=10_000_000)
                        .suffix("×"),
                );
            });
        } else if let Some(maximum) = self
            .session
            .alignment_tracks
            .iter()
            .find(|track| track.config.id == st.align.settings_alignment_id)
            .and_then(|track| {
                self.presented_alignment_lane(st.snapshot.active_panel_id, track.config.id)
            })
            .and_then(|presented| presented.lane.snapshot.as_ref())
            .and_then(|snapshot| {
                snapshot
                    .summaries()
                    .maximum_depth(self.session.panels.active().viewport.interval())
                    .ok()
            })
        {
            ui.small(format!("Coverage autoscale: current maximum {}×", maximum));
        }
    }

    /// What coverage counts and colours: the thresholds for marking an allele, the centre line
    /// and how the two mates of a pair are counted where they overlap.
    fn coverage_counting_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Minimum base quality");
            ui.add(egui::Slider::new(
                &mut st.align.minimum_base_quality,
                0..=60,
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Minimum allele fraction");
            ui.add(
                egui::Slider::new(&mut st.align.minimum_allele_fraction, 0.0..=1.0)
                    .fixed_decimals(2),
            );
        });
        ui.checkbox(
            &mut st.align.quality_weighted_alleles,
            "Weight allele colours by base quality",
        );
        ui.checkbox(
            &mut st.align.show_coverage_center_line,
            "Show coverage centre line",
        );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Overlapping mates in pileup");
            egui::ComboBox::from_id_salt("overlapping-mate-policy")
                .selected_text(match st.align.overlapping_mate_policy {
                    OverlappingMatePolicy::CountOnce => "Count once",
                    OverlappingMatePolicy::CountBoth => "Count both",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.overlapping_mate_policy,
                        OverlappingMatePolicy::CountOnce,
                        "Count once (leftmost end)",
                    );
                    ui.selectable_value(
                        &mut st.align.overlapping_mate_policy,
                        OverlappingMatePolicy::CountBoth,
                        "Count both ends",
                    );
                })
                .response
                .labelled_by(label.id);
        });
    }

    /// Which modification the summary sub-layer plots, when the file carries more than one.
    fn modification_summary_settings_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if st.align.available_modification_codes.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("Modifications lane plots");
                let name = |code: Option<rgv_hts::ModificationCode>| {
                    code.map_or_else(
                        || "Automatic (5mC)".to_owned(),
                        rgv_render::modification_style::modification_code_name,
                    )
                };
                egui::ComboBox::from_id_salt("modification-lane-code")
                    .selected_text(name(st.align.modification_lane_code))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.align.modification_lane_code, None, name(None));
                        for code in st.align.available_modification_codes.clone() {
                            ui.selectable_value(
                                &mut st.align.modification_lane_code,
                                Some(code),
                                name(Some(code)),
                            );
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        }
    }

    /// How reads are drawn and arranged: row height, colour, grouping, sorting, stacking, sampling and linking.
    #[allow(clippy::too_many_lines)]
    fn reads_section_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Row height");
            if ui.button("Expanded").clicked() {
                st.align.alignment_density = 1.0;
            }
            if ui.button("Squished").clicked() {
                st.align.alignment_density = 0.55;
            }
            if ui.button("Collapsed").clicked() {
                st.align.alignment_density = MIN_VERTICAL_DENSITY;
            }
            ui.small(format!("{:.2}×", st.align.alignment_density));
        });
        alignment_style_controls(
            ui,
            &mut st.align.color_mode,
            &mut st.align.group_mode,
            &mut st.align.group_order,
            &mut st.align.sort_mode,
            &mut st.align.sort_order,
            &mut st.align.style_tag_editor,
        );
        if st.align.sort_mode == AlignmentSortMode::Base {
            let anchor = st.align.settings_filters.alignment_sort_anchor.or_else(|| {
                alignment_sort_position(
                    AlignmentSortMode::Base,
                    None,
                    self.session.panels.active().viewport,
                )
            });
            if let Some(anchor) = anchor {
                ui.small(format!(
                    "Base-sort anchor: {}:{}",
                    self.session.panels.active().contig_name,
                    anchor.saturating_add(1)
                ));
            }
        }
        Self::alignment_tag_value_list_settings_ui(ui, st);
        mapping_quality_display_ui(ui, &mut st.align.mapping_quality_display);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Read stacking");
            egui::ComboBox::from_id_salt("read-stacking-mode")
                .selected_text(match st.align.read_stacking_mode {
                    ReadStackingMode::Stable => "Stable across navigation",
                    ReadStackingMode::Compact => "Compact each view",
                    ReadStackingMode::Igv => "As IGV packs",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.read_stacking_mode,
                        ReadStackingMode::Stable,
                        "Stable across navigation",
                    )
                    .on_hover_text(
                        "Builds an organised row architecture and keeps each read on its row",
                    );
                    ui.selectable_value(
                        &mut st.align.read_stacking_mode,
                        ReadStackingMode::Compact,
                        "Compact each view",
                    )
                    .on_hover_text(
                        "Rebuilds the current view for density; reads may move while navigating",
                    );
                    ui.selectable_value(
                        &mut st.align.read_stacking_mode,
                        ReadStackingMode::Igv,
                        "As IGV packs",
                    )
                    .on_hover_text(
                        "Packs rows by IGV's rule over the reads IGV would have loaded, for \
                         comparing the two side by side",
                    );
                })
                .response
                .labelled_by(label.id);
            if st.align.read_stacking_mode == ReadStackingMode::Stable
                && ui
                    .button("Rebuild stable architecture")
                    .on_hover_text(
                        "Use the current known neighbourhood as a new organised stable baseline",
                    )
                    .clicked()
            {
                st.align.compact_repack_requested = true;
            }
        });
        ui.small(match st.align.read_stacking_mode {
            ReadStackingMode::Stable => {
                "Builds an organised row architecture and keeps each read on its row."
            }
            ReadStackingMode::Compact => {
                "Rebuilds the current view for density; reads may move while navigating."
            }
            ReadStackingMode::Igv => {
                "Rows as IGV packs them for the same jump. Rows change when IGV would reload."
            }
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Read display");
            let mut downsampled = st.align.read_sampling.is_downsampled();
            egui::ComboBox::from_id_salt("read-sampling-mode")
                .selected_text(if downsampled {
                    "Downsampled"
                } else {
                    "Complete"
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut downsampled, true, "Downsampled")
                        .on_hover_text(
                            "Shows a stable subset of reads in deep regions; coverage always counts every read",
                        );
                    ui.selectable_value(&mut downsampled, false, "Complete")
                        .on_hover_text(
                            "Shows every read, or none above the complete-read limit",
                        );
                })
                .response
                .labelled_by(label.id);
            if downsampled != st.align.read_sampling.is_downsampled() {
                st.align.read_sampling = if downsampled {
                    AlignmentReadSampling::downsampled_default()
                } else {
                    AlignmentReadSampling::Complete
                };
            }
            if let AlignmentReadSampling::Downsampled {
                window_bases,
                maximum_reads,
            } = &mut st.align.read_sampling
            {
                ui.add(
                    egui::DragValue::new(maximum_reads)
                        .range(
                            1..=AlignmentReadSampling::MAXIMUM_READS_PER_WINDOW,
                        )
                        .suffix(" reads"),
                );
                ui.label("per");
                ui.add(
                    egui::DragValue::new(window_bases)
                        .range(1..=AlignmentReadSampling::MAXIMUM_WINDOW_BASES)
                        .suffix(" bp"),
                );
            }
        });
        ui.small(if st.align.read_sampling.is_downsampled() {
            "Deep regions show a stable subset of reads. Coverage, alleles and junctions count every read."
        } else {
            "Every read is shown; regions above the complete-read limit show coverage only."
        });
        ui.checkbox(&mut st.align.one_alignment_per_row, "One alignment per row")
            .on_hover_text(
                "Every read (or pair) gets a row of its own instead of sharing rows end to end.",
            );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Link reads");
            let name = |linking: rgv_core::ReadLinking| match linking {
                rgv_core::ReadLinking::None => "Not linked".to_owned(),
                rgv_core::ReadLinking::ReadName => "By read name".to_owned(),
                rgv_core::ReadLinking::Tag(tag) => {
                    format!("By tag {}", String::from_utf8_lossy(&tag))
                }
            };
            let linking = &mut st.align.settings_filters.read_linking;
            let mut choices = vec![
                rgv_core::ReadLinking::None,
                rgv_core::ReadLinking::ReadName,
                rgv_core::ReadLinking::Tag(*b"BX"),
                rgv_core::ReadLinking::Tag(*b"MI"),
            ];
            // A tag set elsewhere (the read menu or automation) stays selectable.
            if !choices.contains(linking) {
                choices.push(*linking);
            }
            egui::ComboBox::from_id_salt("read-linking")
                .selected_text(name(*linking))
                .show_ui(ui, |ui| {
                    for choice in choices {
                        ui.selectable_value(linking, choice, name(choice));
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text(
                    "Join the parts of a split read (by name) or the reads of a barcode or \
                     molecule (by tag) on one row with a line across each gap.",
                );
        });
    }

    /// Paired-end display: mates on one row, insert-size bounds and overlapping mates.
    #[allow(clippy::too_many_lines)]
    fn pairs_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.checkbox(&mut st.align.view_as_pairs, "View as pairs")
            .on_hover_text(
                "Pack primary ends with the same read name on one row and select them as one template",
            );
        ui.checkbox(
            &mut st.align.flag_unmapped_mate,
            "Outline reads with an unmapped mate",
        );
        ui.checkbox(
            &mut st.align.override_pair_bounds,
            "Set expected insert-size bounds",
        );
        if st.align.override_pair_bounds {
            ui.horizontal_wrapped(|ui| {
                ui.label("Expected insert size");
                ui.add(
                    egui::DragValue::new(&mut st.align.minimum_template_length)
                        .range(0..=10_000_000)
                        .suffix(" bp min"),
                );
                ui.add(
                    egui::DragValue::new(&mut st.align.maximum_template_length)
                        .range(0..=10_000_000)
                        .suffix(" bp max"),
                );
            });
        }
        if let Some(percentiles) = st.align.template_length_percentiles {
            let (minimum, maximum) = (
                percentiles.minimum.unwrap_or_default(),
                percentiles.maximum.unwrap_or_default(),
            );
            if ui
                .button(format!(
                    "Use this view's 0.5–99.5 percentiles ({minimum}–{maximum} bp)"
                ))
                .on_hover_text(
                    "Store the template lengths at IGV's insert-size percentiles as this track's expected bounds. They then stay fixed as you navigate.",
                )
                .clicked()
            {
                st.align.override_pair_bounds = true;
                st.align.minimum_template_length = minimum;
                st.align.maximum_template_length = maximum;
            }
        }
        if let Some(bounds) = st.align.pair_summary.inferred_bounds {
            ui.small(format!(
                "Inferred from {} of {} proper templates: median {} bp, expected {}–{} bp{}",
                st.align.pair_summary.sampled_templates,
                st.align.pair_summary.eligible_proper_templates,
                st.align
                    .pair_summary
                    .median_template_length
                    .unwrap_or_default(),
                bounds.minimum.unwrap_or_default(),
                bounds.maximum.unwrap_or_default(),
                if st.align.pair_summary.all_eligible_records {
                    ""
                } else {
                    " (incomplete query)"
                },
            ));
        } else {
            ui.small(format!(
                "Insert-size inference unavailable: {} proper templates ({} required)",
                st.align.pair_summary.sampled_templates,
                rgv_hts::MIN_TEMPLATE_LENGTH_SAMPLES,
            ));
        }
    }

    /// Bases drawn on reads, and the smallest insertions, deletions and clips marked.
    #[allow(clippy::too_many_lines)]
    fn bases_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Bases drawn");
            egui::ComboBox::from_id_salt("read-base-display-mode")
                .selected_text(read_base_display_mode_label(
                    st.align.read_base_display_mode,
                ))
                .show_ui(ui, |ui| {
                    for mode in [
                        ReadBaseDisplayMode::Mismatches,
                        ReadBaseDisplayMode::All,
                        ReadBaseDisplayMode::Hidden,
                    ] {
                        ui.selectable_value(
                            &mut st.align.read_base_display_mode,
                            mode,
                            read_base_display_mode_label(mode),
                        );
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.checkbox(
            &mut st.align.shade_read_bases_by_quality,
            "Shade read bases by quality",
        );
        ui.checkbox(&mut st.align.quick_consensus, "Quick consensus")
            .on_hover_text(
                "On the reads, show a mismatch only where its position's alternate alleles reach the coverage allele-fraction threshold. Isolated sequencing errors are hidden.",
            );
        if st.align.shade_read_bases_by_quality {
            let shading = &mut st.align.base_quality_shading;
            ui.horizontal_wrapped(|ui| {
                ui.label("faintest below quality");
                ui.add(egui::DragValue::new(&mut shading.minimum).range(0..=92));
                ui.label("solid from");
                ui.add(egui::DragValue::new(&mut shading.maximum).range(1..=93));
            });
            shading.maximum = shading.maximum.max(1);
            shading.minimum = shading.minimum.min(shading.maximum - 1);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Show indels ≥");
            ui.add(
                egui::Slider::new(&mut st.align.minimum_indel_size, 1..=10_000)
                    .logarithmic(true)
                    .suffix(" bp"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Mark clips ≥");
            ui.add(
                egui::Slider::new(&mut st.align.minimum_clip_size, 1..=10_000)
                    .logarithmic(true)
                    .suffix(" bp"),
            );
        });
        ui.checkbox(
            &mut st.align.show_soft_clipped_bases,
            "Show soft-clipped bases",
        )
        .on_hover_text("Drawn faintly beyond the cut edge when zoomed in to bases.");
        ui.horizontal_wrapped(|ui| {
            ui.label("Label events ≥");
            ui.add(
                egui::Slider::new(&mut st.align.minimum_event_label_size, 1..=10_000)
                    .logarithmic(true)
                    .suffix(" bp"),
            );
        });
    }

    /// Base modifications on reads and in the summary lane.
    #[allow(clippy::too_many_lines)]
    fn modifications_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.checkbox(
            &mut st.align.show_modified_bases,
            "Show modifications on reads",
        );
        ui.checkbox(
            &mut st.align.settings_filters.modification_cpg_only,
            "CpG sites only",
        );
        ui.checkbox(
            &mut st.align.settings_filters.modification_strands,
            "Split by strand (forward above, reverse below)",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Call confidence ≥");
            ui.add(
                egui::Slider::new(&mut st.align.minimum_modification_probability, 0..=255)
                    .suffix(" / 255"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Modification colours");
            egui::ComboBox::from_id_salt("modified-base-color-mode")
                .selected_text(modified_base_color_mode_label(
                    st.align.modified_base_color_mode,
                ))
                .show_ui(ui, |ui| {
                    for mode in [
                        ModifiedBaseColorMode::ByType,
                        ModifiedBaseColorMode::Mono,
                        ModifiedBaseColorMode::ModifiedVsUnmodified,
                    ] {
                        if ui
                            .selectable_value(
                                &mut st.align.modified_base_color_mode,
                                mode,
                                modified_base_color_mode_label(mode),
                            )
                            .clicked()
                            && mode == ModifiedBaseColorMode::ModifiedVsUnmodified
                        {
                            // That colouring always draws unmodified calls.
                            st.align.show_unmodified_calls = true;
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Modification display");
            egui::ComboBox::from_id_salt("modification-display")
                .selected_text(modification_display_label(st.align.show_unmodified_calls))
                .show_ui(ui, |ui| {
                    for two_colour in [false, true] {
                        ui.selectable_value(
                            &mut st.align.show_unmodified_calls,
                            two_colour,
                            modification_display_label(two_colour),
                        );
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text(rgv_render::modification_style::modification_legend_help(
                    st.align.show_unmodified_calls,
                ));
        });
        if !st.align.available_modification_codes.is_empty() {
            ui.label("Modification legend and visibility")
                .on_hover_text(rgv_render::modification_style::modification_legend_help(
                    st.align.show_unmodified_calls,
                ));
            let palette = *crate::theme::active().palette();
            let swatch = |ui: &mut egui::Ui, token| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 1.0, palette_color32(&palette, token));
            };
            for code in &st.align.available_modification_codes {
                let mut visible = !st.align.hidden_modification_codes.contains(code);
                let name = rgv_render::modification_style::modification_code_name(*code);
                let written = modification_code_label(*code);
                let label = if name == written {
                    name
                } else {
                    format!("{name} ({written})")
                };
                let token = match st.align.modified_base_color_mode {
                    ModifiedBaseColorMode::ByType => {
                        rgv_render::modification_style::modification_type_token(*code)
                    }
                    ModifiedBaseColorMode::Mono | ModifiedBaseColorMode::ModifiedVsUnmodified => {
                        rgv_render::palette::PaletteToken::MODIFICATION_5MC
                    }
                };
                let changed = ui
                    .horizontal(|ui| {
                        swatch(ui, token);
                        ui.checkbox(&mut visible, label).changed()
                    })
                    .inner;
                if changed {
                    if visible {
                        st.align
                            .hidden_modification_codes
                            .retain(|candidate| candidate != code);
                    } else if st.align.hidden_modification_codes.len()
                        < MAX_HIDDEN_MODIFICATION_CODES
                    {
                        st.align.hidden_modification_codes.push(*code);
                    }
                }
            }
            if st.align.show_unmodified_calls {
                ui.horizontal_wrapped(|ui| {
                    swatch(
                        ui,
                        rgv_render::palette::PaletteToken::MODIFICATION_UNMODIFIED,
                    );
                    ui.label("unmodified (no modification is likelier)");
                });
            } else {
                ui.small("Unmodified calls are not drawn; switch to 2-colour to show them.");
            }
            ui.small(
                "Colour strength is the call probability (ML): faint cells are low-confidence \
                 calls. Reads without MM/ML tags are drawn normally.",
            );
        }
    }

    /// Splice junction thresholds and the sashimi lane's appearance.
    #[allow(clippy::too_many_lines)]
    fn splicing_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Junction depth ≥");
            ui.add(
                egui::DragValue::new(&mut st.align.minimum_junction_depth)
                    .range(1..=1_000_000)
                    .suffix(" reads"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("and ≥");
            ui.add(
                egui::DragValue::new(
                    &mut st
                        .align
                        .settings_filters
                        .junction_relative_threshold_percent,
                )
                .range(0.0..=100.0)
                .speed(0.1)
                .max_decimals(1)
                .suffix(" %"),
            );
            ui.label("of the strongest junction at a shared splice site");
        });
        ui.checkbox(
            &mut st.align.settings_filters.show_all_junctions,
            "Show all junctions (ignore both thresholds)",
        );
        ui.small(
                "Weak junctions are hidden from the Sashimi lane only: they still count toward splice-site totals (PSI) and stay in the junction export.",
            );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Library strandedness");
            egui::ComboBox::from_id_salt("junction-library-strandedness")
                .selected_text(library_strandedness_label(
                    st.align.settings_filters.junction_library_strandedness,
                ))
                .show_ui(ui, |ui| {
                    for value in [
                        LibraryStrandedness::Unstranded,
                        LibraryStrandedness::FirstOfPairSense,
                        LibraryStrandedness::FirstOfPairAntisense,
                    ] {
                        ui.selectable_value(
                            &mut st.align.settings_filters.junction_library_strandedness,
                            value,
                            library_strandedness_label(value),
                        );
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Junction strand");
            let name = |selection| match selection {
                rgv_core::JunctionStrandSelection::Combined => "Both strands",
                rgv_core::JunctionStrandSelection::Forward => "Forward (+) only",
                rgv_core::JunctionStrandSelection::Reverse => "Reverse (-) only",
            };
            egui::ComboBox::from_id_salt("junction-strand-selection")
                .selected_text(name(st.align.settings_filters.junction_strand_selection))
                .show_ui(ui, |ui| {
                    for value in [
                        rgv_core::JunctionStrandSelection::Combined,
                        rgv_core::JunctionStrandSelection::Forward,
                        rgv_core::JunctionStrandSelection::Reverse,
                    ] {
                        ui.selectable_value(
                            &mut st.align.settings_filters.junction_strand_selection,
                            value,
                            name(value),
                        );
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.small(
                "A junction's strand comes from XS/TS/ts tags, then the reference splice motif (GT-AG, GC-AG, AT-AC), then this library setting; otherwise it is drawn grey.",
            );
        ui.horizontal_wrapped(|ui| {
            ui.label("Aligned flank ≥");
            ui.add(
                egui::DragValue::new(&mut st.align.minimum_junction_flank)
                    .range(0..=1_000_000)
                    .suffix(" bp each side"),
            );
        });
        ui.small(
                "Counts are recomputed from reads with this much aligned sequence on both sides of the splice.",
            );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Sashimi layout");
            egui::ComboBox::from_id_salt("junction-display-mode")
                .selected_text(match st.align.junction_display_mode {
                    JunctionDisplayMode::Collapsed => "Collapsed",
                    JunctionDisplayMode::Expanded => "Expanded",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.junction_display_mode,
                        JunctionDisplayMode::Collapsed,
                        "Collapsed",
                    );
                    ui.selectable_value(
                        &mut st.align.junction_display_mode,
                        JunctionDisplayMode::Expanded,
                        "Expanded",
                    );
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Count units");
            egui::ComboBox::from_id_salt("sashimi-count-mode")
                .selected_text(match st.align.sashimi_count_mode {
                    SashimiCountMode::Raw => "Raw reads",
                    SashimiCountMode::CountsPerMillion => "CPM",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.sashimi_count_mode,
                        SashimiCountMode::Raw,
                        "Raw reads",
                    );
                    ui.selectable_value(
                        &mut st.align.sashimi_count_mode,
                        SashimiCountMode::CountsPerMillion,
                        "Counts per million mapped reads",
                    );
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Arc scale");
            egui::ComboBox::from_id_salt("sashimi-scale-mode")
                .selected_text(match st.align.sashimi_scale_mode {
                    SashimiScaleMode::Automatic => "Per-track auto",
                    SashimiScaleMode::Fixed => "Fixed",
                    SashimiScaleMode::Shared => "Shared visible tracks",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.sashimi_scale_mode,
                        SashimiScaleMode::Automatic,
                        "Per-track automatic",
                    );
                    ui.selectable_value(
                        &mut st.align.sashimi_scale_mode,
                        SashimiScaleMode::Fixed,
                        "Fixed maximum",
                    );
                    ui.selectable_value(
                        &mut st.align.sashimi_scale_mode,
                        SashimiScaleMode::Shared,
                        "Shared across visible tracks",
                    );
                })
                .response
                .labelled_by(label.id);
            if st.align.sashimi_scale_mode == SashimiScaleMode::Fixed {
                ui.add(
                    egui::DragValue::new(&mut st.align.sashimi_fixed_scale_maximum)
                        .range(1..=1_000_000)
                        .suffix(match st.align.sashimi_count_mode {
                            SashimiCountMode::Raw => " reads",
                            SashimiCountMode::CountsPerMillion => " CPM",
                        }),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Arc labels");
            let shown = if st.align.show_junction_labels {
                st.align.settings_filters.sashimi_label_mode
            } else {
                SashimiLabelMode::None
            };
            let mut mode = shown;
            egui::ComboBox::from_id_salt("sashimi-label-mode")
                .selected_text(sashimi_label_mode_label(mode))
                .show_ui(ui, |ui| {
                    for value in [
                        SashimiLabelMode::Counts,
                        SashimiLabelMode::Psi,
                        SashimiLabelMode::None,
                    ] {
                        ui.selectable_value(&mut mode, value, sashimi_label_mode_label(value));
                    }
                })
                .response
                .labelled_by(label.id);
            // Only a choice made here is written, so an open window never rewrites the
            // saved mode of hidden labels.
            if mode != shown {
                st.align.settings_filters.sashimi_label_mode = mode;
                st.align.show_junction_labels = mode != SashimiLabelMode::None;
            }
        });
        if st.align.sashimi_count_mode == SashimiCountMode::CountsPerMillion {
            ui.small(
                    "CPM uses the whole-file mapped-read count stored in the BAM index; unavailable metadata is shown explicitly and falls back to raw labels.",
                );
        }
    }

    /// Quality thresholds, SAM tag expression, biological predicates and the complete-read limit.
    #[allow(clippy::too_many_lines)]
    fn filters_section_ui(&self, ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Minimum MAPQ");
            ui.add(egui::Slider::new(&mut st.align.minimum_mapq, 0..=60));
        });
        ui.checkbox(
            &mut st.align.include_secondary,
            "Include secondary alignments",
        );
        ui.checkbox(
            &mut st.align.include_supplementary,
            "Include supplementary alignments",
        );
        // Duplicates and QC failures are hidden on a new track. They are view predicates, so
        // these boxes and the "Active read filters" list below show the same state.
        for (flag, label) in [
            (
                rgv_core::AlignmentFlagPredicate::Duplicate,
                "Show duplicate reads",
            ),
            (
                rgv_core::AlignmentFlagPredicate::FailedQualityControl,
                "Show reads that failed quality checks",
            ),
        ] {
            let view = &mut st.align.settings_filters.alignment_view_filter;
            let mut shown = !view.hides_flag(flag);
            if ui
                .checkbox(&mut shown, label)
                .on_hover_text("Applies to the reads drawn and to coverage and summaries.")
                .changed()
            {
                view.set_flag_hidden(flag, !shown);
                st.align.typed_alignment_predicates_changed = true;
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("SAM tags");
            ui.add(
                egui::TextEdit::singleline(&mut st.align.filter_expression)
                    .hint_text("HP=1;RG=tumour;MM"),
            );
        });
        if !st
            .align
            .settings_filters
            .alignment_view_filter
            .all
            .is_empty()
        {
            ui.label("Active read filters");
            let mut remove = None;
            for (index, predicate) in st
                .align
                .settings_filters
                .alignment_view_filter
                .all
                .iter()
                .enumerate()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label(alignment_predicate_label(predicate));
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove filter")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                st.align
                    .settings_filters
                    .alignment_view_filter
                    .all
                    .remove(index);
                st.align.typed_alignment_predicates_changed = true;
            }
        }
        ui.menu_button("Add biological filter…", |ui| {
            for (label, quick) in [
                (
                    "Contains substitution",
                    AlignmentQuickPredicate::Substitution,
                ),
                ("Contains insertion", AlignmentQuickPredicate::Insertion),
                ("Contains deletion", AlignmentQuickPredicate::Deletion),
                ("Contains any indel", AlignmentQuickPredicate::Indel),
                ("Contains soft clipping", AlignmentQuickPredicate::SoftClip),
                ("Contains splice", AlignmentQuickPredicate::Splice),
                ("Duplicate", AlignmentQuickPredicate::Duplicate),
                ("Secondary", AlignmentQuickPredicate::Secondary),
                ("Supplementary", AlignmentQuickPredicate::Supplementary),
            ] {
                let enabled = !quick.requires_reference() || st.align.reference_configured;
                let response = ui.add_enabled(enabled, egui::Button::new(label));
                let response = if enabled {
                    response
                } else {
                    response.on_disabled_hover_text("Requires a matching reference FASTA")
                };
                if response.clicked() {
                    let predicate = quick_alignment_predicate(
                        quick,
                        &self.session.panels.active().contig_name,
                        self.session
                            .panels
                            .active()
                            .viewport
                            .interval()
                            .start()
                            .saturating_add(
                                self.session.panels.active().viewport.interval().len() / 2,
                            ),
                    );
                    if !st
                        .align
                        .settings_filters
                        .alignment_view_filter
                        .all
                        .contains(&predicate)
                    {
                        st.align
                            .settings_filters
                            .alignment_view_filter
                            .all
                            .push(predicate);
                        st.align.typed_alignment_predicates_changed = true;
                    }
                    ui.close();
                }
            }
        });
        if !st
            .align
            .settings_filters
            .alignment_highlight_filter
            .all
            .is_empty()
        {
            ui.label("Highlighted read predicates");
            let mut remove = None;
            for (index, predicate) in st
                .align
                .settings_filters
                .alignment_highlight_filter
                .all
                .iter()
                .enumerate()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label(alignment_predicate_label(predicate));
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove highlight")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                st.align
                    .settings_filters
                    .alignment_highlight_filter
                    .all
                    .remove(index);
                st.align.typed_alignment_predicates_changed = true;
                st.align.alignment_highlight_predicates_changed = true;
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Complete read limit").on_hover_text(
                "At or below the effective limit, every eligible viewport read is shown. Above it, RGV shows no individual reads and asks you to zoom in or raise the limit. The default is 1,000,000; a higher limit can increase memory, query/layout time, and GPU work, and reads are still refused when they do not fit the cache budget. Multi-panel or multi-track workspace allocation can make the effective limit lower than this requested value.",
            );
            ui.add(
                egui::Slider::new(
                    &mut st.align.complete_read_limit,
                    1_000
                        ..=rgv_core::MAXIMUM_CONFIGURABLE_COMPLETE_READ_LIMIT
                            as u32,
                )
                .logarithmic(true),
            );
        });
        if ui.button("Apply filters").clicked() {
            st.align.apply_filter = true;
        }
        if let Some(error) = &st.align.filter_error {
            ui.colored_label(crate::theme::adapt(egui::Color32::DARK_RED), error);
        }
    }

    /// Rarely changed: what opens the inspector, the centre line, finding a read by name and the tags the inspector hides.
    #[allow(clippy::too_many_lines)]
    fn advanced_section_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Open inspectors on");
            egui::ComboBox::from_id_salt("inspector-activation")
                .selected_text(match st.align.inspector_activation {
                    InspectorActivation::Click => "Click",
                    InspectorActivation::Hover => "Hover",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut st.align.inspector_activation,
                        InspectorActivation::Click,
                        "Click",
                    );
                    ui.selectable_value(
                        &mut st.align.inspector_activation,
                        InspectorActivation::Hover,
                        "Hover",
                    );
                })
                .response
                .labelled_by(label.id);
        });
        ui.checkbox(
            &mut st.align.show_read_center_line,
            "Show centre line over reads",
        );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Read/template");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut st.align.read_name_editor)
                        .desired_width(150.0)
                        .hint_text("Exact read name"),
                )
                .labelled_by(label.id);
            if ui.button("Select").clicked()
                || (response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
            {
                st.align.select_read_name_requested = true;
            }
        });
        ui.small(
            "Searches the complete individual-read population admitted for this panel's current viewport; names are not saved in sessions.",
        );
        Self::hidden_read_tags_settings_ui(ui, st);
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn auxiliary_track_settings_ui(
        ui: &mut egui::Ui,
        st: &mut ShellFrame,
        id: TrackId,
        comparison: bool,
    ) {
        let track_control_count = st.tracks.track_controls.len();
        if let Some((index, control)) = st
            .tracks
            .track_controls
            .iter_mut()
            .enumerate()
            .find(|(_, control)| control.id == id)
        {
            let count = st
                .tracks
                .track_counts
                .iter()
                .find(|(candidate, _)| *candidate == id)
                .map_or(0, |(_, count)| *count);
            ui.strong(control.name.clone());
            // A splicing comparison reads this track itself and draws its features as a row:
            // of the track's settings only its name means anything there.
            if comparison {
                ui.add_space(4.0);
                ui.weak(
                    "In a splicing comparison this track is a row of its features. How it is \
                     drawn in a tab of tracks is set from that tab.",
                );
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut control.name);
                });
                return;
            }
            ui.weak(format!(
                "{count} {} in this view",
                if count == 1 { "record" } else { "records" }
            ));
            ui.add_space(4.0);
            ui.separator();
            // What the file holds and where, with the ways to go there.
            if let Some(about) = st.tracks.track_abouts.get(&id).cloned() {
                let (about_panel, about_contig) = st.tracks.about_panel.clone();
                let (go, step) = about_file_section_ui(ui, id, &about, &about_contig);
                if let Some(locus) = go {
                    st.lane_goto = Some((about_panel, locus));
                }
                if let Some(forward) = step {
                    st.feature_step = Some((id, forward));
                }
            }
            if let Some(identity) = st.tracks.builtin_track_identities.get(&id) {
                match identity.asset_role {
                    LandmarkAssetRole::RepresentativeGenes => {
                        if ui.button("Show all transcripts").clicked() {
                            st.inspect.show_all_transcripts_requested =
                                Some(identity.bundle_id.clone());
                        }
                    }
                    LandmarkAssetRole::DetailedTranscripts => {
                        if ui.button("Return to representative genes").clicked() {
                            st.inspect.return_to_representative_genes_requested =
                                Some(identity.bundle_id.clone());
                        }
                    }
                    _ => {}
                }
                ui.small(format!(
                    "Built-in bundle {} · {} · {}",
                    identity.bundle_id,
                    identity.bundle_version,
                    &identity.sha256[..12]
                ));
                ui.separator();
            }
            if let Some((_, settings)) = st
                .tracks
                .feature_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                let gene_models = st.tracks.gene_model_tracks.contains(&id);
                display_section(ui, "feature-display", "Features", "", true, |ui| {
                    let label = ui.label("Row layout");
                    egui::ComboBox::from_id_salt(("feature-display-mode", id.get()))
                        .selected_text(match settings.display_mode {
                            FeatureDisplayMode::Collapsed => "Collapsed",
                            FeatureDisplayMode::Squished => "Squished",
                            FeatureDisplayMode::Expanded => "Expanded",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut settings.display_mode,
                                FeatureDisplayMode::Collapsed,
                                "Collapsed",
                            );
                            ui.selectable_value(
                                &mut settings.display_mode,
                                FeatureDisplayMode::Squished,
                                "Squished",
                            );
                            ui.selectable_value(
                                &mut settings.display_mode,
                                FeatureDisplayMode::Expanded,
                                "Expanded",
                            );
                        })
                        .response
                        .labelled_by(label.id);
                    feature_color_settings_ui(ui, settings, id);
                });
                if gene_models {
                    display_section(ui, "feature-transcripts", "Transcripts", "", true, |ui| {
                        gene_model_transcript_settings_ui(ui, settings, id);
                    });
                }
            }
            if let Some((_, settings)) = st
                .tracks
                .variant_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                let query = st
                    .tracks
                    .variant_settings_queries
                    .iter()
                    .find(|(track_id, _)| *track_id == id)
                    .map(|(_, query)| query.as_ref());
                variant_track_settings_ui(
                    ui,
                    settings,
                    query,
                    st.lists.sample_metadata.as_ref(),
                    &mut st.tracks.variant_settings_sample_search,
                    &mut st.tracks.variant_predicate_scope,
                    &mut st.tracks.variant_predicate_key,
                    &mut st.tracks.variant_predicate_operator,
                    &mut st.tracks.variant_predicate_value,
                    &mut st.tracks.variant_predicate_missing,
                    &mut st.tracks.variant_predicate_error,
                );
            }
            if let Some((_, settings)) = st
                .tracks
                .gwas_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                gwas_track_settings_ui(ui, settings);
            }
            if let Some((_, copy_settings)) = st
                .tracks
                .copy_number_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                let (_, quantitative_settings) = st
                    .tracks
                    .quantitative_settings_controls
                    .iter_mut()
                    .find(|(track_id, _)| *track_id == id)
                    .expect("copy-number tracks have quantitative settings");
                copy_number_track_settings_ui(
                    ui,
                    copy_settings,
                    quantitative_settings,
                    &st.tracks.copy_number_sort_locus,
                );
                display_section(ui, "copy-number-cohort", "Cohort", "", false, |ui| {
                    crate::ui::track_settings::copy_number_cohort_settings_ui(
                        ui,
                        copy_settings,
                        st.lists.sample_metadata.as_ref(),
                        &st.tracks.mutation_track_choices,
                        id,
                    );
                });
            } else if let Some((_, settings)) = st
                .tracks
                .mutation_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                mutation_track_settings_ui(ui, settings);
                display_section(ui, "mutation-colours", "Colours", "", false, |ui| {
                    crate::ui::track_settings::mutation_class_colors_ui(ui, settings, id);
                });
                display_section(ui, "mutation-cohort", "Cohort", "", false, |ui| {
                    crate::ui::track_settings::cohort_sample_settings_ui(
                        ui,
                        &mut settings.cohort,
                        st.lists.sample_metadata.as_ref(),
                        id,
                    );
                });
            } else if let Some((_, settings)) = st
                .tracks
                .quantitative_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                quantitative_track_settings_ui(
                    ui,
                    settings,
                    id,
                    &st.tracks.quantitative_track_choices,
                );
            }
            if let Some((_, settings)) = st
                .tracks
                .interaction_settings_controls
                .iter_mut()
                .find(|(track_id, _)| *track_id == id)
            {
                interaction_track_settings_ui(ui, settings);
            }
            let natural_height = st.tracks.natural_row_height_tracks.contains(&id);
            display_section(ui, "auxiliary-track", "Track", "", false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut control.name);
                });
                sample_association_ui(
                    ui,
                    &mut st.align.edited_track_sample_key,
                    st.lists.sample_metadata.as_ref(),
                );
                if ui
                    .checkbox(&mut control.visible, "Show this track")
                    .changed()
                {
                    control.collapsed = !control.visible;
                }
                ui.add_enabled(
                    !natural_height,
                    egui::Slider::new(&mut control.height, 40.0..=600.0).text("Height"),
                )
                .on_disabled_hover_text(
                    "This matrix height follows its sample count and row height",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Order");
                    if ui
                        .add_enabled(index > 0, egui::Button::new("Move up"))
                        .clicked()
                    {
                        st.tracks.track_move = Some((id, index - 1));
                    }
                    if ui
                        .add_enabled(
                            index + 1 < track_control_count,
                            egui::Button::new("Move down"),
                        )
                        .clicked()
                    {
                        st.tracks.track_move = Some((id, index + 1));
                    }
                });
            });
        }
    }
}

/// What kind of data a read track holds, in a line: whether it is paired and which base
/// modifications it carries.
fn alignment_track_description(
    paired: bool,
    modifications: &[rgv_hts::ModificationCode],
) -> String {
    let reads = if paired { "Paired reads" } else { "Reads" };
    if modifications.is_empty() {
        format!("{reads} · no base modifications")
    } else {
        let names = modifications
            .iter()
            .map(|code| rgv_render::modification_style::modification_code_name(*code))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{reads} · carries {names}")
    }
}

/// The transcript controls of a gene-model track: one transcript per gene or all of them, and
/// the protein-coding filter.
fn gene_model_transcript_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut rgv_core::FeatureTrackSettings,
    id: TrackId,
) {
    let label = ui.label("Transcripts");
    egui::ComboBox::from_id_salt(("gene-model-transcripts", id.get()))
        .selected_text(match settings.transcripts {
            TranscriptDisplay::OnePerGene => "One per gene",
            TranscriptDisplay::All => "All",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut settings.transcripts,
                TranscriptDisplay::OnePerGene,
                "One per gene",
            )
            .on_hover_text(
                "Draw each gene's representative transcript (MANE Select, canonical, APPRIS \
                 principal, …) labelled with the number of other transcripts. Click it to show \
                 all of that gene's transcripts.",
            );
            ui.selectable_value(&mut settings.transcripts, TranscriptDisplay::All, "All");
        })
        .response
        .labelled_by(label.id);
    if settings.transcripts == TranscriptDisplay::OnePerGene
        && settings.display_mode == FeatureDisplayMode::Collapsed
    {
        ui.small("Collapsed overlays every transcript in one row.");
    }
    if settings.transcripts == TranscriptDisplay::OnePerGene
        && !settings.expanded_genes.is_empty()
        && ui
            .button(format!(
                "Show one transcript of all genes ({} expanded)",
                settings.expanded_genes.len()
            ))
            .clicked()
    {
        settings.expanded_genes.clear();
    }
    ui.checkbox(&mut settings.protein_coding_only, "Protein-coding only")
        .on_hover_text(
            "Draw protein-coding genes only (gene or transcript biotype, else a coding \
             sequence). Search still finds the others.",
        );
}

const fn library_strandedness_label(value: LibraryStrandedness) -> &'static str {
    match value {
        LibraryStrandedness::Unstranded => "Unstranded",
        LibraryStrandedness::FirstOfPairSense => "First read sense (fr-secondstrand)",
        LibraryStrandedness::FirstOfPairAntisense => "First read antisense (fr-firststrand, dUTP)",
    }
}

const fn sashimi_label_mode_label(value: SashimiLabelMode) -> &'static str {
    match value {
        SashimiLabelMode::Counts => "Read counts",
        SashimiLabelMode::Psi => "PSI at donor / acceptor",
        SashimiLabelMode::None => "None",
    }
}

/// The modification display's name in the settings window.
const fn modification_display_label(two_colour: bool) -> &'static str {
    if two_colour {
        "Modified and unmodified (2-colour)"
    } else {
        "Modified only"
    }
}

/// Track colour and reverse-strand colour of a feature track. Unticked, features are coloured
/// by strand. A feature that carries its own colour in the file keeps it either way.
fn feature_color_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut rgv_core::FeatureTrackSettings,
    id: rgv_core::TrackId,
) {
    ui.push_id(("feature-colors", id.get()), |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut custom = settings.color.is_some();
            if ui.checkbox(&mut custom, "Track colour").changed() {
                settings.color = custom.then_some([64, 110, 200]);
                if !custom {
                    settings.negative_strand_color = None;
                }
            }
            if let Some(color) = &mut settings.color {
                ui.color_edit_button_srgb(color);
            }
        });
        if let Some(color) = settings.color {
            ui.horizontal_wrapped(|ui| {
                let mut separate = settings.negative_strand_color.is_some();
                if ui
                    .checkbox(&mut separate, "Different colour for the reverse strand")
                    .changed()
                {
                    settings.negative_strand_color = separate.then_some(color);
                }
                if let Some(alternate) = &mut settings.negative_strand_color {
                    ui.color_edit_button_srgb(alternate);
                }
            });
        }
        ui.small("Features with their own colour in the file (BED itemRgb, GFF color) keep it.");
        ui.checkbox(&mut settings.shade_by_score, "Shade by score")
            .on_hover_text("A feature with a low score (0 to 1000) is drawn paler.");
        ui.checkbox(
            &mut settings.alternate_exon_colors,
            "Alternate exon shading",
        )
        .on_hover_text("Every second exon of a feature is drawn a little darker.");
        let mut amino_acids = !settings.hide_amino_acids;
        if ui
            .checkbox(&mut amino_acids, "Amino acids in coding exons")
            .on_hover_text(
                "At base resolution, coding exons are divided into codons and lettered with \
                 their residues, read across splice junctions. The genetic code is set on \
                 the reference sequence track.",
            )
            .changed()
        {
            settings.hide_amino_acids = !amino_acids;
        }
        ui.checkbox(&mut settings.group_by_strand, "Group by strand")
            .on_hover_text("Forward-strand features in the upper rows, reverse-strand below.");
        let mut show_names = !settings.hide_names;
        if ui.checkbox(&mut show_names, "Show feature names").changed() {
            settings.hide_names = !show_names;
        }
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Name size");
            let mut size = settings
                .font_size
                .unwrap_or(rgv_core::FeatureTrackSettings::DEFAULT_FONT_SIZE);
            if ui
                .add(egui::Slider::new(
                    &mut size,
                    rgv_core::FeatureTrackSettings::FONT_SIZE_RANGE,
                ))
                .labelled_by(label.id)
                .changed()
            {
                settings.font_size =
                    (size != rgv_core::FeatureTrackSettings::DEFAULT_FONT_SIZE).then_some(size);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Label features with");
            let mut field = settings.label_field.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut field)
                        .hint_text("usual label")
                        .desired_width(120.0),
                )
                .labelled_by(label.id)
                .on_hover_text(
                    "`name` for the record's own name, or an attribute key such as gene_id, \
                     transcript_id or ID. Empty uses the usual label.",
                )
                .changed()
            {
                let field = field.trim();
                settings.label_field = (!field.is_empty()).then(|| field.to_owned());
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut limited = settings.visibility_window.is_some();
            if ui
                .checkbox(&mut limited, "Draw features only in views up to")
                .on_hover_text("A wider view shows how many features lie where, not the features.")
                .changed()
            {
                settings.visibility_window = limited.then_some(1_000_000);
            }
            if let Some(window) = &mut settings.visibility_window {
                ui.add(
                    egui::DragValue::new(window)
                        .range(1_u64..=1_000_000_000)
                        .speed(1_000.0)
                        .suffix(" bp"),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Feature link");
            let mut template = settings.url_template.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut template)
                        .hint_text("https://example.org/gene/$$")
                        .desired_width(220.0),
                )
                .labelled_by(label.id)
                .on_hover_text(
                    "A web address opened from a selected feature. $$ stands for the \
                     feature's name. A feature with a url attribute of its own uses that.",
                )
                .changed()
            {
                let template = template.trim();
                settings.url_template = (!template.is_empty()).then(|| template.to_owned());
            }
        });
    });
}

/// Controls for how mapping quality fades read bodies.
fn mapping_quality_display_ui(ui: &mut egui::Ui, display: &mut rgv_core::MappingQualityDisplay) {
    use rgv_core::MappingQualityShading as Shading;
    ui.checkbox(&mut display.flag_zero, "Fade reads with mapping quality 0")
        .on_hover_text("A read of mapping quality 0 is placed equally well somewhere else.");
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Shade reads by mapping quality");
        egui::ComboBox::from_id_salt("mapping_quality_shading")
            .selected_text(match display.shading {
                Shading::None => "Off",
                Shading::High => "Fade low quality",
                Shading::Low => "Fade high quality",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut display.shading, Shading::None, "Off");
                ui.selectable_value(&mut display.shading, Shading::High, "Fade low quality");
                ui.selectable_value(&mut display.shading, Shading::Low, "Fade high quality");
            })
            .response
            .labelled_by(label.id);
    });
    if display.shading != Shading::None {
        ui.horizontal_wrapped(|ui| {
            ui.label("between");
            ui.add(egui::DragValue::new(&mut display.low).range(0..=254));
            ui.label("and");
            ui.add(egui::DragValue::new(&mut display.high).range(1..=255));
        });
        // Kept apart so the range the controls show is the range that is applied.
        display.high = display.high.max(1);
        display.low = display.low.min(display.high - 1);
    }
}

/// A genetic code as the settings list names it: NCBI table number and name.
fn genetic_code_label(code: GeneticCode) -> String {
    format!("{}. {}", code.ncbi_id(), code.name())
}

/// Most contigs listed in the "About this file" table; a file naming more says how many.
const ABOUT_FILE_CONTIG_ROWS: usize = 400;

/// The "About this file" section of an annotation track's Display tab: how much was read,
/// what could not be, whether its contigs are the genome's, and what it holds on each contig.
/// Returns the locus to go to, when a contig or "first feature" was clicked, and the direction
/// to step in, when Previous or Next was.
fn about_file_section_ui(
    ui: &mut egui::Ui,
    id: TrackId,
    about: &crate::ui::frame::lane_notices::TrackAbout,
    view_contig: &str,
) -> (Option<String>, Option<bool>) {
    use crate::splicing::scene::grouped;
    use crate::ui::frame::lane_notices::first_feature_locus;
    let summary = &about.summary;
    let headline = match summary.records {
        Some(1) => "1 feature".to_owned(),
        Some(records) => format!("{} features", grouped(records as u64)),
        None => "Read as needed".to_owned(),
    };
    let mut go = None;
    let mut step = None;
    display_section(ui, "about-file", "About this file", &headline, true, |ui| {
        let contigs = summary.contigs.len();
        ui.label(match summary.records {
            Some(records) => format!(
                "{} {} on {} {} read from this file.",
                grouped(records as u64),
                if records == 1 { "feature" } else { "features" },
                grouped(contigs as u64),
                if contigs == 1 {
                    "contig was"
                } else {
                    "contigs were"
                },
            ),
            None => format!(
                "This file is read as it is needed, so its features are not counted. It names \
                 {} {}.",
                grouped(contigs as u64),
                if contigs == 1 { "contig" } else { "contigs" },
            ),
        });
        if about.skipped_lines > 0 {
            let first = about
                .first_skipped
                .as_ref()
                .map_or_else(String::new, |(line, error)| {
                    format!(" The first was line {}: {error}.", grouped(*line as u64))
                });
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} {} could not be read and {} left out.{first}",
                    grouped(about.skipped_lines as u64),
                    if about.skipped_lines == 1 {
                        "line"
                    } else {
                        "lines"
                    },
                    if about.skipped_lines == 1 {
                        "was"
                    } else {
                        "were"
                    },
                ),
            );
        }
        if !about.unknown_contigs.is_empty() {
            let shown = about
                .unknown_contigs
                .iter()
                .take(3)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let more = about.unknown_contigs.len().saturating_sub(3);
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} of its contigs {} not in this genome, so what is on {} cannot be shown: \
                     {shown}{}.",
                    grouped(about.unknown_contigs.len() as u64),
                    if about.unknown_contigs.len() == 1 {
                        "is"
                    } else {
                        "are"
                    },
                    if about.unknown_contigs.len() == 1 {
                        "it"
                    } else {
                        "them"
                    },
                    if more == 0 {
                        String::new()
                    } else {
                        format!(" and {} more", grouped(more as u64))
                    },
                ),
            );
        }
        let held = about.contig(view_contig);
        ui.label(match held {
            Some(held) => match (held.records, held.span) {
                (Some(records), Some((start, end))) => format!(
                    "On {view_contig}: {} {}, from {} to {}.",
                    grouped(records as u64),
                    if records == 1 { "feature" } else { "features" },
                    grouped(start + 1),
                    grouped(end),
                ),
                _ => format!("{view_contig} is in this file."),
            },
            None => format!("This file has nothing on {view_contig}."),
        });
        ui.horizontal_wrapped(|ui| {
            let first = held.and_then(first_feature_locus);
            if ui
                .add_enabled(first.is_some(), egui::Button::new("First on this contig"))
                .on_hover_text("Go to the first feature of this file on the contig in view")
                .clicked()
            {
                go = first;
            }
            if ui
                .button("Previous")
                .on_hover_text("Go to this file's nearest feature before the view")
                .clicked()
            {
                step = Some(false);
            }
            if ui
                .button("Next")
                .on_hover_text("Go to this file's nearest feature after the view")
                .clicked()
            {
                step = Some(true);
            }
        });
        if summary.contigs.is_empty() {
            return;
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt(("about-file-contigs", id))
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new(("about-file-contig-grid", id))
                    .num_columns(3)
                    .striped(true)
                    .spacing(egui::vec2(14.0, 3.0))
                    .show(ui, |ui| {
                        ui.weak("Contig");
                        ui.weak("Features");
                        ui.weak("From and to");
                        ui.end_row();
                        for contig in summary.contigs.iter().take(ABOUT_FILE_CONTIG_ROWS) {
                            let unknown = about.unknown_contigs.contains(&contig.name);
                            match first_feature_locus(contig).filter(|_| !unknown) {
                                Some(locus) => {
                                    if ui
                                        .link(&contig.name)
                                        .on_hover_text(format!("Go to {locus}"))
                                        .clicked()
                                    {
                                        go = Some(locus);
                                    }
                                }
                                None if unknown => {
                                    ui.weak(&contig.name)
                                        .on_hover_text("Not in the genome on screen");
                                }
                                None => {
                                    ui.label(&contig.name);
                                }
                            }
                            ui.label(
                                contig.records.map_or_else(
                                    || "not counted".to_owned(),
                                    |n| grouped(n as u64),
                                ),
                            );
                            ui.label(contig.span.map_or_else(String::new, |(start, end)| {
                                format!("{} to {}", grouped(start + 1), grouped(end))
                            }));
                            ui.end_row();
                        }
                    });
                if summary.contigs.len() > ABOUT_FILE_CONTIG_ROWS {
                    ui.weak(format!(
                        "The first {} of {} contigs are listed.",
                        grouped(ABOUT_FILE_CONTIG_ROWS as u64),
                        grouped(summary.contigs.len() as u64)
                    ));
                }
            });
    });
    (go, step)
}
