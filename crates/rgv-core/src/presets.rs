//! Named bundles of alignment display settings.
//!
//! IGV has three fixed experiment types (DNA, RNA, third generation) with per-type defaults.
//! Here a preset is a named copy of a track's whole settings: three are built in with IGV's
//! per-type values, and any track's current settings can be saved as another and chosen as the
//! default for new tracks.

use serde::{Deserialize, Serialize};

use crate::{AlignmentReadSampling, OverlappingMatePolicy, ReadStackingMode, SessionFilters};

/// The built-in presets, in menu order.
pub const BUILT_IN_ALIGNMENT_PRESETS: [&str; 4] =
    ["Short reads", "RNA", "Long reads", IGV_COMPARISON_PRESET];

/// The preset that shows the reads IGV shows, on the rows IGV puts them on.
pub const IGV_COMPARISON_PRESET: &str = "IGV comparison";

/// A preset a user saved. The settings are kept as the JSON a session stores them as, so a
/// preset written by one version loads in a later one with that version's defaults for
/// anything it does not mention.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AlignmentPreset {
    pub name: String,
    pub settings: serde_json::Value,
}

impl AlignmentPreset {
    /// A preset of `filters` as they stand, without what belongs to one view of one track: the
    /// position a base sort is anchored at.
    #[must_use]
    pub fn capture(name: &str, filters: &SessionFilters) -> Self {
        let mut filters = filters.clone();
        filters.alignment_sort_anchor = None;
        Self {
            name: name.trim().to_owned(),
            settings: serde_json::to_value(&filters).unwrap_or(serde_json::Value::Null),
        }
    }

    /// The settings this preset holds, or `None` if they no longer parse.
    #[must_use]
    pub fn filters(&self) -> Option<SessionFilters> {
        serde_json::from_value(self.settings.clone()).ok()
    }
}

/// The settings of the built-in preset `name`.
///
/// - **Short reads**: the settings of a new track.
/// - **RNA**: IGV's RNA overrides. Insert-size bounds are not inferred (spliced pairs span
///   introns) and are fixed at 50 to 100,000; every junction is counted, with no minimum flank.
/// - **Long reads**: IGV's third-generation overrides. Reads are not downsampled, clips under
///   20 bases are not marked, and no insert-size bounds are inferred.
/// - **IGV comparison**: the reads IGV shows with its default preferences and downsampling
///   off (duplicates and vendor-failed reads hidden, secondary and supplementary shown, every
///   read given a row), packed into rows as IGV packs them, and counted in coverage as IGV
///   counts them (a base covered by both mates of a pair counts twice), and coloured as IGV
///   colours them by default, by insert size and pair orientation. For comparing the two side by
///   side: turn "Downsample reads" off in IGV, or it shows a random subset.
#[must_use]
pub fn built_in_alignment_preset(name: &str) -> Option<SessionFilters> {
    let mut filters = SessionFilters::default();
    match name {
        "Short reads" => {}
        "RNA" => {
            filters.auto_template_length_bounds = false;
            filters.minimum_template_length = Some(50);
            filters.maximum_template_length = Some(100_000);
            filters.minimum_junction_depth = 1;
            filters.minimum_junction_flank = 0;
            filters.show_junctions = true;
        }
        "Long reads" => {
            filters.auto_template_length_bounds = false;
            filters.read_sampling = AlignmentReadSampling::Complete;
            filters.minimum_clip_size = 20;
        }
        IGV_COMPARISON_PRESET => {
            filters.read_stacking_mode = ReadStackingMode::Igv;
            filters.read_sampling = AlignmentReadSampling::Complete;
            filters.include_secondary = true;
            filters.include_supplementary = true;
            // IGV's coverage counts a base covered by both mates of a pair twice.
            filters.overlapping_mate_policy = OverlappingMatePolicy::CountBoth;
            // IGV's default colouring, "insert size and pair orientation".
            filters.alignment_color_mode = crate::AlignmentColorMode::UnexpectedPair;
        }
        _ => return None,
    }
    Some(filters)
}

/// Every preset name on offer: the built-in ones, then `user`'s, without duplicates.
#[must_use]
pub fn alignment_preset_names(user: &[AlignmentPreset]) -> Vec<String> {
    let mut names = BUILT_IN_ALIGNMENT_PRESETS
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<Vec<_>>();
    for preset in user {
        if !names.contains(&preset.name) {
            names.push(preset.name.clone());
        }
    }
    names
}

/// The settings of the preset called `name`: a built-in one, else one of `user`'s.
#[must_use]
pub fn resolve_alignment_preset(name: &str, user: &[AlignmentPreset]) -> Option<SessionFilters> {
    built_in_alignment_preset(name).or_else(|| {
        user.iter()
            .find(|preset| preset.name == name)
            .and_then(AlignmentPreset::filters)
    })
}

/// Adds or replaces a user preset. A built-in name, or an empty one, is refused.
pub fn save_alignment_preset(
    user: &mut Vec<AlignmentPreset>,
    preset: AlignmentPreset,
) -> Result<(), String> {
    if preset.name.is_empty() {
        return Err("a preset needs a name".to_owned());
    }
    if BUILT_IN_ALIGNMENT_PRESETS.contains(&preset.name.as_str()) {
        return Err(format!("{} is a built-in preset", preset.name));
    }
    match user
        .iter_mut()
        .find(|existing| existing.name == preset.name)
    {
        Some(existing) => *existing = preset,
        None => user.push(preset),
    }
    Ok(())
}

/// Removes the saved preset called `name`. Returns whether there was one.
pub fn delete_alignment_preset(user: &mut Vec<AlignmentPreset>, name: &str) -> bool {
    let before = user.len();
    user.retain(|preset| preset.name != name);
    user.len() != before
}

/// A preset as a file: JSON holding its name and settings, readable by any later version.
pub fn alignment_preset_to_file(preset: &AlignmentPreset) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "rgv_alignment_preset": 1,
        "name": preset.name,
        "settings": preset.settings,
    }))
    .unwrap_or_default()
}

/// Reads a preset file written by [`alignment_preset_to_file`]. The settings must still parse.
pub fn alignment_preset_from_file(text: &str) -> Result<AlignmentPreset, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("not a preset file: {error}"))?;
    if value.get("rgv_alignment_preset").is_none() {
        return Err("not an RGV alignment preset file".to_owned());
    }
    let preset = AlignmentPreset {
        name: value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned(),
        settings: value
            .get("settings")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
    };
    if preset.filters().is_none() {
        return Err("the preset's settings could not be read".to_owned());
    }
    Ok(preset)
}

/// The built-in preset the sequencing platforms of a file's read groups (`@RG PL`) point to,
/// when they all agree on one that is not the default.
#[must_use]
pub fn suggested_alignment_preset<'a>(
    platforms: impl IntoIterator<Item = &'a str>,
) -> Option<&'static str> {
    let mut long_reads = None;
    for platform in platforms {
        let long = matches!(
            platform.to_ascii_uppercase().as_str(),
            "PACBIO" | "ONT" | "NANOPORE"
        );
        match long_reads {
            None => long_reads = Some(long),
            Some(seen) if seen != long => return None,
            Some(_) => {}
        }
    }
    (long_reads == Some(true)).then_some("Long reads")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_presets_hold_igvs_per_type_values() {
        assert_eq!(
            built_in_alignment_preset("Short reads"),
            Some(SessionFilters::default())
        );
        let rna = built_in_alignment_preset("RNA").unwrap();
        assert!(!rna.auto_template_length_bounds);
        assert_eq!(
            (rna.minimum_template_length, rna.maximum_template_length),
            (Some(50), Some(100_000))
        );
        assert_eq!(
            (rna.minimum_junction_depth, rna.minimum_junction_flank),
            (1, 0)
        );
        let long = built_in_alignment_preset("Long reads").unwrap();
        assert_eq!(long.read_sampling, AlignmentReadSampling::Complete);
        assert_eq!(long.minimum_clip_size, 20);
        assert!(!long.auto_template_length_bounds);
        let igv = built_in_alignment_preset(IGV_COMPARISON_PRESET).unwrap();
        assert_eq!(igv.read_stacking_mode, ReadStackingMode::Igv);
        assert_eq!(igv.read_sampling, AlignmentReadSampling::Complete);
        assert!(igv.include_secondary && igv.include_supplementary);
        // With mates counted once, depth differed from IGV's wherever a pair overlapped.
        assert_eq!(
            igv.overlapping_mate_policy,
            OverlappingMatePolicy::CountBoth
        );
        // IGV colours by insert size and pair orientation unless told otherwise.
        assert_eq!(
            igv.alignment_color_mode,
            crate::AlignmentColorMode::UnexpectedPair
        );
        assert_eq!(built_in_alignment_preset("Nonsense"), None);
        for name in BUILT_IN_ALIGNMENT_PRESETS {
            assert!(built_in_alignment_preset(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_saved_preset_round_trips_and_built_in_names_are_reserved() {
        let filters = SessionFilters {
            quick_consensus: true,
            alignment_sort_anchor: Some(1_234),
            ..SessionFilters::default()
        };
        let preset = AlignmentPreset::capture("  Tumour review ", &filters);
        assert_eq!(preset.name, "Tumour review");
        let restored = preset.filters().unwrap();
        assert!(restored.quick_consensus);
        // The anchor belongs to the view the preset was saved from.
        assert_eq!(restored.alignment_sort_anchor, None);

        let mut user = Vec::new();
        save_alignment_preset(&mut user, preset.clone()).unwrap();
        save_alignment_preset(&mut user, preset).unwrap();
        assert_eq!(user.len(), 1);
        assert!(
            save_alignment_preset(&mut user, AlignmentPreset::capture("RNA", &filters)).is_err()
        );
        assert!(save_alignment_preset(&mut user, AlignmentPreset::capture(" ", &filters)).is_err());
        assert_eq!(
            alignment_preset_names(&user),
            [
                "Short reads",
                "RNA",
                "Long reads",
                "IGV comparison",
                "Tumour review"
            ]
        );
        assert!(
            resolve_alignment_preset("Tumour review", &user)
                .unwrap()
                .quick_consensus
        );
        assert_eq!(
            resolve_alignment_preset("RNA", &user),
            built_in_alignment_preset("RNA")
        );
        assert_eq!(resolve_alignment_preset("Missing", &user), None);

        // A preset travels as a file and comes back the same; other JSON is refused.
        let file = alignment_preset_to_file(&user[0]);
        assert_eq!(alignment_preset_from_file(&file).as_ref(), Ok(&user[0]));
        assert!(alignment_preset_from_file("{}").is_err());
        assert!(alignment_preset_from_file("not json").is_err());
        assert!(delete_alignment_preset(&mut user, "Tumour review"));
        assert!(!delete_alignment_preset(&mut user, "Tumour review"));
        assert!(user.is_empty());
        save_alignment_preset(&mut user, alignment_preset_from_file(&file).unwrap()).unwrap();

        // A preset saved by an older version still loads: missing fields take their defaults.
        let old = AlignmentPreset {
            name: "old".to_owned(),
            settings: serde_json::json!({
                "minimum_mapping_quality": 20,
                "include_secondary": true,
                "include_supplementary": true,
                "auxiliary_predicates": []
            }),
        };
        assert_eq!(old.filters().unwrap().minimum_mapping_quality, Some(20));
    }

    #[test]
    fn long_read_platforms_suggest_the_long_read_preset() {
        assert_eq!(suggested_alignment_preset(["PACBIO"]), Some("Long reads"));
        assert_eq!(
            suggested_alignment_preset(["ont", "ONT"]),
            Some("Long reads")
        );
        assert_eq!(suggested_alignment_preset(["ILLUMINA"]), None);
        // Mixed platforms, or none stated, suggest nothing.
        assert_eq!(suggested_alignment_preset(["PACBIO", "ILLUMINA"]), None);
        assert_eq!(suggested_alignment_preset([]), None);
    }
}
