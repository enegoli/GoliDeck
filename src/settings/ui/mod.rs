//! Building blocks of the settings window, in a glass look: translucent surfaces with a
//! bright rim and a sheen over a softly colored background, pill-shaped controls,
//! switches, segmented controls, labelled rows, color fields and the icon font.

mod glass;
mod theme;
mod widgets;

use eframe::egui;
use egui::{Color32, FontFamily, RichText, Ui, Vec2};

pub use self::glass::{dialog_frame, paint_background, surface};
pub use self::theme::{apply_theme, setup_fonts, warn_text_color};
pub use self::widgets::{
    card, centered, color_field, columns, combo, divider, fit, optional_color, primary_button, row,
    SIDE_BY_SIDE, segments, set_highlight, slider_row, stage, tab, tab_width, toggle, toggle_row,
};

/// Accent color of the window (selection, switches).
pub const ACCENT: Color32 = Color32::from_rgb(40, 120, 245);
/// Lighter end of the accent gradient.
pub(super) const ACCENT_LIGHT: Color32 = Color32::from_rgb(96, 164, 255);
/// Width of the label column of a row.
pub const LABEL_W: f32 = 192.0;

/// Segoe MDL2 Assets / Segoe Fluent Icons code points used in the window.
pub mod glyph {
    pub const PHOTO: char = '\u{E8B9}';
    pub const SETTINGS: char = '\u{E713}';
    pub const SEARCH: char = '\u{E721}';
    pub const DELETE: char = '\u{E74D}';
    pub const UP: char = '\u{E70E}';
    pub const DOWN: char = '\u{E70D}';
    pub const LEFT: char = '\u{E76B}';
    pub const RIGHT: char = '\u{E76C}';
    pub const REFRESH: char = '\u{E72C}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const STAR: char = '\u{E734}';
    pub const STAR_FILL: char = '\u{E735}';
    pub const RESET: char = '\u{E777}';
    pub const APPS: char = '\u{E71D}';
    pub const COPY: char = '\u{E8C8}';
    pub const DOCUMENT: char = '\u{E8A5}';
    /// A screen with a bar along its bottom edge ("DockBottom").
    pub const DOCK: char = '\u{E90E}';
    /// Sheets on top of each other ("MapLayers").
    pub const LAYERS: char = '\u{E81E}';
    /// Tiles of different sizes ("TaskViewSettings").
    pub const TILES: char = '\u{F246}';
    pub const ADD: char = '\u{E710}';
    pub const EDIT: char = '\u{E70F}';
    pub const UNDO: char = '\u{E7A7}';
    pub const REDO: char = '\u{E7A6}';
    pub const VIEW: char = '\u{E890}';
}

pub(super) fn icon_family() -> FontFamily {
    FontFamily::Name("icons".into())
}

/// Whether the icon font could be loaded (see `setup_fonts`).
pub fn has_icons(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| f.families().contains(&icon_family()))
}

/// A glyph of the icon font as text.
pub fn icon(c: char) -> RichText {
    RichText::new(c.to_string()).family(icon_family())
}

/// Button with an icon in front of its text (just the text if the icon font is missing).
pub fn icon_button(ui: &mut Ui, c: char, text: &str) -> egui::Response {
    if !has_icons(ui.ctx()) {
        return ui.button(text);
    }
    if text.is_empty() {
        ui.add(egui::Button::new(icon(c)).min_size(Vec2::splat(ui.spacing().interact_size.y)))
    } else {
        ui.add(egui::Button::new((icon(c), text)))
    }
}

/// Button with only an icon. `name` is its tooltip and what a screen reader says.
pub fn glyph_button(ui: &mut Ui, c: char, name: &str) -> egui::Response {
    if !has_icons(ui.ctx()) {
        return ui.button(name);
    }
    let size = Vec2::splat(ui.spacing().interact_size.y);
    let button = ui.add(egui::Button::new(icon(c)).min_size(size));
    let enabled = button.enabled();
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    button.on_hover_text(name)
}

/// Small text under a setting that explains it.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().weak());
}

/// How the surfaces are painted this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub dark: bool,
    /// The desktop shows (blurred) through the window: the background is painted
    /// partly transparent.
    pub translucent: bool,
}

fn look_id() -> egui::Id {
    egui::Id::unique("golideck-look")
}

pub fn set_look(ctx: &egui::Context, look: Look) {
    ctx.data_mut(|d| d.insert_temp(look_id(), look));
}

pub fn look(ctx: &egui::Context) -> Look {
    ctx.data(|d| d.get_temp(look_id())).unwrap_or(Look {
        dark: ctx.theme() == egui::Theme::Dark,
        translucent: false,
    })
}

pub(super) fn rgba(c: [u8; 3], a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

pub(super) fn rgba4(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

pub(super) fn mix4(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let l =
        |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2]), l(a[3], b[3])]
}

pub(super) fn bilerp4(
    tl: [u8; 4],
    tr: [u8; 4],
    bl: [u8; 4],
    br: [u8; 4],
    u: f32,
    v: f32,
) -> [u8; 4] {
    mix4(mix4(tl, tr, u), mix4(bl, br, u), v)
}

pub(super) fn mix3(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let l =
        |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2])]
}

pub(super) fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}

/// Lines and tracks in the light theme: a dark blue-gray.
pub(super) fn ink(a: u8) -> Color32 {
    rgba([20, 30, 60], a)
}

pub(super) fn text_color(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(236, 239, 245)
    } else {
        Color32::from_rgb(24, 28, 38)
    }
}
