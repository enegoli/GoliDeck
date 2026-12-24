//! Layout calculation and icon/text preparation when opening a stack popup.

use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow,
};

use super::{AUTO_FAN_MAX, Cell, Entry, FolderButton, Popup, View, contents};
use crate::config::{Edge, Item, StackEffect, StackView, parse_color};
use crate::dock::gfx::{Mask, RectF, rectf};
use crate::dock::{Bmp, Dock, SlotRef, shapes};
use crate::i18n::tr;

/// A folder with an arrow pointing out of it.
const OPEN_FOLDER_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19.5H4.5A1.5 1.5 0 0 1 3 18V6A1.5 1.5 0 0 1 4.5 4.5H9L11 7H19.5A1.5 1.5 0 0 1 21 8.5V10"/><path d="M15 20L21 14M16.5 14H21V18.5"/></svg>"##;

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

impl FolderButton {
    fn offset(&mut self, dx: f32, dy: f32) {
        self.rect = offset(self.rect, dx, dy);
        self.glyph_rect = offset(self.glyph_rect, dx, dy);
        self.text = (self.text.0 + dx, self.text.1 + dy);
    }
}

impl Dock {
    fn stack_bitmap(&mut self, item: &Item, px: f32) -> Option<Bmp> {
        let key = format!("{}|{}", self.icon_key(item), px.round());
        if let Some(b) = self.stack_icons.get(&key) {
            return b.clone();
        }
        if self.stack_icons.len() > 400 {
            self.stack_icons.clear();
        }
        let style = item.style_or(&self.cfg.icon_style);
        let bmp = if style.is_plain() {
            self.load_picture(item, false, px.max(64.0) as u32)
                .and_then(|src| self.make_bitmap(&src, px))
        } else {
            // Same look as on the dock (shape, plate, colors...).
            let pic = self
                .load_picture(item, false, px.max(64.0) as u32)
                .and_then(|src| self.make_plain_bitmap(&src, px));
            let n = px.round().max(1.0) as u32;
            Some(Rc::new(shapes::compose_icon(
                pic.as_ref(),
                &style,
                n,
                self.geom.scale.max(0.5),
            )))
        };
        self.stack_icons.insert(key, bmp.clone());
        bmp
    }

    fn text_layout(&self, text: &str, max_w: f32, centered: bool) -> Option<(Rc<Mask>, f32, f32)> {
        let fmt = self.text_format.as_ref()?;
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&text, fmt, max_w.max(8.0), 1000.0)
                .ok()?;
            if centered {
                let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mask = Rc::new(self.gfx.rasterize(&layout)?);
            Some((mask, m.width.min(max_w), m.height))
        }
    }

    /// The "Open Folder" button with its top-left corner at the origin.
    fn folder_button(&self) -> Option<FolderButton> {
        let s = self.geom.scale;
        let text = tr("Open Folder", "フォルダを開く");
        let (label, tw, th) = self.text_layout(text, self.geom.label_max_w, false)?;
        let (pad, gap) = ((12.0 * s).round(), (6.0 * s).round());
        let glyph_px = th.round().max(1.0);
        let h = (th + 10.0 * s).round();
        let top = ((h - glyph_px) * 0.5).round();
        let color = parse_color(&self.cfg.style.font_color);
        let glyph = self
            .loader
            .from_svg(OPEN_FOLDER_SVG, glyph_px as u32, Some(color))
            .ok()
            .and_then(|src| self.make_bitmap(&src, glyph_px));
        Some(FolderButton {
            rect: rectf(0.0, 0.0, pad + glyph_px + gap + tw.ceil() + pad, h),
            glyph,
            glyph_rect: rectf(pad, top, pad + glyph_px, top + glyph_px),
            label,
            text: (pad + glyph_px + gap, (h - th) * 0.5),
        })
    }

    /// Screen position of a canonical (along, cross) point of the dock.
    fn canon_to_screen(&self, along: f32, cross: f32) -> (f32, f32) {
        let (l, t, _, _) = self.canon_rect(along, along, cross, cross);
        (l + self.geom.x as f32, t + self.geom.y as f32)
    }

    pub(crate) fn open_stack(&mut self, idx: usize) {
        self.close_stack();
        self.finish_closing();
        let Some(stack) = self.cfg.items.get(idx).cloned() else {
            return;
        };
        if !stack.kind.is_container() {
            return;
        }
        let Some(mon) = self.monitor.clone() else {
            return;
        };
        let g = self.geom;
        let s = g.scale;
        let rest = self.compute_layout_at(0.0);
        let Some(slot) = rest
            .order
            .iter()
            .position(|r| *r == SlotRef::Item(idx))
            .and_then(|k| rest.slots.get(k).copied())
        else {
            return;
        };
        let along = slot.center();
        let icon_c = self.canon_to_screen(along, g.edge_offset + g.out[3] + g.size * 0.5);
        let far = self.canon_to_screen(along, g.edge_offset.max(0.0) + g.bg_thick);
        let dir = match g.edge {
            Edge::Top => (0.0, 1.0),
            Edge::Bottom => (0.0, -1.0),
            Edge::Left => (1.0, 0.0),
            Edge::Right => (-1.0, 0.0),
        };
        let work = mon.work;
        let (wl, wt, wr, wb) = (
            work.left as f32,
            work.top as f32,
            work.right as f32,
            work.bottom as f32,
        );

        let (mut entries, message) = contents(&stack, usize::MAX);
        let n = entries.len();
        let ip = g.size.max(32.0 * s).round();
        let gap = (10.0 * s).round();
        let row_gap = (14.0 * s).round();
        let step = ip + row_gap;
        let margin = 8.0 * s;
        let mut button = if stack.is_folder_stack() {
            self.folder_button()
        } else {
            None
        };
        let (bw, bh) = button
            .as_ref()
            .map_or((0.0, 0.0), |b| (b.rect.width(), b.rect.height()));
        // Length the button adds to a fan or to the panel.
        let button_len = if button.is_some() { row_gap + bh } else { 0.0 };

        // Space available away from the dock and along it.
        let avail_cross = match g.edge {
            Edge::Top => wb - far.1,
            Edge::Bottom => far.1 - wt,
            Edge::Left => wr - far.0,
            Edge::Right => far.0 - wl,
        } - gap
            - margin;
        let avail_along = if g.edge.is_horizontal() {
            wr - wl
        } else {
            wb - wt
        } - margin * 2.0;
        let fan_fits = if g.edge.is_horizontal() {
            n as f32 * step + button_len <= avail_cross
        } else {
            n as f32 * step + button_len <= avail_along
        };
        let view = if n == 0 {
            View::Fan
        } else {
            match stack.view {
                StackView::Grid => View::Grid,
                StackView::Fan if fan_fits => View::Fan,
                StackView::Auto if fan_fits && n <= AUTO_FAN_MAX => View::Fan,
                _ => View::Grid,
            }
        };

        let mut cells = Vec::with_capacity(n);
        let mut panel = rectf(0.0, 0.0, 0.0, 0.0);
        let mut title = None;
        let mut title_pos = (0.0, 0.0);
        let mut icon_px = ip;
        let mut message_layout = None;
        let mut message_pill = rectf(0.0, 0.0, 0.0, 0.0);
        let pill_pad = (10.0 * s).round();
        let pill_gap = (8.0 * s).round();

        match view {
            View::Fan => {
                for e in &mut entries {
                    e.label = self.text_layout(&e.item.display_title(), g.label_max_w, false);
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
                let pill_w = |e: &Entry| {
                    e.label
                        .as_ref()
                        .map(|l| l.1 + pill_pad * 2.0)
                        .unwrap_or(0.0)
                };
                let max_pill = entries.iter().map(pill_w).fold(0.0, f32::max);
                let labels_right = match g.edge {
                    Edge::Left => true,
                    Edge::Right => false,
                    _ => centers
                        .iter()
                        .any(|c| c.0 - ip * 0.5 - pill_gap - max_pill < wl + 4.0),
                };
                for (e, c) in entries.iter().zip(centers.iter()) {
                    let icon = rectf(
                        c.0 - ip * 0.5,
                        c.1 - ip * 0.5,
                        c.0 + ip * 0.5,
                        c.1 + ip * 0.5,
                    );
                    let (tw, th) = e.label.as_ref().map(|l| (l.1, l.2)).unwrap_or((0.0, 0.0));
                    let pw = tw + pill_pad * 2.0;
                    let ph = th + 8.0 * s;
                    let pl = if labels_right {
                        icon.right + pill_gap
                    } else {
                        icon.left - pill_gap - pw
                    };
                    let pill = rectf(pl, c.1 - ph * 0.5, pl + pw, c.1 + ph * 0.5);
                    let text = (pl + pill_pad, c.1 - th * 0.5);
                    let hit = rectf(
                        icon.left.min(pill.left) - 3.0 * s,
                        icon.top - 4.0 * s,
                        icon.right.max(pill.right) + 3.0 * s,
                        icon.bottom + 4.0 * s,
                    );
                    cells.push(Cell {
                        icon,
                        pill,
                        text,
                        hit,
                    });
                }
                if let Some(msg) = &message
                    && let Some(l) = self.text_layout(msg, 480.0 * s, false) {
                        let (pw, ph) = (l.1 + pill_pad * 2.0, l.2 + 10.0 * s);
                        let c = (icon_c.0 + far.0 - icon_c.0, far.1);
                        let (cx, cy) = (
                            c.0 + dir.0 * (gap + pw * 0.5),
                            c.1 + dir.1 * (gap + ph * 0.5),
                        );
                        let cx = cx.clamp(wl + pw * 0.5 + 4.0, wr - pw * 0.5 - 4.0);
                        message_pill =
                            rectf(cx - pw * 0.5, cy - ph * 0.5, cx + pw * 0.5, cy + ph * 0.5);
                        message_layout = Some(l);
                    }
                if let Some(b) = &mut button {
                    // The last row: the end of the fan away from a horizontal dock, below
                    // the entries (or the message) beside a vertical one. The fan already
                    // reserves the space; a message near the screen edge does not.
                    let anchor = cells.last().map_or(message_pill, |c| c.icon);
                    let left = if cells.is_empty() && g.edge.is_horizontal() {
                        (anchor.left + anchor.right - bw) * 0.5
                    } else if labels_right {
                        anchor.left
                    } else {
                        anchor.right - bw
                    };
                    let above = anchor.top - row_gap - bh;
                    let below = anchor.bottom + row_gap;
                    let no_room = cells.is_empty() && below + bh > wb - margin;
                    let top = if g.edge == Edge::Bottom || (!g.edge.is_horizontal() && no_room) {
                        above
                    } else {
                        below
                    };
                    b.offset(left.clamp(wl + 4.0, (wr - 4.0 - bw).max(wl + 4.0)).round(), top.round());
                }
            }
            View::Grid => {
                let pad = (14.0 * s).round();
                let line_h = (self.cfg.style.font_size * s * 1.45).ceil();
                let title_h = line_h + (10.0 * s).round();
                let cols = (((n as f32) * 1.5).sqrt().ceil() as usize)
                    .clamp(1, 7)
                    .min(n.max(1));
                let mut rows = n.div_ceil(cols);
                let mut gi = ip;
                let (cell_w, cell_h) = loop {
                    let cw = (gi * 1.9).max(84.0 * s).round();
                    let ch = (gi + 6.0 * s + line_h + 10.0 * s).round();
                    let pw = pad * 2.0 + (cols as f32 * cw).max(bw);
                    let ph = pad * 2.0 + title_h + rows as f32 * ch + button_len;
                    let (pc, pa) = if g.edge.is_horizontal() {
                        (ph, pw)
                    } else {
                        (pw, ph)
                    };
                    if (pc <= avail_cross && pa <= avail_along) || gi <= 28.0 * s {
                        let avail = if g.edge.is_horizontal() {
                            avail_cross
                        } else {
                            avail_along
                        };
                        let max_rows = ((avail - pad * 2.0 - title_h - button_len) / ch)
                            .floor()
                            .max(1.0) as usize;
                        if rows > max_rows {
                            rows = max_rows;
                            entries.truncate(rows * cols);
                        }
                        break (cw, ch);
                    }
                    gi = (gi * 0.85).floor();
                };
                icon_px = gi;
                let pw = pad * 2.0 + (cols as f32 * cell_w).max(bw);
                let ph = pad * 2.0 + title_h + rows as f32 * cell_h + button_len;
                // More than the padding if the button is wider than the cells.
                let inset = ((pw - cols as f32 * cell_w) * 0.5).round();
                let (left, top) = match g.edge {
                    Edge::Top | Edge::Bottom => {
                        let l = (icon_c.0 - pw * 0.5)
                            .clamp(wl + margin, (wr - margin - pw).max(wl + margin));
                        let t = if g.edge == Edge::Top {
                            far.1 + gap
                        } else {
                            far.1 - gap - ph
                        };
                        (l, t)
                    }
                    Edge::Left | Edge::Right => {
                        let t = (icon_c.1 - ph * 0.5)
                            .clamp(wt + margin, (wb - margin - ph).max(wt + margin));
                        let l = if g.edge == Edge::Left {
                            far.0 + gap
                        } else {
                            far.0 - gap - pw
                        };
                        (l, t)
                    }
                };
                panel = rectf(
                    left.round(),
                    top.round(),
                    (left + pw).round(),
                    (top + ph).round(),
                );
                title = self.text_layout(&stack.display_title(), pw - pad * 2.0, true);
                title_pos = (panel.left + pad, panel.top + pad * 0.6);
                for (k, e) in entries.iter_mut().enumerate() {
                    let (r, c) = (k / cols, k % cols);
                    let cl = panel.left + inset + c as f32 * cell_w;
                    let ct = panel.top + pad + title_h + r as f32 * cell_h;
                    let cell = rectf(cl, ct, cl + cell_w, ct + cell_h);
                    let ix = cl + (cell_w - gi) * 0.5;
                    let iy = ct + 4.0 * s;
                    let icon = rectf(
                        ix.round(),
                        iy.round(),
                        (ix + gi).round(),
                        (iy + gi).round(),
                    );
                    e.label = self.text_layout(&e.item.display_title(), cell_w - 8.0 * s, true);
                    cells.push(Cell {
                        icon,
                        pill: rectf(
                            cell.left + 2.0 * s,
                            cell.top,
                            cell.right - 2.0 * s,
                            cell.bottom - 2.0 * s,
                        ),
                        text: (cl + 4.0 * s, icon.bottom + 6.0 * s),
                        hit: cell,
                    });
                }
                if let Some(b) = &mut button {
                    let left = (panel.left + panel.right - bw) * 0.5;
                    b.offset(left.round(), (panel.bottom - pad - bh).round());
                }
            }
        }
        for e in &mut entries {
            e.icon = self.stack_bitmap(&e.picture(), (icon_px * 1.15).round());
        }

        // Window bounds: everything that is drawn, plus the stack icon the items fly out of.
        let origin_box = rectf(
            icon_c.0 - ip * 0.5,
            icon_c.1 - ip * 0.5,
            icon_c.0 + ip * 0.5,
            icon_c.1 + ip * 0.5,
        );
        let mut bb = origin_box;
        for c in &cells {
            bb = union(bb, union(c.hit, union(c.icon, c.pill)));
        }
        if view == View::Grid {
            bb = union(bb, panel);
        }
        if message_layout.is_some() {
            bb = union(bb, message_pill);
        }
        if let Some(b) = &button {
            bb = union(bb, b.rect);
        }
        let pad = (12.0 * s).ceil();
        let b = mon.bounds;
        let left = ((bb.left - pad).floor() as i32).max(b.left);
        let top = ((bb.top - pad).floor() as i32).max(b.top);
        let right = ((bb.right + pad).ceil() as i32).min(b.right);
        let bottom = ((bb.bottom + pad).ceil() as i32).min(b.bottom);
        let (dx, dy) = (-(left as f32), -(top as f32));
        for c in &mut cells {
            c.icon = offset(c.icon, dx, dy);
            c.pill = offset(c.pill, dx, dy);
            c.hit = offset(c.hit, dx, dy);
            c.text = (c.text.0 + dx, c.text.1 + dy);
        }
        if let Some(b) = &mut button {
            b.offset(dx, dy);
        }
        let effect = self.cfg.effects.stack_effect;
        let open_secs = if effect == StackEffect::None {
            0.0
        } else {
            self.cfg.effects.stack_ms as f32 / 1000.0
        };
        let popup = Popup {
            owner: idx,
            view,
            entries,
            cells,
            pos: POINT { x: left, y: top },
            w: (right - left).max(1),
            h: (bottom - top).max(1),
            origin: (icon_c.0 + dx, icon_c.1 + dy),
            dir,
            icon_px,
            panel: offset(panel, dx, dy),
            title,
            title_pos: (title_pos.0 + dx, title_pos.1 + dy),
            message: message_layout,
            message_pill: offset(message_pill, dx, dy),
            folder_button: button,
            hover: None,
            opened: Instant::now(),
            anim: if self.offscreen || open_secs <= 0.0 {
                1.0
            } else {
                0.0
            },
            open_secs,
            closing: None,
            effect,
            needs_redraw: true,
            tracking: false,
        };
        let (w, h) = (popup.w, popup.h);
        self.stack = Some(popup);
        if let Err(e) = self.stack_surf.ensure_size(w, h) {
            crate::util::log(&format!("stack surface: {e}"));
        }
        self.render_stack();
        if !self.offscreen {
            unsafe {
                let _ = ShowWindow(self.stack_hwnd, SW_SHOW);
                let _ = SetWindowPos(
                    self.stack_hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE,
                );
                let _ = SetForegroundWindow(self.stack_hwnd);
            }
        }
        self.needs_redraw = true;
    }
}
