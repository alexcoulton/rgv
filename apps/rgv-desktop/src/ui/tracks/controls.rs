//! The controls of a lane's header as pieces of their own.
//!
//! Each piece is given where it goes and what it stands for, draws itself and reports what was
//! done to it. It knows nothing of the lane it is on, the pane that lane is in, or what the
//! click should do: the view that places it decides that. The track sidebar is built from
//! these, and so can any other view with rows of its own.

use crate::ui::icons::{AppIcon, paint_icon};
use egui::{Color32, Painter, Rect, Response, Sense, Stroke, Ui};

/// The colour of a control under the pointer.
fn hovered_color() -> Color32 {
    crate::theme::adapt(Color32::from_rgb(45, 92, 175))
}

/// Where an eye is pressed: `rect`, under `id`. Draw it with [`paint_eye`] and say what it
/// shows with [`describe_eye`].
pub(crate) fn eye_response(ui: &Ui, rect: Rect, id: egui::Id) -> Response {
    ui.interact(rect, id, Sense::click())
}

/// Tells assistive technology what the eye `response` shows or hides: `description` names the
/// thing and its state, such as "Coverage subtrack visible".
pub(crate) fn describe_eye(response: &Response, shown: bool, description: impl Into<String>) {
    let description = description.into();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, shown, description.clone())
    });
}

/// Draws an eye in `rect`: open with a pupil while its subject shows, struck through while it
/// is hidden. `idle_gray` is its tone when the pointer is elsewhere.
pub(crate) fn paint_eye(painter: &Painter, rect: Rect, hidden: bool, hovered: bool, idle_gray: u8) {
    let color = if hovered {
        hovered_color()
    } else {
        crate::theme::adapt(Color32::from_gray(idle_gray))
    };
    painter.add(egui::epaint::Shape::ellipse_stroke(
        rect.center(),
        egui::vec2(5.0, 3.2),
        Stroke::new(1.0, color),
    ));
    if hidden {
        painter.line_segment(
            [
                rect.left_top() + egui::vec2(2.5, 2.5),
                rect.right_bottom() - egui::vec2(2.5, 2.5),
            ],
            Stroke::new(1.4, color),
        );
    } else {
        painter.circle_filled(rect.center(), 1.6, color);
    }
}

/// An eye, whole: pressed in `rect`, described, and drawn. Returns its response; a click on it
/// asks for its subject to be shown or hidden.
#[allow(dead_code)]
pub(crate) fn eye_button(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    id: egui::Id,
    hidden: bool,
    description: impl Into<String>,
) -> Response {
    let response = eye_response(ui, rect, id);
    describe_eye(&response, !hidden, description);
    paint_eye(painter, rect, hidden, response.hovered(), 105);
    response
}

/// Draws the settings button in `rect`, tinted while the pointer is over it.
pub(crate) fn paint_settings_button(painter: &Painter, rect: Rect, hovered: bool) {
    if hovered {
        painter.rect_filled(
            rect,
            3.0,
            crate::theme::adapt(Color32::from_rgba_unmultiplied(45, 92, 175, 24)),
        );
    }
    paint_icon(
        painter,
        rect.shrink(3.0),
        AppIcon::Settings,
        if hovered {
            hovered_color()
        } else {
            crate::theme::adapt(Color32::from_gray(95))
        },
    );
}

/// A settings button, whole: pressed in `rect`, named for what it opens the settings of, and
/// drawn. Returns its response.
#[allow(dead_code)]
pub(crate) fn settings_button(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    id: egui::Id,
    subject: &str,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Open settings for {subject}"),
        )
    });
    paint_settings_button(painter, rect, response.hovered());
    response
}
