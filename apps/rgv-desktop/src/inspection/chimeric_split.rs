//! **View chimeric alignments in split screen** (FEATURE_PLAN step 3a): the panels are replaced
//! by one per part of a split read, in the order the parts occur along the read, each padded
//! around its part and captioned, with the read selected in every one. **Back to previous view**
//! restores the panels as they were.

use anyhow::{Context as _, Result};
use rgv_core::{MAXIMUM_VIEW_PANELS, PanelId};

use crate::{
    Viewer,
    action::Action,
    inspection::{
        model::SelectedSupplementaryChain,
        rna::{segment_read_coordinates, supplementary_chain_diagram},
    },
    ui::{self, TrackFrameKey},
    workspace::{panels::PendingReadSelection, tracks::replace_panel_track_selection},
};

/// The panels shown before a split, restored by **Back to previous view**.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PanelsBeforeSplit {
    pub(crate) loci: Vec<String>,
    pub(crate) active: usize,
}

/// How the parts of a split read are ordered across the panels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SplitOrder {
    /// The order the parts occur along the read, as it was sequenced.
    #[default]
    Read,
    /// Genome order: contig name, then position.
    Genome,
}

/// One panel of a split: the locus to show and its caption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SplitPanel {
    pub(crate) segment: usize,
    pub(crate) locus: String,
    pub(crate) caption: String,
}

/// The panels of a split for `chain`, at most `limit`, and how many parts the read has in all.
pub(crate) fn split_panels(
    chain: &SelectedSupplementaryChain,
    order: SplitOrder,
    limit: usize,
) -> (Vec<SplitPanel>, usize) {
    let diagram = supplementary_chain_diagram(chain);
    let ordered = match order {
        SplitOrder::Read => diagram.read_order.clone(),
        SplitOrder::Genome => diagram.alignment_order.clone(),
    };
    let total = ordered.len();
    let panels = ordered
        .iter()
        .take(limit.max(1))
        .enumerate()
        .map(|(place, &segment_index)| {
            let segment = &chain.segments[segment_index];
            let span = segment.end.saturating_sub(segment.start).max(1);
            let pad = (span / 5).max(100);
            let (read_start, read_end, _) =
                segment_read_coordinates(&segment.cigar, segment.reverse);
            SplitPanel {
                segment: segment_index,
                locus: format!(
                    "{}:{}-{}",
                    segment.reference_name,
                    segment.start.saturating_sub(pad).saturating_add(1),
                    segment.end.saturating_add(pad)
                ),
                // Short enough for a narrow panel's header; the full position is in the
                // panel's locus.
                caption: format!(
                    "{}/{total} · {} · read {}–{} {}",
                    place + 1,
                    segment.reference_name,
                    read_start + 1,
                    read_end,
                    if segment.reverse { "−" } else { "+" },
                ),
            }
        })
        .collect();
    (panels, total)
}

impl Viewer {
    /// The menu label for the split of a read with `chain_parts` parts when `capacity` panels
    /// fit, saying up front when not every part does.
    pub(crate) fn chimeric_split_label(chain_parts: usize, capacity: usize) -> String {
        if chain_parts > capacity {
            format!(
                "View chimeric alignments in split screen (first {capacity} of {chain_parts} \
                 parts fit)"
            )
        } else {
            "View chimeric alignments in split screen".to_owned()
        }
    }

    /// How many readable panels fit side by side in the window now (at most
    /// [`MAXIMUM_VIEW_PANELS`], at least one).
    pub(crate) fn panels_that_fit(&self) -> usize {
        (1..=MAXIMUM_VIEW_PANELS)
            .rev()
            .find(|count| {
                self.workspace_layout.projected_canvas_width(*count)
                    >= rgv_session::action::reduce::MINIMUM_PANEL_CANVAS_WIDTH
            })
            .unwrap_or(1)
    }

    pub(crate) const fn split_screen_active(&self) -> bool {
        self.panels_before_split.is_some()
    }

    /// Replaces the panels with one per part of the selected split read. Returns how many
    /// panels were opened and how many parts the read has.
    pub(crate) fn view_chimeric_split(&mut self, order: SplitOrder) -> Result<(usize, usize)> {
        let active = self.session.panels.active();
        let track = active
            .selected_alignment_track
            .context("select a split read first")?;
        let chain = active
            .selected_chain
            .clone()
            .context("the selected read has no supplementary alignments")?;
        anyhow::ensure!(
            chain.segments.len() > 1,
            "the selected read is not split: it has one alignment"
        );
        let (panels, total) = split_panels(&chain, order, self.panels_that_fit());
        let active_id = self.session.panels.active().id;
        let before = PanelsBeforeSplit {
            loci: self.session.panels.iter().map(panel_locus).collect(),
            active: self
                .session
                .panels
                .iter()
                .position(|panel| panel.id == active_id)
                .unwrap_or(0),
        };
        self.retain_active_read_selection_for_query_refresh();
        let ids = self.replace_panels(panels.iter().map(|panel| panel.locus.as_str()))?;
        // Kept from the first split only, so splitting again from a split still goes back to
        // the panels before either.
        self.panels_before_split.get_or_insert(before);
        for (id, panel) in ids.iter().zip(&panels) {
            let mut destination_chain = chain.clone();
            destination_chain.active_segment = panel.segment;
            let segment = &chain.segments[panel.segment];
            let contig = self
                .alignment_dictionary_for_track(track)
                .and_then(|dictionary| dictionary.id_by_name(&segment.reference_name));
            let view = self
                .session
                .panels
                .get_mut(*id)
                .context("a split panel is unavailable")?;
            let mut selection = PendingReadSelection::by_name(track, chain.read_name.clone())
                .context("the read has no name")?;
            selection.target_contig = contig;
            selection.target_start = Some(segment.start);
            selection.reveal_when_resolved = true;
            view.pending_read_selection = Some(selection);
            view.note_sought_read();
            view.pending_alignment_reveal = None;
            view.selected_alignment_hit = None;
            view.selected_alignment_track = Some(track);
            view.selected_chain = Some(destination_chain);
            view.caption = Some(panel.caption.clone());
            replace_panel_track_selection(
                view,
                TrackFrameKey::Alignment(track),
                ui::TrackPane::Reads,
            );
        }
        if let Some(first) = ids.first() {
            self.activate_view_panel(*first);
            self.synchronize_alignment_scene_interactions(*first);
        }
        self.mark_display_dirty("chimeric split screen");
        Ok((ids.len(), total))
    }

    /// Shows one part of a split read in the active panel (or a new one), padded as in the split
    /// screen, and selects the read there.
    pub(crate) fn go_to_chain_segment(
        &mut self,
        track: rgv_core::TrackId,
        chain: &SelectedSupplementaryChain,
        segment_index: usize,
        new_panel: bool,
    ) -> Result<()> {
        let segment = chain
            .segments
            .get(segment_index)
            .context("that part of the read is no longer listed")?;
        let span = segment.end.saturating_sub(segment.start).max(1);
        let pad = (span / 5).max(100);
        let locus = format!(
            "{}:{}-{}",
            segment.reference_name,
            segment.start.saturating_sub(pad).saturating_add(1),
            segment.end.saturating_add(pad)
        );
        let contig = self
            .alignment_dictionary_for_track(track)
            .and_then(|dictionary| dictionary.id_by_name(&segment.reference_name));
        self.retain_active_read_selection_for_query_refresh();
        let id = if new_panel {
            self.add_view_panel(&locus)?
        } else {
            let id = self.session.panels.active().id;
            self.navigate_to_locus(id, &locus)?;
            id
        };
        let mut destination_chain = chain.clone();
        destination_chain.active_segment = segment_index;
        let mut selection = PendingReadSelection::by_name(track, chain.read_name.clone())
            .context("the read has no name")?;
        selection.target_contig = contig;
        selection.target_start = Some(segment.start);
        selection.reveal_when_resolved = true;
        let view = self
            .session
            .panels
            .get_mut(id)
            .context("the destination panel is unavailable")?;
        view.pending_read_selection = Some(selection);
        view.note_sought_read();
        view.pending_alignment_reveal = None;
        view.selected_alignment_hit = None;
        view.selected_alignment_track = Some(track);
        view.selected_chain = Some(destination_chain);
        replace_panel_track_selection(view, TrackFrameKey::Alignment(track), ui::TrackPane::Reads);
        self.synchronize_alignment_scene_interactions(id);
        self.mark_display_dirty("supplementary diagram navigation");
        Ok(())
    }

    /// Restores the panels shown before the split.
    pub(crate) fn leave_chimeric_split(&mut self) -> Result<()> {
        let before = self
            .panels_before_split
            .take()
            .context("no split screen is open")?;
        let ids = self.replace_panels(before.loci.iter().map(String::as_str))?;
        for id in &ids {
            if let Some(panel) = self.session.panels.get_mut(*id) {
                panel.caption = None;
            }
        }
        if let Some(id) = ids.get(before.active).or_else(|| ids.first()) {
            self.activate_view_panel(*id);
        }
        self.mark_display_dirty("left chimeric split screen");
        Ok(())
    }

    /// Makes the panels show `loci`, in order, as one step (one undo): the first panel moves,
    /// the others close and new ones open. Checked before anything changes, so a window too
    /// narrow for them all leaves the panels as they were. Returns the panels' ids in order.
    fn replace_panels<'a>(&mut self, loci: impl Iterator<Item = &'a str>) -> Result<Vec<PanelId>> {
        let loci = loci.map(str::to_owned).collect::<Vec<_>>();
        anyhow::ensure!(!loci.is_empty(), "no panels to show");
        let keep = self
            .session
            .panels
            .iter()
            .next()
            .map(|panel| panel.id)
            .context("there is no panel")?;
        let single = loci.len() == 1;
        self.apply_action(Action::GoToLoci {
            panel_id: keep,
            loci,
        })?;
        if single {
            // One locus only moves the panel; the others are closed here.
            let others = self
                .session
                .panels
                .iter()
                .map(|panel| panel.id)
                .filter(|id| *id != keep)
                .collect::<Vec<_>>();
            for id in others {
                self.apply_action(Action::ClosePanel { panel_id: id })?;
            }
            self.activate_view_panel(keep);
        }
        let ids = self
            .session
            .panels
            .iter()
            .map(|panel| panel.id)
            .collect::<Vec<_>>();
        for id in &ids {
            if let Some(panel) = self.session.panels.get_mut(*id) {
                panel.caption = None;
            }
        }
        Ok(ids)
    }
}

fn panel_locus(panel: &crate::workspace::panels::ViewPanelController) -> String {
    let interval = panel.viewport.interval();
    format!(
        "{}:{}-{}",
        panel.contig_name,
        interval.start().saturating_add(1),
        interval.end()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgv_hts::{CigarOp, CigarOpKind, SupplementarySegment};

    fn segment(
        name: &str,
        start: u64,
        length: u64,
        reverse: bool,
        cigar: Vec<CigarOp>,
    ) -> SupplementarySegment {
        SupplementarySegment {
            reference_name: name.to_owned(),
            start,
            end: start + length,
            reverse,
            cigar,
            mapping_quality: Some(60),
            edit_distance: 0,
        }
    }

    fn op(kind: CigarOpKind, length: u32) -> CigarOp {
        CigarOp { kind, len: length }
    }

    /// A 300-base read: bases 101-200 on chr9, 1-100 on chr2, 201-300 on chr1.
    fn chain() -> SelectedSupplementaryChain {
        use CigarOpKind::{Match, SoftClip};
        SelectedSupplementaryChain {
            read_name: b"split".to_vec(),
            segments: vec![
                segment(
                    "chr9",
                    5_000,
                    100,
                    false,
                    vec![op(SoftClip, 100), op(Match, 100), op(SoftClip, 100)],
                ),
                segment(
                    "chr2",
                    1_000,
                    100,
                    false,
                    vec![op(Match, 100), op(SoftClip, 200)],
                ),
                segment(
                    "chr1",
                    20_000,
                    100,
                    false,
                    vec![op(SoftClip, 200), op(Match, 100)],
                ),
            ],
            active_segment: 0,
            malformed_entries: 0,
            truncated: false,
            invalid_tag_type: false,
        }
    }

    #[test]
    fn panels_follow_the_read_and_pad_each_part() {
        let (panels, total) = split_panels(&chain(), SplitOrder::Read, MAXIMUM_VIEW_PANELS);
        assert_eq!(total, 3);
        assert_eq!(
            panels
                .iter()
                .map(|panel| panel.locus.as_str())
                .collect::<Vec<_>>(),
            ["chr2:901-1200", "chr9:4901-5200", "chr1:19901-20200"]
        );
        assert_eq!(panels[0].caption, "1/3 · chr2 · read 1–100 +");
        assert_eq!(panels[2].caption, "3/3 · chr1 · read 201–300 +");
        let (genome, _) = split_panels(&chain(), SplitOrder::Genome, MAXIMUM_VIEW_PANELS);
        assert_eq!(
            genome.iter().map(|panel| panel.segment).collect::<Vec<_>>(),
            [2, 1, 0]
        );
    }

    #[test]
    fn a_read_with_more_parts_than_panels_says_so() {
        assert_eq!(
            Viewer::chimeric_split_label(20, 5),
            "View chimeric alignments in split screen (first 5 of 20 parts fit)"
        );
        assert_eq!(
            Viewer::chimeric_split_label(3, 5),
            "View chimeric alignments in split screen"
        );
        let mut many = chain();
        for index in 0..17 {
            many.segments.push(segment(
                "chr3",
                100_000 * (index + 1),
                50,
                false,
                vec![op(CigarOpKind::Match, 50)],
            ));
        }
        let (panels, total) = split_panels(&many, SplitOrder::Read, 5);
        assert_eq!((panels.len(), total), (5, 20));
        assert!(panels[0].caption.starts_with("1/20 · "));
    }
}
