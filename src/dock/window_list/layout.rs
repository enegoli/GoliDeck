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
    /// More than one page: show the arrows and the page number.
    pub pager: bool,
    /// Line between the rows and the footer. Without a footer there is none.
    pub rule: Option<RECT>,
    pub prev: RECT,
    pub next: RECT,
    dpi: u32,
    gap: i32,
    pub margin: i32,
    width: i32,
    height: i32,
}

fn scale(n: u32, dpi: u32) -> i32 {
    ((n * dpi.clamp(48, 768) + 48) / 96) as i32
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
        let px = |n: u32| scale(n, dpi);
        let gap = px(r.spacing.clamp(2, 24));
        // Rows must stay clear of the rounded window corners even with tight spacing.
        let margin = gap.max(px(8));
        let line = px(24);
        let thumb = px(r.thumbnail_size.clamp(96, 320));
        let limit = count.clamp(1, r.limit.clamp(1, 30) as usize) as i32;
        // Without windows there is only a one-line message.
        let kind = if count == 0 {
            WindowList::Text
        } else {
            r.list.effective(cfg.effects.lightweight)
        };
        let icon = px(if kind == WindowList::Text {
            16
        } else {
            r.icon_size.clamp(16, 64)
        });
        let titles = r.titles || matches!(kind, WindowList::Text | WindowList::Details);
        let title = if titles { line } else { 0 };
        let buttons = line * (1 + i32::from(r.close_button));
        let (width, height, columns) = match kind {
            WindowList::Text if count == 0 => (px(240), px(36), 1),
            WindowList::Text => (px(340), px(32), 1),
            WindowList::Details => (px(380), (icon + px(12)).max(px(48)), 1),
            WindowList::Icons => (
                // The icon stays clear of the buttons in both upper corners.
                (icon + 2 * line + px(8)).max(px(92)),
                px(8) + icon + px(4) + title + px(4),
                r.columns.clamp(1, 8) as i32,
            ),
            WindowList::Strip | WindowList::Grid => (
                thumb.max(buttons + line),
                px(2) + line + thumb * 5 / 8 + title + px(6),
                if kind == WindowList::Strip {
                    limit
                } else {
                    r.columns.clamp(1, 8) as i32
                },
            ),
        };
        // Reserve the footer before limiting the page; never clip the last row.
        let section = px(13);
        let max_w = work.right - work.left - 2 * margin;
        let max_h = work.bottom - work.top - 2 * margin - section - line;
        let min_w = if launch { px(218) } else { px(112) };
        if max_w < min_w.max(buttons + icon + line) || max_h < height {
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
        let pager = count > capacity as usize;
        let inner = (cols * (width + gap) - gap).max(min_w);
        let w = inner + 2 * margin;
        let body = margin + lines * (height + gap) - gap;
        let footer = launch || pager;
        let h = body + margin + if footer { section + line } else { 0 };
        let (x, y) = match cfg.position.edge {
            Edge::Top => (cursor.x - w / 2, cursor.y + px(12)),
            Edge::Bottom => (cursor.x - w / 2, cursor.y - px(12) - h),
            Edge::Left => (cursor.x + px(12), cursor.y - h / 2),
            Edge::Right => (cursor.x - px(12) - w, cursor.y - h / 2),
        };
        let x = x.clamp(work.left, work.right - w);
        let y = y.clamp(work.top, work.bottom - h);
        let bottom = body + section;
        Some(Self {
            bounds: rect(x, y, w, h),
            kind,
            line,
            icon,
            titles,
            close: r.close_button,
            columns: cols as usize,
            capacity: capacity as usize,
            launch: launch.then(|| rect(margin, bottom, px(106), line)),
            pager,
            rule: footer.then(|| rect(margin, body + section / 2, inner, px(1).max(1))),
            prev: rect(w - margin - px(112), bottom, line, line),
            next: rect(w - margin - line, bottom, line, line),
            dpi,
            gap,
            margin,
            // Fill the row when the footer is wider than the cells.
            width: (inner + gap) / cols - gap,
            height,
        })
    }

    /// Logical pixels at the scale of the monitor the list opened on.
    pub fn px(&self, n: u32) -> i32 {
        scale(n, self.dpi)
    }

    pub fn size(&self) -> (i32, i32) {
        let b = self.bounds;
        (b.right - b.left, b.bottom - b.top)
    }

    pub fn cell(&self, index: usize) -> RECT {
        let i = index % self.capacity;
        rect(
            self.margin + (i % self.columns) as i32 * (self.width + self.gap),
            self.margin + (i / self.columns) as i32 * (self.height + self.gap),
            self.width,
            self.height,
        )
    }

    pub fn button(&self, cell: RECT, close: bool) -> RECT {
        let paired = self.close && !close;
        match self.kind {
            WindowList::Text | WindowList::Details => {
                // Centered in the row, with the same distance to the right edge.
                let top = cell.top + (cell.bottom - cell.top - self.line) / 2;
                let left = cell.right - self.px(4) - self.line * (1 + i32::from(paired));
                rect(left, top, self.line, self.line)
            }
            // One button in each corner, so neither covers the icon.
            WindowList::Icons if paired => rect(cell.left, cell.top, self.line, self.line),
            WindowList::Icons => rect(cell.right - self.line, cell.top, self.line, self.line),
            WindowList::Strip | WindowList::Grid => {
                let left = cell.right - self.px(2) - self.line * (1 + i32::from(paired));
                rect(left, cell.top + self.px(1), self.line, self.line)
            }
        }
    }

    pub fn preview(&self, cell: RECT) -> Option<RECT> {
        matches!(self.kind, WindowList::Strip | WindowList::Grid).then(|| RECT {
            top: cell.top + self.px(2) + self.line,
            left: cell.left + self.px(6),
            right: cell.right - self.px(6),
            bottom: self
                .title(cell)
                .map_or(cell.bottom - self.px(6), |title| title.top),
        })
    }

    /// The icon of an icon tile.
    pub fn tile_icon(&self, cell: RECT) -> RECT {
        rect(
            cell.left + (cell.right - cell.left - self.icon) / 2,
            cell.top + self.px(8),
            self.icon,
            self.icon,
        )
    }

    /// The title line below a preview or an icon. Rows place their text beside the icon.
    pub fn title(&self, cell: RECT) -> Option<RECT> {
        let below = match self.kind {
            WindowList::Text | WindowList::Details => return None,
            WindowList::Strip | WindowList::Grid => self.px(6),
            WindowList::Icons => self.px(4),
        };
        self.titles.then(|| RECT {
            left: cell.left + self.px(6),
            top: cell.bottom - below - self.line,
            right: cell.right - self.px(6),
            bottom: cell.bottom - below,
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
                    assert!(l.launch.unwrap().right <= l.prev.left && l.pager);
                    assert!(l.next.bottom < b.bottom - b.top);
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

    #[test]
    fn titles_buttons_and_images_never_overlap() {
        let apart = |a: RECT, b: RECT| {
            a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top
        };
        let within = |a: RECT, b: RECT| {
            a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
        };
        let mut cfg = Config::default();
        cfg.effects.lightweight = false;
        for kind in [WindowList::Strip, WindowList::Grid, WindowList::Icons] {
            cfg.running.list = kind;
            for (icon, thumb) in [(16, 96), (32, 160), (64, 320)] {
                cfg.running.icon_size = icon;
                cfg.running.thumbnail_size = thumb;
                for titles in [true, false] {
                    cfg.running.titles = titles;
                    for close in [true, false] {
                        cfg.running.close_button = close;
                        for dpi in [96, 120, 144, 192] {
                            let work = rect(0, 0, 3840, 2160);
                            let l =
                                Layout::new(&cfg, 4, false, POINT::default(), work, dpi).unwrap();
                            let cell = l.cell(1);
                            let image = l.preview(cell).unwrap_or_else(|| l.tile_icon(cell));
                            assert!(within(image, cell) && image.top < image.bottom);
                            let mut parts = vec![image, l.button(cell, false)];
                            parts.extend(close.then(|| l.button(cell, true)));
                            parts.extend(l.title(cell));
                            assert_eq!(l.title(cell).is_some(), titles);
                            for (i, a) in parts.iter().enumerate() {
                                assert!(within(*a, cell), "{kind:?} {a:?} {cell:?}");
                                for b in &parts[i + 1..] {
                                    assert!(apart(*a, *b), "{kind:?} {dpi} {a:?} {b:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn footer_appears_only_for_launch_or_more_pages() {
        let mut cfg = Config::default();
        cfg.running.limit = 3;
        let open = |count, launch| {
            Layout::new(
                &cfg,
                count,
                launch,
                POINT::default(),
                rect(0, 0, 800, 600),
                96,
            )
            .unwrap()
        };
        let plain = open(3, false);
        assert!(plain.rule.is_none() && !plain.pager);
        let height = |l: &Layout| l.bounds.bottom - l.bounds.top;
        assert_eq!(height(&plain) - plain.cell(2).bottom, plain.cell(0).top);
        let paged = open(4, false);
        assert!(paged.rule.is_some() && paged.pager && paged.launch.is_none());
        let launch = open(3, true);
        assert!(launch.rule.is_some() && !launch.pager);

        // An empty list keeps one row for the message and still launches.
        let empty = open(0, true);
        let button = empty.launch.unwrap();
        assert_eq!((empty.capacity, empty.page(0, 0)), (1, 0..0));
        assert!(empty.cell(0).bottom < button.top);
        assert_eq!(
            empty.hit(&[], 0, (button.left + 1, button.top + 1)),
            Some(Hit::Choose(Choice::Launch))
        );
        assert!(empty.hit(&[], 0, (20, 20)).is_none());
    }
}
