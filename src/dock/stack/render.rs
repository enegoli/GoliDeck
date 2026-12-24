//! Rendering of the stack popup (fan, grid and list views) onto its layered surface.

use windows::Win32::Foundation::RECT;
use windows_numerics::Matrix3x2;

use super::{Button, Hit, View, center};
use crate::config::{StackEffect, parse_color};
use crate::dock::gfx::{Canvas, RectF, Surface, rectf};
use crate::dock::{Bmp, Dock};

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Draws a bitmap centered in `dst`, keeping its aspect ratio.
fn draw_fit(cv: &mut Canvas, bmp: &Bmp, dst: &RectF, opacity: f32) {
    let (bw, bh) = bmp.size();
    let k = dst.width() / bw.max(bh).max(1.0);
    let (w, h) = (bw * k, bh * k);
    let (cx, cy) = center(dst);
    let mut d = rectf(cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5);
    if (w - bw).abs() < 0.01 && (h - bh).abs() < 0.01 {
        // Pixel-align unscaled icons so they stay crisp.
        d = rectf(
            d.left.round(),
            d.top.round(),
            d.left.round() + bw,
            d.top.round() + bh,
        );
    }
    cv.draw_bitmap(bmp, &d, opacity.clamp(0.0, 1.0), None);
}

impl Dock {
    /// Body of the popup, and of what the pointer is on. The popups follow the built-in
    /// theme (a skin keeps the neutral dark look).
    pub(super) fn stack_colors(&self) -> ([u8; 3], [u8; 3]) {
        if self.uses_theme_colors() && !self.dark {
            ([42, 52, 74], [74, 90, 122])
        } else {
            ([20, 24, 36], [64, 76, 102])
        }
    }

    pub(crate) fn render_stack(&mut self) {
        if let Some(p) = &mut self.stack {
            p.needs_redraw = false;
        }
        let Some(p) = self.stack.as_ref().or(self.stack_closing.as_ref()) else {
            return;
        };
        let s = self.geom.scale;
        let text_rgb = parse_color(&self.cfg.style.font_color);
        let mut surf = std::mem::replace(&mut self.stack_surf, Surface::detached());
        let mut cv = surf.canvas();
        cv.clear(RECT {
            left: 0,
            top: 0,
            right: p.w,
            bottom: p.h,
        });
        let done = p.anim >= 1.0 && p.closing.is_none();
        let progress = ease_out(p.anim);
        // How the popup comes and goes: Fly moves the items, Fade and Zoom only change
        // the opacity (and size) of the finished picture.
        let (anim, alpha, zoom) = match p.effect {
            StackEffect::Fly => (p.anim, 1.0, None),
            StackEffect::Fade => (1.0, progress, None),
            StackEffect::Zoom => (1.0, progress, Some(lerp(0.35, 1.0, progress))),
            StackEffect::None => (1.0, 1.0, None),
        };
        let t = ease_out(anim);
        // Text is not scaled with the zoom: it comes in at the end.
        let text_a = if zoom.is_some() {
            ((progress - 0.6) / 0.4).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let zoom_m = zoom.map(|k| Matrix3x2 {
            m11: k,
            m12: 0.0,
            m21: 0.0,
            m22: k,
            m31: p.origin.0 * (1.0 - k),
            m32: p.origin.1 * (1.0 - k),
        });
        let n = p.cells.len();
        let rows = n + usize::from(!p.buttons.is_empty());
        let selected = p.browse.selected_index().map(Hit::Entry);
        let lit = |hit: Hit| done && (p.hover == Some(hit) || selected == Some(hit));
        let button_content = |cv: &mut Canvas, b: &Button, a: f32, text_a: f32| {
            let a = if b.enabled || b.flat { a } else { a * 0.35 };
            if let Some(glyph) = &b.glyph {
                cv.draw_bitmap(glyph, &b.glyph_rect, a * text_a, None);
            }
            if let Some(label) = &b.label {
                cv.draw_mask(label, b.text.0, b.text.1, text_rgb, a * text_a);
            }
        };
        // Pill or panel of liquid glass: cool tinted body, curved top gloss, faint lower
        // caustic bounce and a crisp prism-tinted rim.
        let framed =
            |cv: &mut Canvas, r: &RectF, radius: f32, rgb: [u8; 3], a: f32, border: f32| {
                cv.fill_round_rect(r, radius, rgb, a);
                let h = r.bottom - r.top;
                let gloss = rectf(r.left, r.top, r.right, r.top + h * 0.46);
                cv.set_clip(Some(&gloss));
                cv.fill_round_rect(r, radius, [224, 242, 255], 0.11 * a);
                let caustic = rectf(r.left, r.bottom - h * 0.24, r.right, r.bottom);
                cv.set_clip(Some(&caustic));
                cv.fill_round_rect(r, radius, [232, 224, 255], 0.06 * a);
                cv.set_clip(None);
                cv.stroke_round_rect(r, radius, [235, 246, 255], border);
            };
        let (body, hover_body) = self.stack_colors();

        match p.view {
            View::Fan => {
                if let Some(m) = zoom_m {
                    cv.set_transform(m);
                }
                // Rows fly out one after another.
                let row_progress = |i: usize| {
                    let delay = if rows > 1 {
                        i as f32 / rows as f32 * 0.35
                    } else {
                        0.0
                    };
                    ease_out((anim - delay) / (1.0 - delay).max(0.01))
                };
                for (i, c) in p.cells.iter().enumerate() {
                    let Some(e) = p.browse.entries.get(c.entry) else { continue };
                    let pi = row_progress(i);
                    if pi <= 0.0 {
                        continue;
                    }
                    let hovered = lit(Hit::Entry(c.entry));
                    if done {
                        // Invisible fill so the whole row receives the mouse.
                        cv.fill_rect(&c.hit, [0, 0, 0], 1.0 / 255.0);
                    }
                    if let Some(l) = &e.label {
                        let a = ((pi - 0.55) / 0.45).clamp(0.0, 1.0);
                        if a > 0.0 {
                            let radius = (c.pill.bottom - c.pill.top) * 0.5;
                            if hovered {
                                framed(&mut cv, &c.pill, radius, hover_body, 0.92 * a, 0.55 * a);
                            } else {
                                framed(&mut cv, &c.pill, radius, body, 0.80 * a, 0.30 * a);
                            }
                            cv.draw_mask(&l.mask, c.text.0, c.text.1, text_rgb, a * text_a);
                        }
                    }
                    let (fx, fy) = center(&c.icon);
                    let cx = lerp(p.origin.0, fx, pi);
                    let cy = lerp(p.origin.1, fy, pi);
                    let k = lerp(0.55, 1.0, pi) * if hovered { 1.12 } else { 1.0 };
                    let half = p.icon_px * k * 0.5;
                    let icon = rectf(cx - half, cy - half, cx + half, cy + half);
                    if let Some(bmp) = &e.icon {
                        draw_fit(&mut cv, bmp, &icon, pi);
                    }
                    if let Some(child) = e.child {
                        let pad = 18.0 * s;
                        let bounds = rectf(
                            icon.left - pad,
                            icon.top - pad,
                            icon.right + pad,
                            icon.bottom + pad,
                        );
                        self.draw_stack_indicator(
                            &mut cv,
                            super::super::render::indicator::StackMark {
                                owner: p.owner,
                                child,
                                icon,
                                bounds,
                                image: e.icon.as_deref(),
                                opacity: pi,
                            },
                        );
                    }
                }
                for b in &p.buttons {
                    let a = ((row_progress(n) - 0.55) / 0.45).clamp(0.0, 1.0);
                    let radius = (b.rect.bottom - b.rect.top) * 0.5;
                    if lit(b.hit) {
                        framed(&mut cv, &b.rect, radius, hover_body, 0.92 * a, 0.55 * a);
                    } else {
                        framed(&mut cv, &b.rect, radius, body, 0.80 * a, 0.30 * a);
                    }
                    button_content(&mut cv, b, a, text_a);
                }
                if let Some(l) = &p.message {
                    let a = t;
                    let r = &p.message_pill;
                    let radius = (r.bottom - r.top) * 0.5;
                    framed(&mut cv, r, radius, body, 0.85 * a, 0.3 * a);
                    cv.draw_mask(
                        &l.mask,
                        r.left + 10.0 * s,
                        (r.top + r.bottom) * 0.5 - l.h * 0.5,
                        text_rgb,
                        a * text_a,
                    );
                }
                cv.set_transform(Matrix3x2::identity());
            }
            View::Grid | View::List => {
                // Fly: the panel slides out of the dock while fading in.
                let slide = ((1.0 - t) * 14.0 * s).round();
                let dir = p.anchor.dir;
                let m = zoom_m.unwrap_or(Matrix3x2 {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    m31: -dir.0 * slide,
                    m32: -dir.1 * slide,
                });
                cv.set_transform(m);
                let radius = 16.0 * s;
                framed(&mut cv, &p.panel, radius, body, 0.92 * t, 0.38 * t);
                cv.fill_rect(
                    &rectf(
                        p.panel.left + 12.0 * s,
                        p.line_y,
                        p.panel.right - 12.0 * s,
                        p.line_y + 1.0,
                    ),
                    [255, 255, 255],
                    0.15 * t,
                );
                if let Some(f) = &p.field {
                    // The edit control lies on top of this, in the same color.
                    cv.fill_round_rect(f, 8.0 * s, body, t);
                    cv.stroke_round_rect(f, 8.0 * s, [255, 255, 255], 0.45 * t);
                }
                for c in &p.captions {
                    cv.draw_mask(&c.mask, c.at.0, c.at.1, text_rgb, c.opacity * t * text_a);
                }
                if p.view == View::List {
                    for c in self.stack_columns(p) {
                        cv.draw_mask(&c.mask, c.at.0, c.at.1, text_rgb, c.opacity * t * text_a);
                    }
                }
                for c in &p.cells {
                    let Some(e) = p.browse.entries.get(c.entry) else { continue };
                    if lit(Hit::Entry(c.entry)) {
                        cv.fill_round_rect(&c.pill, 8.0 * s, [255, 255, 255], 0.16);
                    }
                    if selected == Some(Hit::Entry(c.entry)) && done {
                        cv.stroke_round_rect(&c.pill, 8.0 * s, [255, 255, 255], 0.35);
                    }
                    if let Some(bmp) = &e.icon {
                        draw_fit(&mut cv, bmp, &c.icon, t);
                    }
                    if let Some(child) = e.child {
                        let mut bounds = c.hit;
                        if p.view == View::List {
                            bounds.right = bounds.right.min(c.text.0);
                        } else if e.label.is_some() {
                            bounds.bottom = bounds.bottom.min(c.text.1);
                        }
                        self.draw_stack_indicator(
                            &mut cv,
                            super::super::render::indicator::StackMark {
                                owner: p.owner,
                                child,
                                icon: c.icon,
                                bounds,
                                image: e.icon.as_deref(),
                                opacity: t,
                            },
                        );
                    }
                    if let Some(l) = &e.label {
                        cv.draw_mask(&l.mask, c.text.0, c.text.1, text_rgb, t * text_a);
                    }
                }
                for b in &p.buttons {
                    let radius = if b.flat { 6.0 * s } else { b.rect.height() * 0.5 };
                    let fill = match (lit(b.hit), b.flat) {
                        (true, _) if b.enabled => 0.26,
                        (_, true) => 0.0,
                        _ => 0.12,
                    };
                    cv.fill_round_rect(&b.rect, radius, [255, 255, 255], fill * t);
                    if !b.flat {
                        let border = if b.enabled { 0.28 } else { 0.12 };
                        cv.stroke_round_rect(&b.rect, radius, [255, 255, 255], border * t);
                    }
                    button_content(&mut cv, b, t, text_a);
                }
                let range = p.browse.max_scroll(p.tiles.rows);
                if range > 0 && p.browse.is_loaded() {
                    // Where the visible rows are.
                    let track = p.tiles.area;
                    let share = p.tiles.rows as f32 / (range + p.tiles.rows) as f32;
                    let h = (track.height() * share).max(16.0 * s);
                    let y = track.top + (track.height() - h) * p.browse.scroll as f32 / range as f32;
                    let x = p.panel.right - 8.0 * s;
                    let bar = rectf(x, y, x + 3.0 * s, y + h);
                    cv.fill_round_rect(&bar, 1.5 * s, [255, 255, 255], 0.4 * t);
                }
                cv.set_transform(Matrix3x2::identity());
            }
        }
        if let Some(tip) = p.tip.as_ref().filter(|_| done) {
            let r = &tip.rect;
            let radius = 8.0 * s;
            cv.fill_round_rect(r, radius, hover_body, 0.98);
            cv.stroke_round_rect(r, radius, [235, 246, 255], 0.55);
            let x = (r.left + r.right - tip.label.w) * 0.5;
            let y = (r.top + r.bottom - tip.label.h) * 0.5;
            cv.draw_mask(&tip.label.mask, x, y, text_rgb, 1.0);
        }

        self.stack_surf = surf;
        if !self.offscreen {
            let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            if let Err(e) = self
                .stack_surf
                .present_alpha(self.stack_hwnd, p.pos, None, a)
            {
                crate::util::log(&format!("stack present failed: {e}"));
            }
        }
    }
}
