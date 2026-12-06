//! The tab strip: one tab for each view of the loaded tracks, between the menu and the
//! toolbar. It is shown once there are two tabs; with one, the window looks as it always has
//! and a new tab is opened from the toolbar's **+**, the View menu or the shortcut.

use crate::ui::frame::ShellFrame;
use crate::{Viewer, ui};
use rgv_session::tabs::TabInfo;

/// Height of the strip, in points.
pub(crate) const TAB_STRIP_HEIGHT: f32 = 28.0;
/// Widest a tab's name is drawn before it is cut short.
const TAB_NAME_WIDTH: f32 = 190.0;

/// What the strip, a menu or a shortcut asked of the tabs this frame. Applied after the frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TabRequest {
    New,
    Select(usize),
    Close(usize),
    /// Close every tab but this one.
    CloseOthers(usize),
    Reopen,
    /// Open a splicing comparison of the gene at the view.
    Splicing,
    Rename(usize, String),
    Move(usize, usize),
}

/// The tabs as the strip shows them this frame, and what was asked of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct TabStripDraft {
    pub(crate) tabs: Vec<TabInfo>,
    pub(crate) can_reopen: bool,
    pub(crate) request: Option<TabRequest>,
}

/// What a tab is called: the name it was given, or the place it shows.
pub(crate) fn tab_title(tab: &TabInfo) -> String {
    tab.name.clone().unwrap_or_else(|| {
        if let Some(gene) = &tab.splicing_gene {
            format!("Splicing · {gene}")
        } else if tab.panel_count > 1 {
            format!("{} +{}", tab.locus, tab.panel_count - 1)
        } else {
            tab.locus.clone()
        }
    })
}

/// Where a tab dropped at `pointer_x` goes, given the tabs' extents left to right.
pub(crate) fn drop_index(extents: &[(f32, f32)], pointer_x: f32) -> usize {
    extents
        .iter()
        .position(|(left, right)| pointer_x < (left + right) * 0.5)
        .unwrap_or(extents.len())
}

/// A rename in progress: which tab, and the text so far.
#[derive(Clone, Debug)]
struct Renaming {
    tab: u32,
    text: String,
    focused: bool,
}

impl Viewer {
    pub(super) fn show_tab_strip(ui: &mut egui::Ui, st: &mut ShellFrame) {
        if !Self::tab_strip_shown(ui.ctx(), st) {
            return;
        }
        egui::Panel::top("tab-strip")
            .exact_size(TAB_STRIP_HEIGHT)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    Self::tab_strip_ui(ui, st);
                });
            });
    }

    fn tab_strip_ui(ui: &mut egui::Ui, st: &mut ShellFrame) {
        let rename_id = egui::Id::new("tab-strip-rename");
        let mut renaming = ui.ctx().data(|data| data.get_temp::<Renaming>(rename_id));
        let tabs = st.tab_strip.tabs.clone();
        let count = tabs.len();
        // While a page (Settings, the guide and so on) is on screen, no tab of tracks is the
        // current one; choosing any of them returns to the tracks.
        let mut pages = ui::docked::AppPages::load(ui.ctx());
        let page_shown = pages.current.is_some();
        let mut extents = Vec::with_capacity(count);
        let mut dropped: Option<(usize, f32)> = None;
        for (index, tab) in tabs.iter().enumerate() {
            let title = tab_title(tab);
            if let Some(edit) = renaming.as_mut().filter(|edit| edit.tab == tab.id.get()) {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut edit.text)
                        .desired_width(TAB_NAME_WIDTH)
                        .hint_text(tab.locus.clone()),
                );
                if !edit.focused {
                    response.request_focus();
                    edit.focused = true;
                }
                extents.push((response.rect.left(), response.rect.right()));
                let cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
                if response.lost_focus() {
                    if !cancelled {
                        st.tab_strip.request = Some(TabRequest::Rename(index, edit.text.clone()));
                    }
                    renaming = None;
                }
                continue;
            }
            // One painted widget per tab, of a fixed height: the name, then the close button.
            let font = egui::TextStyle::Body.resolve(ui.style());
            let shown =
                crate::ui::navigation::elided_text(ui.painter(), &title, &font, TAB_NAME_WIDTH);
            let shown_current = tab.current && !page_shown;
            let text_color = if shown_current {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().text_color()
            };
            let galley = ui.painter().layout_no_wrap(shown, font, text_color);
            let (pad, gap, close_side, height) = (8.0, 4.0, 16.0, 22.0);
            let width = pad + galley.size().x + gap + close_side + pad * 0.5;
            let (whole, label) =
                ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
            let close_rect = egui::Rect::from_center_size(
                egui::pos2(
                    whole.right() - pad * 0.5 - close_side * 0.5,
                    whole.center().y,
                ),
                egui::Vec2::splat(close_side),
            );
            let close = ui
                .interact(
                    close_rect,
                    egui::Id::new(("tab-strip-close", tab.id.get())),
                    egui::Sense::click(),
                )
                .on_hover_text("Close tab");
            close.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close tab")
            });
            if ui.is_rect_visible(whole) {
                let fill = if shown_current {
                    ui.visuals().selection.bg_fill.gamma_multiply(0.35)
                } else if label.hovered() || close.hovered() {
                    ui.visuals().widgets.hovered.weak_bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(whole, 5.0, fill);
                ui.painter().galley(
                    egui::pos2(whole.left() + pad, whole.center().y - galley.size().y * 0.5),
                    galley,
                    text_color,
                );
                if close.hovered() {
                    ui.painter()
                        .rect_filled(close_rect, 3.0, ui.visuals().widgets.hovered.bg_fill);
                }
                ui::icons::paint_icon(
                    ui.painter(),
                    close_rect.shrink(4.0),
                    ui::icons::AppIcon::Close,
                    text_color.gamma_multiply(if close.hovered() { 1.0 } else { 0.6 }),
                );
            }
            extents.push((whole.left(), whole.right()));
            let label = label.on_hover_text(if tab.name.is_some() {
                format!("{title}\n{}", tab.locus)
            } else {
                title.clone()
            });
            label.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    shown_current,
                    format!("Tab {}: {title}", index + 1),
                )
            });
            if close.clicked() || label.middle_clicked() {
                st.tab_strip.request = Some(TabRequest::Close(index));
            } else if label.double_clicked() {
                renaming = Some(Renaming {
                    tab: tab.id.get(),
                    text: tab.name.clone().unwrap_or_default(),
                    focused: false,
                });
            } else if label.clicked() {
                pages.current = None;
                if !tab.current {
                    st.tab_strip.request = Some(TabRequest::Select(index));
                }
            }
            if label.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if label.drag_stopped()
                && let Some(pointer) = ui.ctx().pointer_interact_pos()
            {
                dropped = Some((index, pointer.x));
            }
            label.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    renaming = Some(Renaming {
                        tab: tab.id.get(),
                        text: tab.name.clone().unwrap_or_default(),
                        focused: false,
                    });
                    ui.close();
                }
                if ui
                    .add_enabled(index > 0, egui::Button::new("Move left"))
                    .clicked()
                {
                    st.tab_strip.request = Some(TabRequest::Move(index, index - 1));
                    ui.close();
                }
                if ui
                    .add_enabled(index + 1 < count, egui::Button::new("Move right"))
                    .clicked()
                {
                    st.tab_strip.request = Some(TabRequest::Move(index, index + 1));
                    ui.close();
                }
                ui.separator();
                if ui.button("Close").clicked() {
                    st.tab_strip.request = Some(TabRequest::Close(index));
                    ui.close();
                }
                if ui.button("Close other tabs").clicked() {
                    st.tab_strip.request = Some(TabRequest::CloseOthers(index));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        st.tab_strip.can_reopen,
                        egui::Button::new("Reopen closed tab"),
                    )
                    .clicked()
                {
                    st.tab_strip.request = Some(TabRequest::Reopen);
                    ui.close();
                }
            });
        }
        if let Some((from, pointer_x)) = dropped {
            let target = drop_index(&extents, pointer_x);
            // Dropping a tab on its own place, or just past itself, leaves it where it is.
            let to = if target > from { target - 1 } else { target };
            if to != from {
                st.tab_strip.request = Some(TabRequest::Move(from, to));
            }
        }
        // The pages open as tabs, after the tabs of tracks.
        let mut page_to_close = None;
        for page in pages.open.clone() {
            let current = pages.current == Some(page);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let text_color = if current {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().text_color()
            };
            let galley = ui
                .painter()
                .layout_no_wrap(page.title().to_owned(), font, text_color);
            let (pad, gap, close_side, height) = (8.0, 4.0, 16.0, 22.0);
            let width = pad + galley.size().x + gap + close_side + pad * 0.5;
            let (whole, label) =
                ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
            let close_rect = egui::Rect::from_center_size(
                egui::pos2(
                    whole.right() - pad * 0.5 - close_side * 0.5,
                    whole.center().y,
                ),
                egui::Vec2::splat(close_side),
            );
            let close = ui
                .interact(
                    close_rect,
                    egui::Id::new(("tab-strip-close-page", page.title())),
                    egui::Sense::click(),
                )
                .on_hover_text("Close tab");
            close.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close tab")
            });
            if ui.is_rect_visible(whole) {
                let fill = if current {
                    ui.visuals().selection.bg_fill.gamma_multiply(0.35)
                } else if label.hovered() || close.hovered() {
                    ui.visuals().widgets.hovered.weak_bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(whole, 5.0, fill);
                ui.painter().galley(
                    egui::pos2(whole.left() + pad, whole.center().y - galley.size().y * 0.5),
                    galley,
                    text_color,
                );
                if close.hovered() {
                    ui.painter()
                        .rect_filled(close_rect, 3.0, ui.visuals().widgets.hovered.bg_fill);
                }
                ui::icons::paint_icon(
                    ui.painter(),
                    close_rect.shrink(4.0),
                    ui::icons::AppIcon::Close,
                    text_color.gamma_multiply(if close.hovered() { 1.0 } else { 0.6 }),
                );
            }
            label.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    current,
                    format!("Tab: {}", page.title()),
                )
            });
            if close.clicked() || label.middle_clicked() {
                page_to_close = Some(page);
            } else if label.clicked() {
                pages.current = Some(page);
            }
        }
        if let Some(page) = page_to_close {
            pages.close(page);
        }
        pages.store(ui.ctx());
        let new_tab = ui
            .add(egui::Button::new("+").frame_when_inactive(false))
            .on_hover_text("New tab: another view of the same tracks");
        new_tab
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "New tab"));
        if new_tab.clicked() {
            st.tab_strip.request = Some(TabRequest::New);
        }
        ui.ctx().data_mut(|data| match renaming {
            Some(edit) => {
                data.insert_temp(rename_id, edit);
            }
            None => data.remove::<Renaming>(rename_id),
        });
    }

    /// Does what the strip, a menu or a shortcut asked of the tabs.
    pub(crate) fn apply_tab_request(&mut self, request: TabRequest) {
        match request {
            TabRequest::New => {
                self.new_tab();
            }
            TabRequest::Select(index) => {
                self.select_tab(index);
            }
            TabRequest::Close(index) => {
                self.close_tab(index);
            }
            TabRequest::CloseOthers(keep) => {
                let Some(keep_id) = self.tab_infos().get(keep).map(|tab| tab.id) else {
                    return;
                };
                if let Ok(index) = self.tab_index(keep_id) {
                    self.select_tab(index);
                }
                let others: Vec<_> = self
                    .tab_infos()
                    .into_iter()
                    .filter(|tab| tab.id != keep_id)
                    .map(|tab| tab.id)
                    .collect();
                for id in others {
                    if let Ok(index) = self.tab_index(id) {
                        self.close_tab(index);
                    }
                }
            }
            TabRequest::Reopen => {
                self.reopen_closed_tab();
            }
            TabRequest::Splicing => {
                if let Err(error) = self.open_splicing_tab() {
                    self.report_error(error.to_string());
                }
            }
            TabRequest::Rename(index, name) => {
                self.rename_tab(index, Some(name));
            }
            TabRequest::Move(from, to) => {
                self.move_tab(from, to);
            }
        }
    }

    /// Shows the tab after the one on screen (`forward`) or before it, going round at the ends.
    pub(crate) fn step_tab(&mut self, forward: bool) {
        let count = self.session.tabs.len();
        if count < 2 {
            return;
        }
        let current = self.session.tabs.current_index();
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        self.select_tab(next);
    }
}

#[cfg(test)]
mod tests {
    use super::{drop_index, tab_title};
    use rgv_session::tabs::{TabId, TabInfo};

    fn tab(name: Option<&str>, panels: usize) -> TabInfo {
        TabInfo {
            id: TabId::new(1),
            name: name.map(str::to_owned),
            locus: "chr12:6,531,000-6,532,000".to_owned(),
            panel_count: panels,
            current: false,
            splicing_gene: None,
        }
    }

    #[test]
    fn a_tab_is_called_by_its_name_or_by_where_it_is() {
        assert_eq!(tab_title(&tab(Some("GAPDH"), 3)), "GAPDH");
        assert_eq!(tab_title(&tab(None, 1)), "chr12:6,531,000-6,532,000");
        assert_eq!(tab_title(&tab(None, 3)), "chr12:6,531,000-6,532,000 +2");
        let comparison = TabInfo {
            splicing_gene: Some("BTF3".to_owned()),
            ..tab(None, 1)
        };
        assert_eq!(tab_title(&comparison), "Splicing · BTF3");
    }

    #[test]
    fn a_dropped_tab_goes_before_the_tab_whose_middle_it_is_left_of() {
        let extents = [(0.0, 100.0), (102.0, 202.0), (204.0, 304.0)];
        assert_eq!(drop_index(&extents, 10.0), 0);
        assert_eq!(drop_index(&extents, 60.0), 1);
        assert_eq!(drop_index(&extents, 160.0), 2);
        assert_eq!(drop_index(&extents, 400.0), 3);
    }
}
