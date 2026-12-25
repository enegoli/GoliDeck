//! The dock while one deck gives way to the next one. Pictures are taken of both, and only
//! those move: what is behind them has already changed. They, the timer and the additional
//! height of the window go away with the last frame.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoA,
};
use windows::core::BOOL;

use super::frame_layout::FrameLayout;
use super::gfx::{Bitmap, Canvas, Surface};
use super::layout::Slot;
use super::motion::{Face, Pane, Path, Stage};
use super::state::{Dock, Geom, SlotRef};
use crate::config::{DeckMotion, DeckScope, Edge};

/// The switch for animations in the settings of Windows.
pub(crate) fn system_animations() -> bool {
    // For watching the motions on a computer that has them turned off.
    #[cfg(debug_assertions)]
    if std::env::var_os("GOLIDECK_TEST_ANIMATIONS").is_some() {
        return true;
    }
    let mut on = BOOL::from(true);
    let read = unsafe {
        SystemParametersInfoA(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

/// One deck on the way.
struct Stop {
    deck: String,
    face: Face,
    /// The layout it rests in. Of the deck's own items only the space is left.
    lay: FrameLayout,
    /// How far the icons were magnified in the picture.
    zoom: f32,
}

pub(super) struct Transition {
    motion: DeckMotion,
    stage: Stage,
    /// Next to each other; the first one is at the place `first` of the path.
    stops: Vec<Stop>,
    first: i32,
    path: Path,
    /// The window as it was before it got higher.
    geom: Geom,
    /// The deck's own items are mixed here before they go over the bar.
    layer: Option<Bitmap>,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Transition {
    pub(super) fn whole(&self) -> bool {
        self.stage.scope == DeckScope::Dock
    }

    fn stop(&self, place: i32) -> Option<&Stop> {
        self.stops.get(usize::try_from(place - self.first).ok()?)
    }

    /// Index of the picture before the current place, and how far it is to the one after it.
    fn between(&self, now: Instant) -> (usize, f32) {
        let at = self.path.at(now) - self.first as f32;
        let i = (at.floor().max(0.0) as usize).min(self.stops.len().saturating_sub(2));
        (i, (at - i as f32).clamp(0.0, 1.0))
    }

    /// Where this deck comes next, and whether it already has a picture there.
    fn place_for(&self, deck: &str, forward: bool, now: Instant) -> (i32, bool) {
        let step = if forward { 1 } else { -1 };
        let next = self.path.to + step;
        if self.stop(next).is_some_and(|s| s.deck == deck) {
            return (next, true);
        }
        // Beyond the two that are seen now. A deck that was still to come is left out.
        let lower = self.first + self.between(now).0 as i32;
        (if forward { lower + 2 } else { lower - 1 }, false)
    }

    /// Turns to the picture at `place`. Those that are no longer passed are dropped.
    fn turn(&mut self, place: i32, new: Option<Stop>, now: Instant, time: Duration) {
        let lower = self.first + self.between(now).0 as i32;
        if let Some(stop) = new {
            if place < self.first {
                self.stops.insert(0, stop);
                self.first = place;
            } else {
                let i = (place - self.first) as usize;
                if i < self.stops.len() {
                    self.stops[i] = stop;
                } else {
                    self.stops.push(stop);
                }
            }
        }
        self.path.turn(now, place, time);
        let keep = lower.min(place)..=(lower + 1).max(place);
        let first = self.first;
        let mut at = first;
        self.stops.retain(|_| {
            at += 1;
            keep.contains(&(at - 1))
        });
        self.first = first.max(*keep.start());
    }

    /// What stays in place while the middle changes, between both layouts. All of the dock
    /// takes no clicks while it moves; nor do the items of the middle.
    pub(super) fn layout(&self, now: Instant) -> FrameLayout {
        let (i, f) = self.between(now);
        let (lo, hi) = (&self.stops[i].lay, &self.stops[i + 1].lay);
        let m = |a: f32, b: f32| mix(a, b, f);
        let same = lo.order == hi.order;
        let slots = if same {
            let pairs = lo.slots.iter().zip(&hi.slots);
            pairs
                .map(|(a, b)| Slot { start: m(a.start, b.start), len: m(a.len, b.len), scale: m(a.scale, b.scale) })
                .collect()
        } else {
            hi.slots.clone()
        };
        FrameLayout {
            order: hi.order.clone(),
            slots,
            presence: vec![1.0; hi.order.len()],
            bg_a0: m(lo.bg_a0, hi.bg_a0),
            bg_a1: m(lo.bg_a1, hi.bg_a1),
            c0: hi.c0,
            base: hi.base,
            hover_top: m(lo.hover_top, hi.hover_top),
            scroll_max: self.last().lay.scroll_max,
            ..FrameLayout::default()
        }
    }

    /// The one it is going to.
    fn last(&self) -> &Stop {
        self.stop(self.path.to).unwrap_or(&self.stops[0])
    }

    fn draw(&self, cv: &mut Canvas, now: Instant) {
        let (i, f) = self.between(now);
        self.stage.compose(cv, self.motion, &self.stops[i].face, &self.stops[i + 1].face, f);
    }

    /// Draws the whole dock.
    pub(super) fn draw_dock(&self, cv: &mut Canvas, now: Instant) {
        self.draw(cv, now);
    }

    /// Draws the deck's own items between the shared ones.
    pub(super) fn draw_middle(&mut self, cv: &mut Canvas, geom: &Geom, now: Instant) {
        let size = (geom.w.max(1) as u32, geom.h.max(1) as u32);
        let (i, f) = self.between(now);
        let (lo, hi) = (&self.stops[i].face, &self.stops[i + 1].face);
        self.stage.compose_middle(cv, &mut self.layer, size, self.motion, lo, hi, f);
    }

    /// The part along the dock that is drawn on until the end.
    pub(super) fn extent(&self) -> (f32, f32) {
        self.stops.windows(2).fold((f32::MAX, f32::MIN), |(a, b), pair| {
            let (lo, hi) = self.stage.extent(self.motion, &pair[0].face, &pair[1].face);
            (a.min(lo), b.max(hi))
        })
    }

    pub(super) fn panes(&self, now: Instant) -> Vec<Pane> {
        let (i, f) = self.between(now);
        self.stage.panes(self.motion, &self.stops[i].face, &self.stops[i + 1].face, f)
    }
}

impl Dock {
    /// How the deck changes now: not at all while nobody can see it, or where animations
    /// are not wanted. The chosen motion is kept for later.
    pub(super) fn deck_motion(&self) -> Option<(DeckScope, DeckMotion, Duration)> {
        let (motion, ms) = self.cfg.decks.motion();
        let shown = self.window_visible
            && self.reveal_state
            && self.reveal >= 1.0
            && !self.layout_pending
            && !self.user_hidden;
        let wanted = motion != DeckMotion::None
            && !self.cfg.effects.lightweight
            && (self.offscreen || system_animations());
        (shown && wanted).then_some((self.cfg.decks.scope, motion, Duration::from_millis(ms as u64)))
    }

    /// The pictures of the shown deck, unless some deck is already on its way.
    pub(super) fn start_leaving(&mut self, scope: DeckScope, motion: DeckMotion) -> bool {
        if self.transition.is_some() {
            return true;
        }
        let geom = self.geom;
        let lay = self.compute_layout();
        if scope == DeckScope::Dock {
            // Its icons are only pictures from now on.
            self.effects.clear();
            // Turning around, the dock gets higher than it is at rest.
            let content = lay.hover_top + if self.shows_all_labels() { geom.label_h + 6.0 } else { 0.0 };
            let middle = lay.c0 + geom.bg_thick * 0.5;
            let need = middle + self.stage(scope).headroom(motion, content - middle) + 4.0;
            self.raise_window((need - geom.thick).ceil().max(0.0));
        }
        let zoom = self.zoom;
        let Some(stop) = self.take_picture(scope, lay, zoom) else {
            self.geom = geom;
            return false;
        };
        self.zoom = 0.0;
        self.transition = Some(Transition {
            motion,
            stage: self.stage(scope),
            stops: vec![stop],
            first: 0,
            path: Path::new(0, 0, Instant::now(), Duration::ZERO),
            geom,
            layer: None,
        });
        true
    }

    /// The other half: the deck that is shown from now on comes in.
    pub(super) fn start_arriving(&mut self, forward: bool, time: Duration) {
        let Some(mut transition) = self.transition.take() else { return };
        // Taking the picture can take a moment. That is not a part of the movement.
        let (place, known) = transition.place_for(&self.deck, forward, Instant::now());
        let mut new = None;
        if !known {
            let lay = self.compute_layout_at(0.0);
            new = self.take_picture(transition.stage.scope, lay, 0.0);
            if new.is_none() {
                self.end_transition(transition);
                return;
            }
        }
        let now = Instant::now();
        if transition.stops.len() < 2 {
            let place = if forward { 1 } else { -1 };
            transition.path = Path::new(0, place, now, time);
            transition.first = place.min(0);
            if let Some(new) = new {
                transition.stops.insert((place > 0) as usize, new);
            }
        } else {
            transition.turn(place, new, now, time);
        }
        self.transition = Some(transition);
        self.full_present = true;
        self.needs_redraw = true;
    }

    /// Goes on with the transition, or ends it when its time is over.
    pub(super) fn update_transition(&mut self, now: Instant) {
        let Some(t) = &self.transition else { return };
        self.needs_redraw = true;
        if t.path.done(now) {
            self.finish_transition();
        }
    }

    /// Shows the deck that was on its way in, at rest. Everything that was only there for
    /// the movement is gone afterwards.
    pub(super) fn finish_transition(&mut self) {
        if let Some(t) = self.transition.take() {
            self.end_transition(t);
        }
    }

    fn end_transition(&mut self, t: Transition) {
        // Back to a deck whose picture was taken under the pointer: it goes on from there.
        self.zoom = if self.hovering { t.last().zoom } else { 0.0 };
        self.geom = t.geom;
        self.last_dirty = None;
        self.full_present = true;
        self.needs_redraw = true;
        self.layout = self.compute_layout();
    }

    /// Makes room for a movement toward the inside of the screen. The dock stays where it is.
    fn raise_window(&mut self, by: f32) {
        let g = &mut self.geom;
        let free = self.monitor.as_ref().map_or(0, |m| {
            let b = &m.bounds;
            match g.edge {
                Edge::Bottom => g.y - b.top,
                Edge::Top => b.bottom - g.y - g.h,
                Edge::Left => b.right - g.x - g.w,
                Edge::Right => g.x - b.left,
            }
        });
        let by = (by as i32).min(free).max(0);
        g.thick += by as f32;
        match g.edge {
            Edge::Bottom => (g.y, g.h) = (g.y - by, g.h + by),
            Edge::Top => g.h += by,
            Edge::Left => g.w += by,
            Edge::Right => (g.x, g.w) = (g.x - by, g.w + by),
        }
    }

    fn stage(&self, scope: DeckScope) -> Stage {
        let g = &self.geom;
        let across = |c0: f32, c1: f32| {
            let r = self.local_rectf(0.0, 1.0, c0, c1);
            if g.edge.is_horizontal() { (r.top, r.bottom) } else { (r.left, r.right) }
        };
        let base = g.edge_offset + g.out[3];
        Stage {
            scope,
            edge: g.edge,
            bar: across(g.edge_offset, g.edge_offset + g.bg_thick),
            icons: across(base, base + g.size),
            brink: across(0.0, 0.0).0,
            room: g.along_len,
            scale: g.scale,
        }
    }

    /// Draws the shown deck, or only its own items, and keeps the picture.
    fn take_picture(&mut self, scope: DeckScope, lay: FrameLayout, zoom: f32) -> Option<Stop> {
        let g = self.geom;
        if let Err(e) = self.gfx.ensure_size(g.w, g.h) {
            crate::util::log(&format!("no memory for the picture: {e}"));
            return None;
        }
        // Not a part of the window's contents: all of it has to be drawn again.
        self.full_present = true;
        let (from, to) = self.middle_slots(&lay);
        let first = lay.slots.get(from).map(|s| s.start);
        let middle = match lay.clip.filter(|_| lay.scroll_range.is_some()) {
            Some(_) => {
                let before = from.checked_sub(1).and_then(|i| lay.slots.get(i)).map(|s| s.end());
                let after = lay.slots.get(to).map(|s| s.start);
                (before.unwrap_or(lay.bg_a0 + g.out[0]), after.unwrap_or(lay.bg_a1 - g.out[2]))
            }
            None => {
                let end = lay.slots[..to].last().map(|s| s.end());
                match first.filter(|_| from < to).zip(end) {
                    Some(range) => range,
                    // Nothing of its own: a line between the shared items.
                    None => {
                        let before = lay.slots[..from].last().map(|s| s.end());
                        let at = before.or(first).unwrap_or((lay.bg_a0 + lay.bg_a1) * 0.5);
                        (at, at)
                    }
                }
            }
        };
        let mut surf = std::mem::replace(&mut self.gfx.surf, Surface::detached());
        let mut cv = surf.canvas();
        cv.clear(RECT { left: 0, top: 0, right: g.w, bottom: g.h });
        self.icon_blur.clear();
        let now = Instant::now();
        let (span, own) = match scope {
            DeckScope::Dock => {
                self.draw_last_live_glass(&mut cv, &lay);
                self.paint(&mut cv, &lay, true, now);
                ((lay.bg_a0, lay.bg_a1), FrameLayout::default())
            }
            DeckScope::Items => {
                let own = part(&lay, from, to);
                self.paint(&mut cv, &own, false, now);
                (middle, own)
            }
        };
        let everything = RECT { left: 0, top: 0, right: g.w, bottom: g.h };
        let (pic, at) = cv.cut(everything);
        self.gfx.surf = surf;
        self.icon_blur.clear();
        // What a scrolled list hides is no part of the movement.
        let view = own.clip.unwrap_or((f32::MIN, f32::MAX));
        let mut cells: Vec<(f32, f32)> = own
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (a, b) = (s.start, s.end());
                if own.is_scrollable_slot(i) { (a.max(view.0), b.min(view.1)) } else { (a, b) }
            })
            .chain(own.btn_prev)
            .chain(own.btn_next)
            .filter(|(a, b)| b - a >= 1.0)
            .collect();
        cells.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rest = match scope {
            DeckScope::Dock => part(&lay, 0, 0),
            DeckScope::Items => without(&lay, from, to),
        };
        Some(Stop {
            deck: self.deck.clone(),
            face: Face { pic: std::rc::Rc::new(pic), at, span, cells },
            lay: rest,
            zoom,
        })
    }

    /// The slots that change with the deck. The group of minimized windows is not one of
    /// them, unless it scrolls along.
    fn middle_slots(&self, lay: &FrameLayout) -> (usize, usize) {
        let (from, mut to) = self.own_slots(&lay.order);
        let scrolls = lay.scroll_range.is_some_and(|(_, end)| end == lay.order.len());
        if !scrolls && to > from && lay.order.get(to - 1) == Some(&SlotRef::Minimized) {
            to -= 1;
        }
        (from, to)
    }
}

/// The layout with only the slots `from..to`.
fn part(lay: &FrameLayout, from: usize, to: usize) -> FrameLayout {
    let mut own = lay.clone();
    own.order = lay.order[from..to].to_vec();
    own.slots = lay.slots[from..to].to_vec();
    own.presence = lay.presence[from..to].to_vec();
    own.scroll_range = lay.scroll_range.map(|(a, b)| (a.max(from) - from, b.min(to).max(from) - from));
    own
}

/// The layout without them.
fn without(lay: &FrameLayout, from: usize, to: usize) -> FrameLayout {
    let mut rest = lay.clone();
    rest.order.drain(from..to);
    rest.slots.drain(from..to);
    rest.presence.drain(from..to);
    rest
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use std::path::Path as FilePath;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{Config, DockBackground, Item, LabelMode, MAIN_DECK, SharedPlace, WidgetAction, tests::file_at};
    use crate::util::ComGuard;

    const FIRST: [WidgetAction; 7] = [
        WidgetAction::ShowDesktop, WidgetAction::DeckNext, WidgetAction::VolumeUp, WidgetAction::MediaPlay,
        WidgetAction::WindowMinimize, WidgetAction::Snip, WidgetAction::VolumeMixer,
    ];
    const SECOND: [WidgetAction; 7] = [
        WidgetAction::ShowDesktop, WidgetAction::MicMute, WidgetAction::MediaNext, WidgetAction::WindowMaximize,
        WidgetAction::DeckList, WidgetAction::VolumeMute, WidgetAction::VolumeMixer,
    ];

    /// Two decks of five items between a shared one on either side, as in the reference.
    fn test_dock(edge: Edge, change: impl FnOnce(&mut Config)) -> (Dock, String) {
        let mut cfg = Config::default();
        // Another test may set it at any time, to the same one.
        crate::i18n::apply(cfg.settings.language);
        cfg.position.edge = edge;
        cfg.effects.glow = false;
        cfg.behavior.auto_hide = false;
        let item = |action: WidgetAction| Item::widget(action.into());
        let shared = |action, place| Item { shared: place, ..item(action) };
        cfg.items = vec![shared(FIRST[0], SharedPlace::Start)];
        cfg.items.extend(FIRST[1..6].iter().map(|a| item(*a)));
        cfg.items.push(shared(FIRST[6], SharedPlace::End));
        let b = cfg.add_deck("B", None);
        cfg.insert_into_deck(&b, 0, SECOND[1..6].iter().map(|a| item(*a)).collect());
        change(&mut cfg);
        let mut dock = Dock::new(HWND::default(), cfg.sanitized(), file_at(FilePath::new("")), true).unwrap();
        dock.window_visible = true;
        dock.reveal = 1.0;
        dock.reveal_state = true;
        dock.render();
        (dock, b)
    }

    /// The part of the picture that the window has at rest, and the rest of it.
    fn shown(dock: &Dock, rest: &Geom) -> (Vec<u8>, Vec<u8>) {
        let g = &dock.geom;
        let (dx, dy) = match g.edge {
            Edge::Bottom => (0, g.h - rest.h),
            Edge::Right => (g.w - rest.w, 0),
            Edge::Top | Edge::Left => (0, 0),
        };
        let (mut inside, mut outside) = (Vec::new(), Vec::new());
        for (y, row) in dock.gfx.pixels().chunks_exact(4 * g.w as usize).enumerate() {
            if (dy..dy + rest.h).contains(&(y as i32)) {
                let (a, b) = (4 * dx as usize, 4 * (dx + rest.w) as usize);
                inside.extend_from_slice(&row[a..b]);
                outside.extend_from_slice(&row[..a]);
                outside.extend_from_slice(&row[b..]);
            } else {
                outside.extend_from_slice(row);
            }
        }
        (inside, outside)
    }

    /// The largest difference of a color, and of anything outside the window at rest.
    fn difference(a: &(Vec<u8>, Vec<u8>), b: &(Vec<u8>, Vec<u8>)) -> u8 {
        assert_eq!(a.0.len(), b.0.len());
        let rows = a.0.chunks(1024).zip(b.0.chunks(1024)).filter(|(a, b)| a != b);
        let inside = rows.flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b))).max();
        let empty = [0; 1024];
        let rest = a.1.chunks(1024).chain(b.1.chunks(1024)).filter(|row| **row != empty[..row.len()]);
        inside.into_iter().chain(rest.flatten().copied()).max().unwrap_or(0)
    }

    fn hold(dock: &mut Dock, at: f32) {
        let t = dock.transition.as_mut().unwrap();
        t.path = Path::hold(t.first as f32 + at, t.path.to);
        dock.render();
    }

    fn choose(cfg: &mut Config, scope: DeckScope, motion: DeckMotion) {
        cfg.decks.scope = scope;
        match scope {
            DeckScope::Items => cfg.decks.items_motion = motion,
            DeckScope::Dock => cfg.decks.dock_motion = motion,
        }
    }

    fn motions() -> impl Iterator<Item = (DeckScope, DeckMotion)> {
        [DeckScope::Dock, DeckScope::Items].into_iter().flat_map(|scope| {
            scope.motions().iter().filter(|m| **m != DeckMotion::None).map(move |m| (scope, *m))
        })
    }

    /// Keeps the picture if `GOLIDECK_FRAMES` is set.
    fn write(dock: &Dock, name: &str) {
        if let Some(dir) = std::env::var_os("GOLIDECK_FRAMES") {
            let (path, g) = (FilePath::new(&dir).join(format!("{name}.png")), dock.geom);
            dock.loader.save_png(&path.to_string_lossy(), g.w as u32, g.h as u32, dock.gfx.pixels()).unwrap();
        }
    }

    /// Goes to the second deck and looks at the first frame, the last one, and what is there
    /// afterwards.
    fn joins(edge: Edge, scope: DeckScope, motion: DeckMotion, change: fn(&mut Config, &str), start: fn(&mut Dock)) {
        let what = format!("{edge:?} {scope:?} {motion:?}");
        let ready = |motion| {
            let (mut dock, b) = test_dock(edge, |c| {
                choose(c, scope, motion);
                let b = c.decks.list[1].id.clone();
                change(c, &b);
            });
            start(&mut dock);
            dock.full_present = true;
            dock.render();
            (dock, b)
        };
        let (mut dock, b) = ready(motion);
        let geom = dock.geom;
        let before = shown(&dock, &geom);
        write(&dock, "before");
        dock.go_to_deck(&b);
        assert!(dock.transition.is_some(), "{what}");
        hold(&mut dock, 0.0);
        write(&dock, "first");
        let apart = difference(&before, &shown(&dock, &geom));
        assert!(apart <= 3, "{what}: first frame, {apart}");
        for f in [0.25, 0.5, 0.75] {
            hold(&mut dock, f);
            // A sign on clear glass has a contrast of about 140, and a crossfade a quarter of it.
            let apart = difference(&before, &shown(&dock, &geom));
            assert!(apart > 30, "{what} at {f}: {apart}");
        }
        hold(&mut dock, 1.0);
        let last = shown(&dock, &geom);
        write(&dock, "last");
        dock.hovering = false;
        dock.finish_transition();
        assert!(dock.transition.is_none() && dock.geom == geom, "{what}");
        dock.render();
        write(&dock, "after");
        let apart = difference(&last, &shown(&dock, &geom));
        assert!(apart <= 3, "{what}: last frame, {apart}");
        // Exactly what a dock shows that has never moved.
        let (mut still, b) = ready(DeckMotion::None);
        still.hovering = false;
        still.zoom = 0.0;
        still.go_to_deck(&b);
        assert!(still.deck == b && still.transition.is_none(), "{what}");
        still.full_present = true;
        still.render();
        write(&dock, "moved");
        write(&still, "still");
        let (moved, still) = (shown(&dock, &geom), shown(&still, &geom));
        let differ: Vec<(usize, usize)> = (0..moved.0.len() / 4)
            .filter(|i| moved.0[i * 4..i * 4 + 4] != still.0[i * 4..i * 4 + 4])
            .map(|i| (i % geom.w as usize, i / geom.w as usize))
            .collect();
        assert!(moved == still, "{what}: something is left over at {:?}..{:?}, {}", differ.first(), differ.last(), differ.len());
    }

    fn all_join(edges: &[Edge], change: fn(&mut Config, &str), start: fn(&mut Dock)) {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for edge in edges {
            for (scope, motion) in motions() {
                joins(*edge, scope, motion, change, start);
            }
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn every_motion_joins_both_resting_docks_without_a_trace() {
        all_join(&Edge::ALL, |_, _| (), |_| ());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn motions_join_decks_of_different_lengths() {
        // Two items, and none at all.
        let few = |c: &mut Config, b: &str| {
            let own = c.deck_view(b, false).items;
            for i in own.into_iter().skip(2).rev() {
                c.items.remove(i);
            }
        };
        all_join(&[Edge::Bottom], few, |_| ());
        all_join(&[Edge::Left], |c, b| c.items.retain(|i| i.deck != b), |_| ());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn motions_join_docks_that_scroll() {
        all_join(&[Edge::Bottom], |c, _| c.icons.max_visible = 3, |dock| {
            assert!(dock.layout.scroll_max > 60.0);
            dock.scroll = 60.0;
            dock.scroll_target = 60.0;
        });
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn motions_join_magnified_icons_labels_and_bare_docks() {
        all_join(&[Edge::Bottom], |c, _| c.style.label_mode = LabelMode::Always, |_| ());
        // The label under the pointer goes away at once.
        let bare = |c: &mut Config, _: &str| {
            c.style.background = Some(DockBackground::None);
            c.style.label_mode = LabelMode::Never;
        };
        all_join(&[Edge::Bottom], bare, |dock| {
            dock.hovering = true;
            dock.zoom = 1.0;
            dock.mouse_along = dock.layout.slots[2].center();
        });
        all_join(&[Edge::Top], |c, _| c.decks.include_shared = false, |_| ());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn the_name_never_covers_a_turning_dock() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for (scope, seen) in [(DeckScope::Dock, false), (DeckScope::Items, true)] {
            let picture = |named: bool, end: bool| {
                let (mut dock, _) = test_dock(Edge::Bottom, |c| {
                    choose(c, scope, DeckMotion::Slide);
                    c.decks.show_name = named;
                });
                dock.step_deck(true);
                hold(&mut dock, 0.5);
                if end {
                    dock.finish_transition();
                    dock.render();
                }
                dock.gfx.pixels().to_vec()
            };
            assert_eq!(picture(true, false) != picture(false, false), seen, "{scope:?}");
            assert!(picture(true, true) != picture(false, true), "{scope:?}: afterwards");
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn quick_changes_go_to_the_latest_deck() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for (scope, motion) in motions() {
            let (mut dock, b) = test_dock(Edge::Bottom, |c| choose(c, scope, motion));
            let mut cfg = dock.cfg.clone();
            let c = cfg.add_deck("C", None);
            let d = cfg.add_deck("D", None);
            dock.apply_config(cfg);
            let geom = dock.geom;
            dock.step_deck(true);
            hold(&mut dock, 0.4);
            dock.step_deck(true);
            assert_eq!(dock.deck, c);
            {
                let t = dock.transition.as_ref().unwrap();
                assert_eq!((t.first, t.path.to, t.stops.len()), (0, 2, 3));
                assert!((t.path.at(Instant::now()) - 0.4).abs() < 0.1, "goes on from there");
            }
            // Previous while C is on its way: B, without passing C.
            dock.step_deck(false);
            assert_eq!(dock.deck, b);
            {
                let t = dock.transition.as_ref().unwrap();
                assert_eq!((t.path.to, t.stops.len(), t.last().deck.as_str()), (1, 2, b.as_str()));
            }
            // Many in a row never pile up.
            for _ in 0..12 {
                dock.step_deck(true);
                assert!(dock.transition.as_ref().unwrap().stops.len() <= 3);
            }
            assert_eq!(dock.deck, dock.transition.as_ref().unwrap().last().deck);
            dock.go_to_deck(&d);
            dock.render();
            dock.finish_transition();
            assert!(dock.geom == geom && dock.transition.is_none());
            // Round the end of the list it still goes on in the direction of the input.
            dock.step_deck(true);
            assert_eq!(dock.deck, MAIN_DECK);
            assert_eq!(dock.transition.as_ref().unwrap().path.to, 1);
            dock.finish_transition();
            dock.step_deck(false);
            assert_eq!((dock.deck.as_str(), dock.transition.as_ref().unwrap().path.to), (d.as_str(), -1));
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn moving_items_take_no_input() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for scope in [DeckScope::Dock, DeckScope::Items] {
            let (mut dock, b) = test_dock(Edge::Bottom, |c| c.decks.scope = scope);
            let centers: Vec<f32> = dock.layout.slots.iter().map(Slot::center).collect();
            dock.go_to_deck(&b);
            hold(&mut dock, 0.5);
            let hits: Vec<bool> = centers.iter().map(|c| dock.item_at(*c).is_some()).collect();
            // The shared ones on both sides stay where they are, unless the whole dock moves.
            let fixed = scope == DeckScope::Items;
            assert_eq!(hits, [fixed, false, false, false, false, false, fixed]);
            // Every reason to stop ends at the new deck, at rest.
            dock.relayout();
            assert!(dock.transition.is_none() && dock.deck == b);
            dock.layout = dock.compute_layout();
            assert!(centers.iter().all(|c| dock.item_at(*c).is_some()));
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn nothing_moves_where_it_is_not_wanted_or_seen() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        type Change = fn(&mut Dock);
        let cases: [(&str, Change); 5] = [
            ("lightweight", |d| d.cfg.effects.lightweight = true),
            ("none", |d| d.cfg.decks.items_motion = DeckMotion::None),
            ("hidden", |d| d.window_visible = false),
            ("sliding out", |d| d.reveal = 0.5),
            ("display change", |d| d.layout_pending = true),
        ];
        for (what, change) in cases {
            let (mut dock, b) = test_dock(Edge::Bottom, |_| ());
            assert!(dock.deck_motion().is_some());
            change(&mut dock);
            dock.go_to_deck(&b);
            assert!(dock.transition.is_none() && dock.deck == b, "{what}");
        }
    }

    /// How long the frames take: run it with `--release --nocapture`.
    #[test]
    #[ignore = "Measures"]
    fn frame_times() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        for (scope, motion) in motions() {
            let (mut dock, b) = test_dock(Edge::Bottom, |c| {
                choose(c, scope, motion);
                (c.icons.size, c.icons.zoom_size) = (64, 96);
                let more = (0..12).map(|i| Item::widget(FIRST[i % 7].into())).collect();
                c.insert_into_deck(MAIN_DECK, 2, more);
            });
            let start = Instant::now();
            dock.go_to_deck(&b);
            let first = start.elapsed();
            let mut times: Vec<Duration> = (0..=60)
                .map(|i| {
                    let start = Instant::now();
                    hold(&mut dock, i as f32 / 60.0);
                    start.elapsed()
                })
                .collect();
            times.sort();
            println!("{scope:?} {motion:?}: start {first:?}, frame {:?}, longest {:?}", times[30], times[60]);
        }
    }

    /// Writes the frames of every motion to a folder, for looking at them next to the
    /// reference: `GOLIDECK_FRAMES`, and optionally `GOLIDECK_FRAMES_EDGE`. On the way back
    /// (`GOLIDECK_FRAMES_BACK`) the first frame is the one where the deck arrives.
    #[test]
    #[ignore = "Writes pictures"]
    fn write_frames() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let edge = std::env::var("GOLIDECK_FRAMES_EDGE").unwrap_or_default();
        let edge = Edge::ALL.into_iter().find(|e| format!("{e:?}") == edge).unwrap_or(Edge::Bottom);
        let background = std::env::var("GOLIDECK_FRAMES_BACKGROUND").unwrap_or_default();
        for (scope, motion) in motions() {
            let (mut dock, b) = test_dock(edge, |c| {
                choose(c, scope, motion);
                c.position.edge_offset = std::env::var("GOLIDECK_FRAMES_OFFSET").map_or(8, |v| v.parse().unwrap());
                c.glass.tint_opacity = 60;
                // As large as in the reference.
                if std::env::var_os("GOLIDECK_FRAMES_LARGE").is_some() {
                    (c.icons.size, c.icons.zoom_size, c.icons.spacing) = (66, 80, 16);
                    c.icon_style.shape = crate::config::IconShape::Rounded;
                }
                if background == "none" {
                    c.style.background = Some(DockBackground::None);
                }
            });
            dock.go_to_deck(&b);
            if std::env::var_os("GOLIDECK_FRAMES_BACK").is_some() {
                dock.finish_transition();
                dock.go_to_deck(MAIN_DECK);
            }
            for percent in [0, 10, 25, 50, 75, 90, 100] {
                hold(&mut dock, percent as f32 / 100.0);
                write(&dock, &format!("{scope:?}-{motion:?}-{percent:03}"));
            }
        }
    }
}
