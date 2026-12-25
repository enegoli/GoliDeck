//! Drawing of one dock frame.
//!
//! Static highlights and glyphs are cached; live glass samples the scene beneath them.

pub(super) mod indicator;
mod lens;

use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;
use windows_numerics::Matrix3x2;

use super::gfx::{Bitmap, Canvas, Mask, Ramp, RectF, rectf};
use super::glass::{BlurRegion, BlurShape};
use super::layout::Slot;
use super::motion::Pane;
use super::{Bmp, Dock, DropAt, FrameLayout, ScrollDir, SlotRef, ease, shapes};
use crate::config::{
    BlurMode, ClickEffect, DockBackground, Edge, IconShape, IconStyle, ItemKind, LabelMode,
    ShowEffect, ZoomEffect, parse_color, try_parse_color,
};
use lens::IconPose;

/// How long the picture of an unchanged dock is kept. Short pauses of the mouse over the
/// dock should not make it start over.
const KEEP_PICTURE: Duration = Duration::from_secs(3);

fn separator_width(image_width: f32, dpi_scale: f32, slot: &Slot) -> f32 {
    // Keep the moving slot center, but cap even wide skins at the unzoomed slot width.
    let rest_width = slot.len / slot.scale.max(1.0);
    (image_width * dpi_scale).min(rest_width).max(1.0)
}

/// The area of the plate of an icon or a widget for the desktop blur, kept a little inside
/// the plate's antialiased edge.
fn plate_blur_region(style: &IconStyle, plate: shapes::Plate) -> Option<BlurRegion> {
    let (h, wide) = (plate.h, plate.stretch > 0.0);
    let (half, shape) = match style.shape {
        IconShape::None => return None,
        IconShape::Square => (h, BlurShape::Rounded(h * 0.04)),
        IconShape::Rounded => (
            h,
            BlurShape::Rounded(h * 2.0 * (style.corner as f32 / 100.0).min(0.5)),
        ),
        IconShape::Squircle => (h, BlurShape::Rounded(h * 0.44)),
        // The ends of a wide one are half circles.
        IconShape::Circle if wide => (h, BlurShape::Rounded(h - 0.75)),
        IconShape::Circle => (h, BlurShape::Ellipse),
        // The circle inside the hexagon (it touches all six sides).
        IconShape::Hexagon if wide => (h * 0.866, BlurShape::Rounded(h * 0.8)),
        IconShape::Hexagon => (h * 0.866, BlurShape::Ellipse),
        IconShape::Diamond if wide => (h * 0.6, BlurShape::Rounded(h * 0.3)),
        IconShape::Diamond => (h, BlurShape::Diamond(h * 0.1)),
    };
    let half = half - 0.75;
    (half > 1.0).then_some(BlurRegion {
        left: plate.cx - half - plate.stretch,
        top: plate.cy - half,
        right: plate.cx + half + plate.stretch,
        bottom: plate.cy + half,
        shape,
    })
}

/// Picture of an item to draw in a slot.
enum Pic<'a> {
    Item(usize),
    Ghost(&'a super::IconRes),
    Minimized,
}

/// What the pointer does to a frame.
struct Hover {
    slot: Option<usize>,
    /// How far the effects on that slot have come in (0..1).
    amount: f32,
    /// The slot whose label is shown because of the pointer.
    label: Option<usize>,
}

/// The text of a notice, and the plate behind it.
struct NoticeText {
    mask: Rc<Mask>,
    plate: RectF,
    pad: f32,
}

/// The slots are drawn in two passes: the fixed ones first, then those that scroll
/// inside `clip` (if the scrollable section is longer than its place).
fn slot_passes(clip: Option<&RectF>) -> impl Iterator<Item = Option<&RectF>> {
    std::iter::once(None).chain(clip.map(Some))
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

    /// Dark lines and highlights on a light background instead of light ones on a dark one.
    pub(crate) fn light_theme(&self) -> bool {
        self.uses_theme_colors() && !self.dark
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
        let title = self.cfg.item_title(self.cfg.items.get(idx)?);
        // Trim at the resting slot width, so zooming never invalidates the cached mask.
        let g = self.geom;
        let max_w = if self.cfg.style.label_mode == LabelMode::Always && g.edge.is_horizontal() {
            (g.size * self.item_aspect(idx) + g.spacing - 4.0 * g.scale).max(1.0)
        } else {
            g.label_max_w
        };
        let entry = self.text_mask(&title, max_w)?;
        self.label_cache.insert(idx, entry.clone());
        Some(entry)
    }

    /// One line of text in the font of the labels: (mask, width, height).
    fn text_mask(&self, text: &str, max_w: f32) -> Option<(Rc<Mask>, f32, f32)> {
        let fmt = self.text_format.as_ref()?;
        let text: Vec<u16> = text.replace(['\r', '\n'], " ").encode_utf16().collect();
        unsafe {
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&text, fmt, max_w, 1000.0)
                .ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mask = Rc::new(self.gfx.rasterize(&layout)?);
            Some((mask, m.width.min(max_w), m.height))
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

    /// The transform that mirrors across the icons' base line toward the screen edge,
    /// and how the reflection fades out there.
    fn mirror(&self, base: f32) -> (Matrix3x2, Ramp) {
        let g = &self.geom;
        let fx = &self.cfg.effects;
        let along_y = g.edge.is_horizontal();
        // Device position of the base line, and the direction of the screen edge.
        let (from, direction) = match g.edge {
            Edge::Bottom => (g.h as f32 - base, 1.0),
            Edge::Right => (g.w as f32 - base, 1.0),
            Edge::Top | Edge::Left => (base, -1.0),
        };
        let mut m = Matrix3x2::identity();
        if along_y {
            (m.m22, m.m32) = (-1.0, 2.0 * from);
        } else {
            (m.m11, m.m31) = (-1.0, 2.0 * from);
        }
        let ramp = Ramp {
            along_y,
            from,
            to: from + direction * (g.size * fx.reflection_size as f32 / 100.0),
            a0: fx.reflection_opacity as f32 / 100.0,
            a1: 0.0,
        };
        (m, ramp)
    }

    /// Frees the picture of the dock, which is as long as the screen edge, once nothing has
    /// changed for a while. Windows keeps showing the last frame; `render` starts from a
    /// transparent picture again, like the parts of the old one outside the drawn band.
    pub(super) fn free_idle_picture(&mut self, now: Instant) {
        if !self.wants_frame() && now.duration_since(self.last_render) >= KEEP_PICTURE {
            self.gfx.surf.free();
        }
    }

    /// Draws the frame for the current state and shows it.
    pub(crate) fn render(&mut self) {
        self.last_render = Instant::now();
        if let Err(e) = self.gfx.ensure_size(self.geom.w, self.geom.h) {
            crate::util::log(&format!("no memory for the picture: {e}"));
            self.full_present = true;
            self.finish_transition();
            return;
        }
        let now = Instant::now();
        let mut transition = self.transition.take();
        self.layout = match &transition {
            Some(t) => t.layout(now),
            None => self.compute_layout(),
        };
        self.ensure_skin_bitmaps();
        self.ensure_effect_bitmaps();
        self.ensure_minimized_icon();
        let lay = self.layout.clone();
        // "Zoom" transition: icons grow out of the screen edge.
        let show_scale = if self.cfg.effects.show_effect == ShowEffect::Zoom {
            0.5 + 0.5 * ease(self.reveal)
        } else {
            1.0
        };
        let hover = self.frame_hover(&lay);
        // It would cover the dock where that turns around, and comes up right after.
        let turning = transition.as_ref().is_some_and(|t| t.whole());
        let notice = if turning { None } else { self.notice_text(&lay) };
        let alpha = self.window_alpha();
        let full = self.full_present || alpha != self.last_alpha;
        let moving = transition.as_ref().map(|t| t.extent());
        let dirty = self.dirty_band(&lay, hover.label, notice.as_ref(), moving, full);

        let mut surf = std::mem::replace(&mut self.gfx.surf, super::gfx::Surface::detached());
        let mut cv = surf.canvas();
        cv.clear(dirty);
        self.icon_blur.clear();
        if self.reveal > 0.0 {
            // Invisible (alpha 1/255) fill so the whole dock area receives the mouse.
            let hit = self.local_rectf(lay.bg_a0, lay.bg_a1, 0.0, lay.hover_top);
            cv.fill_rect(&hit, [0, 0, 0], 1.0 / 255.0);
        }
        if let Some(t) = transition.as_ref().filter(|t| t.whole()) {
            t.draw_dock(&mut cv, now);
        } else if self.reveal > 0.0 {
            self.draw_live_glass(&mut cv, &lay, now);
            self.draw_background(&mut cv, &lay, hover.amount);
            // Only the scrollable section is clipped, not the fixed items around it.
            let g = self.geom;
            let clip = lay
                .clip
                .map(|(c0, c1)| self.local_rectf(c0, c1, -g.thick, g.thick * 2.0));
            self.draw_dividers(&mut cv, &lay, clip.as_ref());
            self.icon_blur = self.draw_icons(&mut cv, &lay, &hover, clip.as_ref(), show_scale, now);
            self.draw_scroll_hints(&mut cv, &lay);
            self.draw_dragged_item(&mut cv, &lay);
            self.draw_labels(&mut cv, &lay, hover.label, show_scale);
            if let Some(t) = &mut transition {
                t.draw_middle(&mut cv, &g, now);
            }
        } else if !self.offscreen {
            self.live_glass.stop(self.hwnd);
        }
        if let Some(notice) = &notice {
            self.draw_notice(&mut cv, notice);
        }
        self.gfx.surf = surf;
        let panes = transition.as_ref().filter(|t| t.whole()).map(|t| t.panes(now));
        self.transition = transition;

        if !self.offscreen {
            let pos = POINT { x: self.geom.x, y: self.geom.y };
            let dirty = if full { None } else { Some(dirty) };
            if let Err(e) = self.gfx.present(self.hwnd, pos, dirty, alpha) {
                crate::util::log(&format!("present failed: {e}"));
                self.full_present = true;
                if self.live_glass.active() {
                    // Retry once without the sampled layer; don't spin on a lost window.
                    self.live_glass.fail(self.hwnd);
                    self.needs_redraw = true;
                    self.update_backdrop(&lay, panes);
                }
                return;
            }
            self.update_backdrop(&lay, panes);
        }
        self.last_alpha = alpha;
        self.full_present = false;
    }

    /// Draws the dock at rest as it is without the pointer: the picture of a deck for a
    /// transition. Without `bar` only the items of the layout.
    pub(super) fn paint(&mut self, cv: &mut Canvas, lay: &FrameLayout, bar: bool, now: Instant) {
        self.ensure_skin_bitmaps();
        self.ensure_effect_bitmaps();
        self.ensure_minimized_icon();
        let hover = Hover { slot: None, amount: 0.0, label: None };
        let hovering = std::mem::replace(&mut self.hovering, false);
        if bar {
            self.draw_background(cv, lay, 0.0);
        }
        let g = self.geom;
        let clip = lay.clip.map(|(c0, c1)| self.local_rectf(c0, c1, -g.thick, g.thick * 2.0));
        self.draw_dividers(cv, lay, clip.as_ref());
        self.draw_icons(cv, lay, &hover, clip.as_ref(), 1.0, now);
        self.draw_scroll_hints(cv, lay);
        self.draw_labels(cv, lay, None, 1.0);
        self.hovering = hovering;
    }

    /// The labels are always there, on the side of the icons away from the screen edge.
    pub(super) fn shows_all_labels(&self) -> bool {
        self.cfg.style.label_mode == LabelMode::Always && self.geom.edge.is_horizontal()
    }

    fn frame_hover(&self, lay: &FrameLayout) -> Hover {
        let slot = self.hovering.then(|| lay.hit(self.mouse_along)).flatten();
        let grows = self.cfg.icons.zoom_effect != ZoomEffect::None
            && self.geom.zoom_size / self.geom.size.max(1.0) > 1.0;
        let amount = if grows { self.zoom } else { self.hovering as u8 as f32 };
        let label = slot.filter(|&si| {
            self.cfg.style.label_mode == LabelMode::Hover
                && self.notice.is_none()
                && self.panel.is_none()
                && self.drag.is_none()
                && self.reveal > 0.99
                && self.ext_drag.as_ref().is_none_or(|e| matches!(e.at, DropAt::Onto(_)))
                && matches!(lay.order[si], SlotRef::Item(i) if !self.cfg.items[i].kind.is_divider() && !self.effects.contains_key(&i))
        });
        Hover { slot, amount, label }
    }

    /// The part of the window that this frame or the one before it draws on.
    fn dirty_band(
        &mut self,
        lay: &FrameLayout,
        hover_label: Option<usize>,
        notice: Option<&NoticeText>,
        moving: Option<(f32, f32)>,
        full: bool,
    ) -> RECT {
        let g = self.geom;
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
        let mut reach = 2.0;
        if self.cfg.effects.glow_on() || self.cfg.behavior.click_effect == ClickEffect::Flash {
            reach += g.zoom_size * 0.6;
        }
        if self.uses_glass() {
            reach += self.glass_bmp.as_ref().map_or(0.0, |b| b.2);
        }
        a0 -= reach;
        a1 += reach;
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
        if let Some(n) = notice {
            let (lo, hi) = if g.edge.is_horizontal() {
                (n.plate.left, n.plate.right)
            } else {
                (n.plate.top, n.plate.bottom)
            };
            a0 = a0.min(lo - 1.0);
            a1 = a1.max(hi + 1.0);
        }
        if let Some((lo, hi)) = moving {
            a0 = a0.min(lo);
            a1 = a1.max(hi);
        }
        if let Some(drag) = &self.drag {
            let reach = g.zoom_size * self.item_aspect(drag.item);
            a0 = a0.min(self.mouse_along - reach);
            a1 = a1.max(self.mouse_along + reach);
        }
        let now = self.band_rect(a0, a1);
        let before = self.last_dirty.replace(now).unwrap_or(now);
        if full {
            return RECT { left: 0, top: 0, right: g.w, bottom: g.h };
        }
        RECT {
            left: now.left.min(before.left),
            top: now.top.min(before.top),
            right: now.right.max(before.right),
            bottom: now.bottom.max(before.bottom),
        }
    }

    fn background_opacity(&self) -> f32 {
        self.cfg.style.skin_opacity as f32 / 100.0
    }

    /// The desktop refracted by the glass, if that is on and available.
    fn draw_live_glass(&mut self, cv: &mut Canvas, lay: &FrameLayout, now: Instant) {
        if self.offscreen {
            return;
        }
        let dst = self.local_rectf(
            lay.bg_a0.round(),
            lay.bg_a1.round(),
            lay.c0.round(),
            (lay.c0 + self.geom.bg_thick).round(),
        );
        let capture = self.live_capture(dst, lay, now);
        let opacity = self.background_opacity();
        if let Some(image) = self.live_glass.prepare(self.hwnd, capture) {
            cv.draw_bitmap(image, &dst, opacity, None);
        }
    }

    /// The desktop as it was refracted last. A moving picture of the dock takes it along.
    pub(super) fn draw_last_live_glass(&self, cv: &mut Canvas, lay: &FrameLayout) {
        if let Some(image) = self.live_glass.last_image() {
            let c1 = (lay.c0 + self.geom.bg_thick).round();
            let dst = self.local_rectf(lay.bg_a0.round(), lay.bg_a1.round(), lay.c0.round(), c1);
            cv.draw_bitmap(image, &dst, self.background_opacity(), None);
        }
    }

    fn draw_background(&self, cv: &mut Canvas, lay: &FrameLayout, hover_amount: f32) {
        let g = self.geom;
        let opacity = self.background_opacity();
        cv.set_transform(self.skin_transform());
        let bg = self.bottom_space(lay.bg_a0, lay.bg_a1, lay.c0, lay.c0 + g.bg_thick);
        match self.effective_background() {
            DockBackground::None => {}
            DockBackground::Skin => {
                if let (Some(ns), Some(bmp)) = (
                    &self.skin.background,
                    self.skin_bmps.as_ref().and_then(|b| b.0.as_ref()),
                ) {
                    Self::draw_nine(cv, bmp, ns.margins, bg, g.scale, opacity);
                }
            }
            DockBackground::Glass => {
                if let Some((_, bmp, pad)) = &self.glass_bmp {
                    let side = (pad + self.glass_radius().ceil() + 2.0)
                        .min((bmp.width as f32 - 2.0) * 0.5);
                    let d = rectf(bg.left - pad, bg.top - pad, bg.right + pad, bg.bottom + pad);
                    Self::draw_nine(cv, bmp, [side, 0.0, side, 0.0], d, 1.0, opacity);
                    if !self.cfg.effects.lightweight && hover_amount > 0.0 {
                        let light = self.cfg.glass.highlight as f32 / 100.0;
                        shapes::glass_glint(
                            cv,
                            bg,
                            self.glass_radius(),
                            self.mouse_along,
                            g.scale,
                            light * opacity * hover_amount,
                        );
                    }
                } else {
                    let r = 10.0 * g.scale;
                    cv.fill_round_rect(&bg, r, [22, 24, 30], 0.62 * opacity);
                    cv.stroke_round_rect(&bg, r, [255, 255, 255], 0.22 * opacity);
                }
            }
        }
        cv.set_transform(Matrix3x2::identity());
    }

    /// Separators and the boundaries of the scrollable section.
    fn draw_dividers(&self, cv: &mut Canvas, lay: &FrameLayout, clip: Option<&RectF>) {
        let g = self.geom;
        let mode = self.effective_background();
        let opacity = self.background_opacity();
        let half = (g.size + (g.out[1] + g.out[3]) * 0.5) * 0.5;
        let center = lay.base + g.size * 0.5;
        let (line_rgb, bound_rgb) = if self.light_theme() {
            ([0, 0, 0], [40, 120, 245])
        } else {
            ([255, 255, 255], [110, 175, 255])
        };
        let line_alpha = if mode == DockBackground::None {
            0.45
        } else {
            0.35 * opacity
        };
        let image = self
            .skin
            .separator
            .as_ref()
            .zip(self.skin_bmps.as_ref().and_then(|b| b.1.as_ref()))
            .filter(|_| mode == DockBackground::Skin);
        for pass in slot_passes(clip) {
            cv.set_clip(pass);
            cv.set_transform(self.skin_transform());
            for (si, (slot, &r)) in lay.slots.iter().zip(&lay.order).enumerate() {
                if lay.is_scrollable_slot(si) != pass.is_some() {
                    continue;
                }
                let p = lay.presence.get(si).copied().unwrap_or(1.0);
                let c = slot.center();
                let area = |half_width: f32, half: f32| {
                    self.bottom_space(c - half_width, c + half_width, center - half, center + half)
                };
                if self.is_scroll_boundary(r) {
                    if slot.len >= 1.0 {
                        cv.fill_round_rect(&area(1.0, half * 0.78), 1.0, bound_rgb, 0.58 * p);
                    }
                } else if !self.is_separator(r) {
                    continue;
                } else if let Some((sep, bmp)) = image {
                    let margins = [0.0, sep.margins[0], 0.0, sep.margins[1]];
                    let dst = area(separator_width(sep.width, g.scale, slot) * 0.5, half);
                    Self::draw_nine(cv, bmp, margins, dst, g.scale, opacity * p);
                } else {
                    cv.fill_rect(&area(0.5, half * 0.8), line_rgb, line_alpha * p);
                }
            }
            cv.set_transform(Matrix3x2::identity());
        }
        cv.set_clip(None);
    }

    fn slot_pic(&self, r: SlotRef) -> Option<Pic<'_>> {
        match r {
            SlotRef::Item(i) => (!self.cfg.items[i].kind.is_divider()).then_some(Pic::Item(i)),
            SlotRef::Ghost(k) => {
                let ghost = self.ghosts.get(k).filter(|g| !g.separator)?;
                ghost.icon.as_ref().map(Pic::Ghost)
            }
            SlotRef::Minimized => Some(Pic::Minimized),
            SlotRef::Gap => None,
        }
    }

    /// Draws the icons with everything that belongs to them. Returns the areas where the
    /// desktop behind their plates is to be blurred.
    fn draw_icons(
        &self,
        cv: &mut Canvas,
        lay: &FrameLayout,
        hover: &Hover,
        clip: Option<&RectF>,
        show_scale: f32,
        now: Instant,
    ) -> Vec<BlurRegion> {
        let fx = &self.cfg.effects;
        let mirror = fx.reflection_on().then(|| self.mirror(lay.base));
        let label = self.cfg.style.label_mode == LabelMode::Always;
        let mut blur = Vec::new();
        for pass in slot_passes(clip) {
            cv.set_clip(pass);
            for (si, (slot, &r)) in lay.slots.iter().zip(&lay.order).enumerate() {
                if lay.is_scrollable_slot(si) != pass.is_some() {
                    continue;
                }
                let Some(pic) = self.slot_pic(r) else { continue };
                if pass.is_some()
                    && let Some((c0, c1)) = lay.clip
                    && (slot.end() < c0 - 1.0 || slot.start > c1 + 1.0)
                {
                    continue;
                }
                let pose = self.icon_pose(lay, si, now, show_scale);
                let IconPose { dst, px, opacity, .. } = pose;
                let fade = pass.and_then(|_| self.edge_fade(lay, slot));
                let amount = if hover.slot == Some(si) { hover.amount } else { 0.0 };
                if let Pic::Item(i) = pic {
                    self.draw_behind_icon(cv, lay, si, i, &pose, amount);
                    let (style, plate) = self.plate_of(i, &dst);
                    if !fx.lightweight && style.wants_blur() && opacity > 0.0 {
                        let region = self.draw_plate_lens(cv, style, plate, &pose, fade, amount);
                        // The native blur window has no scroll clip. A partial
                        // plate must not blur a fixed neighbor or scroll button.
                        blur.extend(region.filter(|r| {
                            pass.is_none_or(|v| {
                                r.left >= v.left
                                    && r.top >= v.top
                                    && r.right <= v.right
                                    && r.bottom <= v.bottom
                            })
                        }));
                    }
                }
                if let Some((m, ramp)) = mirror {
                    cv.set_transform(m);
                    self.draw_pic(cv, &pic, &dst, px, opacity, Some(ramp));
                    cv.set_transform(Matrix3x2::identity());
                }
                self.draw_pic(cv, &pic, &dst, px, opacity, fade);
                if let Pic::Item(item) = pic {
                    let mark = indicator::DockMark {
                        lay,
                        slot: si,
                        item,
                        icon: dst,
                        px,
                        opacity,
                        fade,
                        label,
                    };
                    self.draw_dock_indicator(cv, mark);
                }
            }
        }
        cv.set_clip(None);
        blur
    }

    /// The background of the item that is drawn into `dst`, and where it lies: that of a
    /// widget, an icon's own one or that of all icons.
    pub(super) fn plate_of(&self, item: usize, dst: &RectF) -> (&IconStyle, shapes::Plate) {
        if let Some(tile) = self.icons.get(item).and_then(|r| r.as_ref()?.tile.as_ref()) {
            return (&tile.style, shapes::Plate::tile(dst));
        }
        let style = self.cfg.items[item].custom_background().unwrap_or(&self.cfg.icon_style);
        (style, shapes::Plate::icon(style, dst.left, dst.top, dst.width()))
    }

    /// Highlights and glows under an icon.
    fn draw_behind_icon(
        &self,
        cv: &mut Canvas,
        lay: &FrameLayout,
        si: usize,
        item: usize,
        pose: &IconPose,
        hover_amount: f32,
    ) {
        let g = self.geom;
        let fx = &self.cfg.effects;
        let IconPose { dst, px, .. } = *pose;
        let drop_target = match &self.ext_drag {
            Some(e) => match e.at {
                DropAt::Onto(i) => Some(i),
                _ => None,
            },
            None => self.drag.as_ref().and_then(|d| d.onto),
        };
        let highlight = if drop_target == Some(item) {
            0.28
        } else if self.stack_owner() == Some(item) {
            0.16
        } else {
            0.0
        };
        if highlight > 0.0 {
            let pad = 4.0 * g.scale;
            let area = rectf(dst.left - pad, dst.top - pad, dst.right + pad, dst.bottom + pad);
            let (rgb, k) = if self.light_theme() {
                ([0, 0, 0], 0.5)
            } else {
                ([255, 255, 255], 1.0)
            };
            cv.fill_round_rect(&area, 8.0 * g.scale, rgb, highlight * k);
        }
        let wide = self.item_aspect(item);
        if let Some((_, glow)) = &self.glow_bmp {
            let mut burst = |size: f32, opacity: f32| {
                let (x, y) = ((dst.left + dst.right) * 0.5, (dst.top + dst.bottom) * 0.5);
                // It reaches equally far out of a wide widget on all sides.
                let (h, w) = (size * 0.5, size * 0.5 + px * (wide - 1.0) * 0.5);
                cv.draw_bitmap(glow, &rectf(x - w, y - h, x + w, y + h), opacity, None);
            };
            if fx.glow_on() && hover_amount > 0.0 {
                burst(px * 1.8, fx.glow_strength as f32 / 100.0 * hover_amount);
            }
            if pose.flash > 0.0 {
                burst(px * 2.2, pose.flash.min(1.0));
            }
        }
        if let Some(t) = pose.pulse {
            let px = px * (1.0 + t * 0.9 * fx.launch_strength as f32 / 100.0);
            let c = lay.slots[si].center();
            let half = px * wide * 0.5;
            let area = self.local_rectf(c - half, c + half, lay.base, lay.base + px);
            self.draw_pic(cv, &Pic::Item(item), &area, px, (1.0 - t) * 0.6, None);
        }
    }

    /// The item being dragged follows the cursor.
    fn draw_dragged_item(&self, cv: &mut Canvas, lay: &FrameLayout) {
        let Some(drag) = &self.drag else { return };
        let g = self.geom;
        let px = g.size + (g.zoom_size - g.size) * self.zoom;
        let c = self.mouse_along;
        let opacity = if drag.off { 0.45 } else { 0.9 };
        if self.is_divider(SlotRef::Item(drag.item)) {
            let line = self.local_rectf(c - 1.0, c + 1.0, lay.base, lay.base + px);
            cv.fill_rect(&line, [255, 255, 255], opacity * 0.6);
        } else {
            let half = px * self.item_aspect(drag.item) * 0.5;
            let dst = self.local_rectf(c - half, c + half, lay.base, lay.base + px);
            self.draw_pic(cv, &Pic::Item(drag.item), &dst, px, opacity, None);
        }
    }

    /// Persistent labels stay inside their icon's slot and scroll viewport.
    /// A single hover label can use the full width, as in older versions.
    fn draw_labels(
        &mut self,
        cv: &mut Canvas,
        lay: &FrameLayout,
        hover_label: Option<usize>,
        show_scale: f32,
    ) {
        let g = self.geom;
        if self.cfg.style.label_mode == LabelMode::Always {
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
                let top = lay.base + g.size * slot.scale * show_scale;
                self.draw_label(cv, i, slot.center(), top);
            }
            cv.set_clip(None);
        } else if let Some(si) = hover_label
            && let SlotRef::Item(i) = lay.order[si]
        {
            let slot = lay.slots[si];
            self.draw_label(cv, i, slot.center(), lay.base + g.size * slot.scale);
        }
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

    /// Where the notice goes: over its item or the middle of the dock, clear of the labels.
    fn notice_text(&self, lay: &FrameLayout) -> Option<NoticeText> {
        let notice = self.notice.as_ref().filter(|_| self.reveal > 0.0)?;
        let g = self.geom;
        let (mask, tw, th) = self.text_mask(&notice.text, g.label_max_w)?;
        let slot = lay
            .order
            .iter()
            .position(|r| matches!(r, SlotRef::Item(i) if Some(*i) == notice.item))
            .and_then(|si| lay.slots.get(si));
        let c = slot.map_or((lay.bg_a0 + lay.bg_a1) * 0.5, Slot::center);
        let pad = 7.0 * g.scale;
        let (w, h) = (tw + pad * 2.0, th + pad);
        let (along, cross) = if g.edge.is_horizontal() { (w, h) } else { (h, w) };
        let mut top = lay.hover_top.max(lay.base + g.size) + 4.0 * g.scale;
        if self.shows_all_labels() {
            top += g.label_h;
        }
        let top = top.min(g.thick - cross - 1.0).max(0.0);
        let start = (c - along * 0.5).clamp(1.0, (g.along_len - along - 1.0).max(1.0));
        let plate = self.local_rectf(start, start + along, top, top + cross);
        let plate = rectf(
            plate.left.round(),
            plate.top.round(),
            plate.left.round() + w.round(),
            plate.top.round() + h.round(),
        );
        Some(NoticeText { mask, plate, pad })
    }

    fn draw_notice(&self, cv: &mut Canvas, notice: &NoticeText) {
        let NoticeText { mask, plate, pad } = notice;
        let r = (plate.height() * 0.5).min(9.0 * self.geom.scale);
        // Readable on any wallpaper, also without the shadow of the labels.
        cv.fill_round_rect(plate, r, [22, 25, 32], 0.88);
        cv.stroke_round_rect(plate, r, [255, 255, 255], 0.2);
        let (x, y) = ((plate.left + pad).round(), (plate.top + pad * 0.5).round());
        cv.draw_mask(mask, x, y, [255, 255, 255], 1.0);
    }

    /// Keeps the blur window under the glass (only while the dock is fully shown).
    /// `panes`: where the glass of a moving dock is seen.
    fn update_backdrop(&mut self, lay: &FrameLayout, panes: Option<Vec<Pane>>) {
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
        if let Some(panes) = panes.filter(|_| want_dock_blur) {
            regions.extend(panes.iter().map(|p| {
                let inset = if p.corner > 0.0 { 1.0 } else { 0.0 };
                BlurRegion {
                    left: ox + p.area.left + inset,
                    top: oy + p.area.top + inset,
                    right: ox + p.area.right - inset,
                    bottom: oy + p.area.bottom - inset,
                    shape: BlurShape::Rounded((self.glass_radius() * p.corner - inset).max(0.0)),
                }
            }));
        } else if want_dock_blur {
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
    fn edge_fade(&self, lay: &FrameLayout, slot: &Slot) -> Option<Ramp> {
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
    fn draw_scroll_hints(&mut self, cv: &mut Canvas, lay: &FrameLayout) {
        let g = self.geom;
        let Some((c0, c1)) = lay.clip else { return };
        let mid = lay.base + g.size * 0.5;
        let light_theme = self.light_theme();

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
        let bmp = crate::vector::render_svg(&svg, px, Some(rgb))
            .map(|img| Rc::new(Bitmap::from_rgba(img.width, img.height, img.pixels)));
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
            Pic::Ghost(res) => (*res, false),
            Pic::Minimized => return,
        };
        let size = self.geom.size;
        let other = if alt { res.other_picture(px, size) } else { None };
        if let Some(bmp) = other.or_else(|| res.picture(px, size)) {
            cv.draw_bitmap_ramp(bmp, &bmp.fit(dst), opacity.clamp(0.0, 1.0), None, ramp);
        }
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
    fn an_idle_dock_frees_its_picture_and_draws_the_same_again() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for edge in Edge::ALL {
            let mut cfg = Config::default();
            cfg.position.edge = edge;
            cfg.items = (0..5)
                .map(|i| Item {
                    kind: ItemKind::Quit,
                    title: format!("Exit {i}"),
                    ..Default::default()
                })
                .collect();
            let mut dock = Dock::new(HWND::default(), cfg, file_at(Path::new("")), true).unwrap();
            dock.reveal = 1.0;
            dock.mouse_along = dock.compute_layout().slots[1].center();
            dock.hovering = true;
            dock.zoom = 1.0;
            dock.render();
            let shown = dock.gfx.pixels().to_vec();
            assert!(shown.iter().any(|&b| b != 0));

            dock.free_idle_picture(dock.last_render + KEEP_PICTURE / 2);
            assert_eq!(dock.gfx.pixels().len(), shown.len(), "{edge:?}: freed too early");
            dock.free_idle_picture(dock.last_render + KEEP_PICTURE);
            assert!(dock.gfx.pixels().is_empty(), "{edge:?}: still in memory");

            // Only the band around the dock is drawn and sent to the window.
            assert!(!dock.full_present);
            dock.render();
            assert!(dock.gfx.pixels() == shown, "{edge:?}: another picture");

            // The first frame after the pause may be smaller than the last one before it.
            dock.free_idle_picture(dock.last_render + KEEP_PICTURE);
            dock.hovering = false;
            dock.zoom = 0.0;
            dock.render();
            let rest = dock.gfx.pixels().to_vec();
            dock.full_present = true;
            dock.render();
            assert!(dock.gfx.pixels() == rest, "{edge:?}: stale pixels");
        }
    }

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
