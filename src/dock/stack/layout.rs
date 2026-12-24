//! Layout of the stack popup: where everything goes, and preparing texts and icons.

use std::borrow::Cow;
use std::rc::Rc;

use golideck_core::stack::{fit_crumbs, format_size, shorten};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_LINE_METRICS, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_CHARACTER, IDWriteTextLayout,
};

use super::browse::Notice;
use super::folder::{IconJob, date_text, load_icon};
use super::{AUTO_FAN_MAX, Button, Caption, Cell, Entry, Field, Hit, Popup, Tiles, Tip, View, search};
use crate::config::{Edge, Item, StackView, parse_color};
use crate::dock::gfx::{Mask, RectF, rectf};
use crate::dock::state::styled_icon;
use crate::dock::{Bmp, Dock, SlotRef};
use crate::i18n::{is_ja, tr};

/// Rows of a list that is not limited by the screen.
const MAX_LIST_ROWS: usize = 16;
/// A list panel that can change its contents in place is at least this high.
const MIN_LIST_ROWS: usize = 4;

/// Line icons in the current text color.
mod glyph {
    /// A folder with an arrow pointing out of it.
    pub const OPEN_FOLDER: &str = r#"<path d="M12 19.5H4.5A1.5 1.5 0 0 1 3 18V6A1.5 1.5 0 0 1 4.5 4.5H9L11 7H19.5A1.5 1.5 0 0 1 21 8.5V10"/><path d="M15 20L21 14M16.5 14H21V18.5"/>"#;
    pub const SEARCH: &str = r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21"/>"#;
    pub const BACK: &str = r#"<path d="M20 12H4.5M11 5L4 12L11 19"/>"#;
    pub const RETRY: &str = r#"<path d="M20 12A8 8 0 1 1 17.5 6.2M18 2.5V7H13.5"/>"#;
    pub const CLOSE: &str = r#"<path d="M6 6L18 18M18 6L6 18"/>"#;
    pub const MORE: &str = r#"<path d="M5 9L12 16L19 9"/>"#;
    pub const EVERYTHING: &str = r#"<path d="M4 6H20M4 12H20M4 18H20"/>"#;
}

#[derive(Clone)]
pub(crate) struct Label {
    pub mask: Rc<Mask>,
    pub w: f32,
    pub h: f32,
    /// Not the whole text.
    pub cut: bool,
}

/// Where the popup belongs, in screen coordinates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    /// Center of the stack icon.
    pub icon: (f32, f32),
    /// The side of the dock the popup starts at.
    pub far: (f32, f32),
    /// Unit vector pointing away from the dock.
    pub dir: (f32, f32),
}

/// Space for the popup, in screen coordinates.
struct Room {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    gap: f32,
    margin: f32,
    /// Away from the dock and along it.
    cross: f32,
    along: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
    /// Several lines, broken anywhere.
    Wrap,
}

fn union(a: RectF, b: RectF) -> RectF {
    rectf(
        a.left.min(b.left),
        a.top.min(b.top),
        a.right.max(b.right),
        a.bottom.max(b.bottom),
    )
}

fn offset(r: RectF, dx: f32, dy: f32) -> RectF {
    rectf(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy)
}

fn square(center: (f32, f32), size: f32) -> RectF {
    let half = size * 0.5;
    rectf(center.0 - half, center.1 - half, center.0 + half, center.1 + half)
}

impl Button {
    fn offset(&mut self, dx: f32, dy: f32) {
        self.rect = offset(self.rect, dx, dy);
        self.glyph_rect = offset(self.glyph_rect, dx, dy);
        self.text = (self.text.0 + dx, self.text.1 + dy);
    }
}

/// Buttons side by side, starting at the origin.
struct Row {
    buttons: Vec<Button>,
    w: f32,
    h: f32,
}

impl Row {
    fn new(buttons: impl IntoIterator<Item = Option<Button>>, gap: f32) -> Self {
        let mut row = Row {
            buttons: buttons.into_iter().flatten().collect(),
            w: 0.0,
            h: 0.0,
        };
        for (i, b) in row.buttons.iter_mut().enumerate() {
            let left = if i == 0 { 0.0 } else { row.w + gap };
            b.offset(left, 0.0);
            row.w = left + b.rect.width();
            row.h = row.h.max(b.rect.height());
        }
        row
    }

    fn put(self, p: &mut Popup, left: f32, top: f32) {
        for mut b in self.buttons {
            b.offset(left.round(), top.round());
            p.buttons.push(b);
        }
    }
}

/// Name of an entry in a list: the file name with its extension. Like in Explorer the
/// extension of shortcuts is left out.
fn list_name(e: &Entry) -> Cow<'_, str> {
    if e.child.is_some() {
        return e.item.display_title().into();
    }
    let shortcut = !e.folder && crate::shortcuts::link_path(&e.name);
    if shortcut { e.item.title.as_str().into() } else { e.name.as_str().into() }
}

/// The whole name, for an entry that had to be shortened.
fn full_name(e: &Entry) -> Cow<'_, str> {
    if e.child.is_some() {
        e.item.display_title().into()
    } else {
        e.name.as_str().into()
    }
}

/// Rough width of a name in ems, good enough to choose the width of a list.
fn ems(name: &str) -> f32 {
    name.chars().map(|c| if c.is_ascii() { 0.56 } else { 1.0 }).sum()
}

impl Dock {
    fn text_layout(&self, text: &str, max_w: f32, align: Align) -> Option<(IDWriteTextLayout, Label)> {
        let fmt = self.text_format.as_ref()?;
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&text, fmt, max_w.max(8.0), 1000.0)
                .ok()?;
            match align {
                Align::Left => {}
                Align::Center => {
                    let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                Align::Wrap => {
                    let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_CHARACTER);
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mut line = [DWRITE_LINE_METRICS::default()];
            let mut lines = 0;
            let cut = layout.GetLineMetrics(Some(&mut line), &mut lines).is_ok()
                && line[0].isTrimmed.as_bool();
            let label = Label {
                mask: Rc::new(self.gfx.rasterize(&layout)?),
                w: m.width.min(max_w),
                h: m.height,
                cut,
            };
            Some((layout, label))
        }
    }

    fn label(&self, text: &str, max_w: f32, align: Align) -> Option<Label> {
        Some(self.text_layout(text, max_w, align)?.1)
    }

    /// Width of a text on one line.
    fn text_width(&self, text: &str) -> f32 {
        let Some(fmt) = &self.text_format else { return 0.0 };
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let layout = self.gfx.dwrite.CreateTextLayout(&text, fmt, 100_000.0, 1000.0);
            if layout.and_then(|l| l.GetMetrics(&mut m)).is_err() {
                return 0.0;
            }
        }
        m.widthIncludingTrailingWhitespace
    }

    /// A button with its top-left corner at the origin.
    fn button(&self, hit: Hit, svg: &str, text: &str, max_w: f32) -> Option<Button> {
        let s = self.geom.scale;
        let line = self.label("Ag", 100.0, Align::Left)?.h;
        let (pad, gap) = ((12.0 * s).round(), (6.0 * s).round());
        let glyph_px = line.round().max(1.0);
        let h = (line + 10.0 * s).round();
        let top = ((h - glyph_px) * 0.5).round();
        let color = parse_color(&self.cfg.style.font_color);
        let has_glyph = !svg.is_empty();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{svg}</svg>"#
        );
        let glyph = has_glyph
            .then(|| self.loader.from_svg(&svg, glyph_px as u32, Some(color)).ok())
            .flatten()
            .and_then(|src| self.make_bitmap(&src, glyph_px));
        // A lone glyph makes a round button.
        let left = if text.is_empty() { top } else { pad };
        let text_x = if has_glyph { left + glyph_px + gap } else { left };
        let label = if text.is_empty() {
            None
        } else {
            Some(self.label(text, max_w, Align::Left)?)
        };
        let w = match &label {
            Some(l) => text_x + l.w.ceil() + pad,
            None => h,
        };
        Some(Button {
            hit,
            enabled: true,
            flat: false,
            rect: rectf(0.0, 0.0, w, h),
            glyph,
            glyph_rect: rectf(left, top, left + glyph_px, top + glyph_px),
            text: (text_x, label.as_ref().map_or(0.0, |l| (h - l.h) * 0.5)),
            label: label.map(|l| l.mask),
        })
    }

    fn stack_button(&self, hit: Hit, p: &Popup) -> Option<Button> {
        let (svg, text) = match hit {
            Hit::OpenFolder => (glyph::OPEN_FOLDER, tr("Open Folder", "フォルダを開く")),
            Hit::Search => (glyph::SEARCH, ""),
            Hit::Back => (glyph::BACK, tr("Back", "戻る")),
            Hit::Retry => (glyph::RETRY, tr("Try Again", "再試行")),
            Hit::ClearSearch => (glyph::CLOSE, tr("Clear Search", "検索を解除")),
            Hit::ShowAll => (glyph::EVERYTHING, tr("Show All", "条件を解除して表示")),
            Hit::More => (glyph::MORE, tr("Show More", "さらに表示")),
            Hit::Entry(_) | Hit::Crumb(_) => return None,
        };
        let mut b = self.button(hit, svg, text, self.geom.label_max_w)?;
        b.enabled = hit != Hit::Back || p.browse.can_go_back();
        Some(b)
    }

    /// What helps when there is nothing to show.
    fn notice_buttons(&self, notice: Notice, p: &Popup) -> Vec<Option<Button>> {
        let hits: &[Hit] = match notice {
            Notice::Denied | Notice::Unavailable | Notice::Unread => &[Hit::Retry],
            Notice::Filtered => &[Hit::ShowAll],
            Notice::NoHit => &[Hit::ClearSearch],
            Notice::NoHitSoFar if p.browse.query().is_some() => &[Hit::Retry, Hit::ClearSearch],
            Notice::NoHitSoFar => &[Hit::Retry],
            Notice::EmptyGroup | Notice::Loading | Notice::EmptyFolder => &[],
        };
        hits.iter().map(|&hit| self.stack_button(hit, p)).collect()
    }

    /// Screen position of a canonical (along, cross) point of the dock.
    fn canon_to_screen(&self, along: f32, cross: f32) -> (f32, f32) {
        let (l, t, _, _) = self.canon_rect(along, along, cross, cross);
        (l + self.geom.x as f32, t + self.geom.y as f32)
    }

    pub(super) fn stack_anchor(&self, idx: usize) -> Option<Anchor> {
        let g = self.geom;
        let rest = self.compute_layout_at(0.0);
        let k = rest.order.iter().position(|r| *r == SlotRef::Item(idx))?;
        let along = rest.slots.get(k)?.center();
        Some(Anchor {
            icon: self.canon_to_screen(along, g.edge_offset + g.out[3] + g.size * 0.5),
            far: self.canon_to_screen(along, g.edge_offset.max(0.0) + g.bg_thick),
            dir: match g.edge {
                Edge::Top => (0.0, 1.0),
                Edge::Bottom => (0.0, -1.0),
                Edge::Left => (1.0, 0.0),
                Edge::Right => (-1.0, 0.0),
            },
        })
    }

    /// Lays out the open popup for its current contents, and draws it.
    pub(super) fn arrange_stack(&mut self) {
        let Some(mut p) = self.stack.take() else { return };
        if let (Some(mon), Some(stack)) = (self.monitor.clone(), self.cfg.items.get(p.owner).cloned()) {
            self.arrange_popup(&mut p, &stack, mon.work, mon.bounds);
            self.load_visible_icons(&mut p);
            if let Err(e) = self.stack_surf.ensure_size(p.w, p.h) {
                crate::util::log(&format!("stack surface: {e}"));
            }
        }
        self.stack = Some(p);
        self.render_stack();
        self.sync_stack_field();
    }

    fn arrange_popup(&self, p: &mut Popup, stack: &Item, work: RECT, bounds: RECT) {
        let g = self.geom;
        let s = g.scale;
        let far = p.anchor.far;
        let (gap, margin) = ((10.0 * s).round(), 8.0 * s);
        let mut room = Room {
            left: work.left as f32,
            top: work.top as f32,
            right: work.right as f32,
            bottom: work.bottom as f32,
            gap,
            margin,
            cross: 0.0,
            along: 0.0,
        };
        room.cross = match g.edge {
            Edge::Top => room.bottom - far.1,
            Edge::Bottom => far.1 - room.top,
            Edge::Left => room.right - far.0,
            Edge::Right => far.0 - room.left,
        } - gap
            - margin;
        room.along = if g.edge.is_horizontal() {
            room.right - room.left
        } else {
            room.bottom - room.top
        } - margin * 2.0;

        p.cells.clear();
        p.buttons.clear();
        p.captions.clear();
        p.columns.clear();
        p.tiles = Tiles::default();
        (p.panel, p.message_pill) = (RectF::default(), RectF::default());
        (p.message, p.field, p.tip) = (None, None, None);
        p.browse.entries.iter_mut().for_each(Entry::hide);

        let ip = g.size.max(32.0 * s).round();
        let step = ip + (14.0 * s).round();
        let n = p.browse.entries.len();
        // Below the entries of a fan; a grid or list has its own places for buttons.
        let foot = if p.browse.is_folder() && p.browse.query().is_none() {
            let search = if n > 0 { self.stack_button(Hit::Search, p) } else { None };
            Row::new([self.stack_button(Hit::OpenFolder, p), search], 6.0 * s)
        } else {
            Row::new([], 0.0)
        };
        let foot_len = if foot.buttons.is_empty() { 0.0 } else { step - ip + foot.h };
        let fan_room = if g.edge.is_horizontal() { room.cross } else { room.along };
        let fan_fits = p.browse.is_whole() && n as f32 * step + foot_len <= fan_room;
        let inner = p.browse.depth() > 0;
        p.view = match stack.view {
            _ if p.browse.query().is_some() => View::List,
            _ if n == 0 => if inner { View::List } else { View::Fan },
            StackView::List => View::List,
            StackView::Grid => View::Grid,
            // A fan has no room for the way back.
            StackView::Fan if inner => View::List,
            StackView::Auto if inner && n <= AUTO_FAN_MAX => View::List,
            StackView::Fan if fan_fits => View::Fan,
            StackView::Auto if fan_fits && n <= AUTO_FAN_MAX => View::Fan,
            _ => View::Grid,
        };
        match p.view {
            View::Fan => self.arrange_fan(p, &room, foot),
            View::Grid | View::List => self.arrange_panel(p, &room, stack, foot),
        }

        // Window bounds: everything that is drawn, plus the stack icon the items fly out of.
        let mut bb = square(p.anchor.icon, ip);
        for c in &p.cells {
            bb = union(bb, union(c.hit, union(c.icon, c.pill)));
        }
        if p.view != View::Fan {
            bb = union(bb, p.panel);
        }
        if p.message.is_some() {
            bb = union(bb, p.message_pill);
        }
        for b in &p.buttons {
            bb = union(bb, b.rect);
        }
        let pad = (12.0 * s).ceil();
        let left = ((bb.left - pad).floor() as i32).max(bounds.left);
        let top = ((bb.top - pad).floor() as i32).max(bounds.top);
        let right = ((bb.right + pad).ceil() as i32).min(bounds.right);
        let bottom = ((bb.bottom + pad).ceil() as i32).min(bounds.bottom);
        p.pos = POINT { x: left, y: top };
        p.w = (right - left).max(1);
        p.h = (bottom - top).max(1);

        // From the screen to the window.
        let (dx, dy) = (-(left as f32), -(top as f32));
        for c in &mut p.cells {
            c.icon = offset(c.icon, dx, dy);
            c.pill = offset(c.pill, dx, dy);
            c.hit = offset(c.hit, dx, dy);
            c.text = (c.text.0 + dx, c.text.1 + dy);
        }
        for b in &mut p.buttons {
            b.offset(dx, dy);
        }
        for c in &mut p.captions {
            c.at = (c.at.0 + dx, c.at.1 + dy);
        }
        p.origin = (p.anchor.icon.0 + dx, p.anchor.icon.1 + dy);
        p.panel = offset(p.panel, dx, dy);
        p.message_pill = offset(p.message_pill, dx, dy);
        p.tiles.area = offset(p.tiles.area, dx, dy);
        p.line_y += dy;
        p.field = p.field.map(|f| offset(f, dx, dy));
        if p.view != View::Fan {
            self.place_tiles(p);
        }
    }

    fn arrange_fan(&self, p: &mut Popup, room: &Room, foot: Row) {
        let g = self.geom;
        let s = g.scale;
        let Anchor { icon: icon_c, far, dir } = p.anchor;
        let Room { left: wl, top: wt, right: wr, bottom: wb, gap, margin, .. } = *room;
        let ip = g.size.max(32.0 * s).round();
        let row_gap = (14.0 * s).round();
        let step = ip + row_gap;
        let pill_pad = (10.0 * s).round();
        let pill_gap = (8.0 * s).round();
        let n = p.browse.entries.len();
        p.icon_px = ip;
        (p.browse.scroll, p.browse.cols) = (0, 1);
        p.tiles.rows = n;
        let mut foot = foot;
        if let Some(notice) = p.browse.notice() {
            // Everything that helps, then the usual button.
            let back = p.browse.can_go_back().then(|| self.stack_button(Hit::Back, p)).flatten();
            let mut buttons = vec![back];
            buttons.extend(self.notice_buttons(notice, p));
            buttons.push(foot.buttons.pop().and_then(|_| self.stack_button(Hit::OpenFolder, p)));
            foot = Row::new(buttons, 6.0 * s);
        }
        let (bw, bh) = (foot.w, foot.h);
        let button_len = if foot.buttons.is_empty() { 0.0 } else { row_gap + bh };

        for e in &mut p.browse.entries {
            e.label = self.label(&e.item.display_title(), g.label_max_w, Align::Left);
        }
        let mut centers = Vec::with_capacity(n);
        if g.edge.is_horizontal() {
            let curve = if n >= 3 { ip * 0.5 } else { 0.0 };
            for i in 0..n {
                let k = if n > 1 {
                    i as f32 / (n - 1) as f32
                } else {
                    0.0
                };
                let cross = gap + ip * 0.5 + i as f32 * step;
                centers.push((icon_c.0 + curve * k * k, far.1 + dir.1 * cross));
            }
        } else {
            let total = (n.max(1) - 1) as f32 * step + ip + button_len;
            let top = (icon_c.1 - total * 0.5)
                .clamp(wt + margin, (wb - margin - total).max(wt + margin));
            for i in 0..n {
                centers.push((
                    far.0 + dir.0 * (gap + ip * 0.5),
                    top + ip * 0.5 + i as f32 * step,
                ));
            }
        }
        let pill_w = |e: &Entry| e.label.as_ref().map_or(0.0, |l| l.w + pill_pad * 2.0);
        let max_pill = p.browse.entries.iter().map(pill_w).fold(0.0, f32::max);
        let labels_right = match g.edge {
            Edge::Left => true,
            Edge::Right => false,
            _ => centers
                .iter()
                .any(|c| c.0 - ip * 0.5 - pill_gap - max_pill < wl + 4.0),
        };
        for (i, (e, c)) in p.browse.entries.iter().zip(centers.iter()).enumerate() {
            let icon = square(*c, ip);
            let (tw, th) = e.label.as_ref().map_or((0.0, 0.0), |l| (l.w, l.h));
            let pw = tw + pill_pad * 2.0;
            let ph = th + 8.0 * s;
            let pl = if labels_right {
                icon.right + pill_gap
            } else {
                icon.left - pill_gap - pw
            };
            let pill = rectf(pl, c.1 - ph * 0.5, pl + pw, c.1 + ph * 0.5);
            p.cells.push(Cell {
                entry: i,
                icon,
                pill,
                text: (pl + pill_pad, c.1 - th * 0.5),
                hit: rectf(
                    icon.left.min(pill.left) - 3.0 * s,
                    icon.top - 4.0 * s,
                    icon.right.max(pill.right) + 3.0 * s,
                    icon.bottom + 4.0 * s,
                ),
            });
        }
        if let Some(notice) = p.browse.notice()
            && let Some(l) = self.label(notice.text(), 480.0 * s, Align::Left)
        {
            let (pw, ph) = (l.w + pill_pad * 2.0, l.h + 10.0 * s);
            let (cx, cy) = (
                far.0 + dir.0 * (gap + pw * 0.5),
                far.1 + dir.1 * (gap + ph * 0.5),
            );
            let cx = cx.clamp(wl + pw * 0.5 + 4.0, (wr - pw * 0.5 - 4.0).max(wl + pw * 0.5 + 4.0));
            p.message_pill = rectf(cx - pw * 0.5, cy - ph * 0.5, cx + pw * 0.5, cy + ph * 0.5);
            p.message = Some(l);
        }
        if !foot.buttons.is_empty() {
            // The last row: the end of the fan away from a horizontal dock, below
            // the entries (or the message) beside a vertical one. The fan already
            // reserves the space; a message near the screen edge does not.
            let anchor = p.cells.last().map_or(p.message_pill, |c| c.icon);
            let left = if p.cells.is_empty() && g.edge.is_horizontal() {
                (anchor.left + anchor.right - bw) * 0.5
            } else if labels_right {
                anchor.left
            } else {
                anchor.right - bw
            };
            let above = anchor.top - row_gap - bh;
            let below = anchor.bottom + row_gap;
            let no_room = p.cells.is_empty() && below + bh > wb - margin;
            let top = if g.edge == Edge::Bottom || (!g.edge.is_horizontal() && no_room) {
                above
            } else {
                below
            };
            foot.put(p, left.clamp(wl + 4.0, (wr - 4.0 - bw).max(wl + 4.0)), top);
        }
    }

    /// A panel with a header, the search field, a grid or list, and a footer.
    fn arrange_panel(&self, p: &mut Popup, room: &Room, stack: &Item, foot: Row) {
        let g = self.geom;
        let s = g.scale;
        let horizontal = g.edge.is_horizontal();
        let ip = g.size.max(32.0 * s).round();
        let row_gap = (14.0 * s).round();
        let pad = (14.0 * s).round();
        let small = (6.0 * s).round();
        let line_h = (self.cfg.style.font_size * s * 1.45).ceil();
        let nav = p.browse.navigates();
        let searching = p.browse.query().is_some();
        let list = p.view == View::List;
        let n = p.browse.entries.len();
        let (avail_w, avail_h) = if horizontal {
            (room.along, room.cross)
        } else {
            (room.cross, room.along)
        };

        // Header: the title, or the way through the folders with its buttons.
        let folder = self.stack_button(Hit::OpenFolder, p);
        let search = if searching { None } else { self.stack_button(Hit::Search, p) };
        let back = Row::new([if nav { self.stack_button(Hit::Back, p) } else { None }], small);
        let (tools, foot) = if nav {
            (Row::new([search, folder], small), Row::new([], small))
        } else if searching {
            (Row::new([], small), Row::new([folder], small))
        } else {
            (Row::new([], small), foot)
        };
        let crumb_h = line_h + small;
        let mut head_h = if nav {
            tools.h + small + crumb_h + small
        } else {
            line_h + (10.0 * s).round()
        };
        let field_h = (line_h + 10.0 * s).round();
        if searching {
            head_h += field_h + (8.0 * s).round();
        }

        // Below the entries: how many there are, if not all of them are shown.
        let status = self.stack_status(p);
        let status_row = Row::new(status.1.iter().map(|&hit| self.stack_button(hit, p)), small);
        let status_h = if status.0.is_empty() { 0.0 } else { row_gap + status_row.h.max(line_h) };
        let button_len = if foot.buttons.is_empty() { 0.0 } else { row_gap + foot.h };
        let foot_h = status_h + button_len;
        let mut min_w = foot.w;
        if nav {
            min_w = min_w.max(back.w + pad + tools.w);
        }
        if status_h > 0.0 {
            min_w = min_w.max(status_row.w + 130.0 * s);
        }

        let notice = p.browse.notice();
        let notice_row = Row::new(notice.map_or(Vec::new(), |k| self.notice_buttons(k, p)), small);
        let columns;
        let (cols, rows, cell);
        if list {
            let icon = (24.0 * s).round();
            let row_h = (icon.max(line_h) + 8.0 * s).round();
            p.icon_px = icon;
            // The size stays while typing, and for a folder that appears in its place.
            let want = if searching {
                p.browse.unsearched().max(MIN_LIST_ROWS)
            } else if nav || n == 0 {
                n.max(MIN_LIST_ROWS)
            } else {
                n
            };
            let fit = ((avail_h - pad * 2.0 - head_h - foot_h) / row_h).floor().max(1.0) as usize;
            let em = self.cfg.style.font_size * s;
            let names = p.browse.entries.iter().map(|e| ems(&list_name(e))).fold(0.0, f32::max);
            let name_w = if searching || n == 0 { 360.0 * s } else { names * em + 8.0 * s };
            let (date, size) = p.browse.columns();
            let column = |on: bool, sample: &str| if on { self.text_width(sample).ceil() + row_gap } else { 0.0 };
            let mut extra = (column(date, "0000/00/00 00:00"), column(size, "9,999.9 MB"));
            let base = icon + small * 4.0;
            let most = avail_w - pad * 2.0;
            let mut name_w = name_w.clamp(200.0 * s, 360.0 * s).max(min_w - base - extra.0 - extra.1);
            // Too narrow for everything: the name counts most, then the date.
            let least = base + name_w.min(160.0 * s);
            if least + extra.0 + extra.1 > most {
                extra.1 = 0.0;
            }
            if least + extra.0 + extra.1 > most {
                extra.0 = 0.0;
            }
            name_w = name_w.min(most - base - extra.0 - extra.1).max(40.0 * s);
            columns = extra;
            cols = 1;
            rows = want.min(MAX_LIST_ROWS).min(fit);
            cell = (base + name_w + extra.0 + extra.1, row_h);
        } else {
            columns = (0.0, 0.0);
            let mut gi = ip;
            // As many of the narrowest cells as fit side by side.
            let fit = ((avail_w - pad * 2.0) / (84.0 * s).round()).floor().max(1.0) as usize;
            cols = (((n as f32) * 1.5).sqrt().ceil() as usize).clamp(1, 7).min(n.max(1)).min(fit);
            let all = n.div_ceil(cols);
            (rows, cell) = loop {
                let cw = (gi * 1.9).max(84.0 * s).round();
                let ch = (gi + 6.0 * s + line_h + 10.0 * s).round();
                let pw = pad * 2.0 + (cols as f32 * cw).max(min_w);
                let ph = pad * 2.0 + head_h + all as f32 * ch + foot_h;
                if (pw <= avail_w && ph <= avail_h) || gi <= 28.0 * s {
                    let fit = ((avail_h - pad * 2.0 - head_h - foot_h) / ch).floor().max(1.0);
                    break (all.min(fit as usize), (cw, ch));
                }
                gi = (gi * 0.85).floor();
            };
            p.icon_px = gi;
        }
        let inner_w = (cols as f32 * cell.0).max(min_w);
        let pw = pad * 2.0 + inner_w;
        let ph = pad * 2.0 + head_h + rows as f32 * cell.1 + foot_h;
        let clamp = |v: f32, lo: f32, hi: f32| v.clamp(lo, hi.max(lo));
        let (icon_c, far) = (p.anchor.icon, p.anchor.far);
        let across = clamp(icon_c.0 - pw * 0.5, room.left + room.margin, room.right - room.margin - pw);
        let down = clamp(icon_c.1 - ph * 0.5, room.top + room.margin, room.bottom - room.margin - ph);
        let (left, top) = match g.edge {
            Edge::Top => (across, far.1 + room.gap),
            Edge::Bottom => (across, far.1 - room.gap - ph),
            Edge::Left => (far.0 + room.gap, down),
            Edge::Right => (far.0 - room.gap - pw, down),
        };
        p.panel = rectf(left.round(), top.round(), (left + pw).round(), (top + ph).round());
        let panel = p.panel;
        let (x0, x1) = (panel.left + pad, panel.right - pad);
        let mut y = panel.top + pad * 0.6;
        if nav {
            let (tools_w, tools_h) = (tools.w, tools.h);
            back.put(p, x0, y);
            tools.put(p, x1 - tools_w, y);
            y += tools_h + small;
            self.place_crumbs(p, stack, x0, y, x1 - x0, crumb_h);
            y += crumb_h;
            p.line_y = (y + 2.0 * s).round();
        } else {
            let title = self.label(&stack.display_title(), pw - pad * 2.0, Align::Center);
            p.line_y = (y + title.as_ref().map_or(line_h, |l| l.h) + 4.0 * s).round();
            if let Some(l) = title {
                p.captions.push(Caption { mask: l.mask, at: (x0, y), opacity: 1.0 });
            }
        }
        let area_top = panel.top + pad + head_h;
        if searching {
            let top = (area_top - field_h - (8.0 * s).round()).round();
            p.field = Some(rectf(x0, top, x1, top + field_h));
            // Self-tests have no edit control to show the text.
            if self.offscreen
                && let Some(l) = self.label(p.browse.query().unwrap_or(""), x1 - x0 - field_h, Align::Left)
            {
                let at = (x0 + 10.0 * s, top + (field_h - l.h) * 0.5);
                p.captions.push(Caption { mask: l.mask, at, opacity: 1.0 });
            }
            if let Some(mut b) = self.stack_button(Hit::ClearSearch, p) {
                // Only the cross, at the end of the field.
                b.label = None;
                b.flat = true;
                b.rect = rectf(0.0, 0.0, field_h, field_h);
                let inset = ((field_h - b.glyph_rect.width()) * 0.5 + 2.0 * s).round();
                b.glyph_rect = rectf(inset, inset, field_h - inset, field_h - inset);
                b.offset((x1 - field_h).round(), top);
                p.buttons.push(b);
            }
        }

        // More than the padding if the buttons are wider than the cells.
        let inset = ((pw - cols as f32 * cell.0) * 0.5).round();
        let area_left = panel.left + inset;
        p.browse.cols = cols;
        p.tiles = Tiles {
            area: rectf(
                area_left,
                area_top,
                area_left + cols as f32 * cell.0,
                area_top + rows as f32 * cell.1,
            ),
            cell,
            rows,
            columns,
        };
        if let Some(l) = notice.and_then(|k| self.label(k.text(), inner_w - small * 2.0, Align::Wrap)) {
            let row_len = if notice_row.buttons.is_empty() { 0.0 } else { small + notice_row.h };
            let area = p.tiles.area;
            let mid = (panel.left + panel.right) * 0.5;
            let top = (area.top + ((area.height() - l.h - row_len) * 0.5).max(0.0)).round();
            let (w, h) = (notice_row.w, l.h);
            p.captions.push(Caption { mask: l.mask, at: (mid - l.w * 0.5, top), opacity: 0.9 });
            notice_row.put(p, mid - w * 0.5, top + h + small);
        }
        if status_h > 0.0 {
            let top = p.tiles.area.bottom + row_gap * 0.5;
            let h = status_row.h.max(line_h);
            let text_w = x1 - x0 - status_row.w - small;
            if let Some(l) = self.label(&status.0, text_w, Align::Left) {
                p.captions.push(Caption { mask: l.mask, at: (x0, top + (h - l.h) * 0.5), opacity: 0.8 });
            }
            let left = x1 - status_row.w;
            status_row.put(p, left, top);
        }
        let (foot_w, foot_height) = (foot.w, foot.h);
        foot.put(p, (panel.left + panel.right - foot_w) * 0.5, panel.bottom - pad - foot_height);
    }

    /// Text and buttons below the entries, when those shown are not simply all there are.
    fn stack_status(&self, p: &Popup) -> (String, Vec<Hit>) {
        let b = &p.browse;
        let (shown, total) = (b.entries.len(), b.total());
        let mut parts: Vec<String> = Vec::new();
        let mut hits = Vec::new();
        if b.is_partial() && shown > 0 {
            parts.push(tr("Only part of the folder was read", "一部のみ表示中").into());
            hits.push(Hit::Retry);
        }
        if b.has_more() {
            parts.push(if is_ja() {
                format!("{total} 件中 {shown} 件")
            } else {
                format!("{shown} of {total}")
            });
            hits.push(Hit::More);
        } else if b.query().is_some_and(|q| !q.trim().is_empty()) {
            parts.push(if is_ja() {
                format!("{total} 件一致")
            } else {
                format!("{total} found")
            });
        } else if b.query().is_some() || (!b.is_whole() && shown > 0) {
            parts.push(if is_ja() { format!("{total} 件") } else { format!("{total} items") });
        }
        if b.filter_lifted() && shown > 0 {
            parts.push(tr("conditions lifted", "表示条件を解除中").into());
        }
        (parts.join(tr(", ", "・")), hits)
    }

    /// "Projects > 26045 > Drawings": parents lead back to where they were left.
    fn place_crumbs(&self, p: &mut Popup, stack: &Item, x: f32, y: f32, avail: f32, h: f32) {
        let s = self.geom.scale;
        let pad = (6.0 * s).round();
        let root = stack.display_title();
        let names: Vec<&str> = std::iter::once(root.as_str())
            .chain(p.browse.path().iter().map(String::as_str))
            .collect();
        let last = names.len() - 1;
        let labels: Vec<Option<Label>> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let most = if i == last { avail * 0.7 } else { 160.0 * s };
                let short = shorten(name, most, |t| self.text_width(t));
                self.label(short.as_deref().unwrap_or(name), most + 2.0, Align::Left)
            })
            .collect();
        let widths: Vec<f32> = labels
            .iter()
            .map(|l| l.as_ref().map_or(0.0, |l| l.w.ceil() + pad * 2.0))
            .collect();
        let (Some(sep), Some(dots)) = (
            self.label("›", avail, Align::Left),
            self.label("…", avail, Align::Left),
        ) else {
            return;
        };
        let shown = fit_crumbs(&widths, sep.w.ceil(), dots.w.ceil(), avail);
        let mut left = x;
        for (k, crumb) in shown.iter().enumerate() {
            if k > 0 {
                p.captions.push(Caption {
                    mask: sep.mask.clone(),
                    at: (left, y + (h - sep.h) * 0.5),
                    opacity: 0.55,
                });
                left += sep.w.ceil();
            }
            let Some(i) = *crumb else {
                p.captions.push(Caption {
                    mask: dots.mask.clone(),
                    at: (left, y + (h - dots.h) * 0.5),
                    opacity: 0.55,
                });
                left += dots.w.ceil();
                continue;
            };
            if let Some(l) = &labels[i] {
                p.buttons.push(Button {
                    hit: Hit::Crumb(i),
                    enabled: i != last,
                    flat: true,
                    rect: rectf(left.round(), y.round(), (left + widths[i]).round(), (y + h).round()),
                    glyph: None,
                    glyph_rect: RectF::default(),
                    label: Some(l.mask.clone()),
                    text: (left + pad, y + (h - l.h) * 0.5),
                });
            }
            left += widths[i];
        }
    }

    /// The visible entries of a grid or list for the current scroll position.
    fn place_tiles(&self, p: &mut Popup) {
        let s = self.geom.scale;
        let Tiles { area, cell: (cw, ch), rows, columns } = p.tiles;
        let (cols, list) = (p.browse.cols, p.view == View::List);
        p.browse.settle(rows);
        p.cells.clear();
        let first = if p.browse.is_loaded() { p.browse.scroll * cols } else { 0 };
        let visible = first..(first + rows * cols).min(p.browse.entries.len());
        for (i, e) in p.browse.entries.iter_mut().enumerate() {
            if !visible.contains(&i) {
                e.hide();
                continue;
            }
            let k = i - first;
            let (left, top) = (area.left + (k % cols) as f32 * cw, area.top + (k / cols) as f32 * ch);
            let hit = rectf(left, top, left + cw, top + ch);
            let px = p.icon_px;
            if list {
                let pad = (6.0 * s).round();
                let icon = rectf(left + pad, top + ((ch - px) * 0.5).round(), 0.0, 0.0);
                let icon = rectf(icon.left, icon.top, icon.left + px, icon.top + px);
                let x = icon.right + pad;
                let name_w = left + cw - pad - columns.0 - columns.1 - x;
                if e.label.is_none() {
                    let name = list_name(e);
                    let short = shorten(&name, name_w, |t| self.text_width(t));
                    let text = short.as_deref().unwrap_or(&name);
                    e.label = self.label(text, name_w + 2.0, Align::Left).map(|mut l| {
                        l.cut |= short.is_some();
                        l
                    });
                }
                let th = e.label.as_ref().map_or(0.0, |l| l.h);
                p.cells.push(Cell {
                    entry: i,
                    icon,
                    pill: hit,
                    text: (x, top + (ch - th) * 0.5),
                    hit,
                });
            } else {
                let icon_left = left + (cw - px) * 0.5;
                let icon_top = top + 4.0 * s;
                let icon = rectf(
                    icon_left.round(),
                    icon_top.round(),
                    (icon_left + px).round(),
                    (icon_top + px).round(),
                );
                if e.label.is_none() {
                    e.label = self.label(&e.item.display_title(), cw - 8.0 * s, Align::Center);
                }
                p.cells.push(Cell {
                    entry: i,
                    icon,
                    pill: rectf(hit.left + 2.0 * s, hit.top, hit.right - 2.0 * s, hit.bottom - 2.0 * s),
                    text: (left + 4.0 * s, icon.bottom + 6.0 * s),
                    hit,
                });
            }
        }
        p.columns = if list { self.list_columns(p) } else { Vec::new() };
    }

    /// Date and size of the visible entries of a list.
    fn list_columns(&self, p: &Popup) -> Vec<Caption> {
        let mut out = Vec::new();
        let (date_w, size_w) = p.tiles.columns;
        let pad = (6.0 * self.geom.scale).round();
        let column_gap = (14.0 * self.geom.scale).round();
        for c in &p.cells {
            let Some(e) = p.browse.entries.get(c.entry) else { continue };
            let right = c.hit.right - pad;
            // Dates line up at their first digit, sizes at the last one.
            let mut add = |text: String, right: f32, from_left: bool| {
                if !text.is_empty()
                    && let Some(l) = self.label(&text, 1000.0, Align::Left)
                {
                    let x = if from_left { right - date_w + column_gap } else { right - l.w };
                    let at = (x, (c.hit.top + c.hit.bottom - l.h) * 0.5);
                    out.push(Caption { mask: l.mask, at, opacity: 0.75 });
                }
            };
            if size_w > 0.0 && !e.folder && e.child.is_none() {
                add(format_size(e.size), right, false);
            }
            if date_w > 0.0 {
                add(date_text(e.modified), right - size_w, true);
            }
        }
        out
    }

    /// Shows other rows of the same list.
    pub(super) fn scroll_stack_view(&mut self) {
        let Some(mut p) = self.stack.take() else { return };
        if p.view != View::Fan {
            self.place_tiles(&mut p);
            self.load_visible_icons(&mut p);
        }
        p.tip = None;
        p.needs_redraw = true;
        self.stack = Some(p);
    }

    /// The full name of an entry whose label had to be shortened.
    pub(super) fn stack_tip(&self, i: usize) -> Option<Tip> {
        let p = self.stack.as_ref()?;
        let cell = p.cells.iter().find(|c| c.entry == i)?;
        let e = p.browse.entries.get(i).filter(|e| e.label.as_ref().is_some_and(|l| l.cut))?;
        let s = self.geom.scale;
        let (pad, edge) = ((10.0 * s).round(), 2.0 * s);
        let frame = if p.view == View::Fan {
            rectf(0.0, 0.0, p.w as f32, p.h as f32)
        } else {
            p.panel
        };
        let most = (frame.width() - (edge + pad) * 2.0).min(480.0 * s);
        let label = self.label(&full_name(e), most, Align::Wrap)?;
        let (w, h) = (label.w.ceil() + pad * 2.0, label.h.ceil() + pad);
        let left = ((cell.pill.left + cell.pill.right - w) * 0.5)
            .clamp(frame.left + edge, (frame.right - edge - w).max(frame.left + edge));
        let below = cell.pill.bottom + edge;
        let top = if below + h <= frame.bottom - edge { below } else { cell.pill.top - edge - h };
        let top = top.max(edge);
        let rect = rectf(left.round(), top.round(), (left + w).round(), (top + h).round());
        Some(Tip { label, rect })
    }

    // --- Icons ---

    /// Icons for the visible entries only: from the cache, or from a worker thread.
    fn load_visible_icons(&mut self, p: &mut Popup) {
        let px = (p.icon_px * 1.15).round();
        let scale = self.geom.scale.max(0.5);
        let mut wanted: Vec<(String, IconJob)> = Vec::new();
        for c in &p.cells {
            let Some(e) = p.browse.entries.get_mut(c.entry) else { continue };
            if e.icon.is_some() {
                continue;
            }
            e.icon_key = format!("{}|{px}", self.icon_key(&e.picture()));
            if let Some(cached) = self.stack_icons.get(&e.icon_key) {
                e.icon = cached.clone();
                continue;
            }
            // Registered items of a group are local, and few.
            if e.child.is_some() {
                let icon = styled_icon(&self.loader, &e.item, &self.cfg.icon_style, px, scale);
                e.icon = icon.map(Rc::new);
                cache(&mut self.stack_icons, e.icon_key.clone(), e.icon.clone());
                continue;
            }
            let job = IconJob {
                item: e.item.clone(),
                placeholder: e.placeholder,
                common: self.cfg.icon_style.clone(),
                px,
                scale,
            };
            if self.offscreen {
                e.icon = load_icon(&self.loader, &job).map(Rc::new);
                cache(&mut self.stack_icons, e.icon_key.clone(), e.icon.clone());
            } else if !wanted.iter().any(|(key, _)| *key == e.icon_key) {
                wanted.push((e.icon_key.clone(), job));
            }
        }
        if !self.offscreen && p.browse.is_folder() {
            self.stack_jobs.icons(wanted);
        }
    }

    /// A worker has loaded the icon of an entry (which may be out of sight by now).
    pub(super) fn set_stack_icon(&mut self, key: String, icon: Option<Bmp>) {
        if let Some(p) = &mut self.stack {
            for c in &p.cells {
                if let Some(e) = p.browse.entries.get_mut(c.entry).filter(|e| e.icon_key == key) {
                    e.icon = icon.clone();
                    p.needs_redraw = true;
                }
            }
            cache(&mut self.stack_icons, key, icon);
        }
    }

    // --- Search field ---

    /// Creates, moves or removes the edit control to match the popup.
    fn sync_stack_field(&mut self) {
        let Some(p) = &self.stack else { return };
        let (Some(field), false) = (p.field, self.offscreen) else {
            self.stack_field = None;
            return;
        };
        let s = self.geom.scale;
        let px = self.cfg.style.font_size * s;
        let h = (px * 1.4).ceil();
        let top = p.pos.y as f32 + (field.top + field.bottom - h) * 0.5;
        let at = RECT {
            left: p.pos.x + (field.left + 10.0 * s) as i32,
            top: top.round() as i32,
            right: p.pos.x + (field.right - field.height()) as i32,
            bottom: (top + h).round() as i32,
        };
        if let Some(edit) = &self.stack_field {
            edit.place(at);
            return;
        }
        let text = p.browse.query().unwrap_or("").to_owned();
        let family = match self.cfg.style.font_family.trim() {
            "" => "Yu Gothic UI",
            family => family,
        };
        let look = search::Look {
            family,
            px,
            text: parse_color(&self.cfg.style.font_color),
            back: self.stack_colors().0,
        };
        self.stack_field = Field::open(self.stack_hwnd, at, &look, &text);
        if self.stack_field.is_none()
            && let Some(p) = &mut self.stack
        {
            // Without a field there is no search.
            p.browse.end_search();
            self.arrange_stack();
        }
    }
}

/// Keeps the icons of the entries seen last, within limits.
fn cache(icons: &mut std::collections::HashMap<String, Option<Bmp>>, key: String, icon: Option<Bmp>) {
    if icons.len() > 400 {
        icons.clear();
    }
    icons.insert(key, icon);
}
