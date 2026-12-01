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
