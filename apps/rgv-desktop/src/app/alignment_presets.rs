//! Alignment display presets: applying one to a track, saving a track's settings as one,
//! choosing the default for new tracks, and pointing out the built-in preset a file's header
//! suggests. The presets themselves are in `rgv_core::presets`.

use crate::Viewer;
use anyhow::{Context as _, Result};
use rgv_core::{SessionFilters, TrackId};

impl Viewer {
    /// Every preset on offer, built-in ones first.
    pub(crate) fn alignment_preset_names(&self) -> Vec<String> {
        rgv_core::alignment_preset_names(&self.session.settings.alignment_presets)
    }

    /// The settings a newly added alignment track starts with when the user chose a default
    /// preset; `None` leaves the standard settings.
    pub(crate) fn new_alignment_track_filters(&self) -> Option<SessionFilters> {
        let name = self.session.settings.default_alignment_preset.as_deref()?;
        rgv_core::resolve_alignment_preset(name, &self.session.settings.alignment_presets)
    }

    /// Gives `track_id` the settings of the preset `name`, as one undoable settings change. A
    /// base sort keeps the position it was anchored at.
    pub(crate) fn apply_alignment_preset(&mut self, track_id: TrackId, name: &str) -> Result<()> {
        let mut filters =
            rgv_core::resolve_alignment_preset(name, &self.session.settings.alignment_presets)
                .with_context(|| format!("there is no alignment preset called {name}"))?;
        let mut settings = self
            .session
            .alignment_settings(track_id)
            .context("the alignment track was not found")?;
        filters.alignment_sort_anchor = settings.filters.alignment_sort_anchor;
        settings.filters = filters;
        self.set_alignment_settings(vec![(track_id, settings)])?;
        self.session.data_status = format!("Applied the {name} preset");
        Ok(())
    }

    /// Saves the current settings of `track_id` as the preset `name`, replacing a saved preset
    /// of that name.
    pub(crate) fn save_alignment_preset(&mut self, track_id: TrackId, name: &str) -> Result<()> {
        let settings = self
            .session
            .alignment_settings(track_id)
            .context("the alignment track was not found")?;
        let preset = rgv_core::AlignmentPreset::capture(name, &settings.filters);
        let saved = preset.name.clone();
        rgv_core::save_alignment_preset(&mut self.session.settings.alignment_presets, preset)
            .map_err(anyhow::Error::msg)?;
        self.session.submit_settings();
        self.session.data_status = format!("Saved the preset {saved}");
        Ok(())
    }

    /// Deletes a saved preset. A built-in one cannot be deleted. If it was the default for new
    /// tracks, they go back to the standard settings.
    pub(crate) fn delete_alignment_preset(&mut self, name: &str) -> Result<()> {
        anyhow::ensure!(
            rgv_core::delete_alignment_preset(&mut self.session.settings.alignment_presets, name),
            "{name} is not a saved preset"
        );
        if self.session.settings.default_alignment_preset.as_deref() == Some(name) {
            self.session.settings.default_alignment_preset = None;
        }
        self.session.submit_settings();
        self.session.data_status = format!("Deleted the preset {name}");
        Ok(())
    }

    /// Writes a preset (built-in or saved) to `path` as a preset file.
    pub(crate) fn export_alignment_preset(
        &mut self,
        name: &str,
        path: &std::path::Path,
    ) -> Result<()> {
        let filters =
            rgv_core::resolve_alignment_preset(name, &self.session.settings.alignment_presets)
                .with_context(|| format!("there is no alignment preset called {name}"))?;
        let preset = rgv_core::AlignmentPreset::capture(name, &filters);
        std::fs::write(path, rgv_core::alignment_preset_to_file(&preset))
            .with_context(|| format!("could not write {}", path.display()))?;
        self.session.data_status = format!("Exported the preset {name} to {}", path.display());
        Ok(())
    }

    /// Adds the preset in the file at `path` to the saved presets, replacing one of its name.
    pub(crate) fn import_alignment_preset(&mut self, path: &std::path::Path) -> Result<()> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("could not read {}", path.display()))?;
        let preset = rgv_core::alignment_preset_from_file(&text).map_err(anyhow::Error::msg)?;
        let name = preset.name.clone();
        rgv_core::save_alignment_preset(&mut self.session.settings.alignment_presets, preset)
            .map_err(anyhow::Error::msg)?;
        self.session.submit_settings();
        self.session.data_status = format!("Imported the preset {name}");
        Ok(())
    }

    /// Sets the SAM tags left out of the read inspector's tag list, from a list written with
    /// commas or spaces between two-character tags.
    pub(crate) fn set_hidden_read_tags(&mut self, text: &str) -> Result<()> {
        let mut tags = Vec::new();
        for tag in text
            .split(|character: char| character == ',' || character.is_whitespace())
            .filter(|tag| !tag.is_empty())
        {
            anyhow::ensure!(
                tag.len() == 2 && tag.bytes().all(|byte| byte.is_ascii_alphanumeric()),
                "{tag} is not a two-character SAM tag"
            );
            if !tags.iter().any(|known| known == tag) {
                tags.push(tag.to_owned());
            }
        }
        self.session.data_status = if tags.is_empty() {
            "The read inspector lists every tag".to_owned()
        } else {
            format!("The read inspector hides {}", tags.join(", "))
        };
        self.session.settings.hidden_read_tags = tags;
        self.session.submit_settings();
        self.mark_display_dirty("hidden read tags changed");
        Ok(())
    }

    /// Chooses the preset new alignment tracks start with, or none.
    pub(crate) fn set_default_alignment_preset(&mut self, name: Option<&str>) -> Result<()> {
        if let Some(name) = name {
            anyhow::ensure!(
                self.alignment_preset_names()
                    .iter()
                    .any(|known| known == name),
                "there is no alignment preset called {name}"
            );
        }
        self.session.settings.default_alignment_preset = name.map(str::to_owned);
        self.session.submit_settings();
        self.session.data_status = name.map_or_else(
            || "New alignment tracks use the standard settings".to_owned(),
            |name| format!("New alignment tracks use the {name} preset"),
        );
        Ok(())
    }

    /// Once per track, when its header is known: says in the status line that the file's
    /// sequencing platform has a matching preset. Nothing is applied; the user decides.
    pub(crate) fn suggest_alignment_presets(&mut self) {
        let mut suggestion = None;
        for track in &self.session.alignment_tracks {
            let Some(metadata) = &track.scene_metadata else {
                continue;
            };
            if !self.alignment_preset_suggested.insert(track.config.id) {
                continue;
            }
            let platforms = metadata
                .header
                .read_groups
                .iter()
                .filter_map(|group| group.platform.as_deref());
            if let Some(preset) = rgv_core::suggested_alignment_preset(platforms)
                // Only for a track still on the standard settings: anything else was chosen.
                && rgv_core::built_in_alignment_preset("Short reads").as_ref()
                    == Some(&track.config.filters)
            {
                suggestion = Some((track.config.name.clone(), preset));
            }
        }
        if let Some((track, preset)) = suggestion {
            self.session.data_status = format!(
                "{track} looks like long-read data: the {preset} preset is under Presets in the read menu"
            );
        }
    }
}
