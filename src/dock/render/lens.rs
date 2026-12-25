//! The desktop read and the drawn icon must use the same animated geometry.

use std::time::Instant;

use windows::Win32::Foundation::RECT;

use super::plate_blur_region;
use crate::config::IconStyle;
use crate::dock::gfx::{Canvas, Ramp, RectF};
use crate::dock::glass::BlurRegion;
use crate::dock::glass::refraction::{self, Capture, Pane};
use crate::dock::{Dock, FrameLayout, SlotRef, shapes};

pub(in crate::dock) struct IconPose {
    pub dst: RectF,
    pub px: f32,
    pub opacity: f32,
    pub flash: f32,
    pub pulse: Option<f32>,
}

impl Dock {
    pub(super) fn draw_plate_lens(
        &self,
        cv: &mut Canvas,
        style: &IconStyle,
        plate: shapes::Plate,
        pose: &IconPose,
        fade: Option<Ramp>,
        hover: f32,
    ) -> Option<BlurRegion> {
        let dst = pose.dst;
        let radius = (dst.height() * 0.08).round().clamp(2.0, 14.0) as usize;
        if style.wants_refraction() && !self.offscreen && self.live_glass.icons_active() {
            let g = self.geom;
            // The dock's highlight slider is hidden with no dock background.
            let light = hover * 0.92;
            let glint = (light > 0.0).then_some((g.edge.is_horizontal(), self.mouse_along, light));
            let lens = shapes::plate_lens(style, plate, true, glint);
            let scene = self.live_glass.icon_scene(g.x, g.y);
            cv.blur_plate(&dst, radius, scene, |x, y| {
                let mut sample = lens(x, y);
                sample.coverage *= pose.opacity * fade.map_or(1.0, |r| r.opacity(x, y));
                sample
            });
            // Never sample the icon's own native blur window on the next poll.
            return None;
        }
        if pose.opacity <= 0.5 {
            return None;
        }
        let filter = shapes::plate_filter(style, plate);
        cv.blur_under(&dst, radius, |x, y| {
            // What fades out at the end of a scrolling section bends nothing there either.
            let mut sample = filter(x, y);
            sample.coverage *= fade.map_or(1.0, |r| r.opacity(x, y));
            sample
        });
        plate_blur_region(style, plate)
    }

    pub(in crate::dock) fn icon_pose(
        &self,
        lay: &FrameLayout,
        si: usize,
        now: Instant,
        show_scale: f32,
    ) -> IconPose {
        let g = self.geom;
        let slot = &lay.slots[si];
        let presence = lay.presence.get(si).copied().unwrap_or(1.0);
        let effect = match lay.order[si] {
            SlotRef::Item(i) => self.effects.get(&i),
            _ => None,
        };
        let (lift, scale, flash, pulse) = effect.map_or((0.0, 1.0, 0.0, None), |&start| {
            self.launch_effect(start, now)
        });
        let px = g.size * slot.scale * presence * show_scale * scale;
        let c = slot.center();
        let base = lay.base + lift;
        let half = px * self.slot_aspect(lay.order[si]) * 0.5;
        let dst = self.local_rectf(c - half, c + half, base, base + px);
        let mut opacity = self.cfg.icons.opacity as f32 / 100.0;
        let peak = g.zoom_size / g.size.max(1.0) - 1.0;
        if self.cfg.icons.zoom_opaque && peak > 0.0 {
            opacity += (1.0 - opacity) * ((slot.scale - 1.0) / peak).clamp(0.0, 1.0);
        }
        opacity *= presence.clamp(0.0, 1.0).sqrt();
        if let SlotRef::Item(i) = lay.order[si]
            && !self.cfg.widget_ready(&self.cfg.items[i])
        {
            opacity *= 0.4;
        }
        IconPose {
            dst,
            px,
            opacity,
            flash,
            pulse,
        }
    }

    /// The button of a widget at a place of the dock: the item, and which one.
    pub(in crate::dock) fn tile_spot(&self, along: f32, cross: f32) -> Option<(usize, usize)> {
        let si = self.layout.hit(along)?;
        let SlotRef::Item(item) = self.layout.order[si] else { return None };
        let tile = self.icons.get(item)?.as_ref()?.tile.as_ref().filter(|t| !t.scene.spots.is_empty())?;
        let dst = self.icon_pose(&self.layout, si, Instant::now(), 1.0).dst;
        let at = self.local_rectf(along, along, cross, cross);
        let unit = tile.scene.h / dst.height().max(1.0);
        let spot = tile.scene.hit((at.left - dst.left) * unit, (at.top - dst.top) * unit)?;
        Some((item, spot))
    }

    pub(super) fn live_capture(
        &self,
        bar: RectF,
        lay: &FrameLayout,
        now: Instant,
    ) -> Option<Capture> {
        if self.offscreen
            || self.layout_pending
            || self.transition.as_ref().is_some_and(|t| t.whole())
            || !self.window_visible
            || self.reveal < 1.0
            || !self.reveal_state
            || self.cfg.effects.lightweight
        {
            return None;
        }
        let g = self.geom;
        let monitor = self.monitor.as_ref()?.bounds;
        let screen = |r: RectF| {
            Some(RECT {
                left: g.x.checked_add(r.left.floor() as i32)?,
                top: g.y.checked_add(r.top.floor() as i32)?,
                right: g.x.checked_add(r.right.ceil() as i32)?,
                bottom: g.y.checked_add(r.bottom.ceil() as i32)?,
            })
        };
        let dock = if refraction::enabled(&self.cfg) {
            Pane::new(
                screen(bar)?,
                monitor,
                self.glass_radius(),
                self.cfg.glass.blur,
                self.dark,
            )
        } else {
            None
        };
        let mut icons = None;
        for (si, &slot) in lay.order.iter().enumerate() {
            let SlotRef::Item(i) = slot else { continue };
            let refracts = self.plate_of(i, &RectF::default()).0.wants_refraction();
            if self.cfg.items[i].kind.is_divider() || !refracts {
                continue;
            }
            // Fully revealed, so the transition scale is exactly one.
            let IconPose {
                mut dst, opacity, ..
            } = self.icon_pose(lay, si, now, 1.0);
            if opacity <= 0.0 {
                continue;
            }
            if lay.is_scrollable_slot(si) {
                let Some((start, end)) = lay.clip else {
                    continue;
                };
                if g.edge.is_horizontal() {
                    dst.left = dst.left.max(start);
                    dst.right = dst.right.min(end);
                } else {
                    dst.top = dst.top.max(start);
                    dst.bottom = dst.bottom.min(end);
                }
            }
            dst.left = dst.left.max(0.0);
            dst.top = dst.top.max(0.0);
            dst.right = dst.right.min(g.w as f32);
            dst.bottom = dst.bottom.min(g.h as f32);
            if dst.width() > 0.0 && dst.height() > 0.0 {
                let r = screen(dst)?;
                icons = Some(icons.map_or(r, |old| refraction::union(old, r)));
            }
        }
        Capture::new(dock, icons, monitor)
    }
}
