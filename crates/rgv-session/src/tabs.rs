//! Tabs: several views of the same loaded tracks, looked at one at a time.
//!
//! A tab owns a panel workspace (its panels, their loci, history, scroll and selection) and
//! nothing else. Files, track settings and the memory budget belong to the session. The tab on
//! screen keeps its workspace in [`crate::Session::panels`], where the rest of the code has
//! always found the panels; every other tab keeps a parked copy here.
//!
//! A parked panel is not a live panel put to one side. It is rebuilt from the durable part of
//! its state ([`PanelState::parked`]), so it holds no query results, no display caches and no
//! claim on reads. Coming back, it asks for its data the way a newly added panel does. Panel
//! ids are unique across every tab, so nothing keyed by a panel id can mistake a parked tab's
//! panel for one on screen.

use crate::panels::{Panel, PanelWorkspace, session_panel_documents};
use rgv_core::{PanelId, PresentationVisibility, SessionDocument, SessionTab, SplicingView};

/// Identity of a tab for as long as the window is open. Never reused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TabId(u32);

impl TabId {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Most tabs remembered after closing, for [`Tabs::reopen_closed`].
pub const MAXIMUM_CLOSED_TABS: usize = 10;

struct Tab<P> {
    id: TabId,
    name: Option<String>,
    /// The tab's panels while it is not on screen; `None` for the tab on screen.
    parked: Option<PanelWorkspace<P>>,
    /// The rows the tab hid when it left the screen; `None` until it has left once, when it
    /// hides whatever the window hides.
    visibility: Option<PresentationVisibility>,
    /// What a splicing comparison shows; `None` for an ordinary tab of tracks.
    splicing: Option<SplicingView>,
}

struct ClosedTab<P> {
    index: usize,
    id: TabId,
    name: Option<String>,
    workspace: PanelWorkspace<P>,
    visibility: Option<PresentationVisibility>,
    splicing: Option<SplicingView>,
}

/// What one tab is, for a tab strip or a snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TabInfo {
    pub id: TabId,
    /// The name the user gave it, if any.
    pub name: Option<String>,
    /// The focused panel's locus, one-based, which names a tab that has no name of its own.
    pub locus: String,
    pub panel_count: usize,
    pub current: bool,
    /// The gene a splicing comparison is of; `None` for an ordinary tab of tracks.
    pub splicing_gene: Option<String>,
}

/// The panels that left the screen in a tab change. The host releases what it holds for each,
/// as it does for a closed panel, and then asks for the data of the panels now on screen.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TabChange {
    pub left_screen: Vec<PanelId>,
}

/// A tab of a loaded project that was not on screen: its name, panels and hidden rows.
pub type RestoredTab<P> = (
    Option<String>,
    PanelWorkspace<P>,
    Option<PresentationVisibility>,
    Option<SplicingView>,
);

/// The window's tabs. There is always at least one, and exactly one is on screen.
pub struct Tabs<P> {
    tabs: Vec<Tab<P>>,
    current: usize,
    next_id: u32,
    closed: Vec<ClosedTab<P>>,
}

impl<P> Default for Tabs<P> {
    fn default() -> Self {
        Self {
            tabs: vec![Tab {
                id: TabId(1),
                name: None,
                parked: None,
                visibility: None,
                splicing: None,
            }],
            current: 0,
            next_id: 2,
            closed: Vec::new(),
        }
    }
}

fn locus_of<P: Panel>(workspace: &PanelWorkspace<P>) -> String {
    let panel = workspace.active().state();
    let interval = panel.viewport.interval();
    format!(
        "{}:{}-{}",
        panel.contig_name,
        interval.start().saturating_add(1),
        interval.end()
    )
}

fn parked_copy<P: Panel>(workspace: &PanelWorkspace<P>) -> PanelWorkspace<P> {
    PanelWorkspace {
        panels: workspace.panels.iter().map(Panel::parked).collect(),
        active: workspace.active,
        annotation_scroll_points: workspace.annotation_scroll_points,
        id_floor: workspace.id_floor,
    }
}

fn highest_id<P: Panel>(workspace: &PanelWorkspace<P>) -> u64 {
    workspace
        .panels
        .iter()
        .map(|panel| panel.state().id.get())
        .max()
        .unwrap_or_default()
}

impl<P: Panel> Tabs<P> {
    /// A workspace always has a tab, so there is no `is_empty`.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn current_id(&self) -> TabId {
        self.tabs[self.current].id
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// Remembers the rows the tab on screen hides, before it leaves the screen.
    pub fn set_current_visibility(&mut self, visibility: PresentationVisibility) {
        self.tabs[self.current].visibility = Some(visibility);
    }

    /// The rows the tab on screen hid when it was last on screen, if it has been before.
    pub fn current_visibility(&self) -> Option<&PresentationVisibility> {
        self.tabs[self.current].visibility.as_ref()
    }

    /// What the tab on screen compares, when it is a splicing comparison.
    pub fn current_splicing(&self) -> Option<&SplicingView> {
        self.tabs[self.current].splicing.as_ref()
    }

    /// Mutable counterpart of [`Self::current_splicing`].
    pub fn current_splicing_mut(&mut self) -> Option<&mut SplicingView> {
        self.tabs[self.current].splicing.as_mut()
    }

    /// Whether a closed tab can be brought back.
    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Every tab in order. `on_screen` is the workspace of the tab on screen.
    pub fn infos(&self, on_screen: &PanelWorkspace<P>) -> Vec<TabInfo> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let workspace = tab.parked.as_ref().unwrap_or(on_screen);
                TabInfo {
                    id: tab.id,
                    name: tab.name.clone(),
                    locus: locus_of(workspace),
                    panel_count: workspace.len(),
                    current: index == self.current,
                    splicing_gene: tab.splicing.as_ref().map(|view| view.gene.clone()),
                }
            })
            .collect()
    }

    /// The tab that holds panel `id` while it is not on screen.
    pub fn parked_tab_of(&self, id: PanelId) -> Option<TabId> {
        self.tabs.iter().find_map(|tab| {
            tab.parked
                .as_ref()
                .is_some_and(|workspace| workspace.get(id).is_some())
                .then_some(tab.id)
        })
    }

    /// The highest panel id any tab uses, on screen or not, closed tabs included.
    fn highest_panel_id(&self, on_screen: &PanelWorkspace<P>) -> u64 {
        self.tabs
            .iter()
            .filter_map(|tab| tab.parked.as_ref())
            .chain(self.closed.iter().map(|closed| &closed.workspace))
            .map(highest_id)
            .chain(std::iter::once(highest_id(on_screen)))
            .max()
            .unwrap_or_default()
    }

    /// Tells the workspace on screen which panel ids are taken elsewhere, so a panel added to it
    /// gets an id no other tab uses.
    fn guard_panel_ids(&self, on_screen: &mut PanelWorkspace<P>) {
        on_screen.id_floor = 0;
        on_screen.id_floor = self.highest_panel_id(on_screen);
    }

    /// Puts tab `index` on screen. `None` when it already is, or there is no such tab.
    pub fn select(&mut self, index: usize, on_screen: &mut PanelWorkspace<P>) -> Option<TabChange> {
        if index == self.current || index >= self.tabs.len() {
            return None;
        }
        let incoming = self.tabs[index].parked.take()?;
        let left_screen = on_screen
            .panels
            .iter()
            .map(|panel| panel.state().id)
            .collect();
        self.tabs[self.current].parked = Some(parked_copy(on_screen));
        *on_screen = incoming;
        self.current = index;
        self.guard_panel_ids(on_screen);
        Some(TabChange { left_screen })
    }

    /// Opens a tab beside the one on screen showing the same panels at the same loci, and puts
    /// it on screen.
    pub fn open_copy(&mut self, on_screen: &mut PanelWorkspace<P>) -> TabChange {
        let visibility = self.tabs[self.current].visibility.clone();
        self.open_beside(on_screen, visibility, None)
    }

    /// Opens a splicing comparison beside the tab on screen and puts it on screen. Its panels
    /// are a copy of the view it was opened from and show nothing: `hidden` hides every row,
    /// so no reads are loaded for them while the comparison is on screen.
    pub fn open_splicing(
        &mut self,
        on_screen: &mut PanelWorkspace<P>,
        view: SplicingView,
        hidden: PresentationVisibility,
    ) -> TabChange {
        self.open_beside(on_screen, Some(hidden), Some(view))
    }

    /// Opens an ordinary tab of tracks beside the one on screen, hiding the rows `visibility`
    /// names, and puts it on screen.
    pub fn open_tracks(
        &mut self,
        on_screen: &mut PanelWorkspace<P>,
        visibility: PresentationVisibility,
    ) -> TabChange {
        self.open_beside(on_screen, Some(visibility), None)
    }

    fn open_beside(
        &mut self,
        on_screen: &mut PanelWorkspace<P>,
        visibility: Option<PresentationVisibility>,
        splicing: Option<SplicingView>,
    ) -> TabChange {
        let mut next_panel_id = self.highest_panel_id(on_screen);
        let mut copy = parked_copy(on_screen);
        for panel in &mut copy.panels {
            next_panel_id = next_panel_id.saturating_add(1);
            panel.state_mut().id = PanelId::new(next_panel_id);
        }
        let id = TabId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let index = self.current + 1;
        self.tabs.insert(
            index,
            Tab {
                id,
                name: None,
                parked: Some(copy),
                visibility,
                splicing,
            },
        );
        self.select(index, on_screen)
            .expect("a tab just parked beside the current one can be selected")
    }

    /// Closes tab `index`. The last tab cannot be closed. Closing the tab on screen puts its
    /// neighbour there first.
    pub fn close(&mut self, index: usize, on_screen: &mut PanelWorkspace<P>) -> Option<TabChange> {
        if self.tabs.len() == 1 || index >= self.tabs.len() {
            return None;
        }
        let change = if index == self.current {
            let neighbour = if index + 1 < self.tabs.len() {
                index + 1
            } else {
                index - 1
            };
            self.select(neighbour, on_screen)?
        } else {
            TabChange::default()
        };
        let tab = self.tabs.remove(index);
        if index < self.current {
            self.current -= 1;
        }
        if let Some(workspace) = tab.parked {
            self.closed.push(ClosedTab {
                index,
                id: tab.id,
                name: tab.name,
                workspace,
                visibility: tab.visibility,
                splicing: tab.splicing,
            });
            if self.closed.len() > MAXIMUM_CLOSED_TABS {
                self.closed.remove(0);
            }
        }
        self.guard_panel_ids(on_screen);
        Some(change)
    }

    /// Brings back the tab closed last, where it was, and puts it on screen.
    pub fn reopen_closed(&mut self, on_screen: &mut PanelWorkspace<P>) -> Option<TabChange> {
        let closed = self.closed.pop()?;
        let index = closed.index.min(self.tabs.len());
        self.tabs.insert(
            index,
            Tab {
                id: closed.id,
                name: closed.name,
                parked: Some(closed.workspace),
                visibility: closed.visibility,
                splicing: closed.splicing,
            },
        );
        if index <= self.current {
            self.current += 1;
        }
        self.select(index, on_screen)
    }

    /// Names tab `index`; an empty name gives it back its locus for a name.
    pub fn rename(&mut self, index: usize, name: Option<String>) -> bool {
        let name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        match self.tabs.get_mut(index) {
            Some(tab) if tab.name != name => {
                tab.name = name;
                true
            }
            _ => false,
        }
    }

    /// Moves tab `from` to position `to`. The tab on screen stays on screen.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || from == to {
            return false;
        }
        let current_id = self.current_id();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), tab);
        self.current = self
            .index_of(current_id)
            .expect("the tab on screen survives a reorder");
        true
    }

    /// Every tab's panels in order, for saving: the workspace, the tab's name, and whether it is
    /// on screen.
    pub fn workspaces<'a>(
        &'a self,
        on_screen: &'a PanelWorkspace<P>,
    ) -> impl Iterator<Item = (&'a PanelWorkspace<P>, Option<&'a str>, bool)> {
        self.tabs.iter().enumerate().map(move |(index, tab)| {
            (
                tab.parked.as_ref().unwrap_or(on_screen),
                tab.name.as_deref(),
                index == self.current,
            )
        })
    }

    /// The tabs of a loaded document: `current` is on screen (its workspace is the session's),
    /// the others are parked in the order given. `before` come ahead of it and `after` behind.
    pub fn restored(
        before: Vec<RestoredTab<P>>,
        shown: (Option<String>, Option<SplicingView>),
        after: Vec<RestoredTab<P>>,
        on_screen: &mut PanelWorkspace<P>,
    ) -> Self {
        let mut next_id = 1;
        let mut tab = |name: Option<String>,
                       parked: Option<PanelWorkspace<P>>,
                       visibility: Option<PresentationVisibility>,
                       splicing: Option<SplicingView>| {
            let id = TabId(next_id);
            next_id += 1;
            Tab {
                id,
                name,
                parked,
                visibility,
                splicing,
            }
        };
        let current = before.len();
        let mut tabs = Vec::with_capacity(before.len() + after.len() + 1);
        tabs.extend(
            before
                .into_iter()
                .map(|(name, workspace, visibility, splicing)| {
                    tab(name, Some(workspace), visibility, splicing)
                }),
        );
        tabs.push(tab(shown.0, None, None, shown.1));
        tabs.extend(
            after
                .into_iter()
                .map(|(name, workspace, visibility, splicing)| {
                    tab(name, Some(workspace), visibility, splicing)
                }),
        );
        let restored = Self {
            tabs,
            current,
            next_id,
            closed: Vec::new(),
        };
        restored.guard_panel_ids(on_screen);
        restored
    }

    /// The tabs as a project saves them: empty for a single unnamed tab, and otherwise every
    /// tab in order, the one on screen marked and without panels (the document carries those).
    pub fn documents(&self, on_screen: &PanelWorkspace<P>) -> Vec<SessionTab> {
        if self.tabs.len() == 1 && self.tabs[0].name.is_none() {
            return Vec::new();
        }
        self.tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let current = index == self.current;
                let (panels, active_panel) = match (&tab.parked, current) {
                    (Some(workspace), false) => {
                        let (_, panels, active) = session_panel_documents(workspace);
                        (panels, active)
                    }
                    _ => (Vec::new(), on_screen.active().state().id),
                };
                SessionTab {
                    name: tab.name.clone(),
                    current,
                    panels,
                    active_panel,
                    // The document's own presentation is the tab on screen's.
                    visibility: if current {
                        None
                    } else {
                        tab.visibility.clone()
                    },
                    splicing: tab.splicing.clone(),
                }
            })
            .collect()
    }

    /// The tabs of a loaded project, around the workspace already built from its own panels.
    /// A saved tab whose panels cannot be rebuilt is left out rather than failing the project.
    pub fn from_session(session: &SessionDocument, on_screen: &mut PanelWorkspace<P>) -> Self {
        if session.tabs.is_empty() {
            return Self::default();
        }
        let shown = on_screen.active().state();
        let (canvas_width, content_top) = (
            shown.viewport.pixel_width() as f32,
            shown.content_bottom_points,
        );
        let current = session
            .tabs
            .iter()
            .position(|tab| tab.current)
            .unwrap_or_default();
        let parked = |tab: &SessionTab| {
            PanelWorkspace::from_saved_panels(
                &tab.panels,
                tab.active_panel,
                canvas_width,
                content_top,
            )
            .ok()
            .map(|workspace| {
                (
                    tab.name.clone(),
                    workspace,
                    tab.visibility.clone(),
                    tab.splicing.clone(),
                )
            })
        };
        let before = session.tabs[..current].iter().filter_map(parked).collect();
        let after = session.tabs[current + 1..]
            .iter()
            .filter_map(parked)
            .collect();
        Self::restored(
            before,
            (
                session.tabs[current].name.clone(),
                session.tabs[current].splicing.clone(),
            ),
            after,
            on_screen,
        )
    }

    /// The name of the tab on screen.
    pub fn current_name(&self) -> Option<&str> {
        self.tabs[self.current].name.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::PanelState;
    use rgv_core::{ContigId, GenomicInterval, Viewport};

    fn panel(id: u64, start: u64) -> PanelState {
        let interval =
            GenomicInterval::new(ContigId::new(0), start, start + 1_000).expect("interval");
        PanelState::new(
            PanelId::new(id),
            Viewport::new(interval, 800.0).expect("viewport"),
            None,
            "chr1".to_owned(),
            1_000_000,
        )
    }

    fn ids(workspace: &PanelWorkspace) -> Vec<u64> {
        workspace.iter().map(|panel| panel.id.get()).collect()
    }

    fn start(workspace: &PanelWorkspace) -> u64 {
        workspace.active().viewport.interval().start()
    }

    #[test]
    fn a_new_tab_copies_the_view_under_panel_ids_of_its_own() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        assert!(on_screen.push(panel(2, 9_000)));
        let mut tabs = Tabs::default();
        let change = tabs.open_copy(&mut on_screen);
        assert_eq!(change.left_screen, vec![PanelId::new(1), PanelId::new(2)]);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.current_index(), 1);
        assert_eq!(ids(&on_screen), vec![3, 4]);
        assert_eq!(start(&on_screen), 5_000);
        // A panel added now takes an id no tab has.
        assert_eq!(on_screen.next_id(), PanelId::new(5));
    }

    #[test]
    fn each_tab_gets_its_own_view_back() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        tabs.open_copy(&mut on_screen);
        on_screen.active_mut().viewport = panel(0, 70_000).viewport;
        on_screen.active_mut().vertical_scroll_points = 140.0;
        on_screen.active_mut().name = Some("second".to_owned());

        let change = tabs.select(0, &mut on_screen).expect("first tab");
        assert_eq!(change.left_screen, vec![PanelId::new(2)]);
        assert_eq!(ids(&on_screen), vec![1]);
        assert_eq!(start(&on_screen), 5_000);
        assert_eq!(tabs.parked_tab_of(PanelId::new(2)), Some(TabId::new(2)));

        tabs.select(1, &mut on_screen).expect("second tab");
        assert_eq!(ids(&on_screen), vec![2]);
        assert_eq!(start(&on_screen), 70_000);
        assert_eq!(on_screen.active().vertical_scroll_points, 140.0);
        assert_eq!(on_screen.active().name.as_deref(), Some("second"));
        assert_eq!(tabs.select(1, &mut on_screen), None);
    }

    #[test]
    fn a_parked_panel_outlives_the_requests_made_for_it() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        let asked = on_screen.active().request();
        tabs.open_copy(&mut on_screen);
        tabs.select(0, &mut on_screen).expect("first tab");
        // An answer to a question asked before the tab was parked is not for the panel now.
        assert!(!on_screen.active().accepts(asked));
    }

    #[test]
    fn closing_the_tab_on_screen_shows_its_neighbour_and_can_be_taken_back() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        assert_eq!(tabs.close(0, &mut on_screen), None, "the last tab stays");
        tabs.open_copy(&mut on_screen);
        tabs.open_copy(&mut on_screen);
        assert_eq!(ids(&on_screen), vec![3]);
        assert!(tabs.rename(2, Some("  splicing ".to_owned())));

        tabs.close(2, &mut on_screen).expect("close the last tab");
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.current_index(), 1);
        assert_eq!(ids(&on_screen), vec![2]);
        // Its panel id is still spoken for while it can come back.
        assert_eq!(on_screen.next_id(), PanelId::new(4));

        tabs.reopen_closed(&mut on_screen).expect("reopen");
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs.current_index(), 2);
        assert_eq!(ids(&on_screen), vec![3]);
        assert_eq!(tabs.current_name(), Some("splicing"));
        assert!(!tabs.can_reopen());
    }

    #[test]
    fn closing_a_tab_that_is_not_on_screen_changes_nothing_on_screen() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        tabs.open_copy(&mut on_screen);
        let change = tabs.close(0, &mut on_screen).expect("close the first tab");
        assert_eq!(change, TabChange::default());
        assert_eq!(tabs.current_index(), 0);
        assert_eq!(ids(&on_screen), vec![2]);
    }

    #[test]
    fn tabs_are_saved_around_the_one_on_screen_and_come_back_in_order() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        assert!(
            tabs.documents(&on_screen).is_empty(),
            "one tab saves no list"
        );
        tabs.open_copy(&mut on_screen);
        on_screen.active_mut().viewport = panel(0, 70_000).viewport;
        tabs.open_copy(&mut on_screen);
        tabs.rename(0, Some("first".to_owned()));
        tabs.select(1, &mut on_screen).expect("middle tab");

        let saved = tabs.documents(&on_screen);
        assert_eq!(saved.len(), 3);
        assert_eq!(
            saved.iter().map(|tab| tab.current).collect::<Vec<_>>(),
            vec![false, true, false]
        );
        assert!(
            saved[1].panels.is_empty(),
            "the document carries the tab on screen"
        );
        assert_eq!(saved[0].name.as_deref(), Some("first"));
        assert_eq!(saved[0].panels[0].locus.start, 5_000);
        assert_eq!(saved[2].panels[0].locus.start, 70_000);

        let mut document = SessionDocument::new(rgv_core::SessionLocus {
            contig: "chr1".to_owned(),
            start: 70_000,
            end: 71_000,
        });
        document.tabs = saved;
        let mut restored_screen = PanelWorkspace::new(panel(2, 70_000));
        let mut restored = Tabs::from_session(&document, &mut restored_screen);
        assert_eq!(restored.len(), 3);
        assert_eq!(restored.current_index(), 1);
        let infos = restored.infos(&restored_screen);
        assert_eq!(infos[0].name.as_deref(), Some("first"));
        assert_eq!(infos[0].locus, "chr1:5001-6000");
        assert_eq!(infos[2].locus, "chr1:70001-71000");
        restored.select(0, &mut restored_screen).expect("first tab");
        assert!(restored_screen.active().awaiting_placement);
        assert_eq!(ids(&restored_screen), vec![1]);
    }

    #[test]
    fn tabs_reorder_around_the_one_on_screen() {
        let mut on_screen = PanelWorkspace::new(panel(1, 5_000));
        let mut tabs = Tabs::default();
        tabs.open_copy(&mut on_screen);
        tabs.open_copy(&mut on_screen);
        assert!(tabs.move_tab(2, 0));
        assert_eq!(tabs.current_index(), 0);
        let infos = tabs.infos(&on_screen);
        assert_eq!(
            infos.iter().map(|tab| tab.id.get()).collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        assert!(infos[0].current);
        assert_eq!(infos[1].locus, "chr1:5001-6000");
    }
}
