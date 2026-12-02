//! The Help menu's windows: the user guide, as shipped with this build, and About.
//!
//! Which window is open is kept in the egui context, so the menu (which has only the context)
//! can open one without any other state.

/// The user guide shipped with this build.
const USER_GUIDE: &str = include_str!("../../../../docs/USER_GUIDE.md");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelpWindow {
    UserGuide,
    About,
}

fn slot() -> egui::Id {
    egui::Id::new("rgv-help-window")
}

pub(crate) fn open(context: &egui::Context, window: HelpWindow) {
    context.data_mut(|data| data.insert_temp(slot(), window));
    context.request_repaint();
}

/// `RGV 0.1.5`, as About says it.
pub(crate) fn version_line() -> String {
    format!("RGV {}", env!("CARGO_PKG_VERSION"))
}

/// Shows the Help window that is open, if one is.
pub(crate) fn show(context: &egui::Context) {
    let Some(window) = context.data(|data| data.get_temp::<HelpWindow>(slot())) else {
        return;
    };
    let mut open = true;
    match window {
        HelpWindow::UserGuide => {
            egui::Window::new("RGV user guide")
                .open(&mut open)
                .default_width(720.0)
                .default_height(520.0)
                .show(context, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            // The guide is Markdown; headings are set apart and the rest is
                            // shown as written.
                            for line in USER_GUIDE.lines() {
                                if let Some(heading) = line.strip_prefix("# ") {
                                    ui.heading(heading);
                                } else if let Some(heading) = line
                                    .strip_prefix("## ")
                                    .or_else(|| line.strip_prefix("### "))
                                {
                                    ui.add_space(6.0);
                                    ui.strong(heading);
                                } else if line.trim().is_empty() {
                                    ui.add_space(4.0);
                                } else {
                                    ui.label(line);
                                }
                            }
                        });
                });
        }
        HelpWindow::About => {
            egui::Window::new("About RGV")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .show(context, |ui| {
                    ui.heading(version_line());
                    ui.label("Rust Genome Viewer");
                    ui.add_space(6.0);
                    ui.label(format!(
                        "Built for {} {}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ));
                    ui.weak("The user guide in the Help menu is the one shipped with this build.");
                });
        }
    }
    if !open {
        context.data_mut(|data| data.remove::<HelpWindow>(slot()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn about_names_the_version_and_the_guide_is_shipped() {
        assert!(super::version_line().starts_with("RGV "));
        assert!(super::version_line().len() > 4);
        assert!(super::USER_GUIDE.lines().count() > 10);
    }
}
