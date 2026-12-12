//! Live previews for the settings window: dock background, label look, and every
//! animation (hover zoom, click/launch, show/hide, stack/group, add/remove, reorder,
//! and scroll).

use std::f32::consts::PI;

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};

use crate::config::{
    BlurMode, ClickEffect, Config, DockBackground, ShowEffect, StackEffect, StyleConfig, ZoomEffect, parse_color, try_parse_color,
};
use crate::dock::glass;
use crate::dock::layout::{ZoomParams, map_rest};
use crate::i18n::tr;

/// A colorful wallpaper-like backdrop texture, cached per dark/light mode.
pub fn backdrop_texture(ctx: &egui::Context, dark: bool) -> TextureHandle {
    let id = egui::Id::unique(("golideck-preview-backdrop", dark));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let corners: [[f32; 3]; 4] = if dark {
        [[34.0, 52.0, 112.0], [22.0, 96.0, 114.0], [96.0, 42.0, 96.0], [134.0, 78.0, 44.0]]
    } else {
        [[112.0, 154.0, 236.0], [96.0, 200.0, 194.0], [232.0, 144.0, 188.0], [246.0, 196.0, 114.0]]
    };
    let (w, h) = (96usize, 32usize);
    let pixels = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / (w - 1) as f32, (i / w) as f32 / (h - 1) as f32);
            let c = |k: usize| {
                let v = corners[0][k] * (1.0 - x) * (1.0 - y)
                    + corners[1][k] * x * (1.0 - y)
                    + corners[2][k] * (1.0 - x) * y
                    + corners[3][k] * x * y;
                v.round().clamp(0.0, 255.0) as u8
            };
            Color32::from_rgb(c(0), c(1), c(2))
        })
        .collect();
    let t = ctx.load_texture("style-preview-backdrop", egui::ColorImage::new([w, h], pixels), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Distinct colors for fallback / schematic icons so movement is easy to follow.
const TILE_COLORS: [[u8; 3]; 6] = [
    [66, 152, 255],
    [72, 200, 138],
    [250, 156, 62],
    [176, 112, 252],
    [244, 96, 126],
    [54, 196, 214],
];

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_out(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

fn rgba(rgb: [u8; 3], a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Allocates a preview canvas painted with the wallpaper backdrop and a subtle frame.
fn preview_canvas(ui: &mut Ui, size: Vec2, dark: bool, interactive: bool) -> (Rect, egui::Response) {
    let sense = if interactive { Sense::click_and_drag() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let tex = backdrop_texture(ui.ctx(), dark);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().add(egui::epaint::RectShape::filled(rect, 12.0, Color32::WHITE).with_texture(tex.id(), uv));
        let rim = if dark { Color32::from_white_alpha(36) } else { Color32::from_white_alpha(150) };
        ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.0, rim), StrokeKind::Inside);
    }
    (rect, resp)
}

/// Draws a small badge pill in the top-right corner of a preview box.
fn corner_badge(painter: &egui::Painter, rect: Rect, text: &str) {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(10.5), Color32::from_white_alpha(230));
    let pad = vec2(7.0, 2.5);
    let sz = galley.size() + pad * 2.0;
    let b = Rect::from_min_size(pos2(rect.right() - sz.x - 6.0, rect.top() + 6.0), sz);
    painter.rect_filled(b, b.height() * 0.5, Color32::from_black_alpha(110));
    painter.galley(b.min + pad, galley, Color32::from_white_alpha(235));
}

/// Draws a compact translucent dock bar inside a preview.
fn draw_mini_dock_bar(painter: &egui::Painter, rect: Rect, dark: bool, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let r = (rect.height() * 0.34).min(12.0);
    let fill = if dark { rgba([24, 30, 44], 0.62 * alpha) } else { rgba([245, 249, 255], 0.68 * alpha) };
    let rim = if dark { rgba([220, 238, 255], 0.28 * alpha) } else { rgba([255, 255, 255], 0.85 * alpha) };
    painter.rect_filled(rect, r, fill);
    painter.rect_stroke(rect, r, Stroke::new(1.0, rim), StrokeKind::Inside);
}

/// Draws either a real item texture or a crisp color tile icon.
fn draw_icon(painter: &egui::Painter, rect: Rect, tex: Option<&TextureHandle>, idx: usize, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    if let Some(t) = tex {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (a * 255.0).round() as u8);
        painter.image(t.id(), rect, uv, tint);
        return;
    }
    draw_tile(painter, rect, TILE_COLORS[idx % TILE_COLORS.len()], a, None);
}

/// Draws a stylized rounded-square tile icon with a subtle gloss and optional glyph.
fn draw_tile(painter: &egui::Painter, rect: Rect, rgb: [u8; 3], alpha: f32, glyph_ch: Option<&str>) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let r = (rect.width() * 0.24).clamp(2.0, 10.0);
    // Soft drop shadow
    let sh = rect.translate(vec2(0.0, 1.5));
    painter.rect_filled(sh, r, Color32::from_black_alpha((55.0 * a) as u8));
    // Body
    painter.rect_filled(rect, r, rgba(rgb, a));
    // Top highlight strip
    let hi = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + rect.height() * 0.45));
    painter.rect_filled(hi, r, rgba([255, 255, 255], 0.22 * a));
    // Rim
    painter.rect_stroke(rect, r, Stroke::new(1.0, rgba([255, 255, 255], 0.45 * a)), StrokeKind::Inside);
    if let Some(s) = glyph_ch {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            s,
            FontId::proportional((rect.height() * 0.56).max(8.0)),
            rgba([255, 255, 255], 0.95 * a),
        );
    } else {
        // Simple inner dot motif
        let dot_r = (rect.width() * 0.16).max(2.0);
        painter.circle_filled(rect.center(), dot_r, rgba([255, 255, 255], 0.78 * a));
    }
}

/// Draws a soft radial glow approximation using concentric translucent circles.
fn draw_soft_glow(painter: &egui::Painter, center: Pos2, radius: f32, rgb: [u8; 3], strength: f32) {
    let s = strength.clamp(0.0, 1.5);
    if s <= 0.01 || radius <= 1.0 {
        return;
    }
    for (rf, af) in [(1.0, 0.10), (0.72, 0.18), (0.48, 0.28), (0.28, 0.36)] {
        painter.circle_filled(center, radius * rf, rgba(rgb, af * s));
    }
}

/// Resets an animation phase when a configuration signature changes or the user clicks replay.
fn phase_elapsed(ctx: &egui::Context, id: egui::Id, sig: u64, reset: bool) -> f64 {
    let now = ctx.input(|i| i.time);
    let stored = ctx.data(|d| d.get_temp::<(u64, f64)>(id));
    let start = match stored {
        Some((s, t0)) if s == sig && !reset => t0,
        _ => {
            ctx.data_mut(|d| d.insert_temp(id, (sig, now)));
            now
        }
    };
    (now - start).max(0.0)
}

// -----------------------------------------------------------------------------
// Appearance page previews: dock background & label
// -----------------------------------------------------------------------------

/// Preview of the dock background mode (Glass / None / Skin) over a colorful backdrop.
pub fn dock_bg_preview(ui: &mut Ui, cfg: &Config, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, _) = preview_canvas(ui, vec2(w, 86.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let mode = cfg.style.background_mode();
    let bg_op = cfg.style.skin_opacity as f32 / 100.0;
    let dock_dark = glass::is_dark(cfg.glass.theme);

    let count = 5usize;
    let icon_sz = 34.0;
    let gap = 10.0;
    let sep_w = 12.0;
    let total_icons_w = count as f32 * icon_sz + (count - 1) as f32 * gap + sep_w;
    let bar_w = (total_icons_w + 28.0).min(rect.width() - 28.0);
    let bar_h = 46.0;
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - bar_h * 0.5 - 12.0), vec2(bar_w, bar_h));

    match mode {
        DockBackground::None => {
            corner_badge(&painter, rect, tr("No background", "背景なし"));
        }
        DockBackground::Glass => {
            let g = &cfg.glass;
            let r = (g.corner_radius as f32 * 0.72).clamp(0.0, bar_h * 0.5);
            let tint_rgb = try_parse_color(&g.tint_color).unwrap_or(if dock_dark { [28, 34, 48] } else { [242, 247, 255] });
            let tint_a = (g.tint_opacity as f32 / 100.0) * bg_op;
            // Shadow
            if !cfg.effects.lightweight && g.shadow > 0 {
                let sa = (g.shadow as f32 / 100.0) * 0.45 * bg_op;
                painter.rect_filled(bar.translate(vec2(0.0, 4.0)).expand(2.0), r + 2.0, Color32::from_black_alpha((sa * 255.0) as u8));
            }
            // Frosted veil approximation when blur is enabled
            if !cfg.effects.lightweight && g.blur != BlurMode::None {
                let veil = if dock_dark { [22, 28, 42] } else { [240, 246, 255] };
                let va = if g.blur == BlurMode::Acrylic { 0.30 } else { 0.16 } * bg_op;
                painter.rect_filled(bar, r, rgba(veil, va));
            }
            // Glass tint
            painter.rect_filled(bar, r, rgba(tint_rgb, tint_a));
            // Upper highlight gloss
            if g.highlight > 0 {
                let hi_h = bar.height() * 0.48;
                let hi = Rect::from_min_max(bar.min, pos2(bar.right(), bar.top() + hi_h));
                let ha = (g.highlight as f32 / 100.0) * if dock_dark { 0.16 } else { 0.36 } * bg_op;
                painter.rect_filled(hi, r, rgba([255, 255, 255], ha));
            }
            // Rim border
            if g.border_opacity > 0 {
                let ba = (g.border_opacity as f32 / 100.0) * if dock_dark { 0.45 } else { 0.85 } * bg_op;
                painter.rect_stroke(bar, r, Stroke::new(1.2, rgba([255, 255, 255], ba)), StrokeKind::Inside);
            }
            corner_badge(
                &painter,
                rect,
                if dock_dark {
                    tr("Glass (Dark)", "ガラス（ダーク）")
                } else {
                    tr("Glass (Light)", "ガラス（ライト）")
                },
            );
        }
        DockBackground::Skin => {
            let r = 10.0;
            painter.rect_filled(bar, r, rgba([28, 32, 42], 0.78 * bg_op));
            painter.rect_stroke(bar, r, Stroke::new(1.0, rgba([255, 255, 255], 0.32 * bg_op)), StrokeKind::Inside);
            let label = if cfg.style.skin.trim().is_empty() {
                tr("No skin selected", "スキン未選択").to_string()
            } else {
                format!("{}: {}", tr("Skin", "スキン"), cfg.style.skin)
            };
            corner_badge(&painter, rect, &label);
        }
    }

    // Icons + a separator between slot 2 and 3.
    let mut x = bar.center().x - total_icons_w * 0.5;
    let cy = bar.center().y - 1.0;
    let sep_rgb = if mode != DockBackground::Skin && !dock_dark { [0, 0, 0] } else { [255, 255, 255] };
    let sep_a = if mode == DockBackground::None { 0.45 } else { 0.35 * bg_op };
    for i in 0..count {
        if i == 3 {
            let sx = x + sep_w * 0.5 - gap * 0.5;
            painter.vline(sx, (cy - 13.0)..=(cy + 13.0), Stroke::new(1.2, rgba(sep_rgb, sep_a)));
            x += sep_w;
        }
        let ir = Rect::from_center_size(pos2(x + icon_sz * 0.5, cy), vec2(icon_sz, icon_sz));
        // Glow on the center icon if enabled
        if i == 2 && cfg.effects.glow_on() {
            let gc = try_parse_color(&cfg.effects.glow_color).unwrap_or([159, 208, 255]);
            draw_soft_glow(&painter, ir.center(), icon_sz * 0.9, gc, cfg.effects.glow_strength as f32 / 100.0);
        }
        // Subtle reflection hint below icons if enabled
        if cfg.effects.reflection_on() {
            let ref_h = (icon_sz * (cfg.effects.reflection_size as f32 / 100.0) * 0.32).min(12.0);
            let rr = Rect::from_min_size(pos2(ir.left() + 3.0, ir.bottom() + 2.0), vec2(icon_sz - 6.0, ref_h));
            let ra = (cfg.effects.reflection_opacity as f32 / 100.0) * 0.42;
            painter.rect_filled(rr, 3.0, rgba(TILE_COLORS[i % TILE_COLORS.len()], ra));
        }
        let tex = icons.get(i).and_then(|o| o.as_ref());
        draw_icon(&painter, ir, tex, i, 1.0);
        x += icon_sz + gap;
    }
}

/// Live preview of the dock item label style (font size, color, outline, shadow).
pub fn label_preview(ui: &mut Ui, style: &StyleConfig, dark: bool) {
    let w = ui.available_width();
    let (rect, _) = preview_canvas(ui, vec2(w, 54.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let sample = tr("Documents  —  GoliDeck", "ドキュメント  —  GoliDeck");
    let size = style.font_size.clamp(10.0, 28.0);
    let font = FontId::proportional(size);
    let center = rect.center();

    if style.shadow_opacity > 0 {
        let sc = rgba(parse_color(&style.shadow_color), style.shadow_opacity as f32 / 100.0);
        painter.text(center + vec2(1.5, 2.5), Align2::CENTER_CENTER, sample, font.clone(), sc);
    }
    if style.outline_opacity > 0 {
        let oc = rgba(parse_color(&style.outline_color), style.outline_opacity as f32 / 100.0);
        for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
            painter.text(center + vec2(dx, dy), Align2::CENTER_CENTER, sample, font.clone(), oc);
        }
    }
    let fc = rgba(parse_color(&style.font_color), 1.0);
    painter.text(center, Align2::CENTER_CENTER, sample, font, fc);
    corner_badge(&painter, rect, tr("Preview", "プレビュー"));
}

/// The user's icons drawn with the common look (the textures already carry it).
pub fn icons_preview(ui: &mut Ui, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, _) = preview_canvas(ui, vec2(w, 78.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let count = icons.len().clamp(1, 6);
    let sz = 44.0;
    let gap = 12.0;
    let total = count as f32 * sz + (count - 1) as f32 * gap;
    let bar = Rect::from_center_size(rect.center(), vec2(total + 28.0, sz + 16.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);
    let mut x = rect.center().x - total * 0.5;
    for i in 0..count {
        let ir = Rect::from_min_size(pos2(x, rect.center().y - sz * 0.5), vec2(sz, sz));
        draw_icon(&painter, ir, icons.get(i).and_then(|o| o.as_ref()), i, 1.0);
        x += sz + gap;
    }
    corner_badge(&painter, rect, tr("Preview", "プレビュー"));
}

// -----------------------------------------------------------------------------
// Animation previews (shown next to the setting they belong to)
// -----------------------------------------------------------------------------

/// Interactive & auto-sweeping hover zoom preview using the dock's real `map_rest` math.
pub fn zoom_preview(ui: &mut Ui, cfg: &Config, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 120.0), dark, true);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let count = 6usize;
    let base_sz = 26.0f32;
    let ratio = (cfg.icons.zoom_size as f32 / cfg.icons.size.max(1) as f32).clamp(1.0, 2.4);
    let zoom_sz = (base_sz * ratio).min(56.0);
    let spacing = (cfg.icons.spacing as f32 * 0.35).min(8.0);
    let slot_w = base_sz + spacing;
    let rest_len = slot_w * count as f32;
    let start_x = rect.center().x - rest_len * 0.5;
    let rest: Vec<(f32, f32)> = (0..count).map(|i| (start_x + i as f32 * slot_w, slot_w)).collect();
    let window = (start_x, start_x + rest_len);

    // Either follow the real pointer while hovering, or sweep an automatic demo pointer.
    let hovered_pos = resp.hover_pos().filter(|p| rect.contains(*p));
    let t = ui.ctx().input(|i| i.time) as f32;
    let dur = (cfg.icons.zoom_duration_ms as f32 / 1000.0).clamp(0.05, 1.0);

    let (mouse_x, amount, demo_cursor): (Option<f32>, f32, Option<Pos2>) = if let Some(p) = hovered_pos {
        let amt = ui.ctx().animate_bool_with_time(resp.id.with("hover"), true, dur);
        (Some(p.x), amt, None)
    } else {
        // Keep the hover animator decaying if pointer just left.
        let _ = ui.ctx().animate_bool_with_time(resp.id.with("hover"), false, dur);
        // 4.4s cycle: enter -> sweep left-to-right -> leave -> brief rest.
        let cycle = 4.4f32;
        let p = t % cycle;
        let enter_end = dur.min(0.6);
        let sweep_end = 3.2;
        let leave_end = (sweep_end + dur.min(0.6)).min(4.0);
        if p < enter_end {
            let a = ease_in_out(p / enter_end.max(0.01));
            let mx = start_x + slot_w * 0.5;
            (Some(mx), a, Some(pos2(mx, rect.bottom() - 26.0)))
        } else if p < sweep_end {
            let u = (p - enter_end) / (sweep_end - enter_end);
            let mx = egui::lerp((start_x + slot_w * 0.5)..=(start_x + rest_len - slot_w * 0.5), ease_in_out(u));
            (Some(mx), 1.0, Some(pos2(mx, rect.bottom() - 26.0)))
        } else if p < leave_end {
            let a = 1.0 - ease_in_out((p - sweep_end) / (leave_end - sweep_end).max(0.01));
            let mx = start_x + rest_len - slot_w * 0.5;
            (Some(mx), a, Some(pos2(mx, rect.bottom() - 26.0)))
        } else {
            (None, 0.0, None)
        }
    };

    let params = ZoomParams {
        size: base_sz,
        zoom_size: zoom_sz,
        zoom_width: cfg.icons.zoom_width,
        effect: cfg.icons.zoom_effect,
    };
    let (slots, (w0, w1)) = map_rest(&rest, window, &params, mouse_x, amount, 0.5);

    let base_y = rect.bottom() - 16.0;
    let bar = Rect::from_min_max(pos2(w0 - 10.0, base_y - base_sz - 6.0), pos2(w1 + 10.0, base_y + 6.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    let peak = (zoom_sz / base_sz - 1.0).max(0.0);
    let base_op = cfg.icons.opacity as f32 / 100.0;
    // Glow behind the icon under the cursor (the one zoomed the most), as in the dock.
    if cfg.effects.glow_on() && amount > 0.01
        && let Some(s) = slots.iter().max_by(|a, b| a.scale.total_cmp(&b.scale)) {
            let px = base_sz * s.scale;
            let gc = try_parse_color(&cfg.effects.glow_color).unwrap_or([159, 208, 255]);
            let strength = cfg.effects.glow_strength as f32 / 100.0 * amount;
            draw_soft_glow(&painter, pos2(s.center(), base_y - px * 0.5), px * 0.9, gc, strength);
        }
    for (i, s) in slots.iter().enumerate() {
        let px = base_sz * s.scale;
        let cx = s.center();
        let ir = Rect::from_min_max(pos2(cx - px * 0.5, base_y - px), pos2(cx + px * 0.5, base_y));
        let weight = if peak > 0.0 { ((s.scale - 1.0) / peak).clamp(0.0, 1.0) } else { 0.0 };
        let op = if cfg.icons.zoom_opaque { base_op + (1.0 - base_op) * weight } else { base_op };
        let tex = icons.get(i).and_then(|o| o.as_ref());
        draw_icon(&painter, ir, tex, i, op);
    }

    // Show the virtual cursor dot during automatic demo.
    if let Some(cp) = demo_cursor {
        painter.circle_filled(cp, 4.5, rgba([255, 255, 255], 0.85 * amount));
        painter.circle_stroke(cp, 7.5, Stroke::new(1.5, rgba([255, 255, 255], 0.45 * amount)));
    }

    let badge = if hovered_pos.is_some() {
        tr("Hovering", "ホバー中")
    } else if cfg.icons.zoom_effect == ZoomEffect::None {
        tr("Zoom off", "ズームなし")
    } else {
        tr("Hover to try", "カーソルを乗せて試せます")
    };
    corner_badge(&painter, rect, badge);
}

/// Click / launch effect preview (Bounce, Pulse, Zoom, Flash, None).
pub fn click_preview(ui: &mut Ui, cfg: &Config, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 120.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let fx = &cfg.effects;
    let effect = cfg.behavior.click_effect;
    let sig = (effect as u64)
        ^ ((fx.launch_strength as u64) << 8)
        ^ ((fx.launch_ms as u64) << 16)
        ^ ((fx.launch_repeat as u64) << 32);
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("click-anim"), sig, resp.clicked()) as f32;

    let cycle_s = fx.launch_ms.max(100) as f32 / 1000.0;
    let repeat = if effect == ClickEffect::Bounce { fx.launch_repeat.max(1) as f32 } else { 1.0 };
    let active_s = if effect == ClickEffect::None { 0.45 } else { cycle_s * repeat };
    let pause_s = 0.85;
    let period = active_s + pause_s;
    let local = elapsed % period;
    let t = local / cycle_s;

    let strength = fx.launch_strength as f32 / 100.0;
    let icon_sz = 34.0f32;
    let (lift, kscale, flash, pulse) = match effect {
        ClickEffect::Bounce => {
            if t >= repeat {
                (0.0, 1.0, 0.0, None)
            } else {
                let c = t.floor();
                let phase = t - c;
                let height = icon_sz * 0.5 * strength * 0.72f32.powf(c);
                ((PI * phase).sin() * height, 1.0, 0.0, None)
            }
        }
        ClickEffect::Pulse => {
            if local < active_s {
                (0.0, 1.0, 0.0, Some((local / active_s).clamp(0.0, 1.0)))
            } else {
                (0.0, 1.0, 0.0, None)
            }
        }
        ClickEffect::Zoom => {
            if local < active_s {
                let u = (local / active_s).clamp(0.0, 1.0);
                (0.0, 1.0 + 0.4 * strength * (PI * u).sin(), 0.0, None)
            } else {
                (0.0, 1.0, 0.0, None)
            }
        }
        ClickEffect::Flash => {
            if local < active_s {
                let u = (local / active_s).clamp(0.0, 1.0);
                (0.0, 1.0 + 0.06 * strength * (PI * u).sin(), (1.0 - u).powi(2) * strength.min(1.5), None)
            } else {
                (0.0, 1.0, 0.0, None)
            }
        }
        ClickEffect::None => (0.0, 1.0, 0.0, None),
    };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let base_y = rect.bottom() - 18.0;
    let gap = 16.0;
    let bar = Rect::from_center_size(pos2(rect.center().x, base_y - icon_sz * 0.5), vec2(icon_sz * 3.0 + gap * 2.0 + 28.0, icon_sz + 14.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    let glow_rgb = try_parse_color(&fx.glow_color).unwrap_or([160, 210, 255]);
    for i in 0..3usize {
        let offset = (i as f32 - 1.0) * (icon_sz + gap);
        let cx = rect.center().x + offset;
        let tex = icons.get(i).and_then(|o| o.as_ref());
        if i == 1 {
            let px = icon_sz * kscale;
            let cy = base_y - lift - px * 0.5;
            if flash > 0.0 {
                draw_soft_glow(&painter, pos2(cx, cy), px * 1.15, glow_rgb, flash);
            }
            if let Some(pt) = pulse {
                let k = 1.0 + pt * 0.9 * strength;
                let psz = icon_sz * k;
                let pr = Rect::from_min_max(pos2(cx - psz * 0.5, base_y - psz), pos2(cx + psz * 0.5, base_y));
                draw_icon(&painter, pr, tex, i, (1.0 - pt) * 0.65);
            }
            let ir = Rect::from_min_max(pos2(cx - px * 0.5, base_y - lift - px), pos2(cx + px * 0.5, base_y - lift));
            draw_icon(&painter, ir, tex, i, 1.0);
            // Brief click ring at t = 0 so the user sees when the click happens.
            if local < 0.22 {
                let u = local / 0.22;
                let rr = 6.0 + u * 18.0;
                painter.circle_stroke(pos2(cx, base_y - icon_sz * 0.5), rr, Stroke::new(1.8, rgba([255, 255, 255], (1.0 - u) * 0.85)));
            }
        } else {
            let ir = Rect::from_min_max(pos2(cx - icon_sz * 0.5, base_y - icon_sz), pos2(cx + icon_sz * 0.5, base_y));
            draw_icon(&painter, ir, tex, i, 0.82);
        }
    }
    corner_badge(&painter, rect, tr("Click to replay", "クリックで再生"));
}

/// Dock show / hide transition preview (Slide, Fade, SlideFade, Zoom).
pub fn show_hide_preview(ui: &mut Ui, cfg: &Config, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 112.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let effect = cfg.effects.show_effect;
    let ms = cfg.behavior.auto_hide_duration_ms;
    let sig = (effect as u64) ^ ((ms as u64) << 8);
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("show-anim"), sig, resp.clicked()) as f32;

    let dur = (ms as f32 / 1000.0).max(0.01);
    let hold_shown = 0.95;
    let hold_hidden = 0.55;
    let period = dur + hold_shown + dur + hold_hidden;
    let p = elapsed % period;
    let raw = if p < dur {
        p / dur
    } else if p < dur + hold_shown {
        1.0
    } else if p < dur + hold_shown + dur {
        1.0 - (p - dur - hold_shown) / dur
    } else {
        0.0
    };
    let reveal = if ms == 0 { if raw >= 0.5 { 1.0 } else { 0.0 } } else { ease_in_out(raw) };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    // Inner "screen" area so the bottom edge is clearly visible.
    let screen = rect.shrink2(vec2(14.0, 12.0));
    let sc_painter = painter.with_clip_rect(screen);
    painter.rect_stroke(screen, 8.0, Stroke::new(1.0, rgba([255, 255, 255], 0.35)), StrokeKind::Inside);

    let slide = matches!(effect, ShowEffect::Slide | ShowEffect::SlideFade);
    let alpha = if effect == ShowEffect::Slide { 1.0 } else { reveal };
    let scale = if effect == ShowEffect::Zoom { 0.5 + 0.5 * reveal } else { 1.0 };

    let icon_sz = 24.0 * scale;
    let gap = 7.0 * scale;
    let count = 4usize;
    let bar_w = count as f32 * icon_sz + (count - 1) as f32 * gap + 18.0 * scale;
    let bar_h = icon_sz + 10.0 * scale;
    let y_shown = screen.bottom() - bar_h - 6.0;
    let y_hidden = screen.bottom() + 4.0;
    let bar_top = if slide { egui::lerp(y_hidden..=y_shown, reveal) } else { y_shown };
    let bar = Rect::from_min_size(pos2(screen.center().x - bar_w * 0.5, bar_top), vec2(bar_w, bar_h));

    if reveal > 0.01 {
        draw_mini_dock_bar(&sc_painter, bar, dark, alpha);
        let mut x = bar.center().x - (count as f32 * icon_sz + (count - 1) as f32 * gap) * 0.5;
        let cy = bar.center().y;
        for i in 0..count {
            let ir = Rect::from_center_size(pos2(x + icon_sz * 0.5, cy), vec2(icon_sz, icon_sz));
            let tex = icons.get(i).and_then(|o| o.as_ref());
            draw_icon(&sc_painter, ir, tex, i, alpha);
            x += icon_sz + gap;
        }
    }
    corner_badge(&painter, rect, tr("Click to replay", "クリックで再生"));
}

/// Stack / group open & close preview (Fly, Fade, Zoom, None).
pub fn stack_preview(ui: &mut Ui, cfg: &Config, icons: &[Option<TextureHandle>], dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 138.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let effect = cfg.effects.stack_effect;
    let ms = cfg.effects.stack_ms;
    let sig = (effect as u64) ^ ((ms as u64) << 8);
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("stack-anim"), sig, resp.clicked()) as f32;

    let dur = if effect == StackEffect::None { 0.01 } else { (ms as f32 / 1000.0).max(0.05) };
    let hold_open = 1.05;
    let hold_closed = 0.55;
    let period = dur + hold_open + dur + hold_closed;
    let p = elapsed % period;
    let anim = if p < dur {
        p / dur
    } else if p < dur + hold_open {
        1.0
    } else if p < dur + hold_open + dur {
        1.0 - (p - dur - hold_open) / dur
    } else {
        0.0
    };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let dock_y = rect.bottom() - 20.0;
    let base_icon = 26.0;
    let origin = pos2(rect.center().x - 36.0, dock_y);
    let bar = Rect::from_center_size(pos2(rect.center().x, dock_y), vec2(150.0, 32.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    // Base stack icon on the dock
    let stack_ir = Rect::from_center_size(origin, vec2(base_icon, base_icon));
    draw_tile(&painter, stack_ir, [76, 136, 245], 1.0, Some("≡"));
    // Neighbor decorative icons
    for (k, dx) in [(1, 36.0), (2, 72.0)] {
        let ir = Rect::from_center_size(pos2(origin.x + dx, dock_y), vec2(base_icon, base_icon));
        let tex = icons.get(k).and_then(|o| o.as_ref());
        draw_icon(&painter, ir, tex, k, 0.78);
    }

    if anim > 0.01 {
        let progress = ease_out(anim);
        let (eff_anim, alpha, zoom) = match effect {
            StackEffect::Fly => (anim, 1.0, None),
            StackEffect::Fade => (1.0, progress, None),
            StackEffect::Zoom => (1.0, progress, Some(egui::lerp(0.35..=1.0, progress))),
            StackEffect::None => (1.0, 1.0, None),
        };
        let n = 3usize;
        let labels = [
            tr("Documents", "ドキュメント"),
            tr("Pictures", "画像"),
            tr("Tools", "ツール"),
        ];
        let item_sz = 20.0;
        let step_y = 26.0;
        for i in 0..n {
            let delay = i as f32 / n as f32 * 0.35;
            let pi = ease_out((eff_anim - delay) / (1.0 - delay).max(0.01));
            if pi <= 0.01 {
                continue;
            }
            let target_x = origin.x + (i as f32 + 1.0) * 5.0;
            let target_y = origin.y - 28.0 - i as f32 * step_y;
            let (mut cx, mut cy) = (egui::lerp(origin.x..=target_x, pi), egui::lerp(origin.y..=target_y, pi));
            let mut k = egui::lerp(0.55..=1.0, pi);
            if let Some(zk) = zoom {
                cx = origin.x + (cx - origin.x) * zk;
                cy = origin.y + (cy - origin.y) * zk;
                k *= zk;
            }
            let sz = item_sz * k;
            let a = pi * alpha;
            let ir = Rect::from_center_size(pos2(cx, cy), vec2(sz, sz));
            draw_tile(&painter, ir, TILE_COLORS[(i + 1) % TILE_COLORS.len()], a, None);

            // Label pill to the right of the fan icon
            let pill_a = ((pi - 0.45) / 0.55).clamp(0.0, 1.0) * alpha;
            if pill_a > 0.02 {
                let text_a = if zoom.is_some() { ((progress - 0.55) / 0.45).clamp(0.0, 1.0) } else { 1.0 };
                let pill_w = 78.0 * zoom.unwrap_or(1.0);
                let pill_h = 18.0 * zoom.unwrap_or(1.0);
                let pill = Rect::from_min_size(pos2(ir.right() + 6.0, cy - pill_h * 0.5), vec2(pill_w, pill_h));
                painter.rect_filled(pill, pill_h * 0.5, rgba([22, 28, 42], 0.80 * pill_a));
                painter.rect_stroke(pill, pill_h * 0.5, Stroke::new(0.8, rgba([230, 244, 255], 0.35 * pill_a)), StrokeKind::Inside);
                if text_a > 0.05 {
                    painter.text(
                        pos2(pill.left() + 8.0, pill.center().y),
                        Align2::LEFT_CENTER,
                        labels[i],
                        FontId::proportional(10.5),
                        rgba([255, 255, 255], 0.95 * pill_a * text_a),
                    );
                }
            }
        }
    }
    corner_badge(&painter, rect, tr("Click to replay", "クリックで再生"));
}

/// Add / remove icon animation preview.
pub fn add_remove_preview(ui: &mut Ui, cfg: &Config, dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 72.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let on = cfg.effects.add_remove_on();
    let ms = cfg.effects.add_remove_ms;
    let sig = (on as u64) ^ ((ms as u64) << 1);
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("addrm-anim"), sig, resp.clicked()) as f32;

    let dur = if on { (ms as f32 / 1000.0).max(0.05) } else { 0.01 };
    let hold = 0.85;
    let period = dur + hold + dur + hold;
    let p = elapsed % period;
    let raw = if p < dur {
        p / dur
    } else if p < dur + hold {
        1.0
    } else if p < dur + hold + dur {
        1.0 - (p - dur - hold) / dur
    } else {
        0.0
    };
    let presence = if on { ease_in_out(raw) } else if raw >= 0.5 { 1.0 } else { 0.0 };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let sz = 24.0;
    let gap = 8.0;
    let step = sz + gap;
    let total_w = 4.0 * step + presence * step - gap;
    let bar = Rect::from_center_size(rect.center(), vec2(total_w + 22.0, sz + 14.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    let mut x = rect.center().x - total_w * 0.5;
    let cy = rect.center().y;
    for slot in 0..5usize {
        if slot == 2 {
            let cur_w = step * presence;
            if presence > 0.02 {
                let s = sz * presence;
                let ir = Rect::from_center_size(pos2(x + (cur_w - gap * presence) * 0.5, cy), vec2(s, s));
                draw_tile(&painter, ir, [250, 156, 62], presence.sqrt(), Some("+"));
            }
            x += cur_w;
        } else {
            let color_idx = if slot < 2 { slot } else { slot - 1 };
            let ir = Rect::from_center_size(pos2(x + sz * 0.5, cy), vec2(sz, sz));
            draw_tile(&painter, ir, TILE_COLORS[color_idx % TILE_COLORS.len()], 1.0, None);
            x += step;
        }
    }
    corner_badge(
        &painter,
        rect,
        if on {
            tr("Add / Remove", "追加・削除")
        } else {
            tr("Instant", "即時切り替え")
        },
    );
}

/// Reorder glide animation preview.
pub fn reorder_preview(ui: &mut Ui, cfg: &Config, dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 72.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let on = cfg.effects.reorder_on();
    let ms = cfg.effects.reorder_ms;
    let sig = (on as u64) ^ ((ms as u64) << 1);
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("reorder-anim"), sig, resp.clicked()) as f32;

    let dur = if on { (ms as f32 / 1000.0).max(0.05) } else { 0.01 };
    let hold = 0.85;
    let period = dur + hold + dur + hold;
    let p = elapsed % period;
    let raw = if p < dur {
        p / dur
    } else if p < dur + hold {
        1.0
    } else if p < dur + hold + dur {
        1.0 - (p - dur - hold) / dur
    } else {
        0.0
    };
    let u = if on { ease_in_out(raw) } else if raw >= 0.5 { 1.0 } else { 0.0 };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let sz = 24.0;
    let gap = 8.0;
    let step = sz + gap;
    let total_w = 4.0 * sz + 3.0 * gap;
    let bar = Rect::from_center_size(rect.center(), vec2(total_w + 22.0, sz + 14.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    let x0 = rect.center().x - total_w * 0.5 + sz * 0.5;
    let cy = rect.center().y;
    let positions = [
        (0, x0),
        (1, egui::lerp((x0 + step)..=(x0 + step * 2.0), u)),
        (2, egui::lerp((x0 + step * 2.0)..=(x0 + step), u)),
        (3, x0 + step * 3.0),
    ];
    let labels = ["1", "2", "3", "4"];
    for (idx, cx) in positions {
        let lift = if idx == 1 { -(PI * u).sin() * 4.0 } else { 0.0 };
        let ir = Rect::from_center_size(pos2(cx, cy + lift), vec2(sz, sz));
        draw_tile(&painter, ir, TILE_COLORS[idx], 1.0, Some(labels[idx]));
    }
    corner_badge(
        &painter,
        rect,
        if on {
            tr("Reorder", "並べ替え")
        } else {
            tr("Instant", "即時切り替え")
        },
    );
}

/// Horizontal dock scroll animation preview.
pub fn scroll_preview(ui: &mut Ui, cfg: &Config, dark: bool) {
    let w = ui.available_width();
    let (rect, resp) = preview_canvas(ui, vec2(w, 72.0), dark, false);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();

    let ms = cfg.icons.scroll_ms;
    let sig = ms as u64;
    let elapsed = phase_elapsed(ui.ctx(), resp.id.with("scroll-anim"), sig, resp.clicked()) as f32;

    let dur = (ms as f32 / 1000.0).max(0.01);
    let hold = 0.80;
    let period = dur + hold + dur + hold;
    let p = elapsed % period;
    let raw = if p < dur {
        p / dur
    } else if p < dur + hold {
        1.0
    } else if p < dur + hold + dur {
        1.0 - (p - dur - hold) / dur
    } else {
        0.0
    };
    let u = if ms == 0 { if raw >= 0.5 { 1.0 } else { 0.0 } } else { ease_in_out(raw) };

    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let sz = 24.0;
    let gap = 8.0;
    let step = sz + gap;
    let vis_w = 4.0 * sz + 3.0 * gap;
    let bar = Rect::from_center_size(rect.center(), vec2(vis_w + 34.0, sz + 14.0));
    draw_mini_dock_bar(&painter, bar, dark, 1.0);

    let clip = Rect::from_center_size(rect.center(), vec2(vis_w + 6.0, sz + 8.0));
    let cp = painter.with_clip_rect(clip);
    let offset = u * step * 2.0;
    let start_x = clip.left() + 3.0 + sz * 0.5 - offset;
    let cy = rect.center().y;
    for i in 0..6usize {
        let cx = start_x + i as f32 * step;
        let dist_l = (cx - clip.left()) / sz;
        let dist_r = (clip.right() - cx) / sz;
        let fade = dist_l.min(dist_r).clamp(0.0, 1.0);
        if fade > 0.02 {
            let ir = Rect::from_center_size(pos2(cx, cy), vec2(sz, sz));
            draw_tile(&cp, ir, TILE_COLORS[i % TILE_COLORS.len()], fade, Some(&(i + 1).to_string()));
        }
    }
    // Small chevrons indicating more items on either side.
    if u > 0.05 {
        painter.text(pos2(bar.left() + 8.0, cy), Align2::CENTER_CENTER, "‹", FontId::proportional(14.0), rgba([255, 255, 255], 0.8));
    }
    if u < 0.95 {
        painter.text(pos2(bar.right() - 8.0, cy), Align2::CENTER_CENTER, "›", FontId::proportional(14.0), rgba([255, 255, 255], 0.8));
    }
    corner_badge(&painter, rect, tr("Horizontal scroll", "横スクロール"));
}
