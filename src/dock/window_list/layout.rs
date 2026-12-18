//! The same physical-pixel rectangles drive hit testing, GDI and DWM.

use windows::Win32::Foundation::{POINT, RECT};

use super::Choice;
use crate::config::{Config, Edge, WindowList};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Choose(Choice),
    Page(bool),
}

pub(super) fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub(super) fn contains(r: RECT, x: i32, y: i32) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

pub(super) struct Layout {
    pub bounds: RECT,
    pub kind: WindowList,
    pub line: i32,
    pub icon: i32,
    pub titles: bool,
    pub close: bool,
    pub columns: usize,
    pub capacity: usize,
    pub launch: Option<RECT>,
    pub prev: RECT,
    pub next: RECT,
    gap: i32,
    pub width: i32,
    height: i32,
}

impl Layout {
    pub fn new(
        cfg: &Config,
        count: usize,
        launch: bool,
        cursor: POINT,
        work: RECT,
        dpi: u32,
    ) -> Option<Self> {
        let r = &cfg.running;
        let px = |n: u32| ((n * dpi.clamp(48, 768) + 48) / 96) as i32;
        let gap = px(r.spacing.clamp(2, 24));
        let icon = px(r.icon_size.clamp(16, 64));
        let line = px(24);
        let thumb = px(r.thumbnail_size.clamp(96, 320));
        let limit = count.min(r.limit.clamp(1, 30) as usize) as i32;
        let kind = r.list.effective(cfg.effects.lightweight);
        let titles = r.titles || matches!(kind, WindowList::Text | WindowList::Details);
        let buttons = line * (1 + i32::from(r.close_button));
        let (width, height, columns) = match kind {
            WindowList::Text => (px(320), line + px(6), 1),
            WindowList::Details => (px(380), icon.max(2 * line) + px(6), 1),
            WindowList::Strip | WindowList::Grid | WindowList::Icons => {
                let icons = kind == WindowList::Icons;
                let width = if icons {
                    (icon + px(12)).max(px(88))
                } else {
                    thumb
                };
                let image = if icons { icon } else { thumb * 5 / 8 };
                let cols = if kind == WindowList::Strip {
                    limit
                } else {
                    r.columns.clamp(1, 8) as i32
                };
                (width.max(buttons + line), image + line + px(8), cols)
            }
        };
        // Reserve the footer before limiting the page; never clip the last row.
        let max_w = work.right - work.left - 2 * gap;
        let max_h = work.bottom - work.top - 3 * gap - line;
        let min_w = if launch { px(218) } else { px(112) };
        if limit == 0 || max_w < min_w.max(buttons + icon + line) || max_h < height {
            return None;
        }
        let width = width.min(max_w);
        let cols = columns.min(limit).min((max_w + gap) / (width + gap));
        let rows = if kind == WindowList::Strip {
            1
        } else {
            (max_h + gap) / (height + gap)
        };
        let capacity = limit.min(cols * rows);
        let lines = (capacity + cols - 1) / cols;
        let w = (cols * (width + gap) - gap).max(min_w) + 2 * gap;
        let h = lines * (height + gap) + 2 * gap + line;
        let (x, y) = match cfg.position.edge {
            Edge::Top => (cursor.x - w / 2, cursor.y + px(12)),
            Edge::Bottom => (cursor.x - w / 2, cursor.y - px(12) - h),
            Edge::Left => (cursor.x + px(12), cursor.y - h / 2),
            Edge::Right => (cursor.x - px(12) - w, cursor.y - h / 2),
        };
        let x = x.clamp(work.left, work.right - w);
        let y = y.clamp(work.top, work.bottom - h);
        let bottom = h - gap - line;
        Some(Self {
            bounds: rect(x, y, w, h),
            kind,
            line,
            icon,
            titles,
            close: r.close_button,
            columns: cols as usize,
            capacity: capacity as usize,
            gap,
            height,
            width: if cols == 1 { w - 2 * gap } else { width },
            launch: launch.then(|| rect(gap, bottom, px(106), line)),
            prev: rect(w - gap - px(112), bottom, line, line),
            next: rect(w - gap - line, bottom, line, line),
        })
    }

    pub fn cell(&self, index: usize) -> RECT {
        let i = index % self.capacity;
        rect(
            self.gap + (i % self.columns) as i32 * (self.width + self.gap),
            self.gap + (i / self.columns) as i32 * (self.height + self.gap),
            self.width,
            self.height,
        )
    }

    pub fn button(&self, cell: RECT, close: bool) -> RECT {
        let left = cell.right - self.line * (1 + i32::from(self.close && !close));
        rect(left, cell.top, self.line, self.line)
    }

    pub fn preview(&self, cell: RECT) -> Option<RECT> {
        matches!(self.kind, WindowList::Strip | WindowList::Grid).then(|| {
            let pad = self.line / 6;
            RECT {
                top: cell.top + self.line + pad,
                left: cell.left + pad,
                right: cell.right - pad,
                bottom: cell.bottom - pad,
            }
        })
    }

    pub fn page(&self, selected: usize, count: usize) -> std::ops::Range<usize> {
        let start = selected / self.capacity * self.capacity;
        start..count.min(start + self.capacity)
    }

    pub fn turn(&self, selected: usize, count: usize, forward: bool) -> usize {
        let page = self.page(selected, count);
        if forward && page.end < count {
            page.end
        } else if !forward && page.start > 0 {
            page.start - self.capacity
        } else {
            selected
        }
    }

    pub fn hit(&self, minimized: &[bool], selected: usize, (x, y): (i32, i32)) -> Option<Hit> {
        let page = self.page(selected, minimized.len());
        if self.launch.is_some_and(|r| contains(r, x, y)) {
            return Some(Hit::Choose(Choice::Launch));
        }
        if page.start > 0 && contains(self.prev, x, y) {
            return Some(Hit::Page(false));
        }
        if page.end < minimized.len() && contains(self.next, x, y) {
            return Some(Hit::Page(true));
        }
        let i = page.into_iter().find(|&i| contains(self.cell(i), x, y))?;
        let cell = self.cell(i);
        Some(Hit::Choose(
            if self.close && contains(self.button(cell, true), x, y) {
                Choice::Close(i)
            } else if !minimized[i] && contains(self.button(cell, false), x, y) {
                Choice::Minimize(i)
            } else {
                Choice::Activate(i)
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_negative_monitor_on_every_edge_and_scale() {
        let work = rect(-1280, -220, 1280, 860);
        let mut cfg = Config::default();
        cfg.effects.lightweight = false;
        cfg.running.limit = 30;
        cfg.running.thumbnail_size = 320;
        cfg.running.spacing = 24;
        cfg.running.columns = 8;
        for edge in Edge::ALL {
            cfg.position.edge = edge;
            for kind in [
                WindowList::Text,
                WindowList::Details,
                WindowList::Strip,
                WindowList::Grid,
                WindowList::Icons,
            ] {
                cfg.running.list = kind;
                for dpi in [96, 144, 192] {
                    let l =
                        Layout::new(&cfg, 63, true, POINT { x: -1, y: -220 }, work, dpi).unwrap();
                    let b = l.bounds;
                    assert!(
                        work.left <= b.left
                            && work.top <= b.top
                            && b.right <= work.right
                            && b.bottom <= work.bottom
                    );
                    assert!(l.launch.unwrap().right <= l.prev.left);
                    assert!((1..=30).contains(&l.capacity));
                    for i in 0..l.capacity {
                        let c = l.cell(i);
                        assert!(
                            c.left >= 0 && c.right <= b.right - b.left && c.bottom < l.next.top
                        );
                        if kind == WindowList::Strip {
                            assert_eq!(c.top, l.cell(0).top);
                        }
                    }
                }
            }
        }
        assert!(Layout::new(&cfg, 1, false, POINT::default(), rect(0, 0, 80, 20), 192).is_none());
    }

    #[test]
    fn lightweight_fallback_preserves_settings_and_page_indices() {
        let mut cfg = Config::default();
        cfg.running.list = WindowList::Grid;
        cfg.running.limit = 3;
        cfg.effects.lightweight = true;
        let l = Layout::new(&cfg, 7, false, POINT::default(), rect(0, 0, 1024, 768), 96).unwrap();
        assert_eq!(cfg.running.list, WindowList::Grid);
        assert_eq!(l.kind, WindowList::Icons);
        assert!(l.preview(l.cell(0)).is_none() && l.launch.is_none());
        assert_eq!(l.turn(1, 7, true), 3);
        assert_eq!(l.page(5, 7), 3..6);
        assert_eq!(l.page(6, 7), 6..7);
        assert_eq!(l.turn(6, 7, false), 3);
        assert_eq!(l.turn(6, 7, true), 6);
    }

    #[test]
    fn second_page_clicks_keep_the_original_row_index() {
        let mut cfg = Config::default();
        cfg.running.list = WindowList::Text;
        cfg.running.limit = 2;
        cfg.running.close_button = true;
        let l = Layout::new(&cfg, 5, false, POINT::default(), rect(0, 0, 800, 600), 96).unwrap();
        let minimized = [false, false, true, false, false];
        let cell = l.cell(2);
        let close = l.button(cell, true);
        let min = l.button(cell, false);
        assert_eq!(
            l.hit(&minimized, 2, (close.left + 1, close.top + 1)),
            Some(Hit::Choose(Choice::Close(2)))
        );
        assert_eq!(
            l.hit(&minimized, 2, (min.left + 1, min.top + 1)),
            Some(Hit::Choose(Choice::Activate(2)))
        );
        assert_eq!(
            l.hit(&minimized, 2, (cell.left + 1, cell.top + 1)),
            Some(Hit::Choose(Choice::Activate(2)))
        );
        assert_eq!(
            l.hit(&minimized, 0, (l.next.left + 1, l.next.top + 1)),
            Some(Hit::Page(true))
        );
        assert_eq!(
            l.hit(&minimized, 4, (l.prev.left + 1, l.prev.top + 1)),
            Some(Hit::Page(false))
        );
        assert!(
            l.hit(&minimized, 4, (l.next.left + 1, l.next.top + 1))
                .is_none()
        );
    }
}
