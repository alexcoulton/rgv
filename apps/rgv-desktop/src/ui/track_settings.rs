use crate::VariantPredicateOperator;
use rgv_core::{
    CopyNumberSortLocus, CopyNumberSortMode, CopyNumberTrackSettings, CopyNumberValueMode,
    FeatureDisplayMode, GwasColorMode, GwasTrackSettings, InteractionDisplayMode,
    InteractionTrackSettings, MutationColorMode, MutationTrackSettings, QuantitativeArithmetic,
    QuantitativeDisplayMode, QuantitativeMissingMode, QuantitativeScaleMode,
    QuantitativeScaleTransform, QuantitativeTrackSettings, QuantitativeWindowFunction,
    SampleMetadataTable, TrackId, VariantColorMode, VariantColorRange, VariantFieldComparison,
    VariantFieldPredicate, VariantFieldScope, VariantFrequencyColorScale, VariantGenotypeColorMode,
    VariantGenotypeFilter, VariantGenotypeGrouping, VariantMissingValueRule,
    VariantSampleAttributeFilter, VariantSampleAttributeOperator, VariantSampleSortMode,
    VariantSortDirection, VariantTrackSettings, VariantTypeGroup,
};

pub(crate) fn interaction_track_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut InteractionTrackSettings,
) {
    display_section(ui, "interaction-display", "Interactions", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Layout")
                .selected_text(match settings.display_mode {
                    InteractionDisplayMode::Arcs => "Arcs",
                    InteractionDisplayMode::Blocks => "Blocks and connectors",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.display_mode,
                        InteractionDisplayMode::Arcs,
                        "Arcs",
                    );
                    ui.selectable_value(
                        &mut settings.display_mode,
                        InteractionDisplayMode::Blocks,
                        "Blocks and connectors",
                    );
                });
        });
        let mut filter_enabled = settings.minimum_score.is_some();
        if ui
            .checkbox(&mut filter_enabled, "Require minimum score")
            .changed()
        {
            settings.minimum_score = filter_enabled.then_some(0.0);
        }
        if let Some(minimum) = &mut settings.minimum_score {
            ui.add(
                egui::DragValue::new(minimum)
                    .range(0.0..=f32::MAX)
                    .speed(1.0)
                    .prefix("Minimum "),
            );
        }
        let mut fixed_scale = settings.fixed_maximum_score.is_some();
        if ui.checkbox(&mut fixed_scale, "Fixed score scale").changed() {
            settings.fixed_maximum_score = fixed_scale.then_some(1_000.0);
        }
        if let Some(maximum) = &mut settings.fixed_maximum_score {
            ui.add(
                egui::DragValue::new(maximum)
                    .range(f32::EPSILON..=f32::MAX)
                    .speed(1.0)
                    .prefix("Maximum "),
            );
        }
        ui.checkbox(&mut settings.show_labels, "Show bounded interaction labels");
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Arc height")
                .selected_text(match settings.arc_height {
                    rgv_core::InteractionArcHeight::Proportional => "By score (proportional)",
                    rgv_core::InteractionArcHeight::Nested => "By span (nested)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.arc_height,
                        rgv_core::InteractionArcHeight::Proportional,
                        "By score (proportional)",
                    );
                    ui.selectable_value(
                        &mut settings.arc_height,
                        rgv_core::InteractionArcHeight::Nested,
                        "By span (nested)",
                    );
                });
        });
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Show interactions")
                .selected_text(match settings.endpoint_filter {
                    rgv_core::InteractionEndpointFilter::All => "All reaching the view",
                    rgv_core::InteractionEndpointFilter::OneEndInView => "With an end in view",
                    rgv_core::InteractionEndpointFilter::BothEndsInView => "With both ends in view",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.endpoint_filter,
                        rgv_core::InteractionEndpointFilter::All,
                        "All reaching the view",
                    );
                    ui.selectable_value(
                        &mut settings.endpoint_filter,
                        rgv_core::InteractionEndpointFilter::OneEndInView,
                        "With an end in view",
                    );
                    ui.selectable_value(
                        &mut settings.endpoint_filter,
                        rgv_core::InteractionEndpointFilter::BothEndsInView,
                        "With both ends in view",
                    );
                });
        });
        let mut down = settings.arc_direction == rgv_core::InteractionArcDirection::Down;
        if ui.checkbox(&mut down, "Arcs hang downwards").changed() {
            settings.arc_direction = if down {
                rgv_core::InteractionArcDirection::Down
            } else {
                rgv_core::InteractionArcDirection::Up
            };
        }
        ui.checkbox(&mut settings.show_blocks, "Show endpoint blocks under arcs");
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Line thickness");
            ui.add(egui::Slider::new(
                &mut settings.line_thickness,
                1..=InteractionTrackSettings::MAX_LINE_THICKNESS,
            ))
            .labelled_by(label.id);
        });
        ui.horizontal_wrapped(|ui| {
            let mut custom = settings.color.is_some();
            if ui.checkbox(&mut custom, "Track colour").changed() {
                settings.color = custom.then_some([122, 77, 194]);
            }
            if let Some(color) = &mut settings.color {
                ui.color_edit_button_srgb(color);
            }
            let label = ui.label("Opacity");
            ui.add(egui::Slider::new(&mut settings.opacity, 0.05..=1.0))
                .labelled_by(label.id);
        });
        ui.small("Interactions with a colour of their own in the file keep it.");
        ui.small(
        "Minimum score is applied before the query cap. Cross-chromosome endpoints are shown as labelled vertical markers and can open linked panels.",
    );
    });
}

pub(crate) fn gwas_track_settings_ui(ui: &mut egui::Ui, settings: &mut GwasTrackSettings) {
    display_section(ui, "gwas-display", "Manhattan plot", "", true, |ui| {
        egui::ComboBox::from_label("Point colours")
            .selected_text(match settings.color_mode {
                GwasColorMode::Chromosome => "Chromosome palette",
                GwasColorMode::Alternating => "Alternating chromosomes",
                GwasColorMode::Uniform => "Uniform",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut settings.color_mode,
                    GwasColorMode::Chromosome,
                    "Chromosome palette",
                );
                ui.selectable_value(
                    &mut settings.color_mode,
                    GwasColorMode::Alternating,
                    "Alternating chromosomes",
                );
                ui.selectable_value(&mut settings.color_mode, GwasColorMode::Uniform, "Uniform");
            });
        ui.add(egui::Slider::new(&mut settings.point_size, 1.0..=16.0).text("Point size (px)"));
        ui.checkbox(
            &mut settings.scale_points_by_value,
            "Larger points for more significant associations",
        );
        if settings.scale_points_by_value {
            ui.add(
                egui::Slider::new(&mut settings.maximum_point_size, 1.0..=24.0)
                    .text("Largest point (px)"),
            );
        }
        ui.checkbox(
            &mut settings.automatic_maximum,
            "Scale to the loaded associations",
        )
        .on_hover_text(
            "The top of the scale is the largest -log10(p) loaded, rounded up. Unticked, it is \
         the fixed maximum below.",
        );
        ui.add_enabled(
            !settings.automatic_maximum,
            egui::Slider::new(&mut settings.maximum_score, 1.0..=100.0)
                .logarithmic(true)
                .text("Maximum -log10(p)"),
        );
        ui.checkbox(&mut settings.show_axis, "Show the axis and scale labels");
        match settings.color_mode {
            GwasColorMode::Chromosome => {
                ui.small("Chromosome names map deterministically to a bounded palette.");
            }
            GwasColorMode::Alternating => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Odd chromosomes");
                    color_setting_button(ui, &mut settings.alternating_color_one);
                    ui.label("Even chromosomes");
                    color_setting_button(ui, &mut settings.alternating_color_two);
                });
            }
            GwasColorMode::Uniform => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Point colour");
                    color_setting_button(ui, &mut settings.uniform_color);
                });
            }
        }
        ui.small(
        "P-values remain exact in the inspector. Values above the selected scale maximum are clipped only for drawing.",
    );
    });
}

pub(crate) fn color_setting_button(ui: &mut egui::Ui, color: &mut [u8; 4]) {
    let mut value = egui::Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    if ui.color_edit_button_srgba(&mut value).changed() {
        *color = value.to_array();
    }
}

pub(crate) fn effective_copy_number_semantics_for_settings(
    settings: &CopyNumberTrackSettings,
    inferred: rgv_hts::CopyNumberValueSemantics,
) -> rgv_hts::CopyNumberValueSemantics {
    match settings.value_mode {
        CopyNumberValueMode::Automatic => inferred,
        CopyNumberValueMode::LogRatio => rgv_hts::CopyNumberValueSemantics::LogRatio,
        CopyNumberValueMode::Absolute => rgv_hts::CopyNumberValueSemantics::Absolute,
    }
}

pub(crate) fn quantitative_arithmetic_value(
    left: f32,
    right: f32,
    operation: QuantitativeArithmetic,
) -> Option<f32> {
    if !left.is_finite() || !right.is_finite() {
        return None;
    }
    let value = match operation {
        QuantitativeArithmetic::None => left,
        QuantitativeArithmetic::Add => left + right,
        QuantitativeArithmetic::Subtract => left - right,
        QuantitativeArithmetic::Multiply => left * right,
        QuantitativeArithmetic::Divide if right == 0.0 => return None,
        QuantitativeArithmetic::Divide => left / right,
    };
    value.is_finite().then_some(value)
}

#[allow(clippy::too_many_lines)]
pub(crate) fn quantitative_track_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut QuantitativeTrackSettings,
    track_id: TrackId,
    track_choices: &[(TrackId, String)],
) {
    display_section(ui, "signal-scale", "Scale", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Scale range")
                .selected_text(match settings.scale_mode {
                    QuantitativeScaleMode::Automatic => "Per-track automatic",
                    QuantitativeScaleMode::Fixed => "Fixed",
                    QuantitativeScaleMode::Shared => "Shared visible tracks",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.scale_mode,
                        QuantitativeScaleMode::Automatic,
                        "Per-track automatic",
                    );
                    ui.selectable_value(
                        &mut settings.scale_mode,
                        QuantitativeScaleMode::Fixed,
                        "Fixed minimum and maximum",
                    );
                    ui.selectable_value(
                        &mut settings.scale_mode,
                        QuantitativeScaleMode::Shared,
                        "Shared across visible compatible tracks",
                    );
                });
        });
        if settings.scale_mode == QuantitativeScaleMode::Fixed {
            ui.horizontal_wrapped(|ui| {
                ui.label("Range");
                ui.add(
                    egui::DragValue::new(&mut settings.fixed_minimum)
                        .speed(0.1)
                        .prefix("min "),
                );
                ui.add(
                    egui::DragValue::new(&mut settings.fixed_maximum)
                        .speed(0.1)
                        .prefix("max "),
                );
            });
            if settings.fixed_minimum >= settings.fixed_maximum {
                ui.colored_label(
                    crate::theme::adapt(egui::Color32::DARK_RED),
                    "The fixed maximum must be greater than the minimum.",
                );
            }
        }
        if settings.scale_mode == QuantitativeScaleMode::Shared {
            let mut grouped = settings.scale_group.is_some();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut grouped, "Restrict shared scale to group")
                    .changed()
                {
                    settings.scale_group = grouped.then_some(1);
                }
                if let Some(group) = &mut settings.scale_group {
                    ui.add(
                        egui::DragValue::new(group)
                            .range(1..=u32::MAX)
                            .prefix("group "),
                    );
                }
            });
        } else {
            settings.scale_group = None;
        }
        let mut overlaid = settings.overlay_group.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut overlaid, "Overlay with group").changed() {
                settings.overlay_group = overlaid.then_some(1);
            }
            if let Some(group) = &mut settings.overlay_group {
                ui.add(
                    egui::DragValue::new(group)
                        .range(1..=u32::MAX)
                        .prefix("group "),
                );
            }
        });
        if let Some(group) = settings.overlay_group {
            settings.scale_mode = QuantitativeScaleMode::Shared;
            settings.scale_group = Some(group);
        }
        ui.small(
        "Tracks with the same overlay group share one frame. Clear the checkbox to separate this track again.",
    );
        ui.horizontal_wrapped(|ui| {
            ui.label("Baseline");
            ui.add(egui::DragValue::new(&mut settings.baseline).speed(0.1));
        });
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Value scale")
                .selected_text(match settings.scale_transform {
                    QuantitativeScaleTransform::Linear => "Linear",
                    QuantitativeScaleTransform::SignedLog10 => "Signed log10(1 + |value|)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.scale_transform,
                        QuantitativeScaleTransform::Linear,
                        "Linear",
                    );
                    ui.selectable_value(
                        &mut settings.scale_transform,
                        QuantitativeScaleTransform::SignedLog10,
                        "Signed log10(1 + |value|)",
                    );
                });
        });
    });
    display_section(ui, "signal-drawing", "Drawing", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Draw as")
                .selected_text(settings.display_mode.label())
                .show_ui(ui, |ui| {
                    for mode in QuantitativeDisplayMode::ALL {
                        ui.selectable_value(&mut settings.display_mode, mode, mode.label());
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Window function")
                .selected_text(settings.window_function.label())
                .show_ui(ui, |ui| {
                    for function in QuantitativeWindowFunction::ALL {
                        ui.selectable_value(
                            &mut settings.window_function,
                            function,
                            function.label(),
                        )
                        .on_hover_text(function.description());
                    }
                });
        });
    });
    display_section(
        ui,
        "signal-arithmetic",
        "Arithmetic and missing data",
        "",
        false,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("Arithmetic")
                    .selected_text(match settings.arithmetic {
                        QuantitativeArithmetic::None => "None",
                        QuantitativeArithmetic::Add => "Add another track",
                        QuantitativeArithmetic::Subtract => "Subtract another track",
                        QuantitativeArithmetic::Multiply => "Multiply by another track",
                        QuantitativeArithmetic::Divide => "Divide by another track",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.arithmetic,
                            QuantitativeArithmetic::None,
                            "None",
                        );
                        for (operation, label) in [
                            (QuantitativeArithmetic::Add, "Add"),
                            (QuantitativeArithmetic::Subtract, "Subtract"),
                            (QuantitativeArithmetic::Multiply, "Multiply"),
                            (QuantitativeArithmetic::Divide, "Divide"),
                        ] {
                            ui.add_enabled_ui(
                                track_choices.iter().any(|(id, _)| *id != track_id),
                                |ui| {
                                    ui.selectable_value(&mut settings.arithmetic, operation, label);
                                },
                            );
                        }
                    });
            });
            if settings.arithmetic == QuantitativeArithmetic::None {
                settings.operand_track = None;
            } else {
                let choices = track_choices
                    .iter()
                    .filter(|(id, _)| *id != track_id)
                    .collect::<Vec<_>>();
                if !choices
                    .iter()
                    .any(|(id, _)| Some(*id) == settings.operand_track)
                {
                    settings.operand_track = choices.first().map(|(id, _)| *id);
                }
                if let Some(selected) = settings.operand_track {
                    let selected_name = choices
                        .iter()
                        .find(|(id, _)| *id == selected)
                        .map_or("Unavailable track", |(_, name)| name.as_str());
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_label("Operand track")
                            .selected_text(selected_name)
                            .show_ui(ui, |ui| {
                                for (id, name) in &choices {
                                    ui.selectable_value(
                                        &mut settings.operand_track,
                                        Some(*id),
                                        name,
                                    );
                                }
                            });
                    });
                    ui.small(
                "Arithmetic is evaluated only where both source tracks have finite data. Division by zero remains missing.",
            );
                } else {
                    ui.colored_label(
                        crate::theme::adapt(egui::Color32::DARK_RED),
                        "Load another quantitative track to use arithmetic.",
                    );
                }
            }
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("Missing windows")
                    .selected_text(match settings.missing_mode {
                        QuantitativeMissingMode::Gap => "Leave gaps",
                        QuantitativeMissingMode::Baseline => "Baseline marks",
                        QuantitativeMissingMode::Marker => "Grey markers",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.missing_mode,
                            QuantitativeMissingMode::Gap,
                            "Leave gaps",
                        );
                        ui.selectable_value(
                            &mut settings.missing_mode,
                            QuantitativeMissingMode::Baseline,
                            "Mark at baseline",
                        );
                        ui.selectable_value(
                            &mut settings.missing_mode,
                            QuantitativeMissingMode::Marker,
                            "Grey missing-data markers",
                        );
                    });
            });
        },
    );
    display_section(
        ui,
        "signal-colours",
        "Colours and guide lines",
        "",
        false,
        |ui| {
            ui.add(egui::Slider::new(&mut settings.opacity, 0.0..=1.0).text("Opacity"));
            ui.horizontal_wrapped(|ui| {
                let mut positive = egui::Color32::from_rgba_unmultiplied(
                    settings.positive_color[0],
                    settings.positive_color[1],
                    settings.positive_color[2],
                    settings.positive_color[3],
                );
                let mut negative = egui::Color32::from_rgba_unmultiplied(
                    settings.negative_color[0],
                    settings.negative_color[1],
                    settings.negative_color[2],
                    settings.negative_color[3],
                );
                let positive_label = ui.label("Positive");
                if ui
                    .color_edit_button_srgba(&mut positive)
                    .labelled_by(positive_label.id)
                    .changed()
                {
                    settings.positive_color = positive.to_array();
                }
                let negative_label = ui.label("Negative");
                if ui
                    .color_edit_button_srgba(&mut negative)
                    .labelled_by(negative_label.id)
                    .changed()
                {
                    settings.negative_color = negative.to_array();
                }
            });
            ui.checkbox(
                &mut settings.show_range_labels,
                "Show displayed range labels",
            );
            ui.checkbox(&mut settings.flip_y, "Flip the value axis")
                .on_hover_text("Larger values are drawn lower.");
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("Guide lines at");
                let mut text = settings
                    .guide_lines
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text("values, e.g. 10, 30")
                            .desired_width(140.0),
                    )
                    .labelled_by(label.id)
                    .on_hover_text("A horizontal line is drawn at each value within the scale.")
                    .changed()
                {
                    settings.guide_lines = parse_guide_lines(&text);
                }
            });
            ui.horizontal_wrapped(|ui| {
                let mut three_stop = settings.heatmap_mid_color.is_some();
                if ui
                    .checkbox(&mut three_stop, "Heatmap middle colour")
                    .on_hover_text(
                        "The heatmap runs from the negative colour at the scale minimum, through \
                 this colour at the baseline, to the positive colour at the maximum.",
                    )
                    .changed()
                {
                    settings.heatmap_mid_color = three_stop.then_some([250, 250, 250, 255]);
                }
                if let Some(color) = &mut settings.heatmap_mid_color {
                    let mut middle = egui::Color32::from_rgba_unmultiplied(
                        color[0], color[1], color[2], color[3],
                    );
                    if ui.color_edit_button_srgba(&mut middle).changed() {
                        *color = middle.to_array();
                    }
                }
            });
            ui.checkbox(
                &mut settings.normalize_coverage,
                "Normalise coverage (TDF, counts per million)",
            )
            .on_hover_text(
                "Scales a TDF coverage track by a million over the file's total read count. Other \
         sources, and TDF files without a total count, are drawn as they are.",
            );
            ui.small(
        "Absent windows remain missing unless a marker mode is selected; they are never silently converted to zero.",
    );
        },
    );
}

#[allow(clippy::too_many_lines)]
pub(crate) fn copy_number_track_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut CopyNumberTrackSettings,
    quantitative: &mut QuantitativeTrackSettings,
    current_locus: &CopyNumberSortLocus,
) {
    display_section(
        ui,
        "copy-number-values",
        "Values and scale",
        "",
        true,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("Values")
                    .selected_text(match settings.value_mode {
                        CopyNumberValueMode::Automatic => "Infer from source",
                        CopyNumberValueMode::LogRatio => "Log ratio",
                        CopyNumberValueMode::Absolute => "Absolute copy number",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.value_mode,
                            CopyNumberValueMode::Automatic,
                            "Infer: negative values mean log ratio",
                        );
                        ui.selectable_value(
                            &mut settings.value_mode,
                            CopyNumberValueMode::LogRatio,
                            "Log ratio; neutral at 0",
                        );
                        ui.selectable_value(
                            &mut settings.value_mode,
                            CopyNumberValueMode::Absolute,
                            "Absolute copy number; neutral at 2",
                        );
                    });
            });
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("Scale range")
                    .selected_text(match quantitative.scale_mode {
                        QuantitativeScaleMode::Automatic => "Per-track automatic",
                        QuantitativeScaleMode::Fixed => "Fixed",
                        QuantitativeScaleMode::Shared => "Shared compatible matrices",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut quantitative.scale_mode,
                            QuantitativeScaleMode::Automatic,
                            "Per-track automatic",
                        );
                        ui.selectable_value(
                            &mut quantitative.scale_mode,
                            QuantitativeScaleMode::Fixed,
                            "Fixed minimum and maximum",
                        );
                        ui.selectable_value(
                            &mut quantitative.scale_mode,
                            QuantitativeScaleMode::Shared,
                            "Shared compatible matrices",
                        );
                    });
            });
            if quantitative.scale_mode == QuantitativeScaleMode::Fixed {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Range");
                    ui.add(
                        egui::DragValue::new(&mut quantitative.fixed_minimum)
                            .speed(0.1)
                            .prefix("min "),
                    );
                    ui.add(
                        egui::DragValue::new(&mut quantitative.fixed_maximum)
                            .speed(0.1)
                            .prefix("max "),
                    );
                });
                if quantitative.fixed_minimum >= quantitative.fixed_maximum {
                    ui.colored_label(
                        crate::theme::adapt(egui::Color32::DARK_RED),
                        "The fixed maximum must be greater than the minimum.",
                    );
                }
            }
            if quantitative.scale_mode == QuantitativeScaleMode::Shared {
                let mut grouped = quantitative.scale_group.is_some();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut grouped, "Restrict shared scale to group")
                        .changed()
                    {
                        quantitative.scale_group = grouped.then_some(1);
                    }
                    if let Some(group) = &mut quantitative.scale_group {
                        ui.add(
                            egui::DragValue::new(group)
                                .range(1..=u32::MAX)
                                .prefix("group "),
                        );
                    }
                });
            } else {
                quantitative.scale_group = None;
            }
        },
    );
    display_section(ui, "copy-number-samples", "Samples", "", true, |ui| {
        let previous_sort = settings.sort_mode;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Sample order")
                .selected_text(match settings.sort_mode {
                    CopyNumberSortMode::FileOrder => "File order",
                    CopyNumberSortMode::Amplification => "Amplification at locus",
                    CopyNumberSortMode::Deletion => "Deletion at locus",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.sort_mode,
                        CopyNumberSortMode::FileOrder,
                        "File order",
                    );
                    ui.selectable_value(
                        &mut settings.sort_mode,
                        CopyNumberSortMode::Amplification,
                        "Highest base-weighted value first",
                    );
                    ui.selectable_value(
                        &mut settings.sort_mode,
                        CopyNumberSortMode::Deletion,
                        "Lowest base-weighted value first",
                    );
                });
        });
        if settings.sort_mode != previous_sort
            && settings.sort_mode != CopyNumberSortMode::FileOrder
        {
            settings.sort_locus = Some(current_locus.clone());
        }
        if settings.sort_mode != CopyNumberSortMode::FileOrder {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Use current view as sort locus").clicked() {
                    settings.sort_locus = Some(current_locus.clone());
                }
                if let Some(locus) = &settings.sort_locus {
                    ui.monospace(format!(
                        "{}:{}-{}",
                        locus.contig,
                        locus.start.saturating_add(1),
                        locus.end
                    ));
                }
            });
        }
        ui.checkbox(&mut settings.show_sample_names, "Show sample names");
        ui.checkbox(
            &mut settings.show_values,
            "Show values when segments are wide enough",
        );
    });
    display_section(ui, "copy-number-colours", "Colours", "", false, |ui| {
        ui.add(egui::Slider::new(&mut quantitative.opacity, 0.0..=1.0).text("Opacity"));
        ui.horizontal_wrapped(|ui| {
            let mut amplification = egui::Color32::from_rgba_unmultiplied(
                quantitative.positive_color[0],
                quantitative.positive_color[1],
                quantitative.positive_color[2],
                quantitative.positive_color[3],
            );
            let mut deletion = egui::Color32::from_rgba_unmultiplied(
                quantitative.negative_color[0],
                quantitative.negative_color[1],
                quantitative.negative_color[2],
                quantitative.negative_color[3],
            );
            let amplification_label = ui.label("Amplification");
            if ui
                .color_edit_button_srgba(&mut amplification)
                .labelled_by(amplification_label.id)
                .changed()
            {
                quantitative.positive_color = amplification.to_array();
            }
            let deletion_label = ui.label("Deletion");
            if ui
                .color_edit_button_srgba(&mut deletion)
                .labelled_by(deletion_label.id)
                .changed()
            {
                quantitative.negative_color = deletion.to_array();
            }
        });
        ui.checkbox(
            &mut quantitative.show_range_labels,
            "Show displayed range and neutral value",
        );
        ui.small(
        "SEG coordinates are converted from one-based inclusive input unless a track line declares coords=0. Sample sorting uses a base-weighted mean over the saved sort locus.",
    );
    });
}

pub(crate) fn mutation_track_settings_ui(ui: &mut egui::Ui, settings: &mut MutationTrackSettings) {
    display_section(ui, "mutation-display", "Mutations", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Colour by")
                .selected_text(match settings.color_mode {
                    MutationColorMode::Classification => "Variant classification",
                    MutationColorMode::VariantType => "Variant type",
                    MutationColorMode::Uniform => "Uniform",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.color_mode,
                        MutationColorMode::Classification,
                        "Variant classification",
                    );
                    ui.selectable_value(
                        &mut settings.color_mode,
                        MutationColorMode::VariantType,
                        "Variant type (SNP/INS/DEL)",
                    );
                    ui.selectable_value(
                        &mut settings.color_mode,
                        MutationColorMode::Uniform,
                        "Uniform dark markers",
                    );
                });
        });
        ui.checkbox(&mut settings.show_sample_names, "Show sample names");
        ui.checkbox(
            &mut settings.show_gene_labels,
            "Show gene labels when sufficiently zoomed in",
        );
        ui.small(
        "Each tumour sample has its own row. Repeated calls at one sample and locus have a horizontal centre line.",
    );
    });
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn variant_track_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut VariantTrackSettings,
    query: Option<&rgv_hts::VariantQuery>,
    sample_metadata: Option<&SampleMetadataTable>,
    sample_search: &mut String,
    predicate_scope: &mut VariantFieldScope,
    predicate_key: &mut String,
    predicate_operator: &mut VariantPredicateOperator,
    predicate_value: &mut String,
    predicate_missing: &mut VariantMissingValueRule,
    predicate_error: &mut Option<String>,
) {
    display_section(ui, "variant-display", "Variants", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("variant-display-mode")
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
                });
            ui.label("Display mode");
        });

        ui.checkbox(&mut settings.show_genotypes, "Show genotypes");
        if settings.show_genotypes {
            ui.checkbox(
                &mut settings.show_sample_names,
                "Show sample names in gutter",
            );
            ui.add(
                egui::Slider::new(&mut settings.site_band_height, 16.0..=120.0)
                    .text("Site band height"),
            );
            ui.add(
                egui::Slider::new(&mut settings.genotype_row_height, 4.0..=40.0)
                    .text("Genotype row height"),
            );
        }
    });

    let empty_query = rgv_hts::VariantQuery::default();
    let (site_legend, genotype_legend) =
        rgv_layout::variant_color_legends(query.unwrap_or(&empty_query), settings);

    display_section(
        ui,
        "variant-site-colours",
        "Site colours",
        "",
        false,
        |ui| {
            let info_fields = query.map(|q| q.header.info.as_slice()).unwrap_or(&[]);
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("variant-site-color-mode")
                    .selected_text(variant_site_color_mode_label(&settings.color_mode))
                    .show_ui(ui, |ui| {
                        for mode in [
                            VariantColorMode::Type,
                            VariantColorMode::Genotype,
                            VariantColorMode::AlleleFrequency { bars: true },
                            VariantColorMode::AlleleFrequency { bars: false },
                            VariantColorMode::AlleleFraction { bars: true },
                            VariantColorMode::AlleleFraction { bars: false },
                            VariantColorMode::CarrierFraction { bars: true },
                            VariantColorMode::CarrierFraction { bars: false },
                        ] {
                            let label = variant_site_color_mode_label(&mode);
                            ui.selectable_value(&mut settings.color_mode, mode, label);
                        }
                        if !info_fields.is_empty() {
                            ui.separator();
                            for schema in info_fields {
                                let mode = VariantColorMode::InfoField {
                                    key: schema.id.clone(),
                                };
                                let label =
                                    format!("INFO: {} ({:?})", schema.id, schema.value_type);
                                ui.selectable_value(&mut settings.color_mode, mode, label);
                            }
                        }
                    });
                ui.label("Site colours");
            });
            match &settings.color_mode {
                VariantColorMode::AlleleFrequency { .. } => {
                    ui.small("AF, else GMAF, else AC ÷ AN, else the loaded genotypes.");
                }
                VariantColorMode::AlleleFraction { .. } => {
                    ui.small("AC ÷ AN, else allele counts in the loaded genotypes.");
                }
                VariantColorMode::CarrierFraction { .. } => {
                    ui.small("Share of called samples carrying an alternate allele.");
                }
                VariantColorMode::Type
                | VariantColorMode::Genotype
                | VariantColorMode::InfoField { .. } => {}
            }

            let frequency_scale_choice = matches!(
                settings.color_mode,
                VariantColorMode::AlleleFrequency { bars: false }
                    | VariantColorMode::AlleleFraction { bars: false }
            );
            if frequency_scale_choice {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("variant-frequency-color-scale")
                        .selected_text(match settings.frequency_color_scale {
                            VariantFrequencyColorScale::Rarity => "Rarity (log)",
                            VariantFrequencyColorScale::Linear => "Linear",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut settings.frequency_color_scale,
                                VariantFrequencyColorScale::Rarity,
                                "Rarity (log): rare variants stand out",
                            );
                            ui.selectable_value(
                                &mut settings.frequency_color_scale,
                                VariantFrequencyColorScale::Linear,
                                "Linear between two bounds",
                            );
                        });
                    ui.label("Colour scale");
                });
            }
            let linear_frequency_bounds = matches!(
                settings.color_mode,
                VariantColorMode::CarrierFraction { bars: false }
            ) || (frequency_scale_choice
                && settings.frequency_color_scale == VariantFrequencyColorScale::Linear);
            if linear_frequency_bounds {
                let mut custom_bounds =
                    settings.color_scale_min.is_some() || settings.color_scale_max.is_some();
                if ui
                    .checkbox(&mut custom_bounds, "Custom site colour scale bounds")
                    .changed()
                {
                    if custom_bounds {
                        settings.color_scale_min = Some(0.0);
                        settings.color_scale_max = Some(1.0);
                    } else {
                        settings.color_scale_min = None;
                        settings.color_scale_max = None;
                    }
                }
                if custom_bounds {
                    ui.horizontal_wrapped(|ui| {
                        let mut min = settings.color_scale_min.unwrap_or(0.0);
                        let mut max = settings.color_scale_max.unwrap_or(1.0);
                        ui.label("Min");
                        let min_changed =
                            ui.add(egui::DragValue::new(&mut min).speed(0.05)).changed();
                        ui.label("Max");
                        let max_changed =
                            ui.add(egui::DragValue::new(&mut max).speed(0.05)).changed();
                        if min_changed || max_changed {
                            if min > max {
                                max = min;
                            }
                            settings.color_scale_min = Some(min);
                            settings.color_scale_max = Some(max);
                        }
                    });
                }
            }
            if let VariantColorMode::InfoField { key } = &settings.color_mode {
                let color_key = rgv_core::variant_info_color_key(key);
                if site_legend.rarity {
                    ui.horizontal_wrapped(|ui| {
                        ui.small("Population frequency field, coloured by rarity.");
                        if ui.small_button("Use a fixed range").clicked() {
                            settings.field_color_ranges.insert(
                                color_key.clone(),
                                VariantColorRange { min: 0.0, max: 1.0 },
                            );
                        }
                    });
                }
                variant_field_range_ui(ui, settings, &site_legend, "variant-site-range", true);
            }
            if site_legend.rarity {
                variant_rarity_stops_ui(ui, settings);
            }
            variant_color_legend_ui(ui, settings, &site_legend, "variant-site-legend");
        },
    );

    display_section(
        ui,
        "variant-genotypes",
        "Genotypes and sample order",
        "",
        false,
        |ui| {
            let format_fields = query.map(|q| q.header.formats.as_slice()).unwrap_or(&[]);
            let has_mr_gb = format_fields.iter().any(|f| f.id == "MR")
                && format_fields.iter().any(|f| f.id == "GB");
            let gt_color_label = match &settings.genotype_color_mode {
                VariantGenotypeColorMode::Genotype => {
                    "Genotype (Hom Ref / Het / Hom Alt)".to_owned()
                }
                VariantGenotypeColorMode::MethylationRate => {
                    "Methylation rate (MR / GB)".to_owned()
                }
                VariantGenotypeColorMode::FormatField { key } => {
                    if key.eq_ignore_ascii_case("CN") {
                        format!("FORMAT: {key} (Copy number)")
                    } else {
                        format!("FORMAT: {key}")
                    }
                }
            };
            // Offered only for files that declare MR and GB; a session that already uses it keeps the
            // entry so the current choice is never missing from its own list.
            let offer_methylation = has_mr_gb
                || settings.genotype_color_mode == VariantGenotypeColorMode::MethylationRate;
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("variant-genotype-color-mode")
                    .selected_text(gt_color_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.genotype_color_mode,
                            VariantGenotypeColorMode::Genotype,
                            "Genotype (Hom Ref / Het / Hom Alt)",
                        );
                        if offer_methylation {
                            ui.selectable_value(
                                &mut settings.genotype_color_mode,
                                VariantGenotypeColorMode::MethylationRate,
                                if has_mr_gb {
                                    "Methylation rate (MR / GB)"
                                } else {
                                    "Methylation rate (MR / GB — not in header)"
                                },
                            );
                        }
                        if !format_fields.is_empty() {
                            ui.separator();
                            for schema in format_fields {
                                if schema.id == "GT" {
                                    continue;
                                }
                                let mode = VariantGenotypeColorMode::FormatField {
                                    key: schema.id.clone(),
                                };
                                let label = if schema.id.eq_ignore_ascii_case("CN") {
                                    format!("FORMAT: {} (Copy number scale)", schema.id)
                                } else {
                                    format!("FORMAT: {} ({:?})", schema.id, schema.value_type)
                                };
                                ui.selectable_value(&mut settings.genotype_color_mode, mode, label);
                            }
                        }
                    });
                ui.label("Genotype colours");
            });

            if matches!(
                settings.genotype_color_mode,
                VariantGenotypeColorMode::MethylationRate
            ) {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Minimum good bases (GB)");
                    ui.add(
                        egui::DragValue::new(&mut settings.methylation_min_base_count)
                            .range(0..=10_000),
                    );
                });
            } else if matches!(
                settings.genotype_color_mode,
                VariantGenotypeColorMode::FormatField { .. }
            ) {
                variant_field_range_ui(
                    ui,
                    settings,
                    &genotype_legend,
                    "variant-genotype-range",
                    false,
                );
            }
            variant_color_legend_ui(ui, settings, &genotype_legend, "variant-genotype-legend");

            let attribute_columns = sample_metadata
                .map(|table| table.columns.as_slice())
                .unwrap_or(&[]);
            let sort_label = match &settings.sample_sort.mode {
                VariantSampleSortMode::FileOrder => "File order".to_owned(),
                VariantSampleSortMode::SampleName => "Sample name".to_owned(),
                VariantSampleSortMode::GenotypeAtLocus => "Genotype at anchor".to_owned(),
                VariantSampleSortMode::DepthAtLocus => "Depth (DP) at anchor".to_owned(),
                VariantSampleSortMode::QualityAtLocus => "Quality (GQ) at anchor".to_owned(),
                VariantSampleSortMode::SampleAttribute { column, .. } => {
                    format!("Attribute: {column}")
                }
            };
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("variant-sample-sort-mode")
                    .selected_text(sort_label)
                    .show_ui(ui, |ui| {
                        for (mode, label) in [
                            (VariantSampleSortMode::FileOrder, "File order"),
                            (VariantSampleSortMode::SampleName, "Sample name"),
                            (VariantSampleSortMode::GenotypeAtLocus, "Genotype at anchor"),
                            (VariantSampleSortMode::DepthAtLocus, "Depth (DP) at anchor"),
                            (
                                VariantSampleSortMode::QualityAtLocus,
                                "Quality (GQ) at anchor",
                            ),
                        ] {
                            ui.selectable_value(&mut settings.sample_sort.mode, mode, label);
                        }
                        if !attribute_columns.is_empty() {
                            ui.separator();
                            for column in attribute_columns {
                                let selected = matches!(
                                    &settings.sample_sort.mode,
                                    VariantSampleSortMode::SampleAttribute { column: current, .. }
                                        if current == column
                                );
                                if ui
                                    .selectable_label(selected, format!("Attribute: {column}"))
                                    .clicked()
                                    && !selected
                                {
                                    settings.sample_sort.mode =
                                        VariantSampleSortMode::SampleAttribute {
                                            column: column.clone(),
                                            then_by: Vec::new(),
                                        };
                                }
                            }
                        }
                    });
                egui::ComboBox::from_id_salt("variant-sample-sort-dir")
                    .selected_text(match settings.sample_sort.direction {
                        VariantSortDirection::Ascending => "Asc",
                        VariantSortDirection::Descending => "Desc",
                    })
                    .width(64.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.sample_sort.direction,
                            VariantSortDirection::Ascending,
                            "Ascending",
                        );
                        ui.selectable_value(
                            &mut settings.sample_sort.direction,
                            VariantSortDirection::Descending,
                            "Descending",
                        );
                    });
                ui.label("Sort samples");
            });
            if let VariantSampleSortMode::SampleAttribute { column, then_by } =
                &mut settings.sample_sort.mode
            {
                // Tie-breaking columns, in order. Each row can be changed or removed; one more can be
                // added while columns remain.
                let mut remove = None;
                for (index, key) in then_by.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt(("variant-sample-sort-then", index))
                            .selected_text(key.as_str())
                            .show_ui(ui, |ui| {
                                for candidate in attribute_columns {
                                    if candidate != column {
                                        ui.selectable_value(key, candidate.clone(), candidate);
                                    }
                                }
                            });
                        ui.label("then by");
                        if ui.small_button("Remove").clicked() {
                            remove = Some(index);
                        }
                    });
                }
                if let Some(index) = remove {
                    then_by.remove(index);
                }
                let next = attribute_columns
                    .iter()
                    .find(|candidate| *candidate != column && !then_by.contains(candidate));
                if then_by.len() < rgv_core::MAX_VARIANT_SORT_KEYS
                    && let Some(next) = next
                    && ui.small_button("Add a tie-breaking column").clicked()
                {
                    then_by.push(next.clone());
                }
            }
            if let Some(locus) = &settings.sample_sort.locus {
                let locus_label = if settings.sample_sort.anchor.is_some() {
                    format!(
                        "Sort anchor: {}:{} · order fixed at this variant",
                        locus.contig,
                        locus.position + 1
                    )
                } else {
                    format!(
                        "Sort anchor: {}:{} · order is fixed once this variant is loaded",
                        locus.contig,
                        locus.position + 1
                    )
                };
                ui.horizontal_wrapped(|ui| {
                    ui.small(locus_label);
                    if ui.small_button("Clear anchor").clicked() {
                        settings.sample_sort.locus = None;
                        settings.sample_sort.anchor = None;
                    }
                });
            }

            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("variant-genotype-grouping")
                    .selected_text(match settings.genotype_grouping {
                        VariantGenotypeGrouping::SampleOrder => "None (sort order)",
                        VariantGenotypeGrouping::Genotype => "Group by genotype",
                        VariantGenotypeGrouping::Pedigree => "Pedigree order",
                        VariantGenotypeGrouping::SampleAttribute => "Group by sample attribute",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.genotype_grouping,
                            VariantGenotypeGrouping::SampleOrder,
                            "None (sort order)",
                        );
                        ui.selectable_value(
                            &mut settings.genotype_grouping,
                            VariantGenotypeGrouping::Genotype,
                            "Group by genotype",
                        );
                        ui.selectable_value(
                            &mut settings.genotype_grouping,
                            VariantGenotypeGrouping::Pedigree,
                            "Pedigree order from sample metadata",
                        );
                        ui.selectable_value(
                            &mut settings.genotype_grouping,
                            VariantGenotypeGrouping::SampleAttribute,
                            "Group by sample attribute",
                        );
                    });
                ui.label("Group samples");
            });
            if settings.genotype_grouping == VariantGenotypeGrouping::SampleAttribute {
                if attribute_columns.is_empty() {
                    ui.small("Import a Sample Metadata TSV to group samples by attribute.");
                } else {
                    let selected_col = settings
                        .sample_group_attribute
                        .clone()
                        .unwrap_or_else(|| attribute_columns[0].clone());
                    if settings.sample_group_attribute.is_none() {
                        settings.sample_group_attribute = Some(selected_col.clone());
                    }
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("variant-group-attribute-column")
                            .selected_text(&selected_col)
                            .show_ui(ui, |ui| {
                                for column in attribute_columns {
                                    let is_selected = settings.sample_group_attribute.as_deref()
                                        == Some(column.as_str());
                                    if ui.selectable_label(is_selected, column).clicked() {
                                        settings.sample_group_attribute = Some(column.clone());
                                    }
                                }
                            });
                        ui.label("Group column");
                    });
                }
            }

            if let Some(table) = sample_metadata
                && !table.columns.is_empty()
            {
                variant_sample_filter_ui(ui, settings, table);
            }
        },
    );

    display_section(ui, "variant-filters", "Record filters", "", false, |ui| {
        let mut quality_enabled = settings.minimum_quality.is_some();
        if ui
            .checkbox(&mut quality_enabled, "Require minimum QUAL")
            .changed()
        {
            settings.minimum_quality = quality_enabled.then_some(20.0);
        }
        if let Some(quality) = &mut settings.minimum_quality {
            ui.horizontal_wrapped(|ui| {
                ui.label("QUAL ≥");
                ui.add(egui::DragValue::new(quality).range(0.0..=1_000_000.0));
            });
            missing_rule_ui(
                ui,
                "Missing QUAL",
                &mut settings.quality_missing,
                "variant-quality-missing",
            );
        }
        ui.checkbox(&mut settings.pass_only, "PASS records only");

        if let Some(query) = query {
            let mut available_filters = vec!["PASS".to_owned()];
            available_filters.extend(query.header.filters.iter().map(|filter| filter.id.clone()));
            available_filters.sort();
            available_filters.dedup();
            let mut all_filters = settings.allowed_filters.is_empty();
            if ui
                .checkbox(&mut all_filters, "Allow every FILTER value")
                .changed()
            {
                if all_filters {
                    settings.allowed_filters.clear();
                } else {
                    settings.allowed_filters.clone_from(&available_filters);
                }
            }
            if !settings.allowed_filters.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for filter in available_filters {
                        let mut selected = settings.allowed_filters.contains(&filter);
                        if ui.checkbox(&mut selected, &filter).changed() {
                            update_string_membership(
                                &mut settings.allowed_filters,
                                &filter,
                                selected,
                            );
                        }
                    }
                });
            }
        }

        let type_groups = variant_type_groups();
        let mut all_types = settings.variant_types.is_empty();
        if ui
            .checkbox(&mut all_types, "Show every variant type")
            .changed()
        {
            if all_types {
                settings.variant_types.clear();
            } else {
                settings.variant_types = type_groups.iter().map(|(group, _)| *group).collect();
            }
        }
        if !settings.variant_types.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (group, label) in type_groups {
                    let mut selected = settings.variant_types.contains(&group);
                    if ui.checkbox(&mut selected, label).changed() {
                        if selected {
                            if !settings.variant_types.contains(&group) {
                                settings.variant_types.push(group);
                            }
                        } else {
                            settings.variant_types.retain(|value| *value != group);
                        }
                    }
                }
            });
        }

        let mut minimum_af_enabled = settings.minimum_allele_frequency.is_some();
        let mut maximum_af_enabled = settings.maximum_allele_frequency.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut minimum_af_enabled, "Minimum AF").changed() {
                settings.minimum_allele_frequency = minimum_af_enabled.then_some(0.0);
            }
            if let Some(value) = &mut settings.minimum_allele_frequency {
                ui.add(egui::DragValue::new(value).range(0.0..=1.0).speed(0.01));
            }
            if ui.checkbox(&mut maximum_af_enabled, "Maximum AF").changed() {
                settings.maximum_allele_frequency = maximum_af_enabled.then_some(1.0);
            }
            if let Some(value) = &mut settings.maximum_allele_frequency {
                ui.add(egui::DragValue::new(value).range(0.0..=1.0).speed(0.01));
            }
        });
        if minimum_af_enabled || maximum_af_enabled {
            missing_rule_ui(
                ui,
                "Missing AF",
                &mut settings.allele_frequency_missing,
                "variant-af-missing",
            );
        }

        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Selected-sample genotype")
                .selected_text(variant_genotype_filter_label(settings.genotype))
                .show_ui(ui, |ui| {
                    for filter in [
                        VariantGenotypeFilter::Any,
                        VariantGenotypeFilter::Called,
                        VariantGenotypeFilter::Missing,
                        VariantGenotypeFilter::HomReference,
                        VariantGenotypeFilter::Heterozygous,
                        VariantGenotypeFilter::HomAlternate,
                        VariantGenotypeFilter::NonReference,
                        VariantGenotypeFilter::Phased,
                        VariantGenotypeFilter::Unphased,
                    ] {
                        ui.selectable_value(
                            &mut settings.genotype,
                            filter,
                            variant_genotype_filter_label(filter),
                        );
                    }
                });
        });
        ui.small(
            "Record clauses use AND. Alternate alleles, field values, and selected samples use ANY within one clause.",
        );
    });

    display_section(ui, "variant-subset", "Sample subset", "", false, |ui| {
        ui.checkbox(
            &mut settings.sample_subset_enabled,
            "Restrict decoding and review to selected samples",
        );
        if !settings.sample_subset_enabled {
            ui.small("All header samples are decoded within the query's explicit cell budget.");
            return;
        }
        let Some(query) = query else {
            ui.small("Sample names become available after this track finishes loading.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Find sample");
            ui.add(
                egui::TextEdit::singleline(sample_search)
                    .desired_width(220.0)
                    .hint_text("Sample name"),
            )
            .labelled_by(label.id);
            if ui.button("Clear selection").clicked() {
                settings.sample_subset.clear();
            }
        });
        let search = sample_search.to_ascii_lowercase();
        let matching = query
            .header
            .samples
            .iter()
            .enumerate()
            .filter_map(|(index, sample)| {
                (search.is_empty() || sample.to_ascii_lowercase().contains(&search))
                    .then_some(index)
            })
            .collect::<Vec<_>>();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Select matching").clicked() {
                for index in &matching {
                    let sample = &query.header.samples[*index];
                    if settings.sample_subset.len() == rgv_core::MAX_VARIANT_SAMPLE_SUBSET {
                        break;
                    }
                    if !settings.sample_subset.contains(sample) {
                        settings.sample_subset.push(sample.clone());
                    }
                }
            }
            ui.label(format!(
                "{} selected · {} matching · {} total",
                settings.sample_subset.len(),
                matching.len(),
                query.header.samples.len()
            ));
        });
        egui::ScrollArea::vertical().max_height(180.0).show_rows(
            ui,
            19.0,
            matching.len(),
            |ui, rows| {
                for row in rows {
                    let sample = &query.header.samples[matching[row]];
                    let mut selected = settings.sample_subset.contains(sample);
                    if ui.checkbox(&mut selected, sample).changed() {
                        update_string_membership(&mut settings.sample_subset, sample, selected);
                    }
                }
            },
        );
    });

    display_section(
        ui,
        "variant-conditions",
        "INFO and FORMAT conditions",
        "",
        false,
        |ui| {
            let mut remove = None;
            for (index, predicate) in settings.field_predicates.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(format_variant_predicate(predicate));
                    if ui.small_button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                settings.field_predicates.remove(index);
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("Field scope")
                    .selected_text(match predicate_scope {
                        VariantFieldScope::Info => "INFO",
                        VariantFieldScope::Format => "FORMAT",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(predicate_scope, VariantFieldScope::Info, "INFO");
                        ui.selectable_value(predicate_scope, VariantFieldScope::Format, "FORMAT");
                    });
                if let Some(query) = query {
                    let schemas = match predicate_scope {
                        VariantFieldScope::Info => &query.header.info,
                        VariantFieldScope::Format => &query.header.formats,
                    };
                    egui::ComboBox::from_label("Field")
                        .selected_text(predicate_key.as_str())
                        .show_ui(ui, |ui| {
                            for schema in schemas {
                                ui.selectable_value(predicate_key, schema.id.clone(), &schema.id)
                                    .on_hover_text(&schema.description);
                            }
                        });
                } else {
                    let label = ui.label("Field");
                    ui.add(
                        egui::TextEdit::singleline(predicate_key)
                            .desired_width(90.0)
                            .hint_text("Field"),
                    )
                    .labelled_by(label.id);
                }
                egui::ComboBox::from_label("Operator")
                    .selected_text(variant_predicate_operator_label(*predicate_operator))
                    .show_ui(ui, |ui| {
                        for operator in [
                            VariantPredicateOperator::Exists,
                            VariantPredicateOperator::Equals,
                            VariantPredicateOperator::NotEquals,
                            VariantPredicateOperator::Contains,
                            VariantPredicateOperator::GreaterThan,
                            VariantPredicateOperator::GreaterOrEqual,
                            VariantPredicateOperator::LessThan,
                            VariantPredicateOperator::LessOrEqual,
                        ] {
                            ui.selectable_value(
                                predicate_operator,
                                operator,
                                variant_predicate_operator_label(operator),
                            );
                        }
                    });
                if *predicate_operator != VariantPredicateOperator::Exists {
                    let label = ui.label("Value");
                    ui.add(
                        egui::TextEdit::singleline(predicate_value)
                            .desired_width(100.0)
                            .hint_text("Value"),
                    )
                    .labelled_by(label.id);
                }
            });
            missing_rule_ui(
                ui,
                "Missing field",
                predicate_missing,
                "variant-predicate-missing",
            );
            if ui
                .add_enabled(
                    settings.field_predicates.len() < rgv_core::MAX_VARIANT_FIELD_PREDICATES,
                    egui::Button::new("Add condition"),
                )
                .clicked()
            {
                match build_variant_predicate(
                    *predicate_scope,
                    predicate_key,
                    *predicate_operator,
                    predicate_value,
                    *predicate_missing,
                ) {
                    Ok(predicate) => {
                        settings.field_predicates.push(predicate);
                        *predicate_error = None;
                    }
                    Err(error) => *predicate_error = Some(error),
                }
            }
            if let Some(error) = predicate_error {
                ui.colored_label(crate::theme::adapt(egui::Color32::DARK_RED), error);
            }
            ui.small(
            "FORMAT conditions match when any selected sample satisfies the condition; missing behavior is always explicit.",
        );
        },
    );

    if let Some(query) = query {
        ui.small(format!(
            "Query examined {} records · filtered {} · retained {} · decoded {}/{} samples",
            query.provenance.records_examined,
            query.provenance.records_filtered,
            query.records.len(),
            query.provenance.selected_samples,
            query.provenance.total_samples,
        ));
    }
}

pub(crate) fn update_string_membership(values: &mut Vec<String>, value: &str, selected: bool) {
    if selected {
        if !values.iter().any(|candidate| candidate == value) {
            values.push(value.to_owned());
        }
    } else {
        values.retain(|candidate| candidate != value);
    }
}

pub(crate) fn variant_type_groups() -> [(VariantTypeGroup, &'static str); 13] {
    [
        (VariantTypeGroup::Snv, "SNV"),
        (VariantTypeGroup::Mnv, "MNV"),
        (VariantTypeGroup::Insertion, "Insertion"),
        (VariantTypeGroup::Deletion, "Deletion"),
        (VariantTypeGroup::Complex, "Complex"),
        (VariantTypeGroup::StructuralDeletion, "SV deletion"),
        (VariantTypeGroup::StructuralInsertion, "SV insertion"),
        (VariantTypeGroup::Inversion, "Inversion"),
        (VariantTypeGroup::Duplication, "Duplication"),
        (VariantTypeGroup::CopyNumber, "Copy number"),
        (VariantTypeGroup::Breakend, "Breakend"),
        (VariantTypeGroup::SpanningDeletion, "Spanning deletion"),
        (VariantTypeGroup::OtherSymbolic, "Other symbolic"),
    ]
}

pub(crate) fn variant_genotype_filter_label(filter: VariantGenotypeFilter) -> &'static str {
    match filter {
        VariantGenotypeFilter::Any => "Any genotype",
        VariantGenotypeFilter::Called => "Called",
        VariantGenotypeFilter::Missing => "Missing",
        VariantGenotypeFilter::HomReference => "Homozygous reference",
        VariantGenotypeFilter::Heterozygous => "Heterozygous",
        VariantGenotypeFilter::HomAlternate => "Homozygous alternate",
        VariantGenotypeFilter::NonReference => "Any non-reference allele",
        VariantGenotypeFilter::Phased => "Fully phased",
        VariantGenotypeFilter::Unphased => "Contains unphased separator",
    }
}

pub(crate) fn missing_rule_ui(
    ui: &mut egui::Ui,
    label: &str,
    rule: &mut VariantMissingValueRule,
    id: &'static str,
) {
    ui.horizontal_wrapped(|ui| {
        let label_response = ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(match rule {
                VariantMissingValueRule::Include => "Include missing",
                VariantMissingValueRule::Exclude => "Exclude missing",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(rule, VariantMissingValueRule::Include, "Include missing");
                ui.selectable_value(rule, VariantMissingValueRule::Exclude, "Exclude missing");
            })
            .response
            .labelled_by(label_response.id);
    });
}

pub(crate) fn variant_predicate_operator_label(operator: VariantPredicateOperator) -> &'static str {
    match operator {
        VariantPredicateOperator::Exists => "exists",
        VariantPredicateOperator::Equals => "=",
        VariantPredicateOperator::NotEquals => "≠",
        VariantPredicateOperator::Contains => "contains",
        VariantPredicateOperator::GreaterThan => ">",
        VariantPredicateOperator::GreaterOrEqual => "≥",
        VariantPredicateOperator::LessThan => "<",
        VariantPredicateOperator::LessOrEqual => "≤",
    }
}

pub(crate) fn build_variant_predicate(
    scope: VariantFieldScope,
    key: &str,
    operator: VariantPredicateOperator,
    value: &str,
    missing: VariantMissingValueRule,
) -> Result<VariantFieldPredicate, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Choose an INFO or FORMAT field".to_owned());
    }
    let value = value.trim();
    let numeric = || {
        value
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| "A finite numeric comparison value is required".to_owned())
    };
    let comparison = match operator {
        VariantPredicateOperator::Exists => VariantFieldComparison::Exists,
        VariantPredicateOperator::Equals if !value.is_empty() => {
            VariantFieldComparison::Equals(value.to_owned())
        }
        VariantPredicateOperator::NotEquals if !value.is_empty() => {
            VariantFieldComparison::NotEquals(value.to_owned())
        }
        VariantPredicateOperator::Contains if !value.is_empty() => {
            VariantFieldComparison::Contains(value.to_owned())
        }
        VariantPredicateOperator::Equals
        | VariantPredicateOperator::NotEquals
        | VariantPredicateOperator::Contains => {
            return Err("A comparison value is required".to_owned());
        }
        VariantPredicateOperator::GreaterThan => VariantFieldComparison::GreaterThan(numeric()?),
        VariantPredicateOperator::GreaterOrEqual => {
            VariantFieldComparison::GreaterOrEqual(numeric()?)
        }
        VariantPredicateOperator::LessThan => VariantFieldComparison::LessThan(numeric()?),
        VariantPredicateOperator::LessOrEqual => VariantFieldComparison::LessOrEqual(numeric()?),
    };
    Ok(VariantFieldPredicate {
        scope,
        key: key.to_owned(),
        comparison,
        missing,
    })
}

pub(crate) fn format_variant_predicate(predicate: &VariantFieldPredicate) -> String {
    let scope = match predicate.scope {
        VariantFieldScope::Info => "INFO",
        VariantFieldScope::Format => "FORMAT(any selected sample)",
    };
    let comparison = match &predicate.comparison {
        VariantFieldComparison::Exists => "exists".to_owned(),
        VariantFieldComparison::Equals(value) => format!("= {value}"),
        VariantFieldComparison::NotEquals(value) => format!("≠ {value}"),
        VariantFieldComparison::Contains(value) => format!("contains {value}"),
        VariantFieldComparison::GreaterThan(value) => format!("> {value}"),
        VariantFieldComparison::GreaterOrEqual(value) => format!("≥ {value}"),
        VariantFieldComparison::LessThan(value) => format!("< {value}"),
        VariantFieldComparison::LessOrEqual(value) => format!("≤ {value}"),
    };
    let missing = match predicate.missing {
        VariantMissingValueRule::Include => "include missing",
        VariantMissingValueRule::Exclude => "exclude missing",
    };
    format!("{scope}/{} {comparison} · {missing}", predicate.key)
}

fn variant_site_color_mode_label(mode: &VariantColorMode) -> String {
    match mode {
        VariantColorMode::Type => "Variant type".to_owned(),
        VariantColorMode::Genotype => "Selected-sample genotype".to_owned(),
        VariantColorMode::AlleleFrequency { bars: true } => "Allele frequency (bars)".to_owned(),
        VariantColorMode::AlleleFrequency { bars: false } => {
            "Allele frequency (colour scale)".to_owned()
        }
        VariantColorMode::AlleleFraction { bars: true } => {
            "Allele fraction AC/AN (bars)".to_owned()
        }
        VariantColorMode::AlleleFraction { bars: false } => {
            "Allele fraction AC/AN (colour scale)".to_owned()
        }
        VariantColorMode::CarrierFraction { bars: true } => "Carrier fraction (bars)".to_owned(),
        VariantColorMode::CarrierFraction { bars: false } => {
            "Carrier fraction (colour scale)".to_owned()
        }
        VariantColorMode::InfoField { key } => format!("INFO: {key}"),
    }
}

fn legend_color32(color: rgv_layout::Rgba) -> egui::Color32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        channel(color.red),
        channel(color.green),
        channel(color.blue),
        channel(color.alpha),
    )
}

/// The legend of a variant colour mode, drawn from the same colours as the track. The values of
/// a categorical field can be recoloured here; a changed colour is stored with the track.
fn variant_color_legend_ui(
    ui: &mut egui::Ui,
    settings: &mut VariantTrackSettings,
    legend: &rgv_layout::VariantColorLegend,
    id_salt: &str,
) {
    let Some(category_key) = &legend.category_key else {
        ui.horizontal_wrapped(|ui| {
            for item in &legend.items {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 2.0, legend_color32(item.color));
                ui.small(&item.label);
            }
        });
        return;
    };
    if legend.items.is_empty() {
        ui.small("No values among the loaded records.");
    }
    ui.push_id(id_salt, |ui| {
        ui.horizontal_wrapped(|ui| {
            for item in &legend.items {
                // The trailing "… N more" and "Not loaded" entries are not field values.
                if item.label.starts_with('…') || item.label == "Not loaded" {
                    ui.small(&item.label);
                    continue;
                }
                let mut color = legend_color32(item.color);
                if ui.color_edit_button_srgba(&mut color).changed() {
                    settings
                        .category_colors
                        .entry(category_key.clone())
                        .or_default()
                        .insert(item.label.clone(), color.to_srgba_unmultiplied());
                }
                ui.small(&item.label);
            }
        });
        if settings
            .category_colors
            .get(category_key)
            .is_some_and(|table| !table.is_empty())
            && ui.small_button("Reset to default colours").clicked()
        {
            settings.category_colors.remove(category_key);
        }
    });
    ui.small("A value keeps its colour wherever the view is. Values listed are those loaded.");
}

/// Editor for the rarity scale's stops: a frequency (as a percentage) and a colour each, from
/// common to rare. A stop's frequency is kept between its neighbours', so the scale always
/// runs one way; the last two stops cannot be removed.
fn variant_rarity_stops_ui(ui: &mut egui::Ui, settings: &mut VariantTrackSettings) {
    egui::CollapsingHeader::new("Rarity colours")
        .id_salt("variant-rarity-stops")
        .show(ui, |ui| {
            let mut stops = settings.effective_rarity_stops().to_vec();
            let before = stops.clone();
            let mut remove = None;
            for index in 0..stops.len() {
                // Bounds from the neighbours, read before this stop is borrowed for editing.
                let upper = index
                    .checked_sub(1)
                    .map_or(1.0, |above| stops[above].frequency * 0.999);
                let lower = stops
                    .get(index + 1)
                    .map_or(1e-9, |below| below.frequency * 1.001);
                let removable = stops.len() > 2;
                let stop = &mut stops[index];
                ui.horizontal_wrapped(|ui| {
                    ui.color_edit_button_srgb(&mut stop.color);
                    let mut percent = f64::from(stop.frequency) * 100.0;
                    let speed = percent * 0.02;
                    let response = ui.add(
                        egui::DragValue::new(&mut percent)
                            .speed(speed)
                            .range(f64::from(lower) * 100.0..=f64::from(upper) * 100.0)
                            .max_decimals(6)
                            .suffix("%"),
                    );
                    if response.changed() {
                        stop.frequency = (percent / 100.0) as f32;
                    }
                    if ui
                        .add_enabled(removable, egui::Button::new("Remove").small())
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                stops.remove(index);
            }
            ui.horizontal_wrapped(|ui| {
                if stops.len() < rgv_core::MAX_VARIANT_RARITY_STOPS
                    && ui.small_button("Add a rarer stop").clicked()
                    && let Some(last) = stops.last().copied()
                {
                    stops.push(rgv_core::VariantRarityStop {
                        frequency: (last.frequency / 10.0).max(1e-9),
                        color: last.color,
                    });
                }
                if !settings.rarity_stops.is_empty()
                    && ui.small_button("Reset to defaults").clicked()
                {
                    stops = rgv_core::DEFAULT_VARIANT_RARITY_STOPS.to_vec();
                }
            });
            ui.small(
                "Frequencies at or above the first stop take its colour; those at or below the \
                 last take the last. Between stops the colour is blended on a log scale.",
            );
            if stops != before {
                settings.rarity_stops = if stops == rgv_core::DEFAULT_VARIANT_RARITY_STOPS {
                    Vec::new()
                } else {
                    stops
                };
            }
        });
}

/// Min/max editors for a numeric colour field. The range is stored per field, so switching
/// between fields does not carry one field's range to another.
fn variant_field_range_ui(
    ui: &mut egui::Ui,
    settings: &mut VariantTrackSettings,
    legend: &rgv_layout::VariantColorLegend,
    id_salt: &str,
    site: bool,
) {
    let Some((color_key, range)) = &legend.range else {
        return;
    };
    let stored = settings.field_color_ranges.contains_key(color_key);
    ui.push_id(id_salt, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (mut min, mut max) = (range.min, range.max);
            let speed = f64::from(((max - min).abs() / 100.0).max(0.001));
            ui.label("Min");
            let min_changed = ui.add(egui::DragValue::new(&mut min).speed(speed)).changed();
            ui.label("Max");
            let max_changed = ui.add(egui::DragValue::new(&mut max).speed(speed)).changed();
            if min_changed || max_changed {
                if min > max {
                    if min_changed {
                        max = min;
                    } else {
                        min = max;
                    }
                }
                settings
                    .field_color_ranges
                    .insert(color_key.clone(), VariantColorRange { min, max });
            }
            if ui
                .add_enabled(stored, egui::Button::new("Rescale to loaded view").small())
                .on_hover_text(
                    "Takes the range from the records loaded now, then keeps it while you navigate.",
                )
                .clicked()
            {
                settings.field_color_ranges.remove(color_key);
                // The older shared bounds would otherwise override the new range.
                if site {
                    settings.color_scale_min = None;
                    settings.color_scale_max = None;
                } else {
                    settings.genotype_color_scale_min = None;
                    settings.genotype_color_scale_max = None;
                }
            }
        });
    });
}

/// Sample-attribute filter clauses. The first clause is the original single filter; further
/// clauses are combined with it by all-of or any-of.
fn variant_sample_filter_ui(
    ui: &mut egui::Ui,
    settings: &mut VariantTrackSettings,
    table: &SampleMetadataTable,
) {
    let default_clause = || VariantSampleAttributeFilter {
        column: table.columns[0].clone(),
        value: table
            .distinct_values(0)
            .first()
            .copied()
            .unwrap_or_default()
            .to_owned(),
        operator: VariantSampleAttributeOperator::Equals,
    };
    let mut clauses = settings
        .sample_attribute_clauses()
        .cloned()
        .collect::<Vec<_>>();
    let before = clauses.clone();
    let mut filter_enabled = !clauses.is_empty();
    if ui
        .checkbox(&mut filter_enabled, "Filter samples by attribute")
        .changed()
    {
        if filter_enabled {
            clauses.push(default_clause());
        } else {
            clauses.clear();
        }
    }
    let mut remove = None;
    for (index, clause) in clauses.iter_mut().enumerate() {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt(("variant-filter-attr-column", index))
                .selected_text(&clause.column)
                .show_ui(ui, |ui| {
                    for column in &table.columns {
                        ui.selectable_value(&mut clause.column, column.clone(), column);
                    }
                });
            egui::ComboBox::from_id_salt(("variant-filter-attr-operator", index))
                .selected_text(clause.operator.label())
                .width(96.0)
                .show_ui(ui, |ui| {
                    for operator in VariantSampleAttributeOperator::ALL {
                        ui.selectable_value(&mut clause.operator, operator, operator.label());
                    }
                });
            if clause.operator.takes_value() {
                ui.add(
                    egui::TextEdit::singleline(&mut clause.value)
                        .desired_width(96.0)
                        .hint_text("value"),
                );
                if let Some(column_index) = table.column_index(&clause.column) {
                    egui::ComboBox::from_id_salt(("variant-filter-attr-value", index))
                        .selected_text("…")
                        .width(28.0)
                        .show_ui(ui, |ui| {
                            for value in table.distinct_values(column_index) {
                                if ui.selectable_label(clause.value == value, value).clicked() {
                                    value.clone_into(&mut clause.value);
                                }
                            }
                        });
                }
            }
            if ui.small_button("Remove").clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        clauses.remove(index);
    }
    if !clauses.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if clauses.len() < rgv_core::MAX_VARIANT_FIELD_PREDICATES
                && ui.small_button("Add a condition").clicked()
            {
                clauses.push(default_clause());
            }
            if clauses.len() > 1 {
                ui.radio_value(
                    &mut settings.sample_attribute_filter_match_any,
                    false,
                    "Match all",
                );
                ui.radio_value(
                    &mut settings.sample_attribute_filter_match_any,
                    true,
                    "Match any",
                );
            }
        });
    }
    if clauses != before {
        let mut clauses = clauses.into_iter();
        settings.sample_attribute_filter = clauses.next();
        settings.sample_attribute_filters = clauses.collect();
    }
}

/// The guide-line values of a comma- or space-separated list; what is not a number is left
/// out, as are values beyond the most a track draws.
pub(crate) fn parse_guide_lines(text: &str) -> Vec<f32> {
    text.split([',', ' ', ';'])
        .filter_map(|value| value.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .take(rgv_core::MAX_QUANTITATIVE_GUIDE_LINES)
        .collect()
}

/// The mutation classes a MAF commonly names, offered when giving a class its own colour.
const COMMON_MUTATION_CLASSES: [&str; 12] = [
    "Missense_Mutation",
    "Nonsense_Mutation",
    "Frame_Shift_Del",
    "Frame_Shift_Ins",
    "In_Frame_Del",
    "In_Frame_Ins",
    "Splice_Site",
    "Silent",
    "Nonstop_Mutation",
    "Translation_Start_Site",
    "3'UTR",
    "5'UTR",
];

/// Colours of single mutation classes, replacing the built-in ones.
pub(crate) fn mutation_class_colors_ui(
    ui: &mut egui::Ui,
    settings: &mut MutationTrackSettings,
    track_id: TrackId,
) {
    ui.push_id(("mutation-class-colors", track_id.get()), |ui| {
        ui.label("Class colours");
        let mut remove = None;
        for (class, color) in &mut settings.class_colors {
            ui.horizontal_wrapped(|ui| {
                ui.color_edit_button_srgb(color);
                ui.label(class.as_str());
                if ui.small_button("Remove").clicked() {
                    remove = Some(class.clone());
                }
            });
        }
        if let Some(class) = remove {
            settings.class_colors.remove(&class);
        }
        if settings.class_colors.len() < rgv_core::MAX_MUTATION_CLASS_COLORS {
            let name_id = ui.id().with("new-class");
            let mut name = ui.data_mut(|data| data.get_temp::<String>(name_id).unwrap_or_default());
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .hint_text("class, e.g. Missense_Mutation")
                        .desired_width(170.0),
                );
                egui::ComboBox::from_id_salt("common-classes")
                    .selected_text("…")
                    .width(28.0)
                    .show_ui(ui, |ui| {
                        for class in COMMON_MUTATION_CLASSES {
                            if ui.selectable_label(name == class, class).clicked() {
                                class.clone_into(&mut name);
                            }
                        }
                    });
                let class = name.trim().to_owned();
                if ui
                    .add_enabled(!class.is_empty(), egui::Button::new("Set a colour"))
                    .clicked()
                {
                    settings.class_colors.entry(class).or_insert([200, 60, 60]);
                    name.clear();
                }
            });
            ui.data_mut(|data| data.insert_temp(name_id, name));
        }
        ui.small(
            "Used when colouring by variant classification; names match without regard to case.",
        );
    });
}

/// Which samples a cohort track draws and in what order, by the sample table's attributes.
pub(crate) fn cohort_sample_settings_ui(
    ui: &mut egui::Ui,
    cohort: &mut rgv_core::CohortSampleSettings,
    sample_metadata: Option<&SampleMetadataTable>,
    track_id: TrackId,
) {
    ui.push_id(("cohort-samples", track_id.get()), |ui| {
        ui.separator();
        ui.label("Samples by attribute");
        let Some(table) = sample_metadata.filter(|table| !table.columns.is_empty()) else {
            ui.small(
                "Load a sample table (Tracks, Sample attributes) to sort, group and filter \
                 this track's samples by attribute.",
            );
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let mut sorted = !cohort.sort_columns.is_empty();
            if ui.checkbox(&mut sorted, "Sort by").changed() {
                cohort.sort_columns = if sorted {
                    vec![table.columns[0].clone()]
                } else {
                    Vec::new()
                };
            }
            let mut remove = None;
            for (index, column) in cohort.sort_columns.iter_mut().enumerate() {
                egui::ComboBox::from_id_salt(("cohort-sort", index))
                    .selected_text(column.as_str())
                    .show_ui(ui, |ui| {
                        for candidate in &table.columns {
                            ui.selectable_value(column, candidate.clone(), candidate);
                        }
                    });
                if index > 0 && ui.small_button("x").on_hover_text("Remove").clicked() {
                    remove = Some(index);
                }
            }
            if let Some(index) = remove {
                cohort.sort_columns.remove(index);
            }
            if sorted {
                if cohort.sort_columns.len() < 4 && ui.small_button("then by").clicked() {
                    cohort.sort_columns.push(table.columns[0].clone());
                }
                ui.checkbox(&mut cohort.sort_descending, "descending");
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut grouped = cohort.group_column.is_some();
            if ui.checkbox(&mut grouped, "Group by").changed() {
                cohort.group_column = grouped.then(|| table.columns[0].clone());
            }
            if let Some(column) = &mut cohort.group_column {
                egui::ComboBox::from_id_salt("cohort-group")
                    .selected_text(column.as_str())
                    .show_ui(ui, |ui| {
                        for candidate in &table.columns {
                            ui.selectable_value(column, candidate.clone(), candidate);
                        }
                    });
            }
        });
        let default_clause = || VariantSampleAttributeFilter {
            column: table.columns[0].clone(),
            value: table
                .distinct_values(0)
                .first()
                .copied()
                .unwrap_or_default()
                .to_owned(),
            operator: VariantSampleAttributeOperator::Equals,
        };
        let mut filtered = !cohort.filters.is_empty();
        if ui
            .checkbox(&mut filtered, "Show only samples where")
            .changed()
        {
            cohort.filters = if filtered {
                vec![default_clause()]
            } else {
                Vec::new()
            };
        }
        let mut remove = None;
        for (index, clause) in cohort.filters.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt(("cohort-filter-column", index))
                    .selected_text(&clause.column)
                    .show_ui(ui, |ui| {
                        for column in &table.columns {
                            ui.selectable_value(&mut clause.column, column.clone(), column);
                        }
                    });
                egui::ComboBox::from_id_salt(("cohort-filter-operator", index))
                    .selected_text(clause.operator.label())
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for operator in VariantSampleAttributeOperator::ALL {
                            ui.selectable_value(&mut clause.operator, operator, operator.label());
                        }
                    });
                if clause.operator.takes_value() {
                    ui.add(
                        egui::TextEdit::singleline(&mut clause.value)
                            .desired_width(96.0)
                            .hint_text("value"),
                    );
                    if let Some(column_index) = table.column_index(&clause.column) {
                        egui::ComboBox::from_id_salt(("cohort-filter-value", index))
                            .selected_text("…")
                            .width(28.0)
                            .show_ui(ui, |ui| {
                                for value in table.distinct_values(column_index) {
                                    if ui.selectable_label(clause.value == value, value).clicked() {
                                        value.clone_into(&mut clause.value);
                                    }
                                }
                            });
                    }
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            cohort.filters.remove(index);
        }
        if !cohort.filters.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if cohort.filters.len() < rgv_core::MAX_VARIANT_FIELD_PREDICATES
                    && ui.small_button("Add a condition").clicked()
                {
                    cohort.filters.push(default_clause());
                }
                if cohort.filters.len() > 1 {
                    ui.radio_value(&mut cohort.filter_match_any, false, "Match all");
                    ui.radio_value(&mut cohort.filter_match_any, true, "Match any");
                }
            });
        }
    });
}

/// The cohort options of a copy-number track: how rows are drawn, the frequency summary, an
/// overlaid mutation track, and its samples by attribute.
pub(crate) fn copy_number_cohort_settings_ui(
    ui: &mut egui::Ui,
    settings: &mut CopyNumberTrackSettings,
    sample_metadata: Option<&SampleMetadataTable>,
    mutation_tracks: &[(TrackId, String)],
    track_id: TrackId,
) {
    ui.push_id(("copy-number-cohort", track_id.get()), |ui| {
        egui::ComboBox::from_label("Draw each sample as")
            .selected_text(settings.display_mode.label())
            .show_ui(ui, |ui| {
                for mode in rgv_core::CopyNumberDisplayMode::ALL {
                    ui.selectable_value(&mut settings.display_mode, mode, mode.label());
                }
            });
        ui.checkbox(
            &mut settings.frequency_summary,
            "Show amplification and deletion frequency",
        )
        .on_hover_text(
            "Above the rows: the share of the drawn samples amplified (upwards) and deleted \
             (downwards) at each position.",
        );
        if settings.frequency_summary {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut settings.amplification_threshold)
                        .range(0.0..=100.0)
                        .speed(0.01)
                        .prefix("amplified above neutral by "),
                );
                ui.add(
                    egui::DragValue::new(&mut settings.deletion_threshold)
                        .range(0.0..=100.0)
                        .speed(0.01)
                        .prefix("deleted below by "),
                );
            });
        }
        if !mutation_tracks.is_empty() {
            egui::ComboBox::from_label("Mark mutations from")
                .selected_text(
                    settings
                        .overlay_mutation_track
                        .and_then(|selected| {
                            mutation_tracks
                                .iter()
                                .find(|(id, _)| *id == selected)
                                .map(|(_, name)| name.as_str())
                        })
                        .unwrap_or("none"),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut settings.overlay_mutation_track, None, "none");
                    for (id, name) in mutation_tracks {
                        ui.selectable_value(&mut settings.overlay_mutation_track, Some(*id), name);
                    }
                })
                .response
                .on_hover_text(
                    "Mutations of that track are marked on the rows of the samples the two \
                     tracks share, by sample name.",
                );
        }
    });
    cohort_sample_settings_ui(ui, &mut settings.cohort, sample_metadata, track_id);
}

/// One folding section of the Display tab. While folded its header carries a short summary of
/// its state, so the whole configuration reads at a glance without opening anything.
pub(crate) fn display_section(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    summary: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let id = ui.make_persistent_id(("display-section", id));
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    let open = state.is_open();
    state
        .show_header(ui, |ui| {
            ui.strong(title);
            if !open && !summary.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(summary).weak()).truncate());
                });
            }
        })
        .body(|ui| {
            body(ui);
            ui.add_space(4.0);
        });
    ui.separator();
}
