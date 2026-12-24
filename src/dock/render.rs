//! Drawing of one dock frame.
//!
//! Static highlights and glyphs are cached; live glass samples the scene beneath them.

pub(super) mod indicator;
mod lens;

use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;
use windows_numerics::Matrix3x2;

use super::gfx::{Bitmap, Canvas, Mask, Ramp, RectF, rectf};
use super::glass::{BlurRegion, BlurShape};
use super::layout::Slot;
use super::{Bmp, Dock, DropAt, ScrollDir, SlotRef, ease, shapes};
use crate::config::{
    BlurMode, ClickEffect, DockBackground, Edge, IconShape, IconStyle, ItemKind, LabelMode,
    ShowEffect, ZoomEffect, parse_color, try_parse_color,
};
use lens::IconPose;

fn separator_width(image_width: f32, dpi_scale: f32, slot: &Slot) -> f32 {
    // Keep the moving slot center, but cap even wide skins at the unzoomed slot width.
    let rest_width = slot.len / slot.scale.max(1.0);
    (image_width * dpi_scale).min(rest_width).max(1.0)
}

/// The area of an icon's plate (composed into the square at `left`, `top` of `size`
/// pixels) for the desktop blur, kept a little inside the plate's antialiased edge.
fn plate_blur_region(style: &IconStyle, left: f32, top: f32, size: f32) -> Option<BlurRegion> {
    let (fx, fy, fh) = shapes::plate_frame(style);
    let (cx, cy, h) = (left + fx * size, top + fy * size, fh * size);
    let (half, shape) = match style.shape {
        IconShape::None => return None,
        IconShape::Square => (h, BlurShape::Rounded(h * 0.04)),
        IconShape::Rounded => (
            h,
            BlurShape::Rounded(h * 2.0 * (style.corner as f32 / 100.0).min(0.5)),
        ),
        IconShape::Squircle => (h, BlurShape::Rounded(h * 0.44)),
        IconShape::Circle => (h, BlurShape::Ellipse),
        // The circle inside the hexagon (it touches all six sides).
        IconShape::Hexagon => (h * 0.866, BlurShape::Ellipse),
        IconShape::Diamond => (h, BlurShape::Diamond(h * 0.1)),
    };
    let half = half - 0.75;
    (half > 1.0).then_some(BlurRegion {
        left: cx - half,
        top: cy - half,
        right: cx + half,
        bottom: cy + half,
        shape,
    })
}

/// Picture of an item to draw in a slot.
enum Pic<'a> {
    Item(usize),
    Ghost(&'a super::IconRes, bool),
    Minimized,
}

impl Dock {
    /// Transform from "bottom space" (skins are authored for the bottom edge) to window space.
    fn skin_transform(&self) -> Matrix3x2 {
        let t = self.geom.thick;
        match self.geom.edge {
            Edge::Bottom => Matrix3x2::identity(),
            Edge::Top => Matrix3x2 {
                m11: 1.0,
                m12: 0.0,
                m21: 0.0,
                m22: -1.0,
                m31: 0.0,
                m32: t,
            },
            Edge::Left => Matrix3x2 {
                m11: 0.0,
                m12: 1.0,
                m21: -1.0,
                m22: 0.0,
                m31: t,
                m32: 0.0,
            },
            Edge::Right => Matrix3x2 {
                m11: 0.0,
                m12: 1.0,
                m21: 1.0,
                m22: 0.0,
                m31: 0.0,
                m32: 0.0,
            },
        }
    }

    /// Canonical (along, cross) rect -> rect in "bottom space".
    fn bottom_space(&self, a0: f32, a1: f32, c0: f32, c1: f32) -> RectF {
        let t = self.geom.thick;
        rectf(a0.round(), (t - c1).round(), a1.round(), (t - c0).round())
    }

    pub(crate) fn local_rectf(&self, a0: f32, a1: f32, c0: f32, c1: f32) -> RectF {
        let (l, t, r, b) = self.canon_rect(a0, a1, c0, c1);
        rectf(l, t, r, b)
    }

    fn band_rect(&self, a0: f32, a1: f32) -> RECT {
        let g = &self.geom;
        let a0 = (a0.floor() as i32).clamp(0, g.along_len as i32);
        let a1 = (a1.ceil() as i32).clamp(0, g.along_len as i32);
        if g.edge.is_horizontal() {
            RECT {
                left: a0,
                top: 0,
                right: a1,
                bottom: g.h,
            }
        } else {
            RECT {
                left: 0,
                top: a0,
                right: g.w,
                bottom: a1,
            }
        }
    }

    fn ensure_skin_bitmaps(&mut self) {
        if self.skin_bmps.is_some() {
            return;
        }
        let mk = |img: &windows::Win32::Graphics::Imaging::IWICBitmap| {
            Bitmap::from_wic(img).map(Rc::new)
        };
        let bg = self.skin.background.as_ref().and_then(|b| mk(&b.image));
        let sep = self.skin.separator.as_ref().and_then(|s| mk(&s.image));
        self.skin_bmps = Some((bg, sep));
    }

    /// Effective dock background mode. A missing skin falls back to glass.
    pub(crate) fn effective_background(&self) -> DockBackground {
        match self.cfg.style.background_mode() {
            DockBackground::None => DockBackground::None,
            DockBackground::Glass => DockBackground::Glass,
            DockBackground::Skin => {
                if self.skin.background.is_some() {
                    DockBackground::Skin
                } else {
                    DockBackground::Glass
                }
            }
        }
    }

    /// True when the built-in liquid glass background is drawn.
    pub(crate) fn uses_glass(&self) -> bool {
        self.effective_background() == DockBackground::Glass
    }

    /// True when theme light/dark colors apply to separators, highlights and popups.
    pub(crate) fn uses_theme_colors(&self) -> bool {
        matches!(
            self.effective_background(),
            DockBackground::Glass | DockBackground::None
        )
    }

    fn glass_radius(&self) -> f32 {
        (self.cfg.glass.corner_radius as f32 * self.geom.scale)
            .min(self.geom.bg_thick * 0.5)
            .max(0.0)
    }

    /// Builds the glass background and the glow bitmaps when their look changed.
    fn ensure_effect_bitmaps(&mut self) {
        let g = self.geom;
        if self.uses_glass() {
            let gc = &self.cfg.glass;
            let radius = self.glass_radius();
            let thick = g.bg_thick.round().max(2.0) as u32;
            let key = format!(
                "{:?}|{}|{}|{}|{}|{:?}",
                gc, self.dark, thick, radius, g.scale, g.edge
            );
            if self
                .glass_bmp
                .as_ref()
                .map(|(k, _, _)| *k != key)
                .unwrap_or(true)
            {
                let custom = try_parse_color(&gc.tint_color);
                let default_tint = if self.dark {
                    [28, 34, 48]
                } else {
                    [242, 247, 255]
                };
                let look = shapes::GlassLook {
                    tint: custom.unwrap_or(default_tint),
                    custom_tint: custom.is_some(),
                    tint_alpha: gc.tint_opacity as f32 / 100.0,
                    highlight: gc.highlight as f32 / 100.0,
                    border: gc.border_opacity as f32 / 100.0,
                    shadow: if self.cfg.effects.lightweight {
                        0.0
                    } else {
                        gc.shadow as f32 / 100.0
                    },
                    dark: self.dark,
                };
                let pad = (12.0 * g.scale).ceil();
                // Wide middle strip so horizontal liquid-glass tone shifts stretch smoothly across the dock.
                let len = (radius.ceil() as u32) * 2 + 128;
                let bmp = shapes::glass_background_for_edge(
                    &look, len, thick, radius, pad as u32, g.scale, g.edge,
                );
                self.glass_bmp = Some((key, Rc::new(bmp), pad));
            }
        }
        let fx = &self.cfg.effects;
        if fx.glow_on() || self.cfg.behavior.click_effect == ClickEffect::Flash {
            let rgb = try_parse_color(&fx.glow_color).unwrap_or([160, 210, 255]);
            let px = (g.zoom_size * 2.0).round().clamp(16.0, 512.0) as u32;
            let key = format!("{rgb:?}|{px}");
            if self
                .glow_bmp
                .as_ref()
                .map(|(k, _)| *k != key)
                .unwrap_or(true)
            {
                self.glow_bmp = Some((key, Rc::new(shapes::glow(rgb, 1.0, px))));
            }
        }
    }

    /// 9-slice drawing of a skin image.
    pub(super) fn draw_nine(cv: &mut Canvas, img: &Bitmap, m: [f32; 4], dst: RectF, scale: f32, opacity: f32) {
        let (iw, ih) = img.size();
        let (l, t, r, b) = (dst.left, dst.top, dst.right, dst.bottom);
        let (dw, dh) = (r - l, b - t);
        if dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let (mut ml, mut mt, mut mr, mut mb) =
            (m[0] * scale, m[1] * scale, m[2] * scale, m[3] * scale);
        if ml + mr > dw {
            let k = dw / (ml + mr);
            ml *= k;
            mr *= k;
        }
        if mt + mb > dh {
            let k = dh / (mt + mb);
            mt *= k;
            mb *= k;
        }
        let xs = [0.0, m[0], iw - m[2], iw];
        let ys = [0.0, m[1], ih - m[3], ih];
        let xd = [l, (l + ml).round(), (r - mr).round(), r];
        let yd = [t, (t + mt).round(), (b - mb).round(), b];
        for yi in 0..3 {
            for xi in 0..3 {
                let s = rectf(xs[xi], ys[yi], xs[xi + 1], ys[yi + 1]);
                let d = rectf(xd[xi], yd[yi], xd[xi + 1], yd[yi + 1]);
                if s.width() <= 0.0 || s.height() <= 0.0 || d.width() <= 0.0 || d.height() <= 0.0 {
                    continue;
                }
                cv.draw_bitmap(img, &d, opacity, Some(&s));
            }
        }
    }

    /// The label of an item, rasterized once and cached: (mask, width, height).
    fn label_layout(&mut self, idx: usize) -> Option<(Rc<Mask>, f32, f32)> {
        if let Some(l) = self.label_cache.get(&idx) {
            return Some(l.clone());
        }
        let title = self.cfg.items.get(idx)?.display_title();
        let fmt = self.text_format.as_ref()?;
        let text: Vec<u16> = title.replace(['\r', '\n'], " ").encode_utf16().collect();
        // Trim at the resting slot width, so zooming never invalidates the cached mask.
        let g = self.geom;
        let max_w = if self.cfg.style.label_mode == LabelMode::Always && g.edge.is_horizontal() {
            (g.size + g.spacing - 4.0 * g.scale).max(1.0)
        } else {
            g.label_max_w
        };
        unsafe {
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&text, fmt, max_w, 1000.0)
                .ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mask = Rc::new(self.gfx.rasterize(&layout)?);
            let entry = (mask, m.width.min(max_w), m.height);
            self.label_cache.insert(idx, entry.clone());
            Some(entry)
        }
    }

    /// Opacity of the whole window for the show / hide transition.
    fn window_alpha(&self) -> u8 {
        match self.cfg.effects.show_effect {
            ShowEffect::Slide => 255,
            _ => (ease(self.reveal) * 255.0).round() as u8,
        }
    }

    /// Offset (cross axis), scale and opacity changes of a launch / click animation.
    /// Returns (lift, scale, flash) where flash is the strength of a glow burst.
    fn launch_effect(&self, started: Instant, now: Instant) -> (f32, f32, f32, Option<f32>) {
        let fx = &self.cfg.effects;
        let s = fx.launch_strength as f32 / 100.0;
        let cycle = fx.launch_ms.max(100) as f32 / 1000.0;
        let t = now.duration_since(started).as_secs_f32() / cycle;
        let size = self.geom.size;
        match self.cfg.behavior.click_effect {
            ClickEffect::Bounce => {
                let n = fx.launch_repeat.max(1) as f32;
                if t >= n {
                    return (0.0, 1.0, 0.0, None);
                }
                let c = t.floor();
                let phase = t - c;
                // Each bounce a little lower than the one before.
                let height = size * 0.5 * s * 0.72f32.powf(c);
                (
                    (std::f32::consts::PI * phase).sin() * height,
                    1.0,
                    0.0,
                    None,
                )
            }
            ClickEffect::Pulse => (0.0, 1.0, 0.0, Some(t.clamp(0.0, 1.0))),
            ClickEffect::Zoom => {
                let t = t.clamp(0.0, 1.0);
                (
                    0.0,
                    1.0 + 0.4 * s * (std::f32::consts::PI * t).sin(),
                    0.0,
                    None,
                )
            }
            ClickEffect::Flash => {
                let t = t.clamp(0.0, 1.0);
                (
                    0.0,
                    1.0 + 0.06 * s * (std::f32::consts::PI * t).sin(),
                    (1.0 - t).powi(2) * s.min(1.5),
                    None,
                )
            }
            ClickEffect::None => (0.0, 1.0, 0.0, None),
        }
    }

    /// Device line of the icons' base (where reflections are mirrored), and the
    /// transform that mirrors across it.
    fn mirror(&self, base: f32) -> (Matrix3x2, Ramp, f32) {
        let g = &self.geom;
        let (w, h) = (g.w as f32, g.h as f32);
        let reflect_len = g.size * self.cfg.effects.reflection_size as f32 / 100.0;
        let a0 = self.cfg.effects.reflection_opacity as f32 / 100.0;
        match g.edge {
            Edge::Bottom => {
                let y = h - base;
                (
                    Matrix3x2 {
                        m11: 1.0,
                        m12: 0.0,
                        m21: 0.0,
                        m22: -1.0,
                        m31: 0.0,
                        m32: 2.0 * y,
                    },
                    Ramp {
                        along_y: true,
                        from: y,
                        to: y + reflect_len,
                        a0,
                        a1: 0.0,
                    },
                    reflect_len,
                )
            }
            Edge::Top => (
                Matrix3x2 {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: -1.0,
                    m31: 0.0,
                    m32: 2.0 * base,
                },
                Ramp {
                    along_y: true,
                    from: base,
                    to: base - reflect_len,
                    a0,
                    a1: 0.0,
                },
                reflect_len,
            ),
            Edge::Left => (
                Matrix3x2 {
                    m11: -1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    m31: 2.0 * base,
                    m32: 0.0,
                },
                Ramp {
                    along_y: false,
                    from: base,
                    to: base - reflect_len,
                    a0,
                    a1: 0.0,
                },
                reflect_len,
            ),
            Edge::Right => {
                let x = w - base;
                (
                    Matrix3x2 {
                        m11: -1.0,
                        m12: 0.0,
                        m21: 0.0,
                        m22: 1.0,
                        m31: 2.0 * x,
                        m32: 0.0,
                    },
                    Ramp {
                        along_y: false,
                        from: x,
                        to: x + reflect_len,
                        a0,
                        a1: 0.0,
                    },
                    reflect_len,
                )
            }
        }
    }

    pub(crate) fn render(&mut self) {
        self.layout = self.compute_layout();
        self.ensure_skin_bitmaps();
        self.ensure_effect_bitmaps();
        self.ensure_minimized_icon();
        let lay = self.layout.clone();
        let g = self.geom;
        let now = Instant::now();
        let peak = (g.zoom_size / g.size.max(1.0) - 1.0).max(0.0);
        let fx = self.cfg.effects.clone();
        let reveal = ease(self.reveal);
        // "Zoom" transition: icons grow out of the screen edge.
        let show_scale = if fx.show_effect == ShowEffect::Zoom {
            0.5 + 0.5 * reveal
        } else {
            1.0
        };

        let hovered_slot = if self.hovering {
            lay.hit(self.mouse_along)
        } else {
            None
        };
        let hover_amount = if self.cfg.icons.zoom_effect == ZoomEffect::None || peak <= 0.0 {
            if self.hovering { 1.0 } else { 0.0 }
        } else {
            self.zoom
        };
        let mode = self.cfg.style.label_mode;
        let hover_label = hovered_slot.filter(|&si| {
            mode == LabelMode::Hover
                && self.drag.is_none()
                && self.reveal > 0.99
                && self.ext_drag.as_ref().is_none_or(|e| matches!(e.at, DropAt::Onto(_)))
                && matches!(lay.order[si], SlotRef::Item(i) if !self.cfg.items[i].kind.is_divider() && !self.effects.contains_key(&i))
        });

        // Closing a drag gap shrinks the background before the icons finish
        // gliding. Include their actual slots (also the persistent label clips)
        // in last_dirty. The scroll viewport already clips its slots inside the bar.
        let (mut a0, mut a1) = (lay.bg_a0, lay.bg_a1);
        if self.gliding {
            let (lo, hi) = lay.scroll_range.unwrap_or((0, 0));
            for slot in lay.slots[..lo].iter().chain(&lay.slots[hi..]) {
                a0 = a0.min(slot.start);
                a1 = a1.max(slot.end());
            }
        }
        let glow_reach = if fx.glow_on() || self.cfg.behavior.click_effect == ClickEffect::Flash {
            g.zoom_size * 0.6
        } else {
            0.0
        };
        a0 -= 2.0 + glow_reach;
        a1 += 2.0 + glow_reach;
        if self.uses_glass() {
            let pad = self.glass_bmp.as_ref().map(|b| b.2).unwrap_or(0.0);
            a0 -= pad;
            a1 += pad;
        }
        if let Some(si) = hover_label {
            let c = lay.slots[si].center();
            let half = if g.edge.is_horizontal() {
                g.label_max_w * 0.5 + 8.0
            } else {
                g.label_h
            };
            a0 = a0.min(c - half);
            a1 = a1.max(c + half);
        }
        if self.drag.is_some() {
            a0 = a0.min(self.mouse_along - g.zoom_size);
            a1 = a1.max(self.mouse_along + g.zoom_size);
        }
        let mut dirty = self.band_rect(a0, a1);
        if let Some(prev) = self.last_dirty.replace(dirty) {
            dirty = RECT {
                left: dirty.left.min(prev.left),
                top: dirty.top.min(prev.top),
                right: dirty.right.max(prev.right),
                bottom: dirty.bottom.max(prev.bottom),
            };
        }
        let alpha = self.window_alpha();
        let full = self.full_present || alpha != self.last_alpha;
        if full {
            dirty = RECT {
                left: 0,
                top: 0,
                right: g.w,
                bottom: g.h,
            };
        }

        let mut surf = std::mem::replace(&mut self.gfx.surf, super::gfx::Surface::detached());
        let mut cv = surf.canvas();
        cv.clear(dirty);
        let mut icon_blur = Vec::new();

        if !self.offscreen && self.reveal <= 0.0 {
            self.live_glass.stop(self.hwnd);
        }
        if self.reveal > 0.0 {
            // Invisible (alpha 1/255) fill so the whole dock area receives the mouse.
            let hit = self.local_rectf(lay.bg_a0, lay.bg_a1, 0.0, lay.hover_top);
            cv.fill_rect(&hit, [0, 0, 0], 1.0 / 255.0);

            // Background.
            let bg_mode = self.effective_background();
            let bg_opacity = self.cfg.style.skin_opacity as f32 / 100.0;
            if !self.offscreen {
                let dst = self.local_rectf(
                    lay.bg_a0.round(),
                    lay.bg_a1.round(),
                    lay.c0.round(),
                    (lay.c0 + g.bg_thick).round(),
                );
                let capture = self.live_capture(dst, &lay, now);
                if let Some(image) = self.live_glass.prepare(self.hwnd, capture) {
                    cv.draw_bitmap(image, &dst, bg_opacity, None);
                }
            }
            cv.set_transform(self.skin_transform());
            let bg = self.bottom_space(lay.bg_a0, lay.bg_a1, lay.c0, lay.c0 + g.bg_thick);
            match bg_mode {
                DockBackground::None => {}
                DockBackground::Skin => {
                    if let (Some(ns), Some(bmp)) = (
                        &self.skin.background,
                        self.skin_bmps.as_ref().and_then(|b| b.0.as_ref()),
                    ) {
                        Self::draw_nine(&mut cv, bmp, ns.margins, bg, g.scale, bg_opacity);
                    }
                }
                DockBackground::Glass => {
                    if let Some((_, bmp, pad)) = &self.glass_bmp {
                        let side = (pad + self.glass_radius().ceil() + 2.0)
                            .min((bmp.width as f32 - 2.0) * 0.5);
                        let d = rectf(bg.left - pad, bg.top - pad, bg.right + pad, bg.bottom + pad);
                        Self::draw_nine(&mut cv, bmp, [side, 0.0, side, 0.0], d, 1.0, bg_opacity);
                        if !fx.lightweight && hover_amount > 0.0 {
                            let light = self.cfg.glass.highlight as f32 / 100.0;
                            shapes::glass_glint(
                                &mut cv,
                                bg,
                                self.glass_radius(),
                                self.mouse_along,
                                g.scale,
                                light * bg_opacity * hover_amount,
                            );
                        }
                    } else {
                        let r = 10.0 * g.scale;
                        cv.fill_round_rect(&bg, r, [22, 24, 30], 0.62 * bg_opacity);
                        cv.stroke_round_rect(&bg, r, [255, 255, 255], 0.22 * bg_opacity);
                    }
                }
            }

            // Clip region for the scrollable section only (fixed prefix/suffix are never clipped).
            let clip = lay
                .clip
                .map(|(c0, c1)| self.local_rectf(c0, c1, -g.thick, g.thick * 2.0));
            cv.set_transform(Matrix3x2::identity());

            // Separators and scroll boundaries (in skin space), fixed first then clipped scrollable.
            let sep_half = (g.size + (g.out[1] + g.out[3]) * 0.5) * 0.5;
            let sep_center = lay.base + g.size * 0.5;
            let sep_rgb = if self.uses_theme_colors() && !self.dark {
                [0, 0, 0]
            } else {
                [255, 255, 255]
            };
            let sep_alpha = if bg_mode == DockBackground::None {
                0.45
            } else {
                0.35 * bg_opacity
            };
            let bound_rgb = if self.uses_theme_colors() && !self.dark {
                [40, 120, 245]
            } else {
                [110, 175, 255]
            };
            for clipped_pass in [false, true] {
                if clipped_pass && clip.is_none() {
                    continue;
                }
                cv.set_transform(Matrix3x2::identity());
                cv.set_clip(if clipped_pass { clip.as_ref() } else { None });
                cv.set_transform(self.skin_transform());
                for (si, (slot, r)) in lay.slots.iter().zip(lay.order.iter()).enumerate() {
                    if lay.is_scrollable_slot(si) != clipped_pass {
                        continue;
                    }
                    if self.is_scroll_boundary(*r) {
                        if slot.len < 1.0 {
                            continue;
                        }
                        let p = lay.presence.get(si).copied().unwrap_or(1.0);
                        let c = slot.center();
                        let h = sep_half * 0.78;
                        let line =
                            self.bottom_space(c - 1.0, c + 1.0, sep_center - h, sep_center + h);
                        cv.fill_round_rect(&line, 1.0, bound_rgb, 0.58 * p);
                        continue;
                    }
                    if !self.is_separator(*r) {
                        continue;
                    }
                    let p = lay.presence.get(si).copied().unwrap_or(1.0);
                    let c = slot.center();
                    match (
                        &self.skin.separator,
                        self.skin_bmps.as_ref().and_then(|b| b.1.as_ref()),
                    ) {
                        (Some(sk), Some(bmp)) if bg_mode == DockBackground::Skin => {
                            let wdt = separator_width(sk.width, g.scale, slot);
                            let d = self.bottom_space(
                                c - wdt * 0.5,
                                c + wdt * 0.5,
                                sep_center - sep_half,
                                sep_center + sep_half,
                            );
                            Self::draw_nine(
                                &mut cv,
                                bmp,
                                [0.0, sk.margins[0], 0.0, sk.margins[1]],
                                d,
                                g.scale,
                                bg_opacity * p,
                            );
                        }
                        _ => {
                            let d = self.bottom_space(
                                c - 0.5,
                                c + 0.5,
                                sep_center - sep_half * 0.8,
                                sep_center + sep_half * 0.8,
                            );
                            cv.fill_rect(&d, sep_rgb, sep_alpha * p);
                        }
                    }
                }
            }
            cv.set_transform(Matrix3x2::identity());

            // Icons (fixed section unclipped, scrollable section clipped with edge fade).
            let onto = match &self.ext_drag {
                Some(e) => match e.at {
                    DropAt::Onto(i) => Some(i),
                    _ => None,
                },
                None => self.drag.as_ref().and_then(|d| d.onto),
            };
            let open_stack = self.stack_owner();
            let glow = if fx.glow_on() {
                self.glow_bmp.as_ref().map(|g| g.1.clone())
            } else {
                None
            };
            let flash_glow = self.glow_bmp.as_ref().map(|g| g.1.clone());
            let glow_strength = fx.glow_strength as f32 / 100.0;
            let mirror = if fx.reflection_on() {
                Some(self.mirror(lay.base))
            } else {
                None
            };
            for clipped_pass in [false, true] {
                if clipped_pass && clip.is_none() {
                    continue;
                }
                cv.set_clip(if clipped_pass { clip.as_ref() } else { None });
                for (si, (slot, r)) in lay.slots.iter().zip(lay.order.iter()).enumerate() {
                    if lay.is_scrollable_slot(si) != clipped_pass {
                        continue;
                    }
                    let pic = match *r {
                        SlotRef::Item(i) if !self.cfg.items[i].kind.is_divider() => Pic::Item(i),
                        SlotRef::Ghost(k) => {
                            match self.ghosts.get(k).and_then(|gh| gh.icon.as_ref()) {
                                Some(res) => Pic::Ghost(res, self.ghosts[k].separator),
                                None => continue,
                            }
                        }
                        SlotRef::Minimized => Pic::Minimized,
                        _ => continue,
                    };
                    if let Pic::Ghost(_, true) = pic {
                        continue;
                    }
                    if clipped_pass
                        && let Some((c0, c1)) = lay.clip
                        && (slot.end() < c0 - 1.0 || slot.start > c1 + 1.0)
                    {
                        continue;
                    }
                    let pose = self.icon_pose(&lay, si, now, show_scale);
                    let IconPose {
                        dst,
                        px,
                        opacity: op,
                        flash,
                        pulse,
                    } = pose;
                    let c = slot.center();
                    let (dcx, dcy) = ((dst.left + dst.right) * 0.5, (dst.top + dst.bottom) * 0.5);
                    if let Pic::Item(i) = pic {
                        if onto == Some(i) || open_stack == Some(i) {
                            let pad = 4.0 * g.scale;
                            let hl = rectf(
                                dst.left - pad,
                                dst.top - pad,
                                dst.right + pad,
                                dst.bottom + pad,
                            );
                            let a = if onto == Some(i) { 0.28 } else { 0.16 };
                            let rgb = if self.uses_theme_colors() && !self.dark {
                                [0, 0, 0]
                            } else {
                                [255, 255, 255]
                            };
                            cv.fill_round_rect(
                                &hl,
                                8.0 * g.scale,
                                rgb,
                                a * if rgb[0] == 0 { 0.5 } else { 1.0 },
                            );
                        }
                        // Glow behind the icon under the cursor.
                        if let Some(gb) = &glow
                            && hovered_slot == Some(si)
                            && hover_amount > 0.0
                        {
                            let gs = px * 1.8;
                            let gd = rectf(
                                dcx - gs * 0.5,
                                dcy - gs * 0.5,
                                dcx + gs * 0.5,
                                dcy + gs * 0.5,
                            );
                            cv.draw_bitmap(gb, &gd, glow_strength * hover_amount, None);
                        }
                        if flash > 0.0
                            && let Some(gb) = &flash_glow
                        {
                            let gs = px * 2.2;
                            let gd = rectf(
                                dcx - gs * 0.5,
                                dcy - gs * 0.5,
                                dcx + gs * 0.5,
                                dcy + gs * 0.5,
                            );
                            cv.draw_bitmap(gb, &gd, flash.min(1.0), None);
                        }
                        if let Some(t) = pulse {
                            let k = 1.0 + t * 0.9 * fx.launch_strength as f32 / 100.0;
                            let pd = self.local_rectf(
                                c - px * k * 0.5,
                                c + px * k * 0.5,
                                lay.base,
                                lay.base + px * k,
                            );
                            self.draw_pic(&mut cv, &pic, &pd, px * k, (1.0 - t) * 0.6, None);
                        }
                    }
                    let fade = if clipped_pass {
                        self.edge_fade(&lay, slot)
                    } else {
                        None
                    };
                    if let (Pic::Item(i), false) = (&pic, fx.lightweight) {
                        let style = self.cfg.items[*i]
                            .custom_background()
                            .unwrap_or(&self.cfg.icon_style);
                        if style.wants_blur() && op > 0.0 {
                            let hover = if hovered_slot == Some(si) {
                                hover_amount
                            } else {
                                0.0
                            };
                            let region = self.draw_plate_lens(&mut cv, style, &pose, fade, hover);
                            // The native blur window has no scroll clip. A partial
                            // plate must not blur a fixed neighbor or scroll button.
                            icon_blur.extend(region.filter(|r| {
                                !clipped_pass
                                    || clip.is_some_and(|v| {
                                        r.left >= v.left
                                            && r.top >= v.top
                                            && r.right <= v.right
                                            && r.bottom <= v.bottom
                                    })
                            }));
                        }
                    }
                    if let Some((m, ramp, _)) = mirror {
                        // Reflection toward the screen edge, mirrored at the base line.
                        cv.set_transform(m);
                        self.draw_pic(&mut cv, &pic, &dst, px, op, Some(ramp));
                        cv.set_transform(Matrix3x2::identity());
                    }
                    self.draw_pic(&mut cv, &pic, &dst, px, op, fade);
                    if let Pic::Item(i) = pic {
                        let label = mode == LabelMode::Always;
                        self.draw_dock_indicator(
                            &mut cv,
                            indicator::DockMark {
                                lay: &lay,
                                slot: si,
                                item: i,
                                icon: dst,
                                px,
                                opacity: op,
                                fade,
                                label,
                            },
                        );
                    }
                }
            }
            cv.set_clip(None);

            // Arrows / clickable buttons at the ends of a scrolled section.
            if lay.clip.is_some() {
                self.draw_scroll_hints(&mut cv, &lay);
            }

            // Item being dragged follows the cursor.
            if let Some(d) = &self.drag {
                let px = g.size + (g.zoom_size - g.size) * self.zoom;
                let c = self.mouse_along;
                let dst = self.local_rectf(c - px * 0.5, c + px * 0.5, lay.base, lay.base + px);
                let op = if d.off { 0.45 } else { 0.9 };
                let i = d.item;
                if self
                    .cfg
                    .items
                    .get(i)
                    .map(|it| it.kind.is_divider())
                    .unwrap_or(false)
                {
                    let sd = self.local_rectf(c - 1.0, c + 1.0, lay.base, lay.base + px);
                    cv.fill_rect(&sd, [255, 255, 255], op * 0.6);
                } else {
                    self.draw_pic(&mut cv, &Pic::Item(i), &dst, px, op, None);
                }
            }
        }

        // Persistent labels stay inside their icon's slot and scroll viewport.
        // A single hover label can use the full width, as in older versions.
        if mode == LabelMode::Always && self.reveal > 0.0 {
            for (si, slot) in lay.slots.iter().enumerate() {
                let SlotRef::Item(i) = lay.order[si] else {
                    continue;
                };
                if self.cfg.items[i].kind.is_divider() {
                    continue;
                }
                let (mut start, mut end) = (slot.start, slot.end());
                if lay.is_scrollable_slot(si)
                    && let Some((lo, hi)) = lay.clip
                {
                    start = start.max(lo);
                    end = end.min(hi);
                }
                if start >= end || end <= 0.0 || start >= g.along_len {
                    continue;
                }
                cv.set_clip(Some(&self.local_rectf(start, end, 0.0, g.thick)));
                self.draw_label(
                    &mut cv,
                    i,
                    slot.center(),
                    lay.base + g.size * slot.scale * show_scale,
                );
            }
            cv.set_clip(None);
        } else if let Some(si) = hover_label
            && let SlotRef::Item(i) = lay.order[si]
        {
            let slot = lay.slots[si];
            self.draw_label(&mut cv, i, slot.center(), lay.base + g.size * slot.scale);
        }

        self.gfx.surf = surf;
        self.icon_blur = icon_blur;
        if !self.offscreen {
            let pos = POINT { x: g.x, y: g.y };
            let dirty = if full { None } else { Some(dirty) };
            if let Err(e) = self.gfx.present(self.hwnd, pos, dirty, alpha) {
                crate::util::log(&format!("present failed: {e}"));
                self.full_present = true;
                if self.live_glass.active() {
                    // Retry once without the sampled layer; don't spin on a lost window.
                    self.live_glass.fail(self.hwnd);
                    self.needs_redraw = true;
                    self.update_backdrop(&lay);
                }
                return;
            }
            self.update_backdrop(&lay);
        }
        self.last_alpha = alpha;
        self.full_present = false;
    }

    fn draw_label(&mut self, cv: &mut Canvas, i: usize, c: f32, top: f32) {
        if let Some((mask, tw, th)) = self.label_layout(i) {
            let g = self.geom;
            let gap = 6.0 * g.scale;
            let (lx, ly) = match g.edge {
                Edge::Bottom | Edge::Top => {
                    let (l, t, _, _) =
                        self.canon_rect(c - tw * 0.5, c + tw * 0.5, top + gap, top + gap + th);
                    let l = l.clamp(2.0, (g.w as f32 - tw - 2.0).max(2.0));
                    (l, t)
                }
                Edge::Left | Edge::Right => {
                    let (l, t, _, _) =
                        self.canon_rect(c - th * 0.5, c + th * 0.5, top + gap, top + gap + tw);
                    let t = t.clamp(2.0, (g.h as f32 - th - 2.0).max(2.0));
                    (l, t)
                }
            };
            let (lx, ly) = (lx.round(), ly.round());
            let st = &self.cfg.style;
            let o = g.scale.round().max(1.0);
            if st.shadow_opacity > 0 {
                let a = st.shadow_opacity as f32 / 100.0;
                cv.draw_mask(
                    &mask,
                    lx + o,
                    ly + o * 2.0,
                    parse_color(&st.shadow_color),
                    a,
                );
            }
            if st.outline_opacity > 0 {
                let a = st.outline_opacity as f32 / 100.0;
                let rgb = parse_color(&st.outline_color);
                for (dx, dy) in [
                    (-1.0, -1.0),
                    (0.0, -1.0),
                    (1.0, -1.0),
                    (-1.0, 0.0),
                    (1.0, 0.0),
                    (-1.0, 1.0),
                    (0.0, 1.0),
                    (1.0, 1.0),
                ] {
                    cv.draw_mask(&mask, lx + dx * o, ly + dy * o, rgb, a);
                }
            }
            cv.draw_mask(&mask, lx, ly, parse_color(&st.font_color), 1.0);
        }
    }

    /// Keeps the blur window under the glass (only while the dock is fully shown).
    fn update_backdrop(&mut self, lay: &super::FrameLayout) {
        let dock_mode = self.cfg.glass.blur;
        // The sampled dock replaces only its own blur. Zoomed glass icons can
        // extend beyond it and still need the separate Windows blur underneath.
        let live = self.live_glass.dock_active();
        let want_dock_blur = !live && self.uses_glass() && dock_mode != BlurMode::None;
        let want_icon_blur = !self.icon_blur.is_empty();
        let on = !self.cfg.effects.lightweight
            && self.window_visible
            && self.reveal > 0.99
            && (want_dock_blur || want_icon_blur);
        if !on {
            self.backdrop.hide();
            return;
        }
        let g = self.geom;
        let (ox, oy) = (g.x as f32, g.y as f32);
        let mut regions = Vec::with_capacity(1 + self.icon_blur.len());
        let bar = self.local_rectf(lay.bg_a0, lay.bg_a1, lay.c0, lay.c0 + g.bg_thick);
        if want_dock_blur {
            let inset = 1.0;
            regions.push(BlurRegion {
                left: ox + bar.left + inset,
                top: oy + bar.top + inset,
                right: ox + bar.right - inset,
                bottom: oy + bar.bottom - inset,
                shape: BlurShape::Rounded((self.glass_radius() - inset).max(0.0)),
            });
        }
        regions.extend(
            self.icon_blur
                .iter()
                .filter(|r| {
                    !live
                        || r.left < bar.left
                        || r.top < bar.top
                        || r.right > bar.right
                        || r.bottom > bar.bottom
                })
                .map(|r| BlurRegion {
                    left: ox + r.left,
                    top: oy + r.top,
                    right: ox + r.right,
                    bottom: oy + r.bottom,
                    shape: r.shape,
                }),
        );
        let mode = if want_dock_blur {
            dock_mode
        } else {
            BlurMode::Blur
        };
        self.backdrop.update(mode, self.dark, &regions, self.hwnd);
    }

    /// Icons fade out toward an end of a scrolled dock that has more items beyond it.
    fn edge_fade(&self, lay: &super::FrameLayout, slot: &super::layout::Slot) -> Option<Ramp> {
        let (c0, c1) = lay.clip?;
        let fade = self.geom.size * 0.75;
        let along_y = !self.geom.edge.is_horizontal();
        if lay.more.1 && slot.end() > c1 - fade {
            Some(Ramp {
                along_y,
                from: c1 - fade,
                to: c1,
                a0: 1.0,
                a1: 0.0,
            })
        } else if lay.more.0 && slot.start < c0 + fade {
            Some(Ramp {
                along_y,
                from: c0 + fade,
                to: c0,
                a0: 1.0,
                a1: 0.0,
            })
        } else {
            None
        }
    }

    /// Clickable scroll buttons (when `scroll_buttons` is on) or visual chevron hints at
    /// the ends of the scrollable section.
    fn draw_scroll_hints(&mut self, cv: &mut Canvas, lay: &super::FrameLayout) {
        let g = self.geom;
        let Some((c0, c1)) = lay.clip else { return };
        let mid = lay.base + g.size * 0.5;
        let light_theme = self.uses_theme_colors() && !self.dark;

        if let (Some(prev), Some(next)) = (lay.btn_prev, lay.btn_next) {
            let hovered = if self.hovering {
                lay.hit_scroll_btn(self.mouse_along)
            } else {
                None
            };
            let pressed = self.scroll_hold.as_ref().map(|h| h.dir);
            let buttons = [
                (ScrollDir::Prev, lay.more.0, prev, false),
                (ScrollDir::Next, lay.more.1, next, true),
            ];
            for (dir, more, (a0, a1), forward) in buttons {
                let span = (a1 - a0).max(16.0);
                let bw = (span - 4.0 * g.scale).clamp(16.0, g.size * 0.72);
                let bh = (g.size * 0.72).clamp(22.0, g.size);
                let cx = (a0 + a1) * 0.5;
                let plate =
                    self.local_rectf(cx - bw * 0.5, cx + bw * 0.5, mid - bh * 0.5, mid + bh * 0.5);
                let r = (bw.min(bh) * 0.45).max(4.0);
                let is_pressed = more && pressed == Some(dir);
                let is_hovered = more && hovered == Some(dir);
                let (plate_rgb, plate_a, icon_rgb, icon_a) = if is_pressed {
                    ([40, 120, 245], 0.92, [255, 255, 255], 1.0)
                } else if is_hovered {
                    if light_theme {
                        ([255, 255, 255], 0.94, [24, 28, 38], 1.0)
                    } else {
                        ([62, 70, 88], 0.92, [255, 255, 255], 1.0)
                    }
                } else if more {
                    if light_theme {
                        ([255, 255, 255], 0.72, [40, 42, 50], 0.95)
                    } else {
                        ([28, 32, 42], 0.76, [255, 255, 255], 0.95)
                    }
                } else if light_theme {
                    ([255, 255, 255], 0.25, [40, 42, 50], 0.28)
                } else {
                    ([28, 32, 42], 0.28, [255, 255, 255], 0.26)
                };
                cv.fill_round_rect(&plate, r, plate_rgb, plate_a);
                let rim_rgb = if light_theme {
                    [40, 50, 70]
                } else {
                    [255, 255, 255]
                };
                cv.stroke_round_rect(
                    &plate,
                    r,
                    rim_rgb,
                    if is_hovered || is_pressed { 0.35 } else { 0.16 },
                );
                let icon_px = (bw.min(bh) * 0.62).round().max(10.0);
                if let Some(bmp) = self.chevron(forward, icon_px as u32, icon_rgb) {
                    let k = icon_px * 0.5;
                    let d = self.local_rectf(cx - k, cx + k, mid - k, mid + k);
                    cv.draw_bitmap(&bmp, &d, icon_a, None);
                }
            }
            return;
        }

        let px = (g.size * 0.4).round().max(10.0);
        let active_dir = self.cursor_scroll_dir().map(|(d, _)| d);
        let (plate_rgb, rgb) = if light_theme {
            ([255, 255, 255], [40, 42, 50])
        } else {
            ([24, 26, 32], [255, 255, 255])
        };
        for (dir, more, at, forward) in [
            (ScrollDir::Prev, lay.more.0, c0, false),
            (ScrollDir::Next, lay.more.1, c1, true),
        ] {
            if !more {
                continue;
            }
            let active = active_dir == Some(dir);
            let (p_rgb, i_rgb, scale) = if active {
                ([40, 120, 245], [255, 255, 255], 1.15)
            } else {
                (plate_rgb, rgb, 1.0)
            };
            let sz = px * scale;
            let Some(bmp) = self.chevron(forward, (sz * 0.7).round() as u32, i_rgb) else {
                continue;
            };
            let a = if forward {
                at - sz * 0.6
            } else {
                at + sz * 0.6
            };
            let plate =
                self.local_rectf(a - sz * 0.5, a + sz * 0.5, mid - sz * 0.5, mid + sz * 0.5);
            cv.fill_round_rect(&plate, sz * 0.5, p_rgb, if active { 0.92 } else { 0.78 });
            let k = sz * 0.35;
            let d = self.local_rectf(a - k, a + k, mid - k, mid + k);
            cv.draw_bitmap(&bmp, &d, 1.0, None);
        }
    }

    /// A chevron pointing along the dock toward its end (`forward`) or its start.
    fn chevron(&mut self, forward: bool, px: u32, rgb: [u8; 3]) -> Option<Bmp> {
        let horizontal = self.geom.edge.is_horizontal();
        let key = format!("chevron|{forward}|{horizontal}|{px}|{rgb:?}");
        if let Some(b) = self.stack_icons.get(&key) {
            return b.clone();
        }
        let path = match (horizontal, forward) {
            (true, true) => "M9 5l7 7-7 7",
            (true, false) => "M15 5l-7 7 7 7",
            (false, true) => "M5 9l7 7 7-7",
            (false, false) => "M5 15l7-7 7 7",
        };
        let svg = format!(
            r#"<svg viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        );
        let bmp = crate::vector::render_svg(&svg, px, Some(rgb)).map(|img| {
            let mut bgra = img.pixels;
            for p in bgra.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
            Rc::new(Bitmap::from_bgra(img.width, img.height, &bgra))
        });
        self.stack_icons.insert(key, bmp.clone());
        bmp
    }

    fn ensure_minimized_icon(&mut self) {
        let count = self.running.minimized_count();
        if count == 0 {
            self.minimized_icon = None;
            return;
        }
        let px = self.geom.size.round().max(24.0) as u32;
        if self
            .minimized_icon
            .as_ref()
            .is_some_and(|(s, n, _)| *s == px && *n == count)
        {
            return;
        }
        self.minimized_icon = Some((
            px,
            count,
            Rc::new(indicator::minimized_icon(px as f32, count)),
        ));
    }

    fn draw_pic(
        &self,
        cv: &mut Canvas,
        pic: &Pic,
        dst: &RectF,
        px: f32,
        opacity: f32,
        ramp: Option<Ramp>,
    ) {
        if let Pic::Minimized = pic {
            if let Some((_, _, bmp)) = &self.minimized_icon {
                cv.draw_bitmap_ramp(bmp, dst, opacity.clamp(0.0, 1.0), None, ramp);
            }
            return;
        }
        let (res, alt) = match pic {
            Pic::Item(i) => match self.icons.get(*i) {
                Some(Some(res)) => (
                    res,
                    self.cfg.items[*i].kind == ItemKind::RecycleBin && self.recycle_full,
                ),
                _ => return,
            },
            Pic::Ghost(res, _) => (*res, false),
            Pic::Minimized => return,
        };
        let size = self.geom.size;
        let near_base = (px - size).abs() < 0.5;
        let pick = |small: &Option<Bmp>, large: &Option<Bmp>| -> Option<Bmp> {
            if near_base || px < size {
                small.clone().or(large.clone())
            } else {
                large.clone().or(small.clone())
            }
        };
        let bmp = if alt {
            pick(&res.alt_small, &res.alt_large).or_else(|| pick(&res.small, &res.large))
        } else {
            pick(&res.small, &res.large)
        };
        let Some(bmp) = bmp else { return };
        // Keep the aspect ratio inside the square slot.
        let (bw, bh) = bmp.size();
        let k = dst.width().abs() / bw.max(bh);
        let (w, h) = (bw * k, bh * k);
        let cx = (dst.left + dst.right) * 0.5;
        let cy = (dst.top + dst.bottom) * 0.5;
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
        cv.draw_bitmap_ramp(&bmp, &d, opacity.clamp(0.0, 1.0), None, ramp);
    }
}

#[cfg(test)]
mod separator_tests {
    use super::*;
    use crate::dock::layout::{AxisMap, ZoomParams};

    #[test]
    fn skin_separator_keeps_rest_width_under_bubble_zoom() {
        let params = ZoomParams {
            size: 64.0,
            zoom_size: 184.0,
            zoom_width: 4.0,
            effect: ZoomEffect::Bubble,
        };
        let axis = AxisMap::new((0.0, 288.0), &params, Some(144.0), 1.0, 0.5);
        let slot = axis.map_slot(128.0, 32.0);
        assert!(slot.scale > 2.0);
        for (width, dpi, expected) in [(20.0, 1.0, 20.0), (4.0, 1.5, 6.0), (64.0, 1.0, 32.0)] {
            assert!((separator_width(width, dpi, &slot) - expected).abs() < 0.001);
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use std::path::Path;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{Config, Item, tests::file_at};
    use crate::dock::state::Drag;
    use crate::util::ComGuard;

    #[test]
    #[ignore = "Offscreen Windows rendering with DirectWrite and WIC"]
    fn drag_off_clears_gliding_icons_and_labels() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for (edge, scrolling) in Edge::ALL
            .into_iter()
            .flat_map(|edge| [(edge, false), (edge, true)])
        {
            let mut cfg = Config::default();
            cfg.position.edge = edge;
            cfg.icons.size = 76;
            cfg.icons.zoom_size = 106;
            cfg.icons.spacing = 10;
            cfg.style.label_mode = LabelMode::Always;
            cfg.items = (0..7)
                .map(|i| Item {
                    kind: ItemKind::Quit,
                    title: format!("Exit {i}"),
                    ..Default::default()
                })
                .collect();
            if scrolling {
                cfg.items.insert(2, Item::scroll_boundary());
                cfg.items.insert(7, Item::scroll_boundary());
                cfg.icons.max_visible = 2;
            }
            // No window, configuration I/O, input injection or real-time animation.
            let mut dock = Dock::new(HWND::default(), cfg, file_at(Path::new("")), true).unwrap();
            dock.reveal = 1.0;
            dock.render();
            assert_eq!(dock.layout.clip.is_some(), scrolling);
            let start = dock.layout.slots[0].start;
            dock.mouse_along = dock.layout.slots[1].center();
            if scrolling {
                dock.scroll = dock.layout.scroll_max * 0.5;
                dock.hovering = true;
                dock.zoom = 1.0;
            }
            dock.drag = Some(Drag {
                item: 1,
                insert: 1,
                off: true,
                onto: None,
            });
            // The gap has closed, but the following icons still have their old offsets.
            for (i, &id) in dock.ids.iter().enumerate().skip(2) {
                dock.content_pos
                    .insert(id, dock.layout.slots[i].start - start);
            }
            dock.gliding = true;
            dock.render();
            assert!(dock.layout.slots.last().unwrap().end() > dock.layout.bg_a1);

            dock.drag = None;
            dock.instant_change = true;
            let mut edited = dock.cfg.clone();
            edited.items.remove(1);
            dock.apply_config(edited);
            dock.content_pos.clear();
            dock.gliding = false;
            dock.hovering = false;
            dock.zoom = 0.0;
            assert!(!dock.full_present);
            dock.render();
            let partial = dock.gfx.pixels().to_vec();
            assert!(partial.iter().any(|&b| b != 0));
            dock.full_present = true;
            dock.render();
            let (actual, _) = partial.as_chunks::<4>();
            let (expected, _) = dock.gfx.pixels().as_chunks::<4>();
            assert_eq!(actual.len(), expected.len());
            let different = actual.iter().zip(expected).filter(|(a, b)| a != b).count();
            assert_eq!(
                different, 0,
                "{edge:?}, scrolling={scrolling}: stale pixels after drag-off"
            );
        }
    }
}
