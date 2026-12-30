//! Font installation and light/dark egui theme configuration.

use std::sync::{Arc, OnceLock};

use eframe::egui;
use egui::epaint::Shadow;
use egui::epaint::text::{FallbackRequest, FontData, FontInsert};
use egui::{Color32, FontFamily, Stroke, Vec2};

use super::{ACCENT, ACCENT_LIGHT, icon_family, ink, text_color, white};
use crate::i18n::Lang;

/// A font file of Windows and the face in it.
type FontFile = (&'static str, u32);

const YAHEI: FontFile = ("msyh.ttc", 1);
const MALGUN: FontFile = ("malgun.ttf", 0);
const SEGOE: FontFile = ("segoeui.ttf", 0);

/// The fonts for the interface in a language: the first one that is there is used. The
/// number moves the text down, as a part of its size, to the middle of buttons and fields.
fn interface_fonts(lang: Lang) -> &'static [(FontFile, f32)] {
    match lang {
        // Yu Gothic has a tall line gap (measured: ~0.24 em).
        Lang::En | Lang::Ja => &[
            (("YuGothM.ttc", 0), 0.24),
            (("meiryo.ttc", 0), 0.0),
            (("msgothic.ttc", 0), 0.0),
            (SEGOE, 0.0),
        ],
        Lang::ZhCn => &[(YAHEI, 0.0), (("simsun.ttc", 0), 0.0), (SEGOE, 0.0)],
        Lang::Ko => &[(MALGUN, -0.06), (("gulim.ttc", 0), 0.0), (SEGOE, 0.0)],
        Lang::Tr => &[(SEGOE, -0.06)],
    }
}

fn read_font(file: &str) -> Option<Vec<u8>> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    std::fs::read(std::path::Path::new(&windir).join("Fonts").join(file)).ok()
}

fn load_font((file, face): FontFile, nudge: f32) -> Option<FontData> {
    let mut data = FontData::from_owned(read_font(file)?);
    data.index = face;
    data.tweak.y_offset_factor = nudge;
    Some(data)
}

/// Finds characters that the font of the interface does not have, such as the names of
/// other languages, files and apps. Their fonts are large: each is read when it is needed.
fn other_scripts(nudge: f32) -> impl Fn(&FallbackRequest<'_>) -> Option<FontInsert> + Send + Sync {
    let loaded = [YAHEI, MALGUN].map(|font| (font, OnceLock::new()));
    move |request| {
        let hangul = match request.cluster.chars().next()? as u32 {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => true,
            0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => false,
            _ => return None,
        };
        let (font, data) = &loaded[usize::from(hangul)];
        // On the line of the text around them.
        let data = data.get_or_init(|| load_font(*font, nudge)).clone()?;
        Some(FontInsert::new(font.0, data, Vec::new()))
    }
}

/// Installs the font for the language of the interface, the symbol font and the icon font.
pub fn setup_fonts(ctx: &egui::Context, lang: Lang) {
    let mut fonts = egui::FontDefinitions::default();
    let mut nudge = 0.0;
    for &(font, down) in interface_fonts(lang) {
        if let Some(data) = load_font(font, down) {
            nudge = down;
            fonts.font_data.insert("interface".into(), Arc::new(data));
            if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
                f.insert(0, "interface".into());
            }
            if let Some(f) = fonts.families.get_mut(&FontFamily::Monospace) {
                f.push("interface".into());
            }
            break;
        }
    }
    if let Some(bytes) = read_font("seguisym.ttf") {
        fonts
            .font_data
            .insert("symbols".into(), Arc::new(egui::FontData::from_owned(bytes)));
        for fam in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(f) = fonts.families.get_mut(&fam) {
                f.push("symbols".into());
            }
        }
    }
    // Windows 11: Segoe Fluent Icons; Windows 10: Segoe MDL2 Assets (same code points).
    for c in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Some(bytes) = read_font(c) {
            let mut data = egui::FontData::from_owned(bytes);
            // Centers the glyphs on the middle of the text next to them.
            data.tweak.y_offset_factor = -0.05;
            fonts.font_data.insert("icons".into(), Arc::new(data));
            fonts.families.insert(icon_family(), vec!["icons".into()]);
            break;
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_font_providers(vec![Arc::new(other_scripts(nudge))]);
}

/// Secondary / hint text color with WCAG AA (>= 4.5:1) contrast on frosted cards.
pub(super) fn weak_text_color(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(176, 184, 200)
    } else {
        Color32::from_rgb(76, 84, 100)
    }
}

/// Warning / status accent color tuned for both light and dark glass bars.
pub fn warn_text_color(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(245, 190, 78)
    } else {
        Color32::from_rgb(138, 72, 0)
    }
}

/// Light or dark glass look: translucent controls with bright edges, pill-shaped
/// buttons, the accent color for choices.
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |s| {
        let v = &mut s.visuals;
        let text = text_color(dark);
        v.selection.bg_fill = ACCENT.gamma_multiply(if dark { 0.8 } else { 0.9 });
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = if dark { ACCENT_LIGHT } else { ACCENT };
        v.panel_fill = Color32::TRANSPARENT;
        v.weak_text_color = Some(weak_text_color(dark));
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        if dark {
            v.window_fill = Color32::from_rgba_unmultiplied(34, 37, 47, 248);
            v.window_stroke = Stroke::new(1.0, white(36));
            v.extreme_bg_color = Color32::from_rgba_unmultiplied(0, 0, 0, 70);
            v.text_edit_bg_color = Some(Color32::from_rgba_unmultiplied(0, 0, 0, 70));
            v.faint_bg_color = white(8);
        } else {
            v.window_fill = Color32::from_rgba_unmultiplied(250, 251, 254, 250);
            v.window_stroke = Stroke::new(1.0, white(255));
            v.extreme_bg_color = Color32::from_rgba_unmultiplied(236, 240, 248, 220);
            v.text_edit_bg_color = Some(Color32::from_rgba_unmultiplied(236, 240, 248, 220));
            v.faint_bg_color = ink(8);
        }
        v.window_corner_radius = egui::CornerRadius::same(18);
        v.menu_corner_radius = egui::CornerRadius::same(12);
        v.window_shadow = Shadow {
            offset: [0, 14],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 120 } else { 45 }),
        };
        v.popup_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 100 } else { 35 }),
        };

        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, if dark { white(22) } else { ink(22) });
        w.noninteractive.fg_stroke.color = text;
        w.noninteractive.corner_radius = egui::CornerRadius::same(10);
        let (fill, hover, press) = if dark {
            (white(20), white(34), white(46))
        } else {
            (white(190), white(240), ink(18))
        };
        let (edge, edge_hover) = if dark {
            (white(30), white(60))
        } else {
            (ink(26), ACCENT.gamma_multiply(0.45))
        };
        w.inactive.weak_bg_fill = fill;
        w.inactive.bg_fill = if dark { white(30) } else { ink(30) };
        w.inactive.bg_stroke = Stroke::new(1.0, edge);
        w.inactive.fg_stroke.color = text;
        w.hovered.weak_bg_fill = hover;
        w.hovered.bg_fill = if dark { white(44) } else { ink(44) };
        w.hovered.bg_stroke = Stroke::new(1.0, edge_hover);
        w.hovered.fg_stroke.color = text;
        w.active.weak_bg_fill = press;
        w.active.bg_fill = ACCENT;
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
        w.active.fg_stroke.color = text;
        w.open.weak_bg_fill = hover;
        w.open.bg_stroke = Stroke::new(1.0, edge_hover);
        w.open.fg_stroke.color = text;
        for x in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            x.corner_radius = egui::CornerRadius::same(14);
            x.expansion = 0.0;
        }
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 5.0);
        s.spacing.slider_width = 220.0;
        s.spacing.interact_size.y = 28.0;
        if let Some(f) = s.text_styles.get_mut(&egui::TextStyle::Small) {
            f.size = 11.5;
        }
    });
}
