use std::sync::Arc;

use crate::AlignmentHandle;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AlignmentInteractionToken {
    pub hovered: bool,
    pub selected: bool,
    pub selected_chain: bool,
    pub highlighted: bool,
    /// For a read in the selected chain: which of the mark colours it takes, from 1, or 0 for
    /// the plain chain colour. Marked reads use it to tell one read from another.
    pub mark_color: u8,
}

/// How many mark colours there are; a mark colour index is `1..=MARK_COLORS`.
pub const MARK_COLORS: u8 = 8;

/// Camera- and page-independent interaction state keyed only by stable source handles.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AlignmentInteractionState {
    hovered: Option<AlignmentHandle>,
    selected: Option<AlignmentHandle>,
    selected_chain: Arc<[AlignmentHandle]>,
    /// The mark colour of each handle of `selected_chain`, in the same order; empty when none
    /// has one.
    chain_colors: Arc<[u8]>,
    highlighted: Arc<[AlignmentHandle]>,
}

impl AlignmentInteractionState {
    /// Export preserves persistent emphasis but never pointer hover.
    #[must_use]
    pub fn without_hover(&self) -> Self {
        let mut state = self.clone();
        state.hovered = None;
        state
    }

    #[must_use]
    pub fn new(
        hovered: Option<AlignmentHandle>,
        selected: Option<AlignmentHandle>,
        selected_chain: impl IntoIterator<Item = AlignmentHandle>,
    ) -> Self {
        let mut selected_chain = selected_chain.into_iter().collect::<Vec<_>>();
        selected_chain.sort_unstable();
        selected_chain.dedup();
        Self {
            hovered,
            selected,
            selected_chain: selected_chain.into(),
            chain_colors: Arc::from([]),
            highlighted: Arc::from([]),
        }
    }

    /// Replaces the selected chain with `marked`, each handle with its mark colour (`0` for
    /// none, otherwise `1..=MARK_COLORS`).
    #[must_use]
    pub fn with_marked(mut self, marked: impl IntoIterator<Item = (AlignmentHandle, u8)>) -> Self {
        let mut marked = marked.into_iter().collect::<Vec<_>>();
        marked.sort_unstable();
        marked.dedup_by_key(|(handle, _)| *handle);
        self.selected_chain = marked.iter().map(|(handle, _)| *handle).collect();
        self.chain_colors = marked
            .iter()
            .map(|(_, color)| (*color).min(MARK_COLORS))
            .collect();
        self
    }

    #[must_use]
    pub fn with_highlighted(
        mut self,
        highlighted: impl IntoIterator<Item = AlignmentHandle>,
    ) -> Self {
        let mut highlighted = highlighted.into_iter().collect::<Vec<_>>();
        highlighted.sort_unstable();
        highlighted.dedup();
        self.highlighted = highlighted.into();
        self
    }

    #[must_use]
    pub const fn hovered(&self) -> Option<AlignmentHandle> {
        self.hovered
    }

    #[must_use]
    pub const fn selected(&self) -> Option<AlignmentHandle> {
        self.selected
    }

    #[must_use]
    pub fn selected_chain(&self) -> &[AlignmentHandle] {
        &self.selected_chain
    }

    #[must_use]
    pub fn highlighted(&self) -> &[AlignmentHandle] {
        &self.highlighted
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.hovered.is_none()
            && self.selected.is_none()
            && self.selected_chain.is_empty()
            && self.highlighted.is_empty()
    }

    #[must_use]
    pub fn token(&self, handle: AlignmentHandle) -> AlignmentInteractionToken {
        let chain = self.selected_chain.binary_search(&handle).ok();
        AlignmentInteractionToken {
            hovered: self.hovered == Some(handle),
            selected: self.selected == Some(handle),
            selected_chain: chain.is_some(),
            highlighted: self.highlighted.binary_search(&handle).is_ok(),
            mark_color: chain
                .and_then(|index| self.chain_colors.get(index))
                .copied()
                .unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlignmentSourceRevision, RevisionFingerprint, SourceFingerprint};
    use rgv_model::AlignmentSourcePosition;

    fn handle(position: u64) -> AlignmentHandle {
        AlignmentHandle::new(
            AlignmentSourceRevision::new(
                SourceFingerprint::new(RevisionFingerprint::new(1, 2)),
                RevisionFingerprint::new(3, 4),
            ),
            AlignmentSourcePosition::bam_virtual_offset(position),
        )
    }

    #[test]
    fn handle_overlay_state_is_sorted_deduplicated_and_page_independent() {
        let first = handle(1);
        let second = handle(2);
        let state =
            AlignmentInteractionState::new(Some(first), Some(second), [second, first, second]);
        assert_eq!(state.selected_chain(), &[first, second]);
        assert!(!state.is_empty());
        assert_eq!(
            state.token(first),
            AlignmentInteractionToken {
                hovered: true,
                selected: false,
                selected_chain: true,
                highlighted: false,
                mark_color: 0,
            }
        );
    }

    #[test]
    fn default_interaction_requires_no_overlay_scan() {
        assert!(AlignmentInteractionState::default().is_empty());
    }
}
