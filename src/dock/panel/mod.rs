//! Panels: a click on a widget opens one right over it, with the controls themselves. The
//! volume is changed here and not in the settings of Windows.
//!
//! The dock owns the open panel and everything it shows. The window only passes on what the
//! mouse and the keyboard do.

mod field;
pub(crate) mod view;

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use golideck_core::notes::{MAX_MEMO_CHARS, MAX_TODO_CHARS};
use golideck_core::timers::{Countdown, Pomodoro};

use self::field::Field;
use self::view::{Act, State, View, view};
use super::gfx::{Bitmap, Surface, rectf};
use super::glass::{BlurRegion, BlurShape};
use super::shapes::{GlassLook, glass_background_for_edge};
use super::state::{Action, Dock, Geom};
use super::tiles::panel_tint;
use super::window_list::colors::{HIGHLIGHT, colors};
use super::{DOCK_HWND, SlotRef, WM_APP_PANEL_CLOSE, WM_MOUSELEAVE, key_down, lparam_point, run_action, track_mouse_leave, with_dock};
use crate::config::{BlurMode, Edge, ItemKind, Widget, WidgetPanel};
use crate::live::desk::Desk;
use crate::live::Order;
use crate::scene::paint::{Place, Touch};
use crate::scene::theme::{Theme, solid};
use crate::scene::{Rgb, slider_value};

const CLASS: PCWSTR = w!("GoliDeck.Panel");
/// Typed text is saved when the keyboard rests this long.
const SAVE_AFTER: u32 = 700;
const TIMER_SAVE: usize = 1;
/// Corners of the pane and room between the dock and the pane, at 100% scaling.
const RADIUS: f32 = 20.0;
const GAP: f32 = 10.0;
const MARGIN: f32 = 8.0;
/// A turn of the wheel and an arrow key, on a slider from 0 to 1.
const STEP: f32 = 0.02;

static PANEL_HWND: AtomicIsize = AtomicIsize::new(0);

/// Everything the picture of the pane depends on.
#[derive(PartialEq)]
struct PaneKey {
    h: i32,
    scale: f32,
    opacity: f32,
    dark: bool,
    light: bool,
    tint: Option<Rgb>,
}

pub(crate) struct Panel {
    /// The item it belongs to. Its index can change.
    owner: u64,
    pub(super) kind: WidgetPanel,
    pub(super) widget: Widget,
    state: State,
    view: View,
    touch: Touch,
    /// The slider that is moved right now, and where it is.
    held: Option<(Act, f32)>,
    field: Option<Field>,
    tracking: bool,
    /// Pixels of the wheel that are not a whole notch yet.
    wheel: i32,
    hwnd: HWND,
    surface: Surface,
    pane: Option<(PaneKey, Bitmap)>,
    /// The pane without its shadow, on the screen.
    bounds: RECT,
    scale: f32,
}

impl Panel {
    /// Seconds between two different pictures: see `face::ticks`. 0 = faster than that.
    pub(super) fn ticks(&self, desk: &Desk) -> Option<u32> {
        match self.kind {
            WidgetPanel::Calendar | WidgetPanel::World => Some(60),
            WidgetPanel::Media => Some(1),
            WidgetPanel::Timer if desk.timer.counting() => Some(1),
            WidgetPanel::Pomodoro if desk.pomodoro.clock.counting() => Some(1),
            WidgetPanel::Stopwatch if desk.stopwatch.counting() => Some(0),
            _ => None,
        }
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn pad(&self) -> i32 {
        (12.0 * self.scale).ceil() as i32
    }

    /// Window coordinates to units of the scene.
    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        let pad = self.pad();
        ((x - pad) as f32 / self.scale, (y - pad) as f32 / self.scale)
    }

    fn act_at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = self.point(x, y);
        self.view.scene.hit(x, y)
    }
}

/// Where the pane goes, on the screen, and the scale at which it fits there.
/// `along` is the middle of its item, `far` the side of the dock away from the screen edge.
fn place(g: &Geom, work: RECT, along: f32, far: f32, size: (f32, f32)) -> (RECT, f32) {
    let (left, top) = (work.left as f32, work.top as f32);
    let (right, bottom) = (work.right as f32, work.bottom as f32);
    let (gap, margin) = (GAP * g.scale, MARGIN * g.scale);
    let (gx, gy) = (g.x as f32, g.y as f32);
    // The side of the pane that faces the dock.
    let near = match g.edge {
        Edge::Bottom => gy + g.h as f32 - far - gap,
        Edge::Top => gy + far + gap,
        Edge::Left => gx + far + gap,
        Edge::Right => gx + g.w as f32 - far - gap,
    };
    let room = match g.edge {
        Edge::Bottom => (right - left, near - top),
        Edge::Top => (right - left, bottom - near),
        Edge::Left => (right - near, bottom - top),
        Edge::Right => (near - left, bottom - top),
    };
    let across = |room: f32, both: bool| (room - margin * if both { 2.0 } else { 1.0 }).max(40.0);
    let horizontal = g.edge.is_horizontal();
    let fit = (across(room.0, horizontal) / size.0).min(across(room.1, !horizontal) / size.1);
    let scale = g.scale.min(fit);
    let (w, h) = ((size.0 * scale).round(), (size.1 * scale).round());
    let slide = |middle: f32, len: f32, lo: f32, hi: f32| {
        (middle - len * 0.5).clamp(lo + margin, (hi - margin - len).max(lo + margin))
    };
    let (x, y) = match g.edge {
        Edge::Bottom => (slide(gx + along, w, left, right), near - h),
        Edge::Top => (slide(gx + along, w, left, right), near),
        Edge::Left => (near, slide(gy + along, h, top, bottom)),
        Edge::Right => (near - w, slide(gy + along, h, top, bottom)),
    };
    let (x, y) = (x.round() as i32, y.round() as i32);
    (RECT { left: x, top: y, right: x + w as i32, bottom: y + h as i32 }, scale)
}

impl Dock {
    /// The index of the item whose panel is open.
    pub(super) fn panel_owner(&self) -> Option<usize> {
        let id = self.panel.as_ref()?.owner;
        self.ids.iter().position(|i| *i == id)
    }

    /// Opens the panel of the widget at `idx`, or in the group there. A second click closes it.
    pub(super) fn toggle_panel(&mut self, idx: usize, widget: &Widget, kind: WidgetPanel) {
        let same = self.panel_owner() == Some(idx) && self.panel.as_ref().is_some_and(|p| p.kind == kind);
        self.close_panel();
        if !same {
            self.open_panel(idx, widget, kind);
        }
    }

    fn open_panel(&mut self, idx: usize, widget: &Widget, kind: WidgetPanel) {
        self.close_window_list();
        let hwnd = if self.offscreen {
            HWND::default()
        } else {
            match create_window(self.hwnd) {
                Ok(hwnd) => hwnd,
                Err(e) => {
                    crate::util::log(&format!("panel window: {e}"));
                    return;
                }
            }
        };
        PANEL_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        let state = State::default();
        let scale = self.geom.scale;
        self.panel = Some(Panel {
            owner: self.ids.get(idx).copied().unwrap_or(0),
            kind,
            widget: widget.clone(),
            view: view(kind, widget, &self.tiles.context(), &state),
            state,
            touch: Touch::default(),
            held: None,
            field: None,
            tracking: false,
            wheel: 0,
            hwnd,
            surface: Surface::new(),
            pane: None,
            bounds: RECT::default(),
            scale,
        });
        self.sync_tiles();
        self.refresh_panel();
        self.needs_redraw = true;
        if self.offscreen {
            return;
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        self.open_field();
        // After activation, so that nothing can slip between the pane and its blur.
        self.blur_panel();
    }

    pub(super) fn close_panel(&mut self) {
        self.save_field();
        let Some(mut panel) = self.panel.take() else { return };
        PANEL_HWND.store(0, Ordering::SeqCst);
        panel.field = None;
        if !self.offscreen {
            self.windows_backdrop.borrow_mut().hide();
            unsafe {
                if GetCapture() == panel.hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = DestroyWindow(panel.hwnd);
            }
        }
        self.sync_tiles();
        self.needs_redraw = true;
    }

    /// Shows the panel with the current values, at the place and in the size they need.
    pub(super) fn refresh_panel(&mut self) {
        let Some(mut panel) = self.panel.take() else { return };
        panel.view = view(panel.kind, &panel.widget, &self.tiles.context(), &panel.state);
        panel.state.row = panel.state.row.min(panel.view.rows_beyond);
        if let Some((act, value)) = &panel.held {
            // The slider belongs to the hand, not to what a worker has just read.
            let spot = panel.view.scene.spots.iter().position(|s| s.act == *act);
            if let Some(i) = spot {
                panel.view.scene.move_slider(i, *value);
            }
        }
        let count = panel.view.scene.spots.len();
        let there = |i: Option<usize>| i.filter(|i| *i < count);
        panel.touch = Touch { hover: there(panel.touch.hover), down: there(panel.touch.down), focus: there(panel.touch.focus) };
        self.panel = Some(panel);
        let moved = self.place_panel();
        self.paint_panel();
        if moved {
            self.place_field();
            self.blur_panel();
        }
    }

    /// True if the pane has another place or size than before.
    fn place_panel(&mut self) -> bool {
        let Some(idx) = self.panel_owner() else { return false };
        let slot = self.layout.order.iter().position(|r| *r == SlotRef::Item(idx));
        let along = slot.and_then(|i| self.layout.slots.get(i)).map_or(self.mouse_along, |s| s.center());
        let far = self.geom.edge_offset.max(0.0) + self.geom.bg_thick;
        let Some(work) = self.monitor.as_ref().map(|m| m.work) else { return false };
        let geom = self.geom;
        let Some(panel) = &mut self.panel else { return false };
        let size = (panel.view.scene.w, panel.view.scene.h);
        // It stays where it opened while the icons beside it still move.
        let along = match panel.bounds {
            b if b == RECT::default() => along,
            b if geom.edge.is_horizontal() => (b.left + b.right) as f32 * 0.5 - geom.x as f32,
            b => (b.top + b.bottom) as f32 * 0.5 - geom.y as f32,
        };
        let (bounds, scale) = place(&geom, work, along, far, size);
        let moved = panel.bounds != bounds;
        (panel.bounds, panel.scale) = (bounds, scale);
        moved
    }

    /// Windows blurs what is behind the panel.
    fn panel_blurred(&self) -> bool {
        self.tiles.transparency && !self.cfg.effects.lightweight
    }

    /// The color that the user has chosen for its glass.
    fn panel_tint(&self) -> Option<Rgb> {
        let item = self.panel_owner().and_then(|i| self.cfg.items.get(i)).filter(|i| i.kind == ItemKind::Widget);
        panel_tint(&self.cfg, item)
    }

    fn panel_opacity(&self) -> f32 {
        let wished = self.cfg.widgets.panel_opacity as f32 / 100.0;
        if self.panel_blurred() { wished } else { solid(wished) }
    }

    fn panel_theme(&self) -> Theme {
        Theme::panel(self.dark, self.panel_tint(), self.panel_opacity())
    }

    fn paint_panel(&mut self) {
        let theme = self.panel_theme();
        let opacity = self.panel_opacity();
        let light = self.cfg.effects.lightweight;
        let (dark, tint) = (self.dark, self.panel_tint());
        Field::set_colors(theme.text, theme.field);
        let Some(panel) = &mut self.panel else { return };
        let pad = panel.pad();
        let (w, h) = (panel.bounds.right - panel.bounds.left, panel.bounds.bottom - panel.bounds.top);
        if let Err(e) = panel.surface.ensure_size(w + 2 * pad, h + 2 * pad) {
            crate::util::log(&format!("no memory for the panel: {e}"));
            return;
        }
        let radius = RADIUS * panel.scale;
        let key = PaneKey { h, scale: panel.scale, opacity, dark, light, tint };
        if panel.pane.as_ref().is_none_or(|(k, _)| *k != key) {
            let c = colors(dark, tint, opacity);
            let look = GlassLook {
                tint: c.body,
                custom_tint: tint.is_some(),
                // Windows sends clicks on fully transparent pixels to the window below.
                tint_alpha: opacity.max(0.01),
                highlight: HIGHLIGHT,
                border: 0.8,
                shadow: if light { 0.0 } else { 0.5 },
                dark: c.dark,
            };
            // Only the middle is stretched when the pane is drawn, as on the dock.
            let len = (2 * radius.ceil() as i32 + 64).min(w);
            let pane = glass_background_for_edge(&look, len as u32, h as u32, radius, pad as u32, panel.scale, Edge::Bottom);
            panel.pane = Some((key, pane));
        }
        let all = RECT { left: 0, top: 0, right: w + 2 * pad, bottom: h + 2 * pad };
        let mut cv = panel.surface.canvas();
        cv.clear(all);
        if let Some((_, pane)) = &panel.pane {
            let side = (pad as f32 + radius.ceil() + 2.0).min((pane.width as f32 - 2.0) * 0.5);
            let all = rectf(0.0, 0.0, all.right as f32, all.bottom as f32);
            Dock::draw_nine(&mut cv, pane, [side, 0.0, side, 0.0], all, 1.0, 1.0);
        }
        let at = Place { x: pad as f32, y: pad as f32, scale: panel.scale };
        self.tiles.painter.draw(&self.gfx, &mut cv, &panel.view.scene, &theme, at, panel.touch);
        if self.offscreen {
            return;
        }
        let pos = POINT { x: panel.bounds.left - pad, y: panel.bounds.top - pad };
        if let Err(e) = panel.surface.present_alpha(panel.hwnd, pos, None, 255) {
            crate::util::log(&format!("panel present failed: {e}"));
        }
    }

    fn blur_panel(&self) {
        let Some(panel) = self.panel.as_ref().filter(|_| !self.offscreen && self.panel_blurred()) else { return };
        let b = panel.bounds;
        // Stay just inside the antialiased rim, like the dock.
        let region = BlurRegion {
            left: b.left as f32 + 1.0,
            top: b.top as f32 + 1.0,
            right: b.right as f32 - 1.0,
            bottom: b.bottom as f32 - 1.0,
            shape: BlurShape::Rounded(RADIUS * panel.scale - 1.0),
        };
        let dark = self.panel_theme().dark;
        self.windows_backdrop.borrow_mut().update(BlurMode::Blur, dark, &[region], panel.hwnd);
    }

    fn field_place(panel: &Panel) -> Option<RECT> {
        let r = panel.view.input?.rect;
        let at = |v: f32, origin: i32| origin + (v * panel.scale).round() as i32;
        Some(RECT {
            left: at(r.x, panel.bounds.left),
            top: at(r.y, panel.bounds.top),
            right: at(r.right(), panel.bounds.left),
            bottom: at(r.bottom(), panel.bounds.top),
        })
    }

    fn open_field(&mut self) {
        let theme = self.panel_theme();
        let memo = self.tiles.desk.notes.memo.clone();
        let Some(panel) = &mut self.panel else { return };
        let (Some(at), Some(input)) = (Self::field_place(panel), panel.view.input) else { return };
        Field::set_colors(theme.text, theme.field);
        let (limit, text) = if input.lines { (MAX_MEMO_CHARS, memo) } else { (MAX_TODO_CHARS, String::new()) };
        panel.field = Field::open(panel.hwnd, at, 13.0 * panel.scale, input.lines, limit, &text);
    }

    fn place_field(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let at = Self::field_place(panel);
        if let (Some(field), Some(at)) = (&mut panel.field, at) {
            field.place(at);
        }
    }

    /// Keeps what was typed into the memo.
    fn save_field(&mut self) {
        let field = self.panel.as_ref().and_then(|p| p.field.as_ref()).filter(|f| f.lines);
        if let Some(text) = field.map(Field::text) {
            self.edit_notes(|n| n.set_memo(&text));
        }
    }

    fn edit_notes(&mut self, change: impl FnOnce(&mut golideck_core::notes::Notes)) {
        if self.tiles.desk.edit(change).is_err() {
            let text = crate::i18n::tr("The note could not be saved.", "メモを保存できませんでした。");
            self.show_notice(text.into(), self.panel_owner(), super::widgets::REASON_FOR);
        }
        self.refresh_tiles(|a| a == crate::config::WidgetAction::Todo);
    }

    fn add_todo(&mut self) {
        let Some(field) = self.panel.as_ref().and_then(|p| p.field.as_ref()) else { return };
        let text = field.text();
        if text.trim().is_empty() {
            field.focus();
            return;
        }
        let mut added = false;
        self.edit_notes(|n| added = n.add(&text));
        if let Some(panel) = &mut self.panel
            && added
        {
            if let Some(field) = &panel.field {
                field.set_text("");
                field.focus();
            }
            // New ones are at the end.
            panel.state.row = usize::MAX;
        }
        self.refresh_panel();
    }

    fn panel_move(&mut self, x: i32, y: i32) {
        let Some(panel) = &mut self.panel else { return };
        if !panel.tracking && !self.offscreen {
            panel.tracking = track_mouse_leave(panel.hwnd);
        }
        if let Some((act, _)) = panel.held.clone() {
            let (x, _) = panel.point(x, y);
            let spot = panel.view.scene.spots.iter().find(|s| s.act == act);
            if let Some(value) = spot.map(|s| slider_value(s.rect, x)) {
                self.slide(&act, value, false);
            }
            return;
        }
        let hover = panel.act_at(x, y);
        if panel.touch.hover != hover {
            panel.touch.hover = hover;
            self.paint_panel();
        }
    }

    fn panel_leave(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        panel.tracking = false;
        if panel.touch.hover.take().is_some() && panel.held.is_none() {
            self.paint_panel();
        }
    }

    fn panel_press(&mut self, x: i32, y: i32) {
        let Some(panel) = &mut self.panel else { return };
        let hit = panel.act_at(x, y);
        // The keyboard starts from where the mouse was last.
        panel.touch = Touch { hover: hit, down: hit, focus: None };
        let Some(i) = hit else { return self.paint_panel() };
        let spot = panel.view.scene.spots[i].clone();
        if !self.offscreen {
            unsafe { SetCapture(panel.hwnd) };
        }
        if spot.slider.is_some() {
            let value = slider_value(spot.rect, panel.point(x, y).0);
            panel.held = Some((spot.act.clone(), value));
            self.slide(&spot.act, value, false);
        } else {
            self.paint_panel();
        }
    }

    fn panel_release(&mut self, x: i32, y: i32) -> Option<Action> {
        let panel = self.panel.as_mut()?;
        let down = panel.touch.down.take();
        let held = panel.held.take();
        let hit = panel.act_at(x, y);
        panel.touch.hover = hit;
        if !self.offscreen && unsafe { GetCapture() } == panel.hwnd {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if let Some((act, value)) = held {
            self.slide(&act, value, true);
            return None;
        }
        // Released somewhere else: not meant.
        let act = down.filter(|d| Some(*d) == hit).and_then(|i| panel.view.scene.spots.get(i)).map(|s| s.act.clone());
        let Some(act) = act else {
            self.paint_panel();
            return None;
        };
        self.panel_act(act)
    }

    fn panel_capture_lost(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        if panel.touch.down.take().is_some() | panel.held.take().is_some() {
            self.refresh_panel();
        }
    }

    fn panel_wheel(&mut self, x: i32, y: i32, delta: i32) {
        let Some(panel) = &mut self.panel else { return };
        panel.wheel += delta;
        let notches = panel.wheel / 120;
        panel.wheel %= 120;
        if notches == 0 || panel.held.is_some() {
            return;
        }
        let spot = panel.act_at(x, y).map(|i| panel.view.scene.spots[i].clone());
        if let Some((act, value)) = spot.and_then(|s| Some((s.act, s.slider?))).filter(|(act, _)| *act != Act::Seek) {
            self.slide(&act, (value + notches as f32 * STEP).clamp(0.0, 1.0), true);
        } else if panel.view.rows_beyond > 0 {
            let row = panel.state.row as i64 - i64::from(notches);
            panel.state.row = row.clamp(0, panel.view.rows_beyond as i64) as usize;
            self.refresh_panel();
        } else if panel.kind == WidgetPanel::Calendar {
            panel.state.month -= notches;
            self.refresh_panel();
        }
    }

    fn panel_key(&mut self, key: u16) -> Option<Action> {
        let panel = self.panel.as_mut()?;
        let count = panel.view.scene.spots.len();
        let focus = panel.touch.focus.filter(|i| *i < count);
        let spot = focus.map(|i| panel.view.scene.spots[i].clone());
        let forward = key == VK_RIGHT.0 || key == VK_UP.0;
        match key {
            k if k == VK_ESCAPE.0 => self.close_panel(),
            k if k == VK_TAB.0 && count > 0 => {
                let back = key_down(VK_SHIFT.0 as i32);
                panel.touch.focus = Some(match focus {
                    None if back => count - 1,
                    None => 0,
                    Some(i) if back => (i + count - 1) % count,
                    Some(i) => (i + 1) % count,
                });
                self.paint_panel();
            }
            k if [VK_LEFT.0, VK_RIGHT.0, VK_UP.0, VK_DOWN.0].contains(&k) => {
                if let Some((act, value)) = spot.and_then(|s| Some((s.act, s.slider?))) {
                    let step = STEP * if forward { 1.0 } else { -1.0 };
                    self.slide(&act, (value + step).clamp(0.0, 1.0), true);
                } else if panel.kind == WidgetPanel::Calendar {
                    panel.state.month += if key == VK_RIGHT.0 || key == VK_DOWN.0 { 1 } else { -1 };
                    self.refresh_panel();
                }
            }
            k if k == VK_RETURN.0 || k == VK_SPACE.0 => {
                if let Some(spot) = spot.filter(|s| s.slider.is_none()) {
                    return self.panel_act(spot.act);
                }
            }
            _ => {}
        }
        None
    }

    /// A slider was moved. `done`: this is where it stays.
    fn slide(&mut self, act: &Act, value: f32, done: bool) {
        if let Some(held) = self.panel.as_mut().and_then(|p| p.held.as_mut()) {
            held.1 = value;
        }
        let live = &mut self.tiles.hub.live;
        let order = match act {
            Act::Level(sound) => {
                if let Some(e) = live.audio.as_mut().and_then(|a| a.endpoint_mut(*sound)) {
                    e.level = value;
                    // Turning it up means that it is to be heard.
                    e.muted &= value <= 0.0;
                }
                Order::Level(*sound, value)
            }
            Act::AppLevel(key) => {
                if let Some(app) = live.audio.as_mut().and_then(|a| a.apps.iter_mut().find(|a| a.key == *key)) {
                    app.level = value;
                    app.muted &= value <= 0.0;
                }
                Order::AppLevel(key.clone(), value)
            }
            Act::Brightness(i) => {
                if let Some(screen) = live.screens.as_mut().and_then(|s| s.get_mut(*i)) {
                    screen.level = value;
                }
                // Quick Settings has one slider for all.
                let which = self.panel.as_ref().filter(|p| p.kind != WidgetPanel::Quick).map(|_| *i);
                Order::Brightness(which, value)
            }
            Act::Seek => {
                let Some(media) = &mut live.media else { return };
                let place = value * media.length;
                if !done {
                    // The player jumps once, when the slider is released.
                    return self.refresh_panel();
                }
                media.seek(place);
                Order::Seek(place)
            }
            _ => return,
        };
        self.tiles.hub.order(order);
        self.refresh_tiles(|a| !crate::live::topics_of(a).is_empty());
        self.refresh_panel();
        if self.needs_redraw {
            self.frame();
        }
    }

    /// The one place where a click or key on a panel does something.
    fn panel_act(&mut self, act: Act) -> Option<Action> {
        let idx = self.panel_owner();
        let now = self.tiles.desk.now();
        let desk = &mut self.tiles.desk;
        let panel = self.panel.as_mut()?;
        match act {
            Act::Mute(sound) => {
                let endpoint = self.tiles.hub.live.audio.as_mut().and_then(|a| a.endpoint_mut(sound))?;
                endpoint.muted = !endpoint.muted;
                let muted = endpoint.muted;
                self.tiles.hub.order(Order::Muted(sound, muted));
            }
            Act::Devices(sound) => {
                panel.state.devices = if panel.state.devices == Some(sound) { None } else { Some(sound) };
            }
            Act::Device(sound, id) => {
                panel.state.devices = None;
                self.tiles.hub.order(Order::Device(sound, id));
            }
            Act::AppMute(key) => {
                let apps = self.tiles.hub.live.audio.as_mut().map(|a| &mut a.apps)?;
                let app = apps.iter_mut().find(|a| a.key == key)?;
                app.muted = !app.muted;
                let muted = app.muted;
                self.tiles.hub.order(Order::AppMuted(key, muted));
            }
            Act::Track(track) => self.control_media(track),
            Act::Radio(kind) => {
                let on = !self.tiles.hub.live.radios.get(kind)?;
                self.tiles.hub.live.radios.set(kind, on);
                self.tiles.hub.order(Order::Radio(kind, on));
            }
            Act::Dark => {
                self.tiles.system_dark = !self.tiles.system_dark;
                self.start_widget_job(idx.unwrap_or(usize::MAX), super::widgets::Job::Dark);
            }
            Act::Awake => {
                self.toggle_awake();
            }
            Act::Month(months) => panel.state.month += months,
            Act::ThisMonth => panel.state.month = 0,
            Act::TimerSet(minutes) => {
                desk.timer = Countdown::minutes(minutes);
                desk.timer.toggle(now);
            }
            Act::TimerAdd(minutes) => desk.timer.add_minutes(minutes, now),
            Act::TimerToggle => desk.timer.toggle(now),
            Act::TimerReset => desk.timer = Countdown::minutes(panel.widget.timer_minutes()),
            Act::WatchToggle => desk.stopwatch.toggle(now),
            Act::WatchLap => desk.stopwatch.lap(now),
            Act::WatchReset => desk.stopwatch.reset(),
            Act::PomodoroToggle => desk.pomodoro.clock.toggle(now),
            Act::PomodoroSkip => desk.pomodoro.skip(now),
            Act::PomodoroReset => desk.pomodoro = Pomodoro::default(),
            Act::TodoAdd => self.add_todo(),
            Act::TodoToggle(i) => self.edit_notes(|n| {
                if let Some(todo) = n.todos.get_mut(i) {
                    todo.done = !todo.done;
                }
            }),
            Act::TodoRemove(i) => self.edit_notes(|n| n.remove(i)),
            Act::TodoClear => self.edit_notes(|n| n.remove_done()),
            Act::Refresh => {
                if let Some(place) = panel.widget.place() {
                    self.tiles.hub.live.weather.remove(place.key);
                }
                self.tiles.hub.look();
            }
            Act::Source => {
                self.close_panel();
                self.start_widget_job(idx.unwrap_or(usize::MAX), super::widgets::Job::WeatherSource);
                return None;
            }
            Act::Project => {
                self.close_panel();
                self.start_widget_job(idx.unwrap_or(usize::MAX), super::widgets::Job::Keys("Win+P"));
                return None;
            }
            Act::Open(tool) => {
                self.close_panel();
                self.start_widget_job(idx.unwrap_or(usize::MAX), super::widgets::Job::Open(tool));
                return None;
            }
            Act::Settings => {
                self.close_panel();
                return Some(Action::OpenSettings(idx));
            }
            // Only sliders.
            Act::Level(_) | Act::AppLevel(_) | Act::Brightness(_) | Act::Seek => return None,
        }
        self.refresh_tiles(|_| true);
        self.sync_tiles();
        self.refresh_panel();
        if self.needs_redraw {
            self.frame();
        }
        None
    }

    /// The pointer is over the panel, although the message came to the dock.
    pub(super) fn over_panel(&self, x: i32, y: i32) -> bool {
        self.panel.as_ref().is_some_and(|p| {
            let b = p.bounds;
            x >= b.left && x < b.right && y >= b.top && y < b.bottom
        })
    }

    pub(super) fn panel_wheel_at(&mut self, x: i32, y: i32, delta: i32) {
        if let Some(panel) = &self.panel {
            let pad = panel.pad();
            let (left, top) = (panel.bounds.left - pad, panel.bounds.top - pad);
            self.panel_wheel(x - left, y - top, delta);
        }
    }

    /// The configuration has changed: the widget may look or behave differently, or be gone.
    pub(super) fn panel_follows_config(&mut self) {
        let widget = self.panel_owner().and_then(|i| self.cfg.items.get(i)).map(|i| i.widget.clone());
        let Some(panel) = &mut self.panel else { return };
        match widget {
            // One in a group keeps the settings it was opened with.
            Some(widget) if widget.action().and_then(|a| a.panel()) == Some(panel.kind) => {
                panel.widget = widget;
                panel.bounds = RECT::default();
                self.refresh_panel();
            }
            Some(_) => self.refresh_panel(),
            None => self.close_panel(),
        }
    }
}

fn dock_hwnd() -> HWND {
    HWND(DOCK_HWND.load(Ordering::SeqCst) as *mut _)
}

fn request_close() {
    unsafe {
        let _ = PostMessageW(Some(dock_hwnd()), WM_APP_PANEL_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// The panel or its text field lost the focus to the window `other`.
fn focus_lost(other: isize) {
    let panel = PANEL_HWND.load(Ordering::SeqCst);
    let ours = [DOCK_HWND.load(Ordering::SeqCst), panel, field::hwnd()];
    // Closing by itself also takes the focus away.
    if panel != 0 && (other == 0 || !ours.contains(&other)) {
        request_close();
    }
}

/// Enter in the text field.
fn enter_pressed() {
    with_dock(|d| d.add_todo());
}

/// The text field of an open panel.
pub(super) fn is_field(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && hwnd.0 as isize == field::hwnd()
}

fn create_window(owner: HWND) -> windows::core::Result<HWND> {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        if !REGISTERED.swap(true, Ordering::SeqCst) {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("GoliDeck"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(hinst.into()),
            None,
        )
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = lparam_point(lp);
    match msg {
        // The shadow is not part of the panel: the pointer belongs to what lies under it.
        WM_NCHITTEST => {
            if with_dock(|d| d.panel.is_some() && !d.over_panel(x, y)).unwrap_or(false) {
                return LRESULT(HTTRANSPARENT as isize);
            }
        }
        WM_MOUSEMOVE => {
            with_dock(|d| d.panel_move(x, y));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_dock(|d| d.panel_leave());
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            with_dock(|d| d.panel_press(x, y));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let action = with_dock(|d| d.panel_release(x, y)).flatten();
            run_action(dock_hwnd(), action);
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_dock(|d| d.panel_capture_lost());
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            // The place of the wheel is one on the screen.
            with_dock(|d| d.panel_wheel_at(x, y, delta));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let action = with_dock(|d| d.panel_key(wp.0 as u16)).flatten();
            run_action(dock_hwnd(), action);
            return LRESULT(0);
        }
        WM_COMMAND if lp.0 != 0 && lp.0 == field::hwnd() => {
            if (wp.0 >> 16) as u32 == EN_CHANGE {
                unsafe { SetTimer(Some(hwnd), TIMER_SAVE, SAVE_AFTER, None) };
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_SAVE => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_SAVE);
            }
            with_dock(|d| d.save_field());
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => return field::colors(wp),
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                focus_lost(lp.0);
            }
            return LRESULT(0);
        }
        // Alt+F4 closes the panel only.
        WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
            request_close();
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(edge: Edge, work: RECT, scale: f32) -> Geom {
        let thick = 200;
        let (w, h) = (work.right - work.left, work.bottom - work.top);
        let (x, y, gw, gh) = match edge {
            Edge::Bottom => (work.left, work.bottom - thick, w, thick),
            Edge::Top => (work.left, work.top, w, thick),
            Edge::Left => (work.left, work.top, thick, h),
            Edge::Right => (work.right - thick, work.top, thick, h),
        };
        Geom { x, y, w: gw, h: gh, edge, scale, bg_thick: 70.0 * scale, ..Default::default() }
    }

    #[test]
    fn a_panel_fits_beside_the_dock_on_any_screen() {
        // The monitor of the test machines, one at 200%, and one left of the main one.
        let screens = [
            (RECT { left: 0, top: 0, right: 1024, bottom: 728 }, 1.0),
            (RECT { left: 0, top: 0, right: 1920, bottom: 1040 }, 2.0),
            (RECT { left: -2560, top: 40, right: 0, bottom: 1440 }, 1.25),
        ];
        for (work, scale) in screens {
            for edge in Edge::ALL {
                let g = geom(edge, work, scale);
                let len = if edge.is_horizontal() { g.w } else { g.h } as f32;
                for along in [0.0, len * 0.5, len] {
                    for h in [150.0, 420.0, 640.0] {
                        let (b, used) = place(&g, work, along, g.bg_thick, (view::WIDTH, h));
                        let what = format!("{edge:?} {work:?} {along} {h}: {b:?}");
                        assert!(b.left >= work.left && b.right <= work.right, "{what}");
                        assert!(b.top >= work.top && b.bottom <= work.bottom, "{what}");
                        assert!(used <= scale && used > scale * 0.5, "{what} at {used}");
                        // Never over the dock.
                        let clear = match edge {
                            Edge::Bottom => work.bottom - b.bottom,
                            Edge::Top => b.top - work.top,
                            Edge::Left => b.left - work.left,
                            Edge::Right => work.right - b.right,
                        };
                        assert!(clear as f32 > g.bg_thick, "{what}");
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod offscreen_tests {
    use std::path::Path;

    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{Config, IconShape, IconStyle, Item, WidgetAction, WidgetLook, tests::file_at};
    use crate::dock::widgets::Job;
    use crate::live::{Live, Update};
    use crate::scene::Rect;
    use crate::util::ComGuard;
    use crate::widget_os::{Sound, Tool, Track};

    fn dock(items: Vec<Item>) -> Dock {
        dock_with(items, |_| ())
    }

    fn dock_with(items: Vec<Item>, change: impl Fn(&mut Config)) -> Dock {
        let mut cfg = Config { items, ..Default::default() };
        change(&mut cfg);
        cfg.behavior.auto_hide = false;
        cfg.effects.add_remove = false;
        let mut dock = Dock::new(HWND::default(), cfg.sanitized(), file_at(Path::new("")), true).unwrap();
        dock.window_visible = true;
        dock.reveal = 1.0;
        dock.reveal_state = true;
        dock.tiles.hub.live = Live::sample();
        let post = dock.tiles.hub.post();
        post.send(Update::Weather("tokyo", Ok(crate::live::sample_weather())));
        dock.on_live();
        dock.refresh_tiles(|_| true);
        dock.frame();
        dock
    }

    fn widget(action: WidgetAction) -> Item {
        let mut item = Item::widget(action.into());
        item.widget.place = "tokyo".into();
        item
    }

    /// Pictures for looking at, if a folder for them is given.
    fn save(dock: &Dock, name: &str, surface: &Surface) {
        if let Some(dir) = std::env::var_os("GOLIDECK_PICTURES") {
            let path = Path::new(&dir).join(name);
            let (w, h) = (surface.width as u32, surface.height as u32);
            dock.loader.save_png(&path.to_string_lossy(), w, h, surface.pixels()).unwrap();
        }
    }

    fn middle(panel: &Panel, r: Rect, part: f32) -> (i32, i32) {
        let pad = panel.pad() as f32;
        let at = |v: f32| (v * panel.scale + pad) as i32;
        (at(r.x + r.w * part), at(r.y + r.h * 0.5))
    }

    fn click(dock: &mut Dock, act: Act) -> Option<Action> {
        let panel = dock.panel.as_ref().unwrap();
        let spot = panel.view.scene.spots.iter().find(|s| s.act == act);
        let (x, y) = middle(panel, spot.unwrap_or_else(|| panic!("no {act:?}")).rect, 0.5);
        dock.panel_move(x, y);
        dock.panel_press(x, y);
        dock.panel_release(x, y)
    }

    fn open(dock: &mut Dock, action: WidgetAction) {
        let item = widget(action);
        dock.toggle_panel(0, &item.widget, action.panel().unwrap());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn every_panel_is_drawn_in_both_modes() {
        crate::i18n::use_picture_language();
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for dark in [true, false] {
            let mut dock = dock(vec![widget(WidgetAction::Volume)]);
            dock.dark = dark;
            for (i, text) in ["Buy milk", "資料を送る", "Call the office about the new contract and the dates"].into_iter().enumerate() {
                dock.tiles.desk.notes.add(text);
                dock.tiles.desk.notes.todos[i].done = i == 1;
            }
            for action in WidgetAction::ALL.into_iter().filter(|a| a.panel().is_some()) {
                open(&mut dock, action);
                let panel = dock.panel.as_ref().unwrap();
                let shown = panel.surface.pixels().chunks(4).filter(|p| p[3] > 0).count();
                let area = (panel.bounds.right - panel.bounds.left) * (panel.bounds.bottom - panel.bounds.top);
                assert!(shown as i32 > area * 9 / 10, "{action:?}");
                let mode = if dark { "dark" } else { "light" };
                save(&dock, &format!("panel-{mode}-{}.png", action.key()), &panel.surface);
                dock.close_panel();
            }
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn docks_with_widgets_are_drawn_in_every_look() {
        crate::i18n::use_picture_language();
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let actions: Vec<WidgetAction> = WidgetAction::ALL.into_iter().filter(|a| a.panel().is_some() || a.is_wide()).collect();
        for (n, actions) in actions.chunks(11).enumerate() {
            let transparency = n > 0;
            for look in WidgetLook::ALL {
                for edge in [Edge::Bottom, Edge::Left] {
                    let mut dock = dock_with(actions.iter().copied().map(widget).collect(), |cfg| {
                        cfg.widgets.look = look;
                        cfg.position.edge = edge;
                    });
                    for (slot, r) in dock.layout.slots.iter().zip(&dock.layout.order) {
                        let SlotRef::Item(i) = r else { continue };
                        let tile = dock.icons[*i].as_ref().unwrap().tile.as_ref().unwrap();
                        assert_eq!(tile.scene.w > tile.scene.h, edge == Edge::Bottom && actions[*i].is_wide());
                        let want = dock.geom.size * tile.scene.w / tile.scene.h + dock.geom.spacing;
                        assert!((slot.len - want).abs() < 0.5, "{:?}: {} for {want}", actions[*i], slot.len);
                    }
                    for dark in [false, true] {
                        (dock.dark, dock.tiles.transparency) = (dark, transparency);
                        dock.tiles_changed();
                        dock.frame();
                        let mode = if dark { "dark" } else { "light" };
                        save(&dock, &format!("dock-{mode}-{n}-{look:?}-{edge:?}.png").to_lowercase(), &dock.gfx.surf);
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn a_background_of_its_own_changes_neither_size_nor_content_of_a_widget() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let actions = [
            WidgetAction::Volume,
            WidgetAction::NowPlaying,
            WidgetAction::Clock,
            WidgetAction::Weather,
            WidgetAction::System,
            WidgetAction::Calendar,
            WidgetAction::QuickSettings,
        ];
        let colors = ["", "#FFFFFF", "#000000", "#2F6FED", "#D9730D", "#7A4CE0", "#1F9D55"];
        for edge in [Edge::Bottom, Edge::Left] {
            let dock = |own: Option<IconShape>| {
                let items = actions.iter().zip(colors).map(|(a, color)| {
                    let mut item = widget(*a);
                    if let Some(shape) = own {
                        let style = IconStyle { shape, bg_color: color.into(), bg_opacity: 60, ..Default::default() };
                        item.set_style_overrides(&style, true, false);
                    }
                    item
                });
                dock_with(items.collect(), |cfg| cfg.position.edge = edge)
            };
            let common = dock(None);
            save(&common, &format!("own-{edge:?}-common.png").to_lowercase(), &common.gfx.surf);
            for shape in IconShape::ALL {
                let own = dock(Some(shape));
                save(&own, &format!("own-{edge:?}-{shape:?}.png").to_lowercase(), &own.gfx.surf);
                let places = |d: &Dock| d.layout.slots.iter().map(|s| (s.start, s.len)).collect::<Vec<_>>();
                assert_eq!(places(&own), places(&common), "{shape:?} {edge:?}");
                for i in 0..actions.len() {
                    let tile = |d: &Dock| {
                        let icon = d.icons[i].as_ref().unwrap();
                        let picture = icon.small.as_ref().unwrap();
                        let nodes: Vec<Rect> = icon.tile.as_ref().unwrap().scene.nodes.iter().map(|n| n.rect).collect();
                        (nodes, picture.size(), picture.pixels().to_vec())
                    };
                    let ((nodes, size, picture), (own_nodes, own_size, own_picture)) = (tile(&common), tile(&own));
                    assert_eq!((nodes, size), (own_nodes, own_size), "{:?} {shape:?} {edge:?}", actions[i]);
                    assert_ne!(picture, own_picture, "{:?} {shape:?} {edge:?}", actions[i]);
                }
            }
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn a_change_of_the_look_reaches_the_dock_and_the_open_panel() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let items: Vec<Item> = [WidgetAction::Volume, WidgetAction::Clock, WidgetAction::Weather, WidgetAction::Timer].map(widget).into();
        let mut dock = dock(items);
        open(&mut dock, WidgetAction::Volume);
        let shown = |d: &Dock| {
            let tile = |i: usize| d.icons[i].as_ref().unwrap().small.as_ref().unwrap().pixels().to_vec();
            (tile(0), tile(1), d.panel.as_ref().unwrap().surface.pixels().to_vec())
        };
        let mut last = shown(&dock);
        for (name, change) in [
            ("black", (|c| c.widgets.color = "#000000".into()) as fn(&mut Config)),
            ("white", |c| c.widgets.color = "#FFFFFF".into()),
            ("dense", |c| c.widgets.opacity = Some(85)),
            ("round", |c| c.widgets.corner = 50),
            ("blue", |c| c.widgets.color = "#2F6FED".into()),
        ] {
            let mut cfg = dock.cfg.clone();
            change(&mut cfg);
            dock.apply_config(cfg);
            dock.frame();
            save(&dock, &format!("look-{name}.png"), &dock.gfx.surf);
            save(&dock, &format!("look-{name}-panel.png"), &dock.panel.as_ref().unwrap().surface);
            let now = shown(&dock);
            assert!(now.0 != last.0 && now.1 != last.1, "{name}: tiles");
            let same = matches!(name, "dense" | "round");
            assert_eq!(now.2 == last.2, same, "{name}: panel");
            last = now;
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn the_volume_is_changed_on_the_dock_and_nothing_else_opens() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut dock = dock(vec![widget(WidgetAction::Volume), widget(WidgetAction::NowPlaying)]);
        open(&mut dock, WidgetAction::Volume);
        dock.tiles.hub.noted.clear();
        // Dragging the slider sends what the hand does and shows it at once.
        let panel = dock.panel.as_ref().unwrap();
        let slider = panel.view.scene.spots.iter().find(|s| s.act == Act::Level(Sound::Playback)).unwrap().rect;
        let (from, to) = (middle(panel, slider, 0.5), middle(panel, slider, 0.0));
        dock.panel_press(from.0, from.1);
        dock.panel_move(to.0 - 500, to.1 + 80);
        // A worker that has read the old value in the meantime does not move the slider.
        dock.tiles.hub.live.audio = Live::sample().audio;
        dock.refresh_panel();
        let shown = |dock: &Dock| {
            let spots = &dock.panel.as_ref().unwrap().view.scene.spots;
            spots.iter().find(|s| s.act == Act::Level(Sound::Playback)).unwrap().slider.unwrap()
        };
        assert_eq!(shown(&dock), 0.0);
        dock.panel_release(to.0 - 500, to.1 + 80);
        let levels: Vec<f32> = dock
            .tiles
            .hub
            .noted
            .iter()
            .map(|o| if let Order::Level(Sound::Playback, v) = o { *v } else { panic!("{o:?}") })
            .collect();
        assert!((levels[0] - 0.5).abs() < 0.03 && levels.last() == Some(&0.0), "{levels:?}");
        dock.tiles.hub.noted.clear();
        assert!(click(&mut dock, Act::Mute(Sound::Playback)).is_none());
        assert!(click(&mut dock, Act::AppMute("Game".into())).is_none());
        click(&mut dock, Act::Devices(Sound::Playback));
        click(&mut dock, Act::Device(Sound::Playback, "b".into()));
        assert_eq!(
            dock.tiles.hub.noted,
            [
                Order::Muted(Sound::Playback, true),
                Order::AppMuted("Game".into(), false),
                Order::Device(Sound::Playback, "b".into()),
            ]
        );
        assert_eq!(dock.jobs, [], "nothing was asked of Windows itself");
        // Released beside the button: not meant.
        dock.tiles.hub.noted.clear();
        let panel = dock.panel.as_ref().unwrap();
        let mute = panel.view.scene.spots.iter().find(|s| s.act == Act::Mute(Sound::Playback)).unwrap().rect;
        let (x, y) = middle(panel, mute, 0.5);
        dock.panel_press(x, y);
        dock.panel_release(x, y - 300);
        assert_eq!(dock.tiles.hub.noted, []);
        // The gear leads to the settings of Windows, for those who want them.
        click(&mut dock, Act::Open(Tool::SoundSettings));
        assert_eq!(dock.jobs, [Job::Open(Tool::SoundSettings)]);
        assert!(dock.panel.is_none());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn a_click_opens_a_panel_and_another_one_closes_it() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut dock = dock(vec![widget(WidgetAction::Volume), widget(WidgetAction::Calendar), widget(WidgetAction::NowPlaying)]);
        let press = |dock: &mut Dock, slot: usize, part: f32| {
            let s = dock.layout.slots[slot];
            let along = s.start + s.len * part;
            let cross = dock.layout.base + dock.geom.size * 0.5;
            let r = dock.local_rectf(along, along, cross, cross);
            dock.on_lbutton_down(r.left as i32, r.top as i32);
            let place = (r.top as i16 as u16 as isize) << 16 | r.left as i16 as u16 as isize;
            assert!(dock.on_lbutton_up(LPARAM(place)).is_none());
            dock.frame();
        };
        press(&mut dock, 0, 0.5);
        assert_eq!(dock.panel.as_ref().map(|p| p.kind), Some(WidgetPanel::Sound));
        press(&mut dock, 1, 0.5);
        assert_eq!(dock.panel.as_ref().map(|p| p.kind), Some(WidgetPanel::Calendar));
        press(&mut dock, 1, 0.5);
        assert!(dock.panel.is_none());
        // The buttons on the player are not the player.
        dock.tiles.hub.noted.clear();
        press(&mut dock, 2, 0.95);
        assert_eq!(dock.tiles.hub.noted, [Order::Track(Track::Next)]);
        assert!(dock.panel.is_none());
        press(&mut dock, 2, 0.3);
        assert_eq!(dock.panel.as_ref().map(|p| p.kind), Some(WidgetPanel::Media));
        // Without its item there is no panel.
        let mut cfg = dock.cfg.clone();
        cfg.items.remove(2);
        dock.apply_config(cfg);
        assert!(dock.panel.is_none());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn the_wheel_and_the_keyboard_change_values() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut dock = dock(vec![widget(WidgetAction::Volume), widget(WidgetAction::Brightness), widget(WidgetAction::Clock)]);
        let along = |dock: &Dock, slot: usize| dock.layout.slots[slot].center();
        let at = [0, 1, 2].map(|i| along(&dock, i));
        dock.tiles.hub.noted.clear();
        assert!(dock.turn_widget(at[0], 60) && dock.tiles.hub.noted.is_empty());
        assert!(dock.turn_widget(at[0], 60));
        assert!(dock.turn_widget(at[1], -240));
        assert!(!dock.turn_widget(at[2], 120), "a clock cannot be turned");
        assert_eq!(dock.tiles.hub.noted, [Order::Step(Sound::Playback, 5.0), Order::BrightnessStep(-10.0)]);
        open(&mut dock, WidgetAction::Calendar);
        dock.panel_key(VK_RIGHT.0);
        dock.panel_key(VK_RIGHT.0);
        dock.panel_key(VK_LEFT.0);
        assert_eq!(dock.panel.as_ref().unwrap().state.month, 1);
        dock.panel_key(VK_TAB.0);
        dock.panel_key(VK_RETURN.0);
        assert_eq!(dock.panel.as_ref().unwrap().state.month, 0);
        dock.panel_key(VK_ESCAPE.0);
        assert!(dock.panel.is_none());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC and DirectWrite"]
    fn timers_are_run_from_the_panel_and_seen_on_the_dock() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut item = widget(WidgetAction::Timer);
        item.widget.minutes = 7;
        let mut dock = dock(vec![item]);
        let words = |dock: &Dock| dock.icons[0].as_ref().unwrap().tile.as_ref().unwrap().scene.words();
        assert!(words(&dock).contains("07:00"));
        open(&mut dock, WidgetAction::Timer);
        click(&mut dock, Act::TimerSet(3));
        assert!(dock.tiles.desk.timer.counting() && words(&dock).contains("03:00"));
        dock.tiles.desk.pass(std::time::Duration::from_secs(181));
        dock.on_tiles_timer();
        assert_eq!(dock.notice.as_ref().map(|n| n.item), Some(Some(0)));
        assert!(!dock.tiles.desk.timer.counting());
        open(&mut dock, WidgetAction::Todo);
        assert!(dock.panel.is_some());
        dock.tiles.desk.notes.add("a");
        dock.refresh_panel();
        click(&mut dock, Act::TodoToggle(0));
        assert_eq!(dock.tiles.desk.notes.left(), 0);
        click(&mut dock, Act::TodoClear);
        assert!(dock.tiles.desk.notes.todos.is_empty());
    }
}
