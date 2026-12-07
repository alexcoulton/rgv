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

/// What was done to a resize edge this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ResizeEdgeEvent {
    /// An arrow key was pressed while the edge had the focus: move it by this much.
    Keyboard(f32),
    /// A drag of the edge began.
    Started,
    /// The edge was dragged this far down since the last frame; zero while held still.
    Dragged(f32),
    /// The drag ended.
    Stopped,
}

/// The bottom edge of a row, dragged to resize it: sensed over `handle` under `id`, with a
/// resize cursor, arrow keys while it has the focus, and a line along it then. Returns what
/// was done to it this frame, in the order it happened. `description` says what it resizes.
pub(crate) fn resize_edge(
    ui: &Ui,
    painter: &Painter,
    handle: Rect,
    id: egui::Id,
    description: String,
) -> Vec<ResizeEdgeEvent> {
    let mut events = Vec::new();
    let resize = ui
        .interact(handle, id, Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    resize.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::ResizeHandle, true, description.clone())
    });
    if resize.has_focus() {
        let delta = ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                -10.0
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                10.0
            } else {
                0.0
            }
        });
        if delta != 0.0 {
            events.push(ResizeEdgeEvent::Keyboard(delta));
        }
        painter.line_segment(
            [handle.left_center(), handle.right_center()],
            Stroke::new(2.0, crate::theme::adapt(Color32::BLACK)),
        );
    }
    if resize.drag_started() {
        events.push(ResizeEdgeEvent::Started);
    }
    if resize.dragged() {
        events.push(ResizeEdgeEvent::Dragged(resize.drag_delta().y));
    }
    if resize.drag_stopped() {
        events.push(ResizeEdgeEvent::Stopped);
    }
    events
}

/// Where a row's name is pressed: `rect`, under `id`. It takes clicks and drags, or only the
/// pointer's presence while the name is being edited. Read what was done to it with
/// [`row_name_events`].
pub(crate) fn row_name_response(ui: &Ui, rect: Rect, id: egui::Id, renaming: bool) -> Response {
    ui.interact(
        rect,
        id,
        if renaming {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        },
    )
}

/// The keys pressed on a row's name while it had the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowNameKeys {
    /// Enter.
    pub(crate) open_settings: bool,
    /// F2.
    pub(crate) begin_rename: bool,
    /// V.
    pub(crate) toggle_visibility: bool,
    /// C.
    pub(crate) toggle_collapsed: bool,
    /// Alt with arrow up (-1) or down (1); zero for neither.
    pub(crate) reorder: i32,
    /// Shift with Delete.
    pub(crate) remove: bool,
}

/// What was done to a row's name this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowNameEvents {
    /// Double-clicked on the written name, where a name can be edited.
    pub(crate) rename_by_double_click: bool,
    pub(crate) clicked: bool,
    /// The keys pressed, while the name has the focus and is not being edited.
    pub(crate) keys: Option<RowNameKeys>,
    /// The row is being carried by its name: where the pointer is.
    pub(crate) carried: Option<egui::Pos2>,
    /// The row was let go: where.
    pub(crate) dropped: Option<egui::Pos2>,
}

/// Reads what was done to a row's name from its `response`. The keys are consumed, so nothing
/// else acts on them. `rename_hit_rect` is where the name is written; `editable` whether it can
/// be renamed.
pub(crate) fn row_name_events(
    ui: &Ui,
    response: &Response,
    renaming: bool,
    rename_hit_rect: Rect,
    editable: bool,
) -> RowNameEvents {
    let rename_by_double_click = editable
        && response.double_clicked()
        && response
            .interact_pointer_pos()
            .is_some_and(|pointer| rename_hit_rect.contains(pointer));
    let keys = (response.has_focus() && !renaming).then(|| {
        let mut keys = RowNameKeys::default();
        ui.input_mut(|input| {
            keys.open_settings = input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            keys.begin_rename = input.consume_key(egui::Modifiers::NONE, egui::Key::F2);
            keys.toggle_visibility = input.consume_key(egui::Modifiers::NONE, egui::Key::V);
            keys.toggle_collapsed = input.consume_key(egui::Modifiers::NONE, egui::Key::C);
            if input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp) {
                keys.reorder = -1;
            } else if input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown) {
                keys.reorder = 1;
            }
            keys.remove = input.consume_key(egui::Modifiers::SHIFT, egui::Key::Delete);
        });
        keys
    });
    let carried = (!renaming
        && response.dragged()
        && ui.input(|input| input.pointer.is_decidedly_dragging()))
    .then(|| response.interact_pointer_pos())
    .flatten();
    let dropped = (!renaming && response.drag_stopped())
        .then(|| response.interact_pointer_pos())
        .flatten();
    RowNameEvents {
        rename_by_double_click,
        clicked: response.clicked(),
        keys,
        carried,
        dropped,
    }
}

/// The editor a row's name becomes while it is renamed: a line of text in `rect` under `id`,
/// editing `draft`. It takes the focus once when `request_focus` is set. Returns `None` while
/// editing goes on, `Some(None)` when it was cancelled or left empty, and `Some(Some(name))`
/// when a name was entered.
pub(crate) fn rename_editor(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    draft: &mut String,
    request_focus: &mut bool,
    font: egui::FontId,
) -> Option<Option<String>> {
    let editor = ui.put(
        rect,
        egui::TextEdit::singleline(draft)
            .id(id)
            .font(font)
            .desired_width(rect.width())
            .cursor_at_end(true),
    );
    if *request_focus {
        editor.request_focus();
        *request_focus = false;
    }
    // Egui clears widget focus for Escape before TextEdit renders, so cancellation is read
    // from the key and not from `editor.has_focus()` after event processing.
    let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let commit = editor.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    if escape {
        Some(None)
    } else if commit || editor.lost_focus() {
        let name = draft.trim();
        Some((!name.is_empty()).then(|| name.to_owned()))
    } else {
        None
    }
}

/// A right-click menu on `response` that opens at once. Egui fades new areas in over the
/// global animation time, which makes a right-click feel late; the fade is switched off only
/// while this menu is shown, so other motion keeps to the user's preference.
pub(crate) fn context_menu_at_once(
    ui: &Ui,
    response: &Response,
    add_contents: impl FnOnce(&mut Ui),
) {
    let theme = ui.ctx().theme();
    let animation_time = ui.ctx().style_of(theme).animation_time;
    ui.ctx()
        .style_mut_of(theme, |style| style.animation_time = 0.0);
    response.context_menu(add_contents);
    ui.ctx()
        .style_mut_of(theme, |style| style.animation_time = animation_time);
}
