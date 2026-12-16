//! Font installation and light/dark egui theme configuration.

use std::sync::Arc;

use eframe::egui;
use egui::epaint::Shadow;
use egui::{Color32, FontFamily, Stroke, Vec2};

use super::{ACCENT, ACCENT_LIGHT, icon_family, ink, text_color, white};

/// Installs the Japanese UI font, the symbol font and the icon font.
pub fn setup_fonts(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let fonts_dir = std::path::Path::new(&windir).join("Fonts");
    let read = |name: &str| std::fs::read(fonts_dir.join(name)).ok();
    let mut fonts = egui::FontDefinitions::default();
    // The Japanese fonts have a tall ascent: without a nudge their text sits above the
    // middle of buttons and fields (measured: ~0.24 em for Yu Gothic).
    // Fall back to Segoe UI on non-Japanese Windows installations where CJK fonts are absent.
    for (file, nudge) in [
        ("YuGothM.ttc", 0.24),
        ("meiryo.ttc", 0.0),
        ("msgothic.ttc", 0.0),
        ("segoeui.ttf", 0.0),
    ] {
        if let Some(bytes) = read(file) {
            let mut data = egui::FontData::from_owned(bytes);
            data.tweak.y_offset_factor = nudge;
            fonts.font_data.insert("jp".into(), Arc::new(data));
            if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
                f.insert(0, "jp".into());
            }
            if let Some(f) = fonts.families.get_mut(&FontFamily::Monospace) {
                f.push("jp".into());
            }
            break;
        }
    }
    if let Some(bytes) = read("seguisym.ttf") {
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
        if let Some(bytes) = read(c) {
            let mut data = egui::FontData::from_owned(bytes);
            // Centers the glyphs on the middle of the text next to them.
            data.tweak.y_offset_factor = -0.05;
            fonts.font_data.insert("icons".into(), Arc::new(data));
            fonts.families.insert(icon_family(), vec!["icons".into()]);
            break;
        }
    }
    ctx.set_fonts(fonts);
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
