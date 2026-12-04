//! Tabs in the desktop window: several views of the same loaded tracks.
//!
//! The session keeps the tabs ([`rgv_session::tabs::Tabs`]); this is what the window does when
//! the tab on screen changes. The panels that leave the screen are let go exactly as closed
//! panels are, and the panels that arrive ask for their data exactly as added panels do, so
//! tabs add no second way of loading or releasing anything.

use crate::Viewer;
use crate::workspace::panels::PendingReadSelection;
use anyhow::Result;
use rgv_core::PanelId;
use rgv_session::tabs::{TabChange, TabId, TabInfo};

impl Viewer {
    /// Every tab in order, for the tab strip and the workspace snapshot.
    pub(crate) fn tab_infos(&self) -> Vec<TabInfo> {
        self.session.tabs.infos(&self.session.panels)
    }

    /// The position of the tab a one-based number or a name picks out.
    pub(crate) fn tab_index(&self, id: TabId) -> Result<usize> {
        self.session
            .tabs
            .index_of(id)
            .ok_or_else(|| anyhow::anyhow!("there is no tab {}", id.get()))
    }

    /// Opens a tab beside the current one showing the same view, and shows it.
    pub(crate) fn new_tab(&mut self) -> TabId {
        self.before_tab_change();
        let change = self.session.tabs.open_copy(&mut self.session.panels);
        self.after_tab_change(change, "tab opened");
        self.session.tabs.current_id()
    }

    /// Shows tab `index`. Returns whether the tab on screen changed.
    pub(crate) fn select_tab(&mut self, index: usize) -> bool {
        if index == self.session.tabs.current_index() || index >= self.session.tabs.len() {
            return false;
        }
        self.before_tab_change();
        let Some(change) = self.session.tabs.select(index, &mut self.session.panels) else {
            return false;
        };
        self.after_tab_change(change, "tab shown");
        true
    }

    /// Closes tab `index`. The last tab stays.
    pub(crate) fn close_tab(&mut self, index: usize) -> bool {
        if self.session.tabs.len() == 1 || index >= self.session.tabs.len() {
            return false;
        }
        let on_screen = index == self.session.tabs.current_index();
        if on_screen {
            self.before_tab_change();
        }
        let Some(change) = self.session.tabs.close(index, &mut self.session.panels) else {
            return false;
        };
        if on_screen {
            self.after_tab_change(change, "tab closed");
        } else {
            self.tabs_edited();
        }
        true
    }

    /// Brings back the tab closed last and shows it.
    pub(crate) fn reopen_closed_tab(&mut self) -> bool {
        if !self.session.tabs.can_reopen() {
            return false;
        }
        self.before_tab_change();
        let Some(change) = self.session.tabs.reopen_closed(&mut self.session.panels) else {
            return false;
        };
        self.after_tab_change(change, "tab reopened");
        true
    }

    pub(crate) fn rename_tab(&mut self, index: usize, name: Option<String>) -> bool {
        let renamed = self.session.tabs.rename(index, name);
        if renamed {
            self.tabs_edited();
        }
        renamed
    }

    pub(crate) fn move_tab(&mut self, from: usize, to: usize) -> bool {
        let moved = self.session.tabs.move_tab(from, to);
        if moved {
            self.tabs_edited();
        }
        moved
    }

    /// The tab list changed without the tab on screen changing.
    fn tabs_edited(&mut self) {
        self.session.bump_workspace_revision();
        self.window.request_redraw();
    }

    /// Settles what is in progress on the panels about to leave the screen, so nothing of it
    /// is lost or carried into the next tab.
    pub(crate) fn before_tab_change(&mut self) {
        self.finish_overview_capture();
        self.finish_vertical_scrollbar_drag();
        self.dragging = false;
        self.commit_navigation_gesture();
        self.suspend_read_hover();
        self.annotation_hover.borrow_mut().suspend();
        self.annotation_hover_outlines.borrow_mut().clear();
        self.sampling_inspection = None;
        // Each tab hides rows of its own. What this one hides is remembered as it leaves.
        self.session
            .tabs
            .set_current_visibility(self.session.track_presentation.visibility());
        // A selected read is known by its place in a scene that is about to be let go. Keep
        // it by name, as a jump to another place does, so it is selected again on return.
        let selections: Vec<(PanelId, PendingReadSelection)> = self
            .session
            .panels
            .iter()
            .filter(|panel| panel.pending_read_selection.is_none())
            .filter_map(|panel| {
                let hit = panel.selected_alignment_hit?;
                let record = self.alignment_scene_record_for_hit(panel.id, hit)?;
                Some((
                    panel.id,
                    PendingReadSelection::for_record(hit.track, &record)?,
                ))
            })
            .collect();
        for (panel_id, selection) in selections {
            if let Some(panel) = self.session.panels.get_mut(panel_id) {
                panel.pending_read_selection = Some(selection);
            }
        }
    }

    /// Lets go of what was held for the panels that left the screen, and brings up the panels
    /// that are on it now.
    pub(crate) fn after_tab_change(&mut self, change: TabChange, reason: &'static str) {
        for panel_id in change.left_screen {
            self.release_panel_off_screen(panel_id);
        }
        self.session.bump_workspace_revision();
        // The tab now on screen hides its own rows. This is its view of the window's tracks,
        // not an edit of them, so it is not an undo step.
        if let Some(wanted) = self.session.tabs.current_visibility().cloned() {
            let intents = self.session.track_presentation.visibility_intents(&wanted);
            if !intents.is_empty()
                && let Err(error) = self.apply_track_intents_now(&intents)
            {
                tracing::warn!(%error, "a tab's hidden rows could not be restored");
            }
        }
        self.invalidate_navigation_contract(reason);
        // A tab restored from a project is placed on the genome the first time it is shown.
        let dictionary = self.session.reference_dictionary.clone().or_else(|| {
            self.alignment_dictionary_for_track(self.primary_alignment_track_id())
                .cloned()
        });
        if let Some(dictionary) = dictionary {
            self.session.place_awaiting_panels(&dictionary);
        }
        self.synchronize_panel_widths();
        self.refresh_active_panel_context();
        self.request_all_panel_queries();
        self.rebuild_all_panel_displays();
        self.mark_display_dirty(reason);
        self.window.request_redraw();
    }

    /// What every alignment track holds for a panel that is no longer on screen: its
    /// projection, the engine's scene lane for it, and its coverage request, publication and
    /// retained lane. The reads themselves stay cached until the budget wants the room.
    pub(crate) fn release_panel_off_screen(&mut self, panel_id: PanelId) {
        // The panel's committed scenes: left in place they keep its reads held against the
        // cache budget, whatever the engine has let go of.
        self.alignment_panel_scene_stores.remove(&panel_id);
        for track in &mut self.session.alignment_tracks {
            track.release_panel(panel_id);
            if let Some(engine) = &track.coverage_engine {
                engine.release(
                    crate::workspace::alignment_coverage::alignment_coverage_owner(panel_id),
                );
            }
        }
    }
}

impl Viewer {
    /// One automation tab command.
    pub(crate) fn execute_tab_operation(
        &mut self,
        operation: rgv_automation::AutomationTabOperation,
    ) -> crate::automation::AutomationExecution {
        use crate::automation::{AutomationExecution, automation_failure};
        use rgv_automation::{AutomationErrorCode, AutomationTabOperation as Operation};
        let done = |viewer: &Self, message: String| AutomationExecution::Complete {
            message,
            data: serde_json::json!({
                "tab_id": viewer.session.tabs.current_id().get(),
                "tab_count": viewer.session.tabs.len(),
            }),
        };
        let index_of = |viewer: &Self, tab_id: u32| viewer.tab_index(TabId::new(tab_id));
        match operation {
            Operation::New => {
                let id = self.new_tab();
                done(self, format!("Opened tab {}", id.get()))
            }
            Operation::Select { tab_id } => match index_of(self, tab_id) {
                Ok(index) => {
                    self.select_tab(index);
                    done(self, format!("Showing tab {tab_id}"))
                }
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
            Operation::Close { tab_id } => match index_of(self, tab_id) {
                Ok(index) if self.close_tab(index) => done(self, format!("Closed tab {tab_id}")),
                Ok(_) => automation_failure(
                    AutomationErrorCode::InvalidState,
                    "The only remaining tab cannot be closed",
                ),
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
            Operation::Splicing => match self.open_splicing_tab() {
                Ok(id) => done(
                    self,
                    format!("Opened a splicing comparison in tab {}", id.get()),
                ),
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
            Operation::SplicingJunction {
                track_id,
                start,
                end,
            } => match self.open_counted_junction(track_id, start, end) {
                Ok(()) => {
                    let id = self.session.tabs.current_id().get();
                    done(self, format!("Opened the junction in tab {id}"))
                }
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
            Operation::Reopen => {
                if self.reopen_closed_tab() {
                    let id = self.session.tabs.current_id().get();
                    done(self, format!("Reopened tab {id}"))
                } else {
                    automation_failure(
                        AutomationErrorCode::InvalidState,
                        "No closed tab is remembered",
                    )
                }
            }
            Operation::Rename { tab_id, name } => match index_of(self, tab_id) {
                Ok(index) => {
                    self.rename_tab(index, Some(name));
                    done(self, format!("Named tab {tab_id}"))
                }
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
            Operation::Move { tab_id, index } => match index_of(self, tab_id) {
                Ok(from) => {
                    self.move_tab(from, index);
                    done(self, format!("Moved tab {tab_id}"))
                }
                Err(error) => automation_failure(AutomationErrorCode::InvalidState, error),
            },
        }
    }
}
