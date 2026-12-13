//! Frame pacing, animations, scrolling, auto-hide, popup-on-mouseover, and fullscreen suppression.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, HWND_NOTOPMOST, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
};

use super::frame_layout::ScrollDir;
use super::fullscreen;
use super::state::{Dock, DropAt, SlotRef};
use crate::config::{Layering, ZoomEffect};
use crate::monitors;

pub(crate) fn approach(v: &mut f32, target: f32, step: f32) -> bool {
    if (*v - target).abs() < 1e-4 {
        *v = target;
        return false;
    }
    if step <= 0.0 || step >= 1.0 {
        *v = target;
    } else if *v < target {
        *v = (*v + step).min(target);
    } else {
        *v = (*v - step).max(target);
    }
    true
}

pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn cursor_pos() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

pub(crate) fn display_frame_interval() -> Duration {
    let mut info = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if DwmGetCompositionTimingInfo(HWND::default(), &mut info).is_ok()
            && info.rateRefresh.uiNumerator > 0
            && info.rateRefresh.uiDenominator > 0
        {
            let hz = info.rateRefresh.uiNumerator as f64 / info.rateRefresh.uiDenominator as f64;
            if (30.0..=500.0).contains(&hz) {
                return Duration::from_secs_f64(1.0 / hz);
            }
        }
    }
    Duration::from_millis(16)
}

impl Dock {
    /// Direction and strength (0..1) of cursor edge-hover scrolling, if active.
    pub(crate) fn cursor_scroll_dir(&self) -> Option<(ScrollDir, f32)> {
        if !self.cfg.icons.scroll_cursor
            || !self.hovering
            || self.drag.is_some()
            || self.ext_drag.is_some()
            || self.stack.is_some()
            || self.scroll_hold.is_some()
        {
            return None;
        }
        let (c0, c1) = self.layout.clip?;
        let span = c1 - c0;
        if span <= 1.0 {
            return None;
        }
        let zone = (self.geom.size * 0.85).min(span * 0.28).max(16.0);
        if self.mouse_along >= c0 && self.mouse_along < c0 + zone && self.layout.more.0 {
            let t = ((c0 + zone - self.mouse_along) / zone).clamp(0.15, 1.0);
            Some((ScrollDir::Prev, t))
        } else if self.mouse_along > c1 - zone && self.mouse_along <= c1 && self.layout.more.1 {
            let t = ((self.mouse_along - (c1 - zone)) / zone).clamp(0.15, 1.0);
            Some((ScrollDir::Next, t))
        } else {
            None
        }
    }

    /// Moves the gliding items, the scroll position and the grow / shrink animations on.
    fn update_animations(&mut self, dt: f32, now: Instant) {
        // Scrolling.
        let max = self.layout.scroll_max;
        self.scroll_target = self.scroll_target.clamp(0.0, max);
        if (self.scroll - self.scroll_target).abs() > 0.25 {
            let tau = (self.cfg.icons.scroll_ms.max(1) as f32 / 1000.0) / 4.0;
            self.scroll += (self.scroll_target - self.scroll) * (1.0 - (-dt / tau).exp());
            self.needs_redraw = true;
        } else if self.scroll != self.scroll_target {
            self.scroll = self.scroll_target;
            self.needs_redraw = true;
        }
        // Hold-to-scroll on the scroll buttons.
        if let Some(hold) = &mut self.scroll_hold {
            let dir = hold.dir;
            let can = match dir {
                ScrollDir::Prev => self.layout.more.0,
                ScrollDir::Next => self.layout.more.1,
            };
            if !can {
                self.scroll_hold = None;
                self.needs_redraw = true;
            } else if now.duration_since(hold.started) >= Duration::from_millis(320)
                && now.duration_since(hold.last_step) >= Duration::from_millis(110)
            {
                hold.last_step = now;
                let step = self.geom.size + self.geom.spacing;
                let delta = match dir {
                    ScrollDir::Prev => -step,
                    ScrollDir::Next => step,
                };
                self.scroll_by(delta);
            }
        }
        // While dragging near the ends of a scrolled dock, scroll toward them.
        let dragging = self.drag.is_some()
            || self
                .ext_drag
                .as_ref()
                .map(|e| matches!(e.at, DropAt::Insert(_)))
                .unwrap_or(false);
        if dragging {
            if let Some((c0, c1)) = self.layout.clip {
                let zone = self.geom.size * 0.6;
                let speed = (self.geom.size + self.geom.spacing) * 6.0 * dt;
                if self.mouse_along < c0 + zone && self.layout.more.0 {
                    self.scroll_target = (self.scroll_target - speed).max(0.0);
                    self.scroll = self.scroll_target;
                    self.needs_redraw = true;
                } else if self.mouse_along > c1 - zone && self.layout.more.1 {
                    self.scroll_target = (self.scroll_target + speed).min(max);
                    self.scroll = self.scroll_target;
                    self.needs_redraw = true;
                }
            }
        } else if let Some((dir, strength)) = self.cursor_scroll_dir() {
            // Cursor edge-hover scrolling.
            let speed = (self.geom.size + self.geom.spacing) * (1.8 + 4.5 * strength) * dt;
            match dir {
                ScrollDir::Prev => self.scroll_target = (self.scroll_target - speed).max(0.0),
                ScrollDir::Next => self.scroll_target = (self.scroll_target + speed).min(max),
            }
            self.scroll = self.scroll_target;
            self.needs_redraw = true;
        }
        // Grow in / shrink away.
        let dur = Duration::from_millis(self.cfg.effects.add_remove_ms as u64);
        if !self.appear.is_empty() || !self.ghosts.is_empty() {
            self.needs_redraw = true;
        }
        self.appear.retain(|_, t| now.duration_since(*t) < dur);
        let before = self.ghosts.len();
        self.ghosts.retain(|g| now.duration_since(g.started) < dur);
        if self.ghosts.len() != before {
            self.needs_redraw = true;
        }
        // Gliding to new places.
        let order = self.slot_order();
        let sec = self.section_targets(&order, now);
        let glide = self.cfg.effects.reorder_on();
        let tau = self.cfg.effects.reorder_ms.max(1) as f32 / 1000.0 / 3.5;
        let k = 1.0 - (-dt / tau).exp();
        let mut seen = HashSet::with_capacity(order.len());
        let mut gliding = false;
        for (r, t) in order.iter().zip(sec.rest.iter()) {
            let SlotRef::Item(i) = r else { continue };
            let Some(&id) = self.ids.get(*i) else { continue };
            seen.insert(id);
            let pos = self.content_pos.entry(id).or_insert(t.0);
            if !glide {
                *pos = t.0;
            } else if (*pos - t.0).abs() > 0.3 {
                *pos += (t.0 - *pos) * k;
                gliding = true;
            } else {
                *pos = t.0;
            }
        }
        self.content_pos.retain(|id, _| seen.contains(id));
        if gliding || self.gliding {
            self.needs_redraw = true;
        }
        self.gliding = gliding;
    }

    /// Scrolls the dock by `delta` pixels (wheel).
    pub(crate) fn scroll_by(&mut self, delta: f32) {
        let max = self.layout.scroll_max;
        if max <= 0.0 {
            return;
        }
        let step = self.geom.size + self.geom.spacing;
        // Land on whole icons so none is left cut in half.
        let target = ((self.scroll_target + delta) / step).round() * step;
        self.scroll_target = target.clamp(0.0, max);
        self.needs_redraw = true;
    }

    fn cursor_at_edge(&self, p: POINT) -> bool {
        let Some(mon) = &self.monitor else {
            return false;
        };
        if monitors::from_point(p.x, p.y) != mon.handle {
            return false;
        }
        let (along, cross) = self.to_axes(p.x, p.y);
        let (a0, a1) = self.rest_extent();
        (-3.0..=2.5).contains(&cross) && along >= a0 && along <= a1
    }

    fn suppressed(&self) -> bool {
        (self.user_hidden && !self.settings_open) || (self.fs_active && !self.fs_override)
    }

    fn engaged(&self) -> bool {
        self.hovering
            || self.settings_open
            || self.modal_open
            || self.drag.is_some()
            || self.ext_drag.is_some()
            || self.press.is_some()
            || self.scroll_hold.is_some()
            || self.stack.is_some()
    }

    /// Magnification only while hovering and no stack is open.
    fn zoom_target(&self) -> f32 {
        if self.hovering && self.stack.is_none() && self.cfg.icons.zoom_effect != ZoomEffect::None {
            1.0
        } else {
            0.0
        }
    }

    pub(crate) fn wants_frame(&self) -> bool {
        if self.offscreen {
            return false;
        }
        let target_zoom = self.zoom_target();
        let target_reveal = if self.reveal_state && !self.suppressed() {
            1.0
        } else {
            0.0
        };
        self.needs_redraw
            || (self.zoom - target_zoom).abs() > 1e-4
            || (self.reveal - target_reveal).abs() > 1e-4
            || !self.effects.is_empty()
            || self.drag.is_some()
            || self.stack.as_ref().map(|p| p.animating()).unwrap_or(false)
            || self.stack_closing.is_some()
            || self.gliding
            || !self.appear.is_empty()
            || !self.ghosts.is_empty()
            || (self.scroll - self.scroll_target).abs() > 0.01
            || self.scroll_hold.is_some()
            || self.cursor_scroll_dir().is_some()
    }

    /// Updates state based on time and the cursor position.
    fn update(&mut self) {
        self.check_drag_escape();
        let now = Instant::now();
        let dt = now.duration_since(self.last_update).as_secs_f32().min(0.1);
        self.last_update = now;
        let p = cursor_pos();
        let (along, cross) = self.to_axes(p.x, p.y);
        let suppressed = self.suppressed();

        let inside = self.hover_contains(along, cross);
        let was_hovering = self.hovering;
        self.hovering = !suppressed
            && self.reveal > 0.5
            && (inside || self.drag.is_some() || self.ext_drag.is_some());
        if self.hovering {
            if (self.mouse_along - along).abs() > 0.01 {
                self.needs_redraw = true;
            }
            self.mouse_along = along;
        }
        if was_hovering != self.hovering {
            self.needs_redraw = true;
            self.label_cache.retain(|_, _| true);
        }

        // Auto-hide / show.
        let b = &self.cfg.behavior;
        if suppressed {
            self.reveal_state = false;
        } else if !b.auto_hide {
            self.reveal_state = true;
            self.update_popup(now, p);
        } else if self.engaged() {
            self.reveal_state = true;
            self.edge_since = None;
            self.leave_since = None;
        } else {
            let at_edge = self.cursor_at_edge(p);
            let delay = Duration::from_millis(b.auto_hide_delay_ms as u64);
            if !self.reveal_state {
                if at_edge {
                    let since = *self.edge_since.get_or_insert(now);
                    if now.duration_since(since) >= delay {
                        self.check_fullscreen();
                        if !self.suppressed() {
                            self.reveal_state = true;
                            self.leave_since = None;
                        }
                    }
                } else {
                    self.edge_since = None;
                }
            } else if at_edge {
                self.leave_since = None;
            } else {
                let since = *self.leave_since.get_or_insert(now);
                if now.duration_since(since) >= delay {
                    self.reveal_state = false;
                    self.edge_since = None;
                }
            }
        }

        let target_reveal = if self.reveal_state && !self.suppressed() {
            1.0
        } else {
            0.0
        };
        let hide_dur = self.cfg.behavior.auto_hide_duration_ms.max(1) as f32 / 1000.0;
        if approach(&mut self.reveal, target_reveal, dt / hide_dur) {
            self.needs_redraw = true;
        }
        let target_zoom = if self.reveal > 0.99 {
            self.zoom_target()
        } else {
            0.0
        };
        let zoom_dur = self.cfg.icons.zoom_duration_ms.max(1) as f32 / 1000.0;
        if approach(&mut self.zoom, target_zoom, dt / zoom_dur) {
            self.needs_redraw = true;
        }
        let launch = Duration::from_millis(self.launch_total_ms());
        self.effects.retain(|_, t| now.duration_since(*t) < launch);
        self.update_animations(dt, now);

        // Window visibility.
        let show = !self.suppressed() && (self.reveal > 0.0 || target_reveal > 0.0);
        self.set_window_visible(show);

        if self.hovering && !self.tracking_leave && !self.offscreen {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                if TrackMouseEvent(&mut tme).is_ok() {
                    self.tracking_leave = true;
                }
            }
        }
    }

    /// "Popup on mouseover" for the normal layering mode.
    fn update_popup(&mut self, now: Instant, p: POINT) {
        if self.settings_open {
            return;
        }
        if self.cfg.position.layering != Layering::Normal || !self.cfg.behavior.popup_on_mouseover {
            if self.popped {
                self.popped = false;
                self.apply_layering();
            }
            return;
        }
        let delay = Duration::from_millis(self.cfg.behavior.popup_delay_ms as u64);
        if !self.popped {
            if self.cursor_at_edge(p) || self.hovering {
                let since = *self.edge_since.get_or_insert(now);
                if now.duration_since(since) >= delay {
                    self.check_fullscreen();
                    if !self.suppressed() {
                        self.popped = true;
                        self.apply_layering();
                    }
                }
            } else {
                self.edge_since = None;
            }
        } else if self.engaged() || self.cursor_at_edge(p) {
            self.leave_since = None;
        } else {
            let since = *self.leave_since.get_or_insert(now);
            if now.duration_since(since) >= delay {
                self.popped = false;
                self.edge_since = None;
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_NOTOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    let fg = GetForegroundWindow();
                    if !fg.is_invalid() && fg != self.hwnd {
                        let _ = SetWindowPos(
                            self.hwnd,
                            Some(fg),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
        }
    }

    fn set_window_visible(&mut self, show: bool) {
        if show == self.window_visible || self.offscreen {
            return;
        }
        self.window_visible = show;
        unsafe {
            if show {
                self.full_present = true;
                self.needs_redraw = true;
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.apply_layering();
            } else {
                self.close_stack();
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                self.live_glass.stop(self.hwnd);
                self.hovering = false;
                self.zoom = 0.0;
                self.tracking_leave = false;
            }
        }
    }

    pub(crate) fn frame(&mut self) {
        self.update();
        if self.needs_redraw && (self.window_visible || self.offscreen) {
            self.needs_redraw = false;
            self.render();
        } else if !self.window_visible {
            self.needs_redraw = false;
        }
        self.update_stack();
    }

    pub(crate) fn check_fullscreen(&mut self) {
        if !self.cfg.behavior.hide_on_fullscreen {
            self.fs_active = false;
            return;
        }
        let Some(mon) = &self.monitor else { return };
        let fs = fullscreen::is_fullscreen(
            mon.handle,
            mon.bounds,
            &self.cfg.behavior.fullscreen_ignore,
        );
        if fs != self.fs_active {
            self.fs_active = fs;
            self.fs_override = false;
            if fs {
                self.reveal = 0.0;
                self.reveal_state = false;
                self.zoom = 0.0;
                self.set_window_visible(false);
            } else if !self.cfg.behavior.auto_hide {
                self.reveal_state = true;
            }
            self.needs_redraw = true;
        }
    }
}
