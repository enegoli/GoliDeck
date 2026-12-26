//! Rendering of the stack popup (fan, grid and list views) onto its layered surface.

use windows::Win32::Foundation::RECT;
use windows_numerics::Matrix3x2;

use super::{Button, Hit, Popup, View, center};
use crate::config::{StackEffect, parse_color};
use crate::dock::gfx::{Canvas, RectF, Surface, rectf};
use crate::dock::Dock;
use crate::dock::render::indicator::StackMark;

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// What every part of one picture of the popup shares.
struct Look<'a> {
    p: &'a Popup,
    /// Pixels per 96-DPI unit.
    s: f32,
    /// How far the items have come, and the same eased.
    anim: f32,
    t: f32,
    /// Opacity of the text.
    text_a: f32,
    zoom: Option<Matrix3x2>,
    /// Nothing moves any more.
    done: bool,
    selected: Option<Hit>,
    text_rgb: [u8; 3],
    body: [u8; 3],
    hover_body: [u8; 3],
}

impl Look<'_> {
    fn lit(&self, hit: Hit) -> bool {
        self.done && (self.p.hover == Some(hit) || self.selected == Some(hit))
    }

    fn button_content(&self, cv: &mut Canvas, b: &Button, a: f32) {
        let a = if b.enabled || b.flat { a } else { a * 0.35 };
        if let Some(glyph) = &b.glyph {
            cv.draw_bitmap(glyph, &b.glyph_rect, a * self.text_a, None);
        }
        if let Some(label) = &b.label {
            cv.draw_mask(label, b.text.0, b.text.1, self.text_rgb, a * self.text_a);
        }
    }
}

/// Color of the rim around everything that floats on the desktop.
const RIM: [u8; 3] = [235, 246, 255];

/// Pill of liquid glass: cool tinted body, curved top gloss, faint lower caustic bounce
/// and a crisp prism-tinted rim. The gloss ends at a hard line, which only suits a shape
/// of one line of text: on a panel it looks like a bar across the entries.
fn framed(cv: &mut Canvas, r: &RectF, radius: f32, rgb: [u8; 3], a: f32, border: f32) {
    cv.fill_round_rect(r, radius, rgb, a);
    let h = r.bottom - r.top;
    let gloss = rectf(r.left, r.top, r.right, r.top + h * 0.46);
    cv.set_clip(Some(&gloss));
    cv.fill_round_rect(r, radius, [224, 242, 255], 0.11 * a);
    let caustic = rectf(r.left, r.bottom - h * 0.24, r.right, r.bottom);
    cv.set_clip(Some(&caustic));
    cv.fill_round_rect(r, radius, [232, 224, 255], 0.06 * a);
    cv.set_clip(None);
    cv.stroke_round_rect(r, radius, RIM, border);
}

impl Dock {
    /// Body of the popup, and of what the pointer is on. The popups follow the built-in
    /// theme (a skin keeps the neutral dark look).
    pub(super) fn stack_colors(&self) -> ([u8; 3], [u8; 3]) {
        if self.light_theme() {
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
        let progress = ease_out(p.anim);
        // How the popup comes and goes: Fly moves the items, Fade and Zoom only change
        // the opacity (and size) of the finished picture.
        let (anim, alpha, zoom) = match p.effect {
            StackEffect::Fly => (p.anim, 1.0, None),
            StackEffect::Fade => (1.0, progress, None),
            StackEffect::Zoom => (1.0, progress, Some(lerp(0.35, 1.0, progress))),
            StackEffect::None => (1.0, 1.0, None),
        };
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
        let (body, hover_body) = self.stack_colors();
        let look = Look {
            p,
            s,
            anim,
            t: ease_out(anim),
            text_a,
            zoom: zoom_m,
            done: p.anim >= 1.0 && p.closing.is_none(),
            selected: p.browse.selected_index().map(Hit::Entry),
            text_rgb,
            body,
            hover_body,
        };
        match p.view {
            View::Fan => self.draw_fan(&mut cv, &look),
            View::Grid | View::List => self.draw_panel(&mut cv, &look),
        }
        cv.set_transform(Matrix3x2::identity());
        if let Some(tip) = p.tip.as_ref().filter(|_| look.done) {
            let r = &tip.rect;
            let radius = 8.0 * s;
            cv.fill_round_rect(r, radius, hover_body, 0.98);
            cv.stroke_round_rect(r, radius, RIM, 0.55);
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

    /// The rows of the fan view, which fly out one after another.
    fn draw_fan(&self, cv: &mut Canvas, look: &Look) {
        let &Look { p, s, anim, t, text_a, done, text_rgb, body, hover_body, .. } = look;
        let n = p.cells.len();
        let rows = n + usize::from(!p.buttons.is_empty());
        if let Some(m) = look.zoom {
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
            let hovered = look.lit(Hit::Entry(c.entry));
            if done {
                // Invisible fill so the whole row receives the mouse.
                cv.fill_rect(&c.hit, [0, 0, 0], 1.0 / 255.0);
            }
            if let Some(l) = &e.label {
                let a = ((pi - 0.55) / 0.45).clamp(0.0, 1.0);
                if a > 0.0 {
                    let radius = (c.pill.bottom - c.pill.top) * 0.5;
                    if hovered {
                        framed(cv, &c.pill, radius, hover_body, 0.92 * a, 0.55 * a);
                    } else {
                        framed(cv, &c.pill, radius, body, 0.80 * a, 0.30 * a);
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
                cv.draw_bitmap(bmp, &bmp.fit(&icon), pi, None);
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
                    cv,
                    StackMark {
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
            if look.lit(b.hit) {
                framed(cv, &b.rect, radius, hover_body, 0.92 * a, 0.55 * a);
            } else {
                framed(cv, &b.rect, radius, body, 0.80 * a, 0.30 * a);
            }
            look.button_content(cv, b, a);
        }
        if let Some(l) = &p.message {
            let a = t;
            let r = &p.message_pill;
            let radius = (r.bottom - r.top) * 0.5;
            framed(cv, r, radius, body, 0.85 * a, 0.3 * a);
            cv.draw_mask(
                &l.mask,
                r.left + 10.0 * s,
                (r.top + r.bottom) * 0.5 - l.h * 0.5,
                text_rgb,
                a * text_a,
            );
        }
    }

    /// The panel of the grid and list views.
    fn draw_panel(&self, cv: &mut Canvas, look: &Look) {
        let &Look { p, s, t, text_a, done, selected, text_rgb, body, .. } = look;
        // Fly: the panel slides out of the dock while fading in.
        let slide = ((1.0 - t) * 14.0 * s).round();
        let dir = p.anchor.dir;
        let m = look.zoom.unwrap_or(Matrix3x2 {
            m11: 1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            m31: -dir.0 * slide,
            m32: -dir.1 * slide,
        });
        cv.set_transform(m);
        let radius = 16.0 * s;
        cv.fill_round_rect(&p.panel, radius, body, 0.92 * t);
        cv.stroke_round_rect(&p.panel, radius, RIM, 0.38 * t);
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
        for c in p.captions.iter().chain(&p.columns) {
            cv.draw_mask(&c.mask, c.at.0, c.at.1, text_rgb, c.opacity * t * text_a);
        }
        for c in &p.cells {
            let Some(e) = p.browse.entries.get(c.entry) else { continue };
            if look.lit(Hit::Entry(c.entry)) {
                cv.fill_round_rect(&c.pill, 8.0 * s, [255, 255, 255], 0.16);
            }
            if selected == Some(Hit::Entry(c.entry)) && done {
                cv.stroke_round_rect(&c.pill, 8.0 * s, [255, 255, 255], 0.35);
            }
            if let Some(bmp) = &e.icon {
                cv.draw_bitmap(bmp, &bmp.fit(&c.icon), t, None);
            }
            if let Some(child) = e.child {
                let mut bounds = c.hit;
                if p.view == View::List {
                    bounds.right = bounds.right.min(c.text.0);
                } else if e.label.is_some() {
                    bounds.bottom = bounds.bottom.min(c.text.1);
                }
                self.draw_stack_indicator(
                    cv,
                    StackMark {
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
            let fill = match (look.lit(b.hit), b.flat) {
                (true, _) if b.enabled => 0.26,
                (_, true) => 0.0,
                _ => 0.12,
            };
            cv.fill_round_rect(&b.rect, radius, [255, 255, 255], fill * t);
            if !b.flat {
                let border = if b.enabled { 0.28 } else { 0.12 };
                cv.stroke_round_rect(&b.rect, radius, [255, 255, 255], border * t);
            }
            look.button_content(cv, b, t);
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
    }
}
