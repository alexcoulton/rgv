//! Where the application's own surfaces live, now that they are not floating windows.
//!
//! A surface is one of three kinds, by how it is used:
//!
//! * A **page** is somewhere to sit and configure or read: Settings, Sample metadata, Gene
//!   lists, the user guide, Diagnostics. It opens as a tab beside the tabs of tracks and fills
//!   the window below the tab strip.
//! * A **side tab** is used while looking at the data: Regions of interest, the Review queue,
//!   Errors and warnings. It shares the right-hand panel with Properties and Display, so
//!   choosing an item moves the view that stays in sight.
//! * A quick one-off task (command search, finding a read, opening a URL) stays a small dialog.
//!
//! Each surface keeps the code that draws its content; only the container changed. The shell
//! publishes the rectangle a page or a side tab has this frame, and the surface draws into it.

/// A surface that opens as a tab of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AppPage {
    Settings,
    SampleMetadata,
    GeneLists,
    UserGuide,
    Diagnostics,
}

impl AppPage {
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Settings => "Settings",
            Self::SampleMetadata => "Sample metadata",
            Self::GeneLists => "Gene lists",
            Self::UserGuide => "User guide",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

/// The pages open as tabs, in the order they were opened, and the one on screen. While a page
/// is on screen it covers the tracks; the tab of tracks behind it is unchanged.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AppPages {
    pub(crate) open: Vec<AppPage>,
    pub(crate) current: Option<AppPage>,
}

impl AppPages {
    fn id() -> egui::Id {
        egui::Id::new("app-pages")
    }

    pub(crate) fn load(context: &egui::Context) -> Self {
        context
            .data(|data| data.get_temp::<Self>(Self::id()))
            .unwrap_or_default()
    }

    pub(crate) fn store(self, context: &egui::Context) {
        context.data_mut(|data| {
            data.insert_temp(Self::id(), self);
        });
    }

    /// Opens `page` if it is not open, and puts it on screen.
    pub(crate) fn show(&mut self, page: AppPage) {
        if !self.open.contains(&page) {
            self.open.push(page);
        }
        self.current = Some(page);
    }

    /// Closes `page`. When it was on screen, the page beside it takes its place, or the tracks
    /// when it was the last.
    pub(crate) fn close(&mut self, page: AppPage) {
        let Some(index) = self.open.iter().position(|open| *open == page) else {
            return;
        };
        self.open.remove(index);
        if self.current == Some(page) {
            self.current = self
                .open
                .get(index)
                .or_else(|| {
                    index
                        .checked_sub(1)
                        .and_then(|before| self.open.get(before))
                })
                .copied();
        }
    }
}

/// Takes a request to open `page`, made by setting the flag its window used to be opened with,
/// and returns whether the page is the one to draw this frame. The flag is left clear: the page
/// list, not the flag, now says what is open.
pub(crate) fn page_requested(context: &egui::Context, page: AppPage, flag: &mut bool) -> bool {
    let mut pages = AppPages::load(context);
    if std::mem::take(flag) {
        pages.show(page);
        context.request_repaint();
    }
    let current = pages.current == Some(page);
    pages.store(context);
    current
}

fn page_rect_id() -> egui::Id {
    egui::Id::new("app-page-rect")
}

fn side_rect_id() -> egui::Id {
    egui::Id::new("side-tab-rect")
}

/// Publishes where a page is drawn this frame: the window below the tab strip.
pub(crate) fn set_page_rect(context: &egui::Context, rect: egui::Rect) {
    context.data_mut(|data| {
        data.insert_temp(page_rect_id(), rect);
    });
}

/// Publishes where a side tab is drawn this frame: the right-hand panel below its tab row, or
/// nothing when the panel is showing Properties or Display.
pub(crate) fn set_side_rect(context: &egui::Context, rect: Option<egui::Rect>) {
    context.data_mut(|data| {
        if let Some(rect) = rect {
            data.insert_temp(side_rect_id(), rect);
        } else {
            data.remove::<egui::Rect>(side_rect_id());
        }
    });
}

/// An opaque area over `rect` that takes the pointer, so nothing underneath shows or reacts.
fn cover(
    context: &egui::Context,
    id: &'static str,
    rect: egui::Rect,
    margin: egui::Vec2,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    if rect.width() < 80.0 || rect.height() < 60.0 {
        return;
    }
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(rect.min)
        .show(context, |ui| {
            ui.set_clip_rect(rect);
            let (_, _swallow) = ui.allocate_exact_size(rect.size(), egui::Sense::click_and_drag());
            ui.painter()
                .rect_filled(rect, 0.0, ui.visuals().panel_fill.to_opaque());
            let mut content = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.shrink2(margin))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            content.set_clip_rect(rect);
            add_contents(&mut content);
            #[cfg(test)]
            context.data_mut(|data| {
                data.insert_temp(egui::Id::new((id, "used")), content.min_rect());
            });
        });
}

/// Draws `page` over the tracks, under its title. The content lays itself out in the full
/// width and height; a page that is long wraps itself in a scroll area.
pub(crate) fn show_page(
    context: &egui::Context,
    page: AppPage,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let Some(rect) = context.data(|data| data.get_temp::<egui::Rect>(page_rect_id())) else {
        return;
    };
    cover(context, "app-page", rect, egui::vec2(24.0, 14.0), |ui| {
        ui.heading(page.title());
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
        add_contents(ui);
    });
}

/// Draws a side tab's content in the right-hand panel, below the panel's tab row.
pub(crate) fn show_side(context: &egui::Context, add_contents: impl FnOnce(&mut egui::Ui)) {
    let Some(rect) = context.data(|data| data.get_temp::<egui::Rect>(side_rect_id())) else {
        return;
    };
    cover(
        context,
        "side-tab",
        rect,
        egui::vec2(8.0, 6.0),
        add_contents,
    );
}

/// The space a side tab's content took when it was last drawn, to check it against the panel.
#[cfg(test)]
pub(crate) fn side_used_rect(context: &egui::Context) -> Option<egui::Rect> {
    context.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(("side-tab", "used"))))
}

#[cfg(test)]
mod tests {
    use super::{AppPage, AppPages};

    #[test]
    fn a_page_opens_once_and_comes_to_the_screen() {
        let mut pages = AppPages::default();
        pages.show(AppPage::Settings);
        pages.show(AppPage::GeneLists);
        pages.show(AppPage::Settings);
        assert_eq!(pages.open, vec![AppPage::Settings, AppPage::GeneLists]);
        assert_eq!(pages.current, Some(AppPage::Settings));
    }

    #[test]
    fn closing_the_page_on_screen_shows_its_neighbour_then_the_tracks() {
        let mut pages = AppPages::default();
        for page in [AppPage::Settings, AppPage::GeneLists, AppPage::UserGuide] {
            pages.show(page);
        }
        pages.close(AppPage::UserGuide);
        assert_eq!(pages.current, Some(AppPage::GeneLists));
        pages.close(AppPage::Settings);
        assert_eq!(pages.current, Some(AppPage::GeneLists));
        pages.close(AppPage::GeneLists);
        assert_eq!(pages.current, None);
        assert!(pages.open.is_empty());
    }

    #[test]
    fn closing_a_page_behind_leaves_the_one_on_screen() {
        let mut pages = AppPages::default();
        pages.show(AppPage::Settings);
        pages.show(AppPage::Diagnostics);
        pages.close(AppPage::Settings);
        assert_eq!(pages.current, Some(AppPage::Diagnostics));
    }
}
