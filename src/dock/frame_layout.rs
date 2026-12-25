//! Coordinate conversions, 3-section scroll/magnification frame layout, and item identity matching.

use std::time::Instant;

use super::animation::ease;
use super::layout::{AxisMap, Slot, ZoomParams};
use super::state::{Dock, DropAt, SlotRef};
use crate::config::{Edge, Item, ItemKind, SharedPlace, ShowEffect};

pub(crate) struct SectionTargets {
    pub(crate) rest: Vec<(f32, f32)>,
    pub(crate) presence: Vec<f32>,
    pub(crate) mid_start: usize,
    pub(crate) mid_end: usize,
    pub(crate) prefix_len: f32,
    pub(crate) middle_view_len: f32,
    pub(crate) suffix_len: f32,
    pub(crate) btn_w: f32,
    pub(crate) scroll_max: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScrollDir {
    Prev,
    Next,
}

impl ScrollDir {
    /// The sign of a movement in this direction.
    pub(crate) fn sign(self) -> f32 {
        match self {
            ScrollDir::Prev => -1.0,
            ScrollDir::Next => 1.0,
        }
    }
}

pub(crate) struct ScrollHold {
    pub(crate) dir: ScrollDir,
    pub(crate) started: Instant,
    pub(crate) last_step: Instant,
}

/// Layout of one frame (canonical coordinates: along the edge / distance from the edge).
#[derive(Clone, Default, Debug)]
pub(crate) struct FrameLayout {
    pub order: Vec<SlotRef>,
    pub slots: Vec<Slot>,
    pub bg_a0: f32,
    pub bg_a1: f32,
    /// distance of the background's edge side from the screen edge
    pub c0: f32,
    /// distance of the icons' base line from the screen edge
    pub base: f32,
    /// top of the hover area (distance from edge)
    pub hover_top: f32,
    /// Presence of each slot (0..1): items growing in or shrinking away.
    pub presence: Vec<f32>,
    /// Visible part along the axis of the scrollable section when it overflows (`max_visible`).
    pub clip: Option<(f32, f32)>,
    /// Slot index range `(start, end)` inside `order` belonging to the scrollable section.
    pub scroll_range: Option<(usize, usize)>,
    /// Clickable scroll buttons around the scrollable section (`scroll_buttons` enabled).
    pub btn_prev: Option<(f32, f32)>,
    pub btn_next: Option<(f32, f32)>,
    /// More items before / after the visible part.
    pub more: (bool, bool),
    /// Largest scroll offset (px).
    pub scroll_max: f32,
}

impl FrameLayout {
    /// Queued clicks and drops can arrive after a list edit but before render.
    /// Keep the scroll bounds for animation, never the old item indices.
    pub(super) fn invalidate_item_hits(&mut self) {
        self.order.clear();
        self.slots.clear();
        self.presence.clear();
    }

    /// True if slot `si` belongs to the clipped scrollable section.
    pub fn is_scrollable_slot(&self, si: usize) -> bool {
        self.scroll_range
            .map(|(a, b)| si >= a && si < b)
            .unwrap_or(false)
    }

    /// Whether there are more items in that direction.
    pub fn can_scroll(&self, dir: ScrollDir) -> bool {
        match dir {
            ScrollDir::Prev => self.more.0,
            ScrollDir::Next => self.more.1,
        }
    }

    /// Which scroll button (if any) contains `pos`.
    pub fn hit_scroll_btn(&self, pos: f32) -> Option<ScrollDir> {
        if let Some((a, b)) = self.btn_prev
            && pos >= a
            && pos < b
        {
            return Some(ScrollDir::Prev);
        }
        if let Some((a, b)) = self.btn_next
            && pos >= a
            && pos < b
        {
            return Some(ScrollDir::Next);
        }
        None
    }

    /// True if slot `si` is ordered before `along`, respecting clipped scroll boundaries
    /// so scrolled-out items never cross into fixed prefix/suffix regions.
    pub fn slot_is_before(&self, si: usize, along: f32) -> bool {
        if self.is_scrollable_slot(si)
            && let Some((c0, c1)) = self.clip
        {
            if along < c0 {
                return false;
            }
            if along > c1 {
                return true;
            }
        }
        self.slots
            .get(si)
            .map(|s| along > s.center())
            .unwrap_or(false)
    }

    /// Index of the slot under `pos`, ignoring slots scrolled out of view and scroll buttons.
    pub fn hit(&self, pos: f32) -> Option<usize> {
        if self.hit_scroll_btn(pos).is_some() {
            return None;
        }
        for (si, s) in self.slots.iter().enumerate() {
            if self.is_scrollable_slot(si)
                && let Some((a, b)) = self.clip
                && (pos < a || pos >= b)
            {
                continue;
            }
            if pos >= s.start && pos < s.end() {
                return Some(si);
            }
        }
        None
    }
}

impl Dock {
    /// Screen point -> (along, cross) in window space.
    pub(crate) fn to_axes(&self, sx: i32, sy: i32) -> (f32, f32) {
        let g = &self.geom;
        let lx = (sx - g.x) as f32 + 0.5;
        let ly = (sy - g.y) as f32 + 0.5;
        match g.edge {
            Edge::Bottom => (lx, g.h as f32 - ly),
            Edge::Top => (lx, ly),
            Edge::Left => (ly, lx),
            Edge::Right => (ly, g.w as f32 - lx),
        }
    }

    pub(crate) fn local_to_axes(&self, lx: i32, ly: i32) -> (f32, f32) {
        self.to_axes(lx + self.geom.x, ly + self.geom.y)
    }

    /// Canonical rect -> window-local rect (left, top, right, bottom).
    pub(crate) fn canon_rect(&self, a0: f32, a1: f32, c0: f32, c1: f32) -> (f32, f32, f32, f32) {
        let g = &self.geom;
        let (w, h) = (g.w as f32, g.h as f32);
        match g.edge {
            Edge::Bottom => (a0, h - c1, a1, h - c0),
            Edge::Top => (a0, c0, a1, c1),
            Edge::Left => (c0, a0, c1, a1),
            Edge::Right => (w - c1, a0, w - c0, a1),
        }
    }

    /// Along-axis extent of the unmagnified background. Computed from the
    /// config rather than taken from the last rendered frame: a dock that
    /// starts hidden has never been rendered.
    pub(crate) fn rest_extent(&self) -> (f32, f32) {
        let l = self.compute_layout_at(0.0);
        (l.bg_a0, l.bg_a1)
    }

    /// Slot order for the current frame, taking drags into account.
    pub(crate) fn slot_order(&self) -> Vec<SlotRef> {
        let mut order: Vec<SlotRef> = self
            .view
            .items
            .iter()
            .filter(|&&i| self.drag.as_ref().map(|d| d.item != i).unwrap_or(true))
            .map(|&i| SlotRef::Item(i))
            .collect();
        if let Some(d) = &self.drag
            && !d.off
        {
            order.insert(d.insert.min(order.len()), SlotRef::Gap);
        }
        if let Some(e) = &self.ext_drag
            && let DropAt::Insert(i) = e.at
        {
            order.insert(i.min(order.len()), SlotRef::Gap);
        }
        // Removed items shrinking away, at the place they had.
        for (k, gh) in self.ghosts.iter().enumerate() {
            let mut pos = 0;
            let mut items_seen = 0;
            while pos < order.len() && items_seen < gh.at {
                if matches!(order[pos], SlotRef::Item(_)) {
                    items_seen += 1;
                }
                pos += 1;
            }
            order.insert(pos, SlotRef::Ghost(k));
        }
        if self.show_minimized_slot() {
            order.push(SlotRef::Minimized);
        }
        order
    }

    fn show_minimized_slot(&self) -> bool {
        self.cfg.running.management
            && self.running.minimized_count() > 0
            && !matches!(
                self.cfg.running.minimized_view,
                crate::config::MinimizedView::Registered
            )
    }

    pub(crate) fn compute_layout(&self) -> FrameLayout {
        self.compute_layout_at(self.zoom)
    }

    pub(crate) fn is_separator(&self, r: SlotRef) -> bool {
        match r {
            SlotRef::Item(i) => self
                .cfg
                .items
                .get(i)
                .map(|it| it.kind == ItemKind::Separator)
                .unwrap_or(false),
            SlotRef::Ghost(k) => self.ghosts.get(k).map(|g| g.separator).unwrap_or(false),
            SlotRef::Gap | SlotRef::Minimized => false,
        }
    }

    pub(crate) fn is_scroll_boundary(&self, r: SlotRef) -> bool {
        match r {
            SlotRef::Item(i) => self
                .cfg
                .items
                .get(i)
                .map(|it| it.kind == ItemKind::ScrollBoundary)
                .unwrap_or(false),
            SlotRef::Ghost(_) | SlotRef::Gap | SlotRef::Minimized => false,
        }
    }

    pub(crate) fn is_divider(&self, r: SlotRef) -> bool {
        self.is_separator(r) || self.is_scroll_boundary(r)
    }

    /// Where the deck's own slots begin and end in `order`. The shared items on both sides
    /// never scroll.
    pub(super) fn own_slots(&self, order: &[SlotRef]) -> (usize, usize) {
        let shared = |r: &SlotRef| {
            let item = match r {
                SlotRef::Item(i) => Some(*i),
                SlotRef::Gap => self.drag.as_ref().map(|d| d.item),
                SlotRef::Ghost(_) | SlotRef::Minimized => None,
            };
            item.and_then(|i| self.cfg.items.get(i)).map_or(SharedPlace::No, |it| it.shared)
        };
        let start = order.iter().rposition(|r| shared(r) == SharedPlace::Start);
        let end = order.iter().position(|r| shared(r) == SharedPlace::End);
        let start = start.map_or(0, |i| i + 1);
        (start, end.unwrap_or(order.len()).max(start))
    }

    /// Length of a slot at rest.
    fn slot_base(&self, r: SlotRef) -> f32 {
        let g = &self.geom;
        if self.is_scroll_boundary(r) {
            if self.cfg.icons.max_visible == 0 {
                0.0
            } else {
                (g.size * 0.4).round().max(12.0)
            }
        } else if self.is_separator(r) {
            (g.size * 0.5).round()
        } else {
            g.size * self.slot_aspect(r) + g.spacing
        }
    }

    /// Width of a slot's picture in icon sizes: widgets can be wider than icons.
    pub(crate) fn slot_aspect(&self, r: SlotRef) -> f32 {
        match r {
            SlotRef::Item(i) => self.item_aspect(i),
            SlotRef::Gap => self.drag.as_ref().map_or(1.0, |d| self.item_aspect(d.item)),
            SlotRef::Ghost(k) => self.ghosts.get(k).map_or(1.0, |g| g.aspect),
            SlotRef::Minimized => 1.0,
        }
    }

    /// How much of a slot is there (0..1): items growing in, ghosts shrinking away.
    fn presence(&self, r: SlotRef, now: Instant) -> f32 {
        let dur = self.cfg.effects.add_remove_ms.max(1) as f32 / 1000.0;
        match r {
            SlotRef::Item(i) => match self.ids.get(i).and_then(|id| self.appear.get(id)) {
                Some(t) => ease(now.duration_since(*t).as_secs_f32() / dur),
                None => 1.0,
            },
            SlotRef::Ghost(k) => match self.ghosts.get(k) {
                Some(gh) => 1.0 - ease(now.duration_since(gh.started).as_secs_f32() / dur),
                None => 0.0,
            },
            SlotRef::Gap | SlotRef::Minimized => 1.0,
        }
    }

    /// Visible length of the scrollable section at rest: all of it, or `max_visible` icons.
    fn view_len(&self, total: f32) -> f32 {
        let g = &self.geom;
        let max = self.cfg.icons.max_visible;
        if max == 0 {
            return total;
        }
        let cap = max as f32 * (g.size + g.spacing);
        total.min(cap)
    }

    /// Computes the 3-section rest positions (`prefix`, scrollable `middle`, `suffix`) from
    /// the start of the dock contents, before applying the scroll offset to `middle`.
    pub(crate) fn section_targets(&self, order: &[SlotRef], now: Instant) -> SectionTargets {
        let (mid_start, mid_end) =
            crate::config::scroll_bounds(order, |r| self.is_scroll_boundary(*r));
        let own = self.own_slots(order);
        let mid_start = mid_start.max(own.0);
        let mid_end = mid_end.min(own.1).max(mid_start);
        let mut presence = Vec::with_capacity(order.len());
        let mut lens = Vec::with_capacity(order.len());
        for r in order {
            let p = self.presence(*r, now);
            presence.push(p);
            lens.push(self.slot_base(*r) * p);
        }
        let prefix_len: f32 = lens[..mid_start].iter().sum();
        let middle_total: f32 = lens[mid_start..mid_end].iter().sum();
        let suffix_len: f32 = lens[mid_end..].iter().sum();
        let middle_view_len = self.view_len(middle_total);
        let scroll_max = (middle_total - middle_view_len).max(0.0);
        let scrolling = scroll_max > 0.5;
        let btn_w = if scrolling && self.cfg.icons.scroll_buttons {
            (self.geom.size * 0.58).round().max(24.0)
        } else {
            0.0
        };

        let mut rest = Vec::with_capacity(order.len());
        let mut x = 0.0;
        for &l in &lens[..mid_start] {
            rest.push((x, l));
            x += l;
        }
        let mut mx = prefix_len + btn_w;
        for &l in &lens[mid_start..mid_end] {
            rest.push((mx, l));
            mx += l;
        }
        let mut sx = prefix_len + btn_w + middle_view_len + btn_w;
        for &l in &lens[mid_end..] {
            rest.push((sx, l));
            sx += l;
        }

        SectionTargets {
            rest,
            presence,
            mid_start,
            mid_end,
            prefix_len,
            middle_view_len,
            suffix_len,
            btn_w,
            scroll_max,
        }
    }

    /// Layout with the given magnification amount (0 = rest).
    pub(crate) fn compute_layout_at(&self, zoom: f32) -> FrameLayout {
        let g = &self.geom;
        let now = Instant::now();
        let order = self.slot_order();
        let mut sec = self.section_targets(&order, now);
        // Items that are gliding to a new place are drawn where they are now.
        for (r, slot) in order.iter().zip(sec.rest.iter_mut()) {
            if let SlotRef::Item(i) = r
                && let Some(p) = self.ids.get(*i).and_then(|id| self.content_pos.get(id))
            {
                slot.0 = *p;
            }
        }
        let view_len = if order.is_empty() {
            g.size
        } else {
            sec.prefix_len + sec.btn_w + sec.middle_view_len + sec.btn_w + sec.suffix_len
        };
        let free = (g.along_len - view_len - g.out[0] - g.out[2]).max(0.0);
        let center_shift = self.cfg.position.centering as f32 / 100.0 * free * 0.5;
        let rest_start = ((g.along_len - view_len) * 0.5 + center_shift).round();
        let scroll = self.scroll.clamp(0.0, sec.scroll_max);
        let scrolling = sec.scroll_max > 0.5;
        for (k, slot) in sec.rest.iter_mut().enumerate() {
            slot.0 += rest_start;
            if scrolling && k >= sec.mid_start && k < sec.mid_end {
                slot.0 -= scroll;
            }
        }
        let params = ZoomParams {
            size: g.size,
            zoom_size: g.zoom_size,
            zoom_width: self.cfg.icons.zoom_width,
            effect: self.cfg.icons.zoom_effect,
        };
        let anchor = (self.cfg.position.centering as f32 + 100.0) / 200.0;
        let window = (rest_start, rest_start + view_len);
        let axis = AxisMap::new(window, &params, Some(self.mouse_along), zoom, anchor);
        let mut slots: Vec<Slot> = sec.rest.iter().map(|&(s, l)| axis.map_slot(s, l)).collect();
        // A wide widget grows only as far as its place does. An icon is as large as the
        // magnification in its middle, which is more than that of both ends of a wide one.
        for ((slot, &(_, len)), &r) in slots.iter_mut().zip(&sec.rest).zip(&order) {
            if len > 0.0 && self.slot_aspect(r) > 1.0 {
                slot.scale = slot.scale.min(slot.len / len).max(1.0);
            }
        }
        let (a0, a1) = axis.map_span(window.0, window.1);

        let mid_r0 = rest_start + sec.prefix_len + sec.btn_w;
        let mid_r1 = mid_r0 + sec.middle_view_len;
        let clip = scrolling.then(|| axis.map_span(mid_r0, mid_r1));
        let scroll_range = scrolling.then_some((sec.mid_start, sec.mid_end));
        let btn_prev =
            (sec.btn_w > 0.0).then(|| axis.map_span(rest_start + sec.prefix_len, mid_r0));
        let btn_next = (sec.btn_w > 0.0).then(|| axis.map_span(mid_r1, mid_r1 + sec.btn_w));

        let slide = matches!(
            self.cfg.effects.show_effect,
            ShowEffect::Slide | ShowEffect::SlideFade
        );
        let hide = if slide {
            (1.0 - ease(self.reveal))
                * (g.bg_thick + g.edge_offset.max(0.0) + g.zoom_size * 0.25 + 4.0)
        } else {
            0.0
        };
        let c0 = g.edge_offset - hide;
        let base = c0 + g.out[3];
        let visible = |si: usize, s: &Slot| {
            if scroll_range
                .map(|(lo, hi)| si >= lo && si < hi)
                .unwrap_or(false)
            {
                clip.map(|(c0, c1)| s.end() > c0 && s.start < c1)
                    .unwrap_or(true)
            } else {
                true
            }
        };
        let max_icon = slots
            .iter()
            .zip(order.iter())
            .enumerate()
            .filter(|(si, (s, r))| !self.is_divider(**r) && visible(*si, s))
            .map(|(_, (s, _))| g.size * s.scale)
            .fold(g.size, f32::max);
        let hover_top = (c0 + g.bg_thick).max(base + max_icon);
        FrameLayout {
            order,
            slots,
            bg_a0: a0 - g.out[0],
            bg_a1: a1 + g.out[2],
            c0,
            base,
            hover_top,
            presence: sec.presence,
            clip,
            scroll_range,
            btn_prev,
            btn_next,
            more: (
                scrolling && scroll > 0.5,
                scrolling && scroll < sec.scroll_max - 0.5,
            ),
            scroll_max: sec.scroll_max,
        }
    }

    pub(crate) fn hover_contains(&self, along: f32, cross: f32) -> bool {
        let l = &self.layout;
        self.window_visible
            && along >= l.bg_a0
            && along <= l.bg_a1
            && cross >= -2.0
            && cross <= l.hover_top
    }

    /// Item index under an along-axis position in the current layout.
    pub(crate) fn item_at(&self, along: f32) -> Option<usize> {
        let i = self.layout.hit(along)?;
        match self.layout.order.get(i)? {
            SlotRef::Item(idx) => Some(*idx),
            SlotRef::Gap | SlotRef::Ghost(_) | SlotRef::Minimized => None,
        }
    }
}

/// For every item of `new`, the index of the same item in `old` (None for new items).
/// Equal items are matched first (at the same place, then anywhere: moved items); items
/// left over at the same place count as edited, not as removed and added.
pub(crate) fn matching_ids(old: &[Item], new: &[Item]) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    let mut out: Vec<Option<usize>> = vec![None; new.len()];
    for (i, it) in new.iter().enumerate() {
        if old.get(i).is_some_and(|o| o.same_content(it)) {
            out[i] = Some(i);
            used[i] = true;
        }
    }
    for (i, it) in new.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        if let Some(j) = (0..old.len()).find(|&j| !used[j] && old[j].same_content(it)) {
            out[i] = Some(j);
            used[j] = true;
        }
    }
    let mut i = 0;
    let mut prev_old: usize = 0;
    while i < new.len() {
        if let Some(j) = out[i] {
            prev_old = j + 1;
            i += 1;
            continue;
        }
        let run_start = i;
        while i < new.len() && out[i].is_none() {
            i += 1;
        }
        let next_old = if i < new.len() {
            out[i].unwrap_or(old.len())
        } else {
            old.len()
        };
        if next_old < prev_old {
            continue;
        }
        let candidates: Vec<usize> = (prev_old..next_old).filter(|&j| !used[j]).collect();
        for (k, n) in (run_start..i).enumerate() {
            if let Some(&j) = candidates.get(k)
                && (old[j].kind == new[n].kind
                    || (new[n].kind == ItemKind::Web && crate::shortcuts::is_shortcut(&old[j])))
            {
                out[n] = Some(j);
                used[j] = true;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|n| Item::shortcut(*n, format!("C:/{n}.exe")))
            .collect()
    }

    #[test]
    fn matching_follows_moves_removals_and_edits() {
        let old = items(&["a", "b", "c", "d"]);
        let moved = items(&["d", "a", "b", "c"]);
        assert_eq!(
            matching_ids(&old, &moved),
            vec![Some(3), Some(0), Some(1), Some(2)]
        );
        let changed = items(&["a", "c", "d", "x"]);
        assert_eq!(
            matching_ids(&old, &changed),
            vec![Some(0), Some(2), Some(3), None]
        );
        let mut renamed = old.clone();
        renamed[1].title = "B!".into();
        assert_eq!(
            matching_ids(&old, &renamed),
            vec![Some(0), Some(1), Some(2), Some(3)]
        );
        let mut both = items(&["a", "b", "d"]);
        both[1].title = "B!".into();
        assert_eq!(matching_ids(&old, &both), vec![Some(0), Some(1), Some(3)]);
        let inserted = items(&["a", "x", "b", "c", "d"]);
        assert_eq!(
            matching_ids(&old, &inserted),
            vec![Some(0), None, Some(1), Some(2), Some(3)]
        );
        let other = vec![Item::separator(), Item::separator()];
        assert_eq!(matching_ids(&old, &other), vec![None, None]);
    }

    #[test]
    fn frame_layout_hit_separates_fixed_buttons_and_clipped_scroll() {
        let mut lay = FrameLayout {
            order: (0..6).map(SlotRef::Item).collect(),
            slots: vec![
                Slot {
                    start: 100.0,
                    len: 48.0,
                    scale: 1.0,
                },
                Slot {
                    start: 128.0,
                    len: 48.0,
                    scale: 1.0,
                },
                Slot {
                    start: 176.0,
                    len: 48.0,
                    scale: 1.0,
                },
                Slot {
                    start: 224.0,
                    len: 48.0,
                    scale: 1.0,
                },
                Slot {
                    start: 272.0,
                    len: 48.0,
                    scale: 1.0,
                },
                Slot {
                    start: 300.0,
                    len: 48.0,
                    scale: 1.0,
                },
            ],
            clip: Some((176.0, 272.0)),
            scroll_range: Some((1, 5)),
            btn_prev: Some((148.0, 176.0)),
            btn_next: Some((272.0, 300.0)),
            more: (true, true),
            scroll_max: 96.0,
            ..Default::default()
        };
        assert_eq!(lay.hit(135.0), Some(0));
        assert_eq!(lay.hit_scroll_btn(160.0), Some(ScrollDir::Prev));
        assert_eq!(lay.hit(160.0), None);
        assert_eq!(lay.hit_scroll_btn(285.0), Some(ScrollDir::Next));
        assert_eq!(lay.hit(285.0), None);
        assert_eq!(lay.hit(200.0), Some(2));
        assert_eq!(lay.hit(250.0), Some(3));
        assert_eq!(lay.hit(310.0), Some(5));
        assert!(!lay.slot_is_before(1, 135.0));
        assert!(lay.slot_is_before(4, 310.0));
        lay.invalidate_item_hits();
        assert_eq!(lay.hit(310.0), None);
        assert!(lay.order.is_empty());
        assert_eq!(lay.scroll_max, 96.0);
    }
}
