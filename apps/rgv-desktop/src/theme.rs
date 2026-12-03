//! The desktop's active colour theme.
//!
//! [`rgv_render::palette::Theme`] defines each theme once: the alignment palette the GPU
//! renderers and the exports resolve against, the canvas colour and the chrome colours. This
//! module holds which theme is active and gives egui code two ways to use it:
//!
//! * named colours ([`DesktopTheme::canvas`], [`DesktopTheme::chrome_fill`], ...) for the canvas
//!   clear colour and the egui visuals;
//! * [`adapt`], which maps a colour authored for the light theme to its counterpart in the
//!   active theme. Under a light theme it is the identity, so chrome painted through it is
//!   pixel-identical to what it was before themes existed. Under a dark theme it mirrors the
//!   colour's lightness and keeps its hue, which turns near-white fills into near-canvas fills
//!   and dark text into light text without a hand-written dark value for every literal.
//!
//! The active theme is process-wide because the desktop has one window and its painting code
//! is a tree of free functions that share only an `egui::Ui`.

use std::sync::atomic::{AtomicU8, Ordering};

use egui::Color32;
use rgv_core::InterfaceTheme;
use rgv_render::palette::{AlignmentPalette, Theme, ThemeId};

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

pub(crate) const fn theme_id(theme: InterfaceTheme) -> ThemeId {
    match theme {
        InterfaceTheme::Light => ThemeId::Light,
        InterfaceTheme::Dark => ThemeId::Dark,
        InterfaceTheme::LightColorBlind => ThemeId::LightColorBlind,
        InterfaceTheme::DarkColorBlind => ThemeId::DarkColorBlind,
    }
}

pub(crate) const INTERFACE_THEMES: [InterfaceTheme; 4] = [
    InterfaceTheme::Light,
    InterfaceTheme::Dark,
    InterfaceTheme::LightColorBlind,
    InterfaceTheme::DarkColorBlind,
];

pub(crate) const fn theme_label(theme: InterfaceTheme) -> &'static str {
    theme_id(theme).label()
}

const fn encode(id: ThemeId) -> u8 {
    match id {
        ThemeId::Light => 0,
        ThemeId::Dark => 1,
        ThemeId::LightColorBlind => 2,
        ThemeId::DarkColorBlind => 3,
    }
}

const fn decode(value: u8) -> ThemeId {
    match value {
        1 => ThemeId::Dark,
        2 => ThemeId::LightColorBlind,
        3 => ThemeId::DarkColorBlind,
        _ => ThemeId::Light,
    }
}

/// Makes `theme` the theme every later [`active`] and [`adapt`] call sees.
pub(crate) fn set_active(theme: InterfaceTheme) {
    ACTIVE_THEME.store(encode(theme_id(theme)), Ordering::Relaxed);
}

/// The active theme.
pub(crate) fn active() -> DesktopTheme {
    DesktopTheme::new(decode(ACTIVE_THEME.load(Ordering::Relaxed)))
}

/// A colour authored for the light theme, as the active theme shows it.
pub(crate) fn adapt(color: Color32) -> Color32 {
    adapt_for(
        decode(ACTIVE_THEME.load(Ordering::Relaxed)).is_dark(),
        color,
    )
}

/// [`adapt`] for an explicit theme darkness: the identity when `dark` is false.
pub(crate) fn adapt_for(dark: bool, color: Color32) -> Color32 {
    if !dark {
        return color;
    }
    let [red, green, blue, alpha] = color.to_srgba_unmultiplied();
    let [red, green, blue] = mirror_lightness([red, green, blue]);
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// Lightness of the dark canvas and of the brightest dark-theme text, as HSL lightness. White
/// maps to the first and black to the second, linearly in between.
const DARK_LIGHTNESS_OF_WHITE: f32 = 0.118;
const DARK_LIGHTNESS_OF_BLACK: f32 = 0.94;

/// Mirrors the HSL lightness of an sRGB colour onto the dark theme's range, keeping hue and
/// saturation.
fn mirror_lightness(rgb: [u8; 3]) -> [u8; 3] {
    let [red, green, blue] = rgb.map(|channel| f32::from(channel) / 255.0);
    let maximum = red.max(green).max(blue);
    let minimum = red.min(green).min(blue);
    let lightness = (maximum + minimum) * 0.5;
    let chroma = maximum - minimum;
    let mirrored =
        DARK_LIGHTNESS_OF_BLACK + (DARK_LIGHTNESS_OF_WHITE - DARK_LIGHTNESS_OF_BLACK) * lightness;
    if chroma <= f32::EPSILON {
        let grey = (mirrored * 255.0).round() as u8;
        return [grey, grey, grey];
    }
    let saturation = chroma / (1.0 - (2.0 * lightness - 1.0).abs()).max(f32::EPSILON);
    let hue = if (maximum - red).abs() <= f32::EPSILON {
        ((green - blue) / chroma).rem_euclid(6.0)
    } else if (maximum - green).abs() <= f32::EPSILON {
        (blue - red) / chroma + 2.0
    } else {
        (red - green) / chroma + 4.0
    };
    let new_chroma = (1.0 - (2.0 * mirrored - 1.0).abs()) * saturation.min(1.0);
    let secondary = new_chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (new_chroma, secondary, 0.0),
        1 => (secondary, new_chroma, 0.0),
        2 => (0.0, new_chroma, secondary),
        3 => (0.0, secondary, new_chroma),
        4 => (secondary, 0.0, new_chroma),
        _ => (new_chroma, 0.0, secondary),
    };
    let offset = mirrored - new_chroma * 0.5;
    [r, g, b].map(|channel| ((channel + offset).clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The interface's type: Ubuntu Regular for text and Ubuntu Medium (the [`medium_family`]) for
/// what is set a weight heavier, both shipped with the app. The toolkit's own fonts stay
/// behind them, for the glyphs they lack and for monospace.
pub(crate) fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        (
            "ubuntu-regular",
            &include_bytes!("../assets/fonts/Ubuntu-Regular.ttf")[..],
        ),
        (
            "ubuntu-medium",
            &include_bytes!("../assets/fonts/Ubuntu-Medium.ttf")[..],
        ),
    ] {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    }
    let fallbacks = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "ubuntu-regular".to_owned());
    let mut medium = vec!["ubuntu-medium".to_owned()];
    medium.extend(fallbacks);
    fonts.families.insert(medium_family(), medium);
    fonts
}

/// The family of the interface's medium weight: headings and labels that stand out.
pub(crate) fn medium_family() -> egui::FontFamily {
    egui::FontFamily::Name("medium".into())
}

/// A font of the medium weight at `size`, or the regular face where the medium one is not
/// loaded (a context that was not given the interface's fonts).
pub(crate) fn medium_font(context: &egui::Context, size: f32) -> egui::FontId {
    let family = medium_family();
    if context.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        egui::FontId::new(size, family)
    } else {
        egui::FontId::proportional(size)
    }
}

/// The sizes and spacing of the interface's text and controls.
pub(crate) fn apply_metrics(style: &mut egui::Style) {
    use egui::{FontFamily, FontId, TextStyle};
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        ),
        (TextStyle::Heading, FontId::new(17.0, medium_family())),
    ]
    .into();
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.item_spacing = egui::vec2(8.0, 5.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.combo_width = 80.0;
    style.spacing.slider_rail_height = 4.0;
}

/// Buttons, fields and menus with gently rounded corners, in every theme.
fn soften_controls(visuals: &mut egui::Visuals) {
    // A slider shows how far along it is, with a round handle.
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;
    let radius = egui::CornerRadius::same(5);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = radius;
    }
    visuals.menu_corner_radius = egui::CornerRadius::same(7);
    visuals.window_corner_radius = egui::CornerRadius::same(8);
}

/// A right-click menu's rows: plain text the width of the menu, close together, lit under the
/// pointer. Without this a menu's items are the window's filled buttons, each its own size.
pub(crate) fn menu_rows(style: &mut egui::Style) {
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.item_spacing = egui::vec2(6.0, 1.0);
    style.spacing.interact_size.y = 20.0;
    let hovered = style.visuals.widgets.hovered.weak_bg_fill;
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.bg_stroke = egui::Stroke::NONE;
        widget.expansion = 0.0;
    }
    style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    style.visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    style.visuals.widgets.open.weak_bg_fill = hovered;
}

/// One theme as the desktop uses it: the shared [`Theme`] plus `Color32` views of its chrome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DesktopTheme {
    theme: Theme,
}

const fn opaque([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

impl DesktopTheme {
    pub(crate) fn new(id: ThemeId) -> Self {
        Self {
            theme: Theme::new(id),
        }
    }

    pub(crate) const fn is_dark(&self) -> bool {
        self.theme.id.is_dark()
    }

    /// The palette the alignment renderers and exports resolve against.
    pub(crate) const fn palette(&self) -> &AlignmentPalette {
        &self.theme.palette
    }

    /// Clear colour of the genomic canvas render pass.
    pub(crate) fn canvas_clear(&self) -> wgpu::Color {
        let [r, g, b, a] = self.theme.canvas_clear();
        wgpu::Color { r, g, b, a }
    }

    pub(crate) const fn canvas(&self) -> Color32 {
        opaque(self.theme.canvas)
    }

    pub(crate) const fn chrome_fill(&self) -> Color32 {
        opaque(self.theme.chrome_fill)
    }

    pub(crate) const fn chrome_fill_strong(&self) -> Color32 {
        opaque(self.theme.chrome_fill_strong)
    }

    pub(crate) const fn text(&self) -> Color32 {
        opaque(self.theme.text)
    }

    pub(crate) const fn accent(&self) -> Color32 {
        opaque(self.theme.accent)
    }

    /// A light-theme colour as this theme shows it; see [`adapt`].
    pub(crate) fn adapt(&self, color: Color32) -> Color32 {
        adapt_for(self.is_dark(), color)
    }

    /// The `(base, dark-mode)` egui visuals of this theme, before accessibility adjustments.
    pub(crate) fn visuals(&self) -> egui::Visuals {
        if !self.is_dark() {
            // The light theme's chrome is one quiet tone with soft separators; data is on
            // white.
            let mut visuals = egui::Visuals::light();
            let chrome = Color32::from_rgb(244, 245, 247);
            let hairline = Color32::from_rgb(225, 228, 232);
            visuals.panel_fill = chrome;
            visuals.window_fill = Color32::from_rgb(250, 250, 251);
            visuals.faint_bg_color = Color32::from_rgb(236, 238, 241);
            visuals.widgets.noninteractive.bg_stroke.color = hairline;
            // Controls are flat pills a shade darker than the chrome, darker again under the
            // pointer.
            let ink = Color32::from_rgb(40, 45, 54);
            visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(52, 58, 68);
            visuals.widgets.inactive.bg_fill = Color32::from_rgb(230, 233, 237);
            visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(230, 233, 237);
            // A faint edge, so an empty checkbox and a text field can be told from the ground
            // they sit on.
            visuals.widgets.inactive.bg_stroke =
                egui::Stroke::new(1.0, Color32::from_rgb(203, 209, 217));
            visuals.widgets.inactive.fg_stroke.color = ink;
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(218, 223, 230);
            visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(218, 223, 230);
            visuals.widgets.hovered.bg_stroke = egui::Stroke::NONE;
            visuals.widgets.hovered.fg_stroke.color = Color32::from_rgb(20, 24, 31);
            visuals.widgets.hovered.expansion = 0.0;
            visuals.widgets.active.bg_fill = Color32::from_rgb(205, 212, 222);
            visuals.widgets.active.weak_bg_fill = Color32::from_rgb(205, 212, 222);
            visuals.widgets.active.bg_stroke = egui::Stroke::NONE;
            visuals.widgets.active.expansion = 0.0;
            visuals.widgets.open.bg_fill = Color32::from_rgb(218, 223, 230);
            visuals.widgets.open.weak_bg_fill = Color32::from_rgb(218, 223, 230);
            visuals.widgets.open.bg_stroke = egui::Stroke::NONE;
            visuals.selection.bg_fill = Color32::from_rgb(140, 170, 235);
            visuals.selection.stroke.color = Color32::from_rgb(20, 40, 90);
            visuals.window_stroke.color = Color32::from_rgb(208, 212, 218);
            soften_controls(&mut visuals);
            return visuals;
        }
        let mut visuals = egui::Visuals::dark();
        soften_controls(&mut visuals);
        visuals.panel_fill = self.chrome_fill();
        visuals.window_fill = self.chrome_fill();
        visuals.extreme_bg_color = self.canvas();
        visuals.faint_bg_color = self.chrome_fill_strong();
        visuals.hyperlink_color = self.accent();
        visuals.widgets.noninteractive.fg_stroke.color = self.text();
        visuals.selection.bg_fill = self.accent().gamma_multiply(0.55);
        visuals
    }

    pub(crate) const fn egui_theme(&self) -> egui::Theme {
        if self.is_dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lightness(color: Color32) -> f32 {
        let [red, green, blue, _] = color.to_srgba_unmultiplied();
        let channels = [red, green, blue].map(|channel| f32::from(channel) / 255.0);
        let maximum = channels.iter().copied().fold(0.0, f32::max);
        let minimum = channels.iter().copied().fold(1.0, f32::min);
        (maximum + minimum) * 0.5
    }

    #[test]
    fn light_themes_leave_every_colour_exactly_as_authored() {
        for color in [
            Color32::WHITE,
            Color32::BLACK,
            Color32::from_gray(250),
            Color32::from_rgb(45, 92, 175),
            Color32::from_rgba_unmultiplied(75, 91, 112, 42),
        ] {
            assert_eq!(adapt_for(false, color), color);
            for id in [ThemeId::Light, ThemeId::LightColorBlind] {
                assert_eq!(DesktopTheme::new(id).adapt(color), color);
            }
        }
        assert_eq!(DesktopTheme::new(ThemeId::Light).canvas(), Color32::WHITE);
        assert_eq!(
            DesktopTheme::new(ThemeId::Light).canvas_clear(),
            wgpu::Color::WHITE
        );
    }

    #[test]
    fn dark_adaptation_mirrors_lightness_and_keeps_hue_and_alpha() {
        let theme = DesktopTheme::new(ThemeId::Dark);
        // White chrome lands on the canvas colour; dark text becomes light text.
        let white = theme.adapt(Color32::WHITE);
        assert!((lightness(white) - lightness(theme.canvas())).abs() < 0.02);
        assert!(lightness(theme.adapt(Color32::from_gray(45))) > 0.75);
        assert!(lightness(theme.adapt(Color32::BLACK)) > 0.9);
        // Lightness order is reversed, so separations in the light chrome survive.
        let greys = [250, 236, 190, 125, 55, 30].map(|grey| theme.adapt(Color32::from_gray(grey)));
        for pair in greys.windows(2) {
            assert!(lightness(pair[0]) < lightness(pair[1]));
        }
        // The accent blue stays blue and readable on the dark canvas.
        let [red, green, blue, alpha] = theme
            .adapt(Color32::from_rgba_unmultiplied(45, 92, 175, 200))
            .to_srgba_unmultiplied();
        assert!(blue > green && green > red);
        assert_eq!(alpha, 200);
        assert!(lightness(Color32::from_rgb(red, green, blue)) > 0.45);
        // A pale tinted fill becomes a dark fill of the same tint.
        let [red, green, blue, _] = theme
            .adapt(Color32::from_rgb(234, 241, 248))
            .to_srgba_unmultiplied();
        assert!(blue >= green && green >= red && blue < 80);
    }

    #[test]
    fn every_theme_has_readable_chrome_and_matching_egui_visuals() {
        for theme in INTERFACE_THEMES {
            let desktop = DesktopTheme::new(theme_id(theme));
            assert_eq!(desktop.visuals().dark_mode, desktop.is_dark());
            assert_eq!(desktop.egui_theme() == egui::Theme::Dark, desktop.is_dark());
            let contrast = (lightness(desktop.text()) - lightness(desktop.canvas())).abs();
            assert!(contrast > 0.6, "{theme:?} text contrast {contrast}");
            assert_ne!(desktop.chrome_fill(), desktop.canvas());
            assert_eq!(
                *desktop.palette(),
                AlignmentPalette::for_theme(theme_id(theme))
            );
            assert!(!theme_label(theme).is_empty());
        }
        assert_eq!(theme_id(InterfaceTheme::default()), ThemeId::Light);
        assert_eq!(
            decode(encode(ThemeId::DarkColorBlind)),
            ThemeId::DarkColorBlind
        );
    }

    /// DOC-6: the dark-mode branches in the inspectors key off `ui.visuals().dark_mode`, which
    /// was always false while the desktop forced `Visuals::light()`. The theme setting now
    /// decides it, with or without the high-contrast adjustments.
    #[test]
    fn dark_themes_turn_on_egui_dark_mode_and_light_themes_keep_a_quiet_chrome() {
        for theme in INTERFACE_THEMES {
            let desktop = DesktopTheme::new(theme_id(theme));
            for high_contrast in [false, true] {
                let visuals = crate::themed_visuals(&desktop, high_contrast);
                assert_eq!(visuals.dark_mode, desktop.is_dark(), "{theme:?}");
                if high_contrast {
                    let ink = visuals.override_text_color.unwrap();
                    let contrast = (lightness(ink) - lightness(visuals.extreme_bg_color)).abs();
                    assert!(contrast > 0.8, "{theme:?} high contrast {contrast}");
                }
            }
            if !desktop.is_dark() {
                // The light chrome is one quiet tone, and data stays on white.
                let light = crate::themed_visuals(&desktop, false);
                assert_eq!(light.panel_fill, Color32::from_rgb(244, 245, 247));
                assert_eq!(light.extreme_bg_color, Color32::WHITE);
                assert_eq!(light.override_text_color, None);
                let high = crate::themed_visuals(&desktop, true);
                assert_eq!(high.override_text_color, Some(Color32::BLACK));
                assert_eq!(high.extreme_bg_color, Color32::WHITE);
            }
        }
    }

    #[test]
    fn dark_exports_get_the_canvas_underneath_and_light_exports_are_untouched() {
        use rgv_layout::{DisplayList, RectPrimitive, RectShape, Rgba, TextPrimitive};
        let rectangle = |x: f32, color: Rgba| RectPrimitive {
            x,
            y: 1.0,
            width: 2.0,
            height: 3.0,
            color,
            object_id: 0,
            shape: RectShape::Rectangle,
        };
        let mut generic = DisplayList::default();
        generic
            .rectangles
            .push(rectangle(1.0, Rgba::new(0.2, 0.4, 0.6, 1.0)));
        generic.texts.push(TextPrimitive {
            x: 4.0,
            y: 5.0,
            text: "chr1".into(),
            color: Rgba::new(0.1, 0.1, 0.1, 1.0),
            font_size: 10.0,
            proportional: false,
        });
        let alignment = [rectangle(7.0, Rgba::new(0.9, 0.1, 0.1, 1.0))];

        let light = crate::automation::export::themed_export_display_list(
            generic.clone(),
            &alignment,
            40,
            30,
            &DesktopTheme::new(ThemeId::Light),
        );
        assert_eq!(light.rectangles, [generic.rectangles[0], alignment[0]]);
        assert_eq!(light.texts, generic.texts);

        let theme = DesktopTheme::new(ThemeId::Dark);
        let dark = crate::automation::export::themed_export_display_list(
            generic.clone(),
            &alignment,
            40,
            30,
            &theme,
        );
        assert_eq!(dark.rectangles.len(), 3);
        let canvas = dark.rectangles[0];
        assert_eq!(
            (canvas.x, canvas.y, canvas.width, canvas.height),
            (0.0, 0.0, 40.0, 30.0)
        );
        assert_eq!(
            crate::ui::alignment_settings::rgba_to_color32(canvas.color),
            theme.canvas()
        );
        assert_eq!(dark.rectangles[1..], [generic.rectangles[0], alignment[0]]);
        // Dark text authored for a white canvas is exported light.
        assert!(dark.texts[0].color.red > 0.8);
    }
}
