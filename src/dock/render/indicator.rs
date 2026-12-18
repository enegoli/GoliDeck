//! Running state is a foreground decoration, not part of the mirrored icon or glass lens.

use crate::config::{
    Edge, IndicatorColor, IndicatorShape, IndicatorSide, RunningConfig, try_parse_color,
};
use crate::dock::Dock;
use crate::dock::gfx::{Bitmap, Canvas, Ramp, RectF, color, rectf};
use crate::dock::running::Summary;

pub(crate) struct Indicators<'a> {
    cfg: &'a RunningConfig,
    edge: Edge,
    dpi: f32,
    light: bool,
    lightweight: bool,
}

impl Dock {
    pub(crate) fn indicators(&self) -> Indicators<'_> {
        Indicators {
            cfg: &self.cfg.running,
            edge: self.geom.edge,
            dpi: self.geom.scale,
            light: self.uses_theme_colors() && !self.dark,
            lightweight: self.cfg.effects.lightweight,
        }
    }
}

pub(crate) struct DockMark<'a> {
    pub lay: &'a crate::dock::FrameLayout,
    pub slot: usize,
    pub item: usize,
    pub icon: RectF,
    pub px: f32,
    pub opacity: f32,
    pub fade: Option<Ramp>,
    pub label: bool,
}

pub(crate) struct StackMark<'a> {
    pub owner: usize,
    pub child: usize,
    pub icon: RectF,
    pub bounds: RectF,
    pub image: Option<&'a Bitmap>,
    pub opacity: f32,
}

pub(crate) struct Target<'a> {
    pub icon: RectF,
    /// Space available before a neighbor, screen edge or label.
    pub bounds: RectF,
    pub image: Option<&'a Bitmap>,
    pub opacity: f32,
    pub fade: Option<Ramp>,
}

fn side(setting: IndicatorSide, edge: Edge) -> Edge {
    match setting {
        IndicatorSide::Auto | IndicatorSide::Edge => edge,
        IndicatorSide::Center => match edge {
            Edge::Top => Edge::Bottom,
            Edge::Bottom => Edge::Top,
            Edge::Left => Edge::Right,
            Edge::Right => Edge::Left,
        },
        IndicatorSide::Top => Edge::Top,
        IndicatorSide::Bottom => Edge::Bottom,
        IndicatorSide::Left => Edge::Left,
        IndicatorSide::Right => Edge::Right,
    }
}

// Shrink the gap before falling back inside the same side. Never move a marker
// into an adjacent slot, even during click zoom or with negative skin margins.
fn place(target: &Target, edge: Edge, inside: bool, gap: f32, w: f32, h: f32) -> RectF {
    let (r, b) = (target.icon, target.bounds);
    let offset = |room: f32, depth: f32, size: f32| {
        if inside || room < depth {
            -depth - gap.min((size - depth).max(0.0) * 0.5)
        } else {
            gap.min(room - depth)
        }
    };
    let mut x = (r.left + r.right - w) * 0.5;
    let mut y = (r.top + r.bottom - h) * 0.5;
    match edge {
        Edge::Top => y = r.top - h - offset(r.top - b.top, h, r.height()),
        Edge::Bottom => y = r.bottom + offset(b.bottom - r.bottom, h, r.height()),
        Edge::Left => x = r.left - w - offset(r.left - b.left, w, r.width()),
        Edge::Right => x = r.right + offset(b.right - r.right, w, r.width()),
    }
    let max_x = (b.right - w).max(b.left);
    let max_y = (b.bottom - h).max(b.top);
    x = x.round().clamp(b.left, max_x);
    y = y.round().clamp(b.top, max_y);
    rectf(x, y, x + w, y + h)
}

/// Fixed work even for large zoom bitmaps. Sum premultiplied channels before
/// removing alpha, so a transparent border cannot darken the accent.
fn icon_color(bmp: &Bitmap) -> Option<[u8; 3]> {
    let mut sum = [0u32; 4];
    for y in (1..10).step_by(2) {
        for x in (1..10).step_by(2) {
            let i = (y * bmp.height / 10) * bmp.width + x * bmp.width / 10;
            let pixel = bmp.pixels().get(i as usize)?;
            for (channel, value) in sum.iter_mut().zip(pixel.to_be_bytes()) {
                *channel += value as u32;
            }
        }
    }
    let [a, r, g, b] = sum;
    (a != 0).then(|| [r, g, b].map(|v| ((v * 255 + a / 2) / a) as u8))
}

fn contrast([r, g, b]: [u8; 3]) -> [u8; 3] {
    if 3 * r as u32 + 6 * g as u32 + b as u32 > 1450 {
        [12, 20, 34]
    } else {
        [255; 3]
    }
}

fn badge_size(count: usize, height: f32, limit: f32) -> (f32, f32) {
    let h = height.round().min((limit * 0.46).floor()).max(1.0);
    let width = match count {
        0..=9 => 1.0,
        10..=99 => 1.4,
        _ => 1.9,
    };
    ((h * width).round(), h)
}

// Small 3x5 numerals keep counters upright on all four edges without creating
// a DirectWrite layout per icon, count or animation frame.
fn badge(cv: &mut Canvas, r: RectF, count: usize, rgb: [u8; 3]) {
    const GLYPHS: [u16; 11] = [
        0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
        0o02720,
    ];
    let ink = contrast(rgb);
    cv.fill_round_rect(&r, r.height() * 0.5, rgb, 1.0);
    cv.stroke_round_rect(&r, r.height() * 0.5, ink, 0.45);
    let glyphs: &[usize] = match count {
        0..=9 => &[count],
        10..=99 => &[count / 10, count % 10],
        _ => &[9, 9, 10],
    };
    let cols = (glyphs.len() * 4 - 1) as f32;
    let unit = (r.height() / 7.0).min(r.width() / (cols + 2.0)).floor();
    if unit < 1.0 {
        return;
    }
    let x = (r.left + (r.width() - cols * unit) * 0.5).round();
    let y = (r.top + (r.height() - 5.0 * unit) * 0.5).round();
    for (i, &digit) in glyphs.iter().enumerate() {
        for bit in 0..15 {
            if GLYPHS[digit] & (1 << (14 - bit)) != 0 {
                let l = x + (i * 4 + bit % 3) as f32 * unit;
                let t = y + (bit / 3) as f32 * unit;
                cv.fill_round_rect(&rectf(l, t, l + unit, t + unit), 0.0, ink, 1.0);
            }
        }
    }
}

impl Indicators<'_> {
    pub(crate) fn draw(&self, cv: &mut Canvas, summary: Summary, target: Target) {
        let cfg = self.cfg;
        if !cfg.indicator || summary.count == 0 || cfg.opacity == 0 || target.opacity <= 0.0 {
            return;
        }
        let r = target.icon;
        let limit = r
            .width()
            .min(r.height())
            .min(target.bounds.width())
            .min(target.bounds.height())
            .floor();
        if limit < 4.0 {
            return;
        }
        let active = cfg.active && summary.active;
        let mut alpha = target.opacity * cfg.opacity as f32 / 100.0;
        if cfg.minimized && summary.minimized {
            alpha *= 0.5;
        }
        let theme = match (self.light, active) {
            (true, true) => [0, 92, 220],
            (false, true) => [94, 200, 255],
            (true, false) => [28, 38, 54],
            (false, false) => [245, 249, 255],
        };
        let rgb = match cfg.color_mode {
            IndicatorColor::Theme => theme,
            IndicatorColor::Fixed => try_parse_color(&cfg.color).unwrap_or(theme),
            IndicatorColor::Icon => target.image.and_then(icon_color).unwrap_or(theme),
        };
        let edge = side(cfg.side, self.edge);
        let size = (cfg.size as f32 * self.dpi * if active { 1.35 } else { 1.0 })
            .round()
            .clamp(2.0, limit * 0.5);
        let gap = cfg.gap as f32 * self.dpi;
        let shape = if self.lightweight && cfg.shape == IndicatorShape::Glow {
            IndicatorShape::Dot
        } else {
            cfg.shape
        };
        let n = summary.count.min(3) as f32;
        let (long, short) = match shape {
            IndicatorShape::Dot => (size, size),
            IndicatorShape::Line => (limit * 0.72, size * 0.5),
            IndicatorShape::Pill => ((size * 2.8).min(limit * 0.8), size),
            IndicatorShape::Dots => {
                let span = n + (n - 1.0) * 0.5;
                let dot = size.min(limit / span);
                (dot * span, dot)
            }
            IndicatorShape::Triangle => (size * 1.6, size),
            IndicatorShape::Ring => (size * 1.5, size * 1.5),
            IndicatorShape::Highlight => (limit * 0.92, size * 1.5),
            IndicatorShape::Glow => (size * 2.0, size * 2.0),
            IndicatorShape::Badge => {
                badge_size(summary.count, (size * 2.5).max(10.0 * self.dpi), limit)
            }
        };
        let (w, h) = if edge.is_horizontal() || shape == IndicatorShape::Badge {
            (long.round(), short.round())
        } else {
            (short.round(), long.round())
        };
        let dst = place(&target, edge, cfg.inside, gap, w, h);
        // Composite only the small mark, once, through the icon's exact scroll
        // ramp. This also applies opacity uniformly across rims and lettering.
        let marker = mark(shape, edge, w, h, rgb, summary.count);
        cv.draw_bitmap_ramp(&marker, &dst, alpha, None, target.fade);

        if cfg.count && summary.count > 1 && shape != IndicatorShape::Badge {
            let (w, h) = badge_size(summary.count, 14.0 * self.dpi, limit);
            let mut dst = place(&target, Edge::Top, true, 0.0, w, h);
            if edge == Edge::Top {
                dst = place(&target, Edge::Bottom, true, 0.0, w, h);
            }
            let left = if edge == Edge::Right {
                r.left
            } else {
                r.right - w
            };
            dst.left = left
                .round()
                .max(target.bounds.left)
                .min(target.bounds.right - w);
            dst.right = dst.left + w;
            let counter = mark(IndicatorShape::Badge, edge, w, h, rgb, summary.count);
            cv.draw_bitmap_ramp(&counter, &dst, alpha, None, target.fade);
        }
    }
}

fn mark(shape: IndicatorShape, edge: Edge, w: f32, h: f32, rgb: [u8; 3], count: usize) -> Bitmap {
    let rect = rectf(0.0, 0.0, w, h);
    let radius = w.min(h) * 0.5;
    let mut bitmap = Bitmap::from_fn(w as u32, h as u32, |_, _| 0);
    let mut cv = bitmap.canvas();
    let rim = contrast(rgb);
    match shape {
        IndicatorShape::Dot | IndicatorShape::Line | IndicatorShape::Pill => {
            let corner = if shape == IndicatorShape::Line {
                0.0
            } else {
                radius
            };
            cv.fill_round_rect(&rect, corner, rgb, 1.0);
            if radius >= 1.5 {
                cv.stroke_round_rect(&rect, corner, rim, 0.35);
            }
        }
        IndicatorShape::Dots => {
            let n = count.min(3);
            for i in 0..n {
                let start = (w.max(h) - 2.0 * radius) * i as f32 / (n - 1).max(1) as f32;
                let dot = if edge.is_horizontal() {
                    rectf(start, 0.0, start + h, h)
                } else {
                    rectf(0.0, start, w, start + w)
                };
                cv.fill_round_rect(&dot, radius, rgb, 1.0);
                cv.stroke_round_rect(&dot, radius, rim, 0.3);
            }
        }
        IndicatorShape::Triangle => {
            return Bitmap::from_fn(w as u32, h as u32, |x, y| {
                let (along, depth) = match edge {
                    Edge::Bottom => (x / w, y / h),
                    Edge::Top => (x / w, 1.0 - y / h),
                    Edge::Right => (y / h, x / w),
                    Edge::Left => (y / h, 1.0 - x / w),
                };
                color(rgb, 0.5 + (depth - (2.0 * along - 1.0).abs()) * radius)
            });
        }
        IndicatorShape::Ring => {
            let stroke = (radius * 0.45).max(1.0);
            for i in 0..stroke.round() as u32 {
                let d = i as f32;
                cv.stroke_round_rect(&rectf(d, d, w - d, h - d), radius - d, rgb, 1.0);
            }
        }
        IndicatorShape::Highlight => {
            cv.fill_round_rect(&rect, radius * 0.55, rgb, 0.38);
            cv.stroke_round_rect(&rect, radius * 0.55, rgb, 1.0);
        }
        IndicatorShape::Glow => {
            return Bitmap::from_fn(w as u32, h as u32, |x, y| {
                let d = (x - radius).hypot(y - radius) / radius;
                color(rgb, (1.0 - d).max(0.0).powi(2) * 2.0)
            });
        }
        IndicatorShape::Badge => badge(&mut cv, rect, count, rgb),
    }
    bitmap
}

/// A transient group has no item, icon cache entry or associated file. Build one
/// bounded image for both the normal and mirrored passes of the frame.
pub(super) fn minimized_icon(px: f32, count: usize) -> Bitmap {
    let s = px.round().clamp(24.0, 128.0);
    let mut bmp = Bitmap::from_fn(s as u32, s as u32, |_, _| 0);
    let mut cv = bmp.canvas();
    for (x, y, body) in [(0.05, 0.1, [68, 124, 192]), (0.21, 0.27, [31, 72, 138])] {
        let r = rectf(x * s, y * s, (x + 0.71) * s, (y + 0.57) * s);
        cv.fill_round_rect(&r, s * 0.08, body, 1.0);
        cv.stroke_round_rect(&r, s * 0.08, [220, 240, 255], 0.9);
        let pane = rectf(
            r.left + s * 0.05,
            r.top + s * 0.14,
            r.right - s * 0.05,
            r.bottom - s * 0.05,
        );
        cv.fill_round_rect(&pane, s * 0.03, [222, 239, 255], 1.0);
    }
    if count > 0 {
        let (w, h) = badge_size(count, s * 0.38, s);
        badge(&mut cv, rectf(s - w, s - h, s, s), count, [16, 32, 62]);
    }
    bmp
}

impl Dock {
    fn indicator_bounds(
        &self,
        lay: &crate::dock::FrameLayout,
        si: usize,
        icon: RectF,
        label: bool,
    ) -> RectF {
        let g = self.geom;
        let slot = lay.slots[si];
        let (l, t, r, b) = self.canon_rect(slot.start, slot.end(), 0.0, g.thick);
        let mut bounds = rectf(l.min(r), t.min(b), l.max(r), t.max(b));
        let hover = self.cfg.style.label_mode == crate::config::LabelMode::Hover
            && self.hovering
            && self.mouse_along >= slot.start
            && self.mouse_along < slot.end();
        if label || hover {
            match g.edge {
                Edge::Bottom => bounds.top = bounds.top.max(icon.top),
                Edge::Top => bounds.bottom = bounds.bottom.min(icon.bottom),
                Edge::Left => bounds.right = bounds.right.min(icon.right),
                Edge::Right => bounds.left = bounds.left.max(icon.left),
            }
        }
        bounds
    }

    pub(crate) fn draw_dock_indicator(&self, cv: &mut Canvas, mark: DockMark<'_>) {
        if !self.cfg.running.indicator {
            return;
        }
        let image = self
            .icons
            .get(mark.item)
            .and_then(|res| res.as_ref())
            .and_then(|res| {
                let near = (mark.px - self.geom.size).abs() < 0.5;
                if near || mark.px < self.geom.size {
                    res.small.clone().or(res.large.clone())
                } else {
                    res.large.clone().or(res.small.clone())
                }
            });
        self.indicators().draw(
            cv,
            self.running.summary(mark.item),
            Target {
                icon: mark.icon,
                bounds: self.indicator_bounds(mark.lay, mark.slot, mark.icon, mark.label),
                image: image.as_deref(),
                opacity: mark.opacity,
                fade: mark.fade,
            },
        );
    }

    pub(crate) fn draw_stack_indicator(&self, cv: &mut Canvas, mark: StackMark<'_>) {
        if !self.cfg.running.indicator {
            return;
        }
        // A popup is not attached to a screen edge. Explicit sides still apply.
        let mut marks = self.indicators();
        if matches!(
            self.cfg.running.side,
            crate::config::IndicatorSide::Auto
                | crate::config::IndicatorSide::Edge
                | crate::config::IndicatorSide::Center
        ) {
            marks.edge = Edge::Bottom;
        }
        marks.draw(
            cv,
            self.running.child_summary(mark.owner, mark.child),
            Target {
                icon: mark.icon,
                bounds: mark.bounds,
                image: mark.image,
                opacity: mark.opacity,
                fade: None,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RunningConfig;

    fn marks(cfg: &RunningConfig, edge: Edge) -> Indicators<'_> {
        Indicators {
            cfg,
            edge,
            dpi: 1.0,
            light: false,
            lightweight: false,
        }
    }

    fn blank() -> Bitmap {
        Bitmap::from_fn(96, 96, |_, _| 0)
    }

    fn painted(px: &[u32]) -> usize {
        px.iter().filter(|&&p| p >> 24 != 0).count()
    }

    fn target(icon: RectF) -> Target<'static> {
        Target {
            icon,
            bounds: rectf(8.0, 8.0, 88.0, 88.0),
            image: None,
            opacity: 1.0,
            fade: None,
        }
    }

    #[test]
    fn disabled_or_idle_icons_draw_nothing() {
        let mut cfg = RunningConfig::default();
        let summary = Summary {
            count: 2,
            active: true,
            minimized: false,
        };
        let icon = rectf(24.0, 24.0, 72.0, 72.0);
        for enabled in [false, true] {
            cfg.indicator = enabled;
            let idle = if enabled { Summary::default() } else { summary };
            let mut bmp = blank();
            marks(&cfg, Edge::Bottom).draw(&mut bmp.canvas(), idle, target(icon));
            assert_eq!(painted(bmp.pixels()), 0);
        }
    }

    #[test]
    fn every_shape_stays_inside_the_slot_on_each_edge() {
        let icon = rectf(28.0, 28.0, 68.0, 68.0);
        for edge in Edge::ALL {
            for shape in crate::config::IndicatorShape::ALL {
                let cfg = RunningConfig {
                    indicator: true,
                    shape,
                    count: true,
                    size: 8,
                    ..RunningConfig::default()
                };
                let mut bmp = blank();
                marks(&cfg, edge).draw(
                    &mut bmp.canvas(),
                    Summary {
                        count: 4,
                        active: false,
                        minimized: false,
                    },
                    target(icon),
                );
                let px = bmp.pixels();
                assert!(painted(px) > 0, "{edge:?} {shape:?}");
                for y in 0..96 {
                    for x in 0..96 {
                        if px[(y * 96 + x) as usize] >> 24 == 0 {
                            continue;
                        }
                        assert!(
                            (8..88).contains(&x) && (8..88).contains(&y),
                            "{edge:?} {shape:?} at {x},{y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn clip_keeps_marks_out_of_the_neighbor() {
        let cfg = RunningConfig {
            indicator: true,
            inside: false,
            side: crate::config::IndicatorSide::Bottom,
            ..RunningConfig::default()
        };
        let mut bmp = blank();
        {
            let mut cv = bmp.canvas();
            cv.set_clip(Some(&rectf(0.0, 0.0, 96.0, 40.0)));
            marks(&cfg, Edge::Bottom).draw(
                &mut cv,
                Summary {
                    count: 1,
                    active: false,
                    minimized: false,
                },
                target(rectf(30.0, 8.0, 62.0, 36.0)),
            );
        }
        let px = bmp.pixels();
        assert!(px[..40 * 96].iter().any(|&p| p >> 24 != 0));
        assert!(px[40 * 96..].iter().all(|&p| p >> 24 == 0));
    }

    #[test]
    fn missing_room_moves_the_mark_inside_the_same_side() {
        let icon = rectf(10.0, 70.0, 40.0, 94.0);
        let bounds = rectf(0.0, 0.0, 96.0, 96.0);
        let target = Target {
            icon,
            bounds,
            image: None,
            opacity: 1.0,
            fade: None,
        };
        let dst = place(&target, Edge::Bottom, false, 4.0, 10.0, 10.0);
        assert!(dst.bottom <= icon.bottom + 0.01);
        assert!(dst.top >= icon.top - 0.01);
        let outside = place(
            &Target {
                icon: rectf(20.0, 20.0, 60.0, 60.0),
                bounds,
                image: None,
                opacity: 1.0,
                fade: None,
            },
            Edge::Bottom,
            false,
            3.0,
            8.0,
            8.0,
        );
        assert!(outside.top >= 60.0);
    }

    #[test]
    fn auto_side_follows_the_dock_edge_and_center_faces_inward() {
        assert_eq!(
            side(crate::config::IndicatorSide::Auto, Edge::Left),
            Edge::Left
        );
        assert_eq!(
            side(crate::config::IndicatorSide::Center, Edge::Bottom),
            Edge::Top
        );
        assert_eq!(
            side(crate::config::IndicatorSide::Right, Edge::Top),
            Edge::Right
        );
    }

    #[test]
    fn icon_color_ignores_transparent_padding() {
        let bmp = Bitmap::from_fn(20, 20, |x, y| {
            if (4.0..16.0).contains(&x) && (4.0..16.0).contains(&y) {
                color([200, 40, 10], 1.0)
            } else {
                0
            }
        });
        let rgb = icon_color(&bmp).unwrap();
        assert!(rgb[0] > 150 && rgb[1] < 80 && rgb[2] < 40, "{rgb:?}");
        let clear = Bitmap::from_fn(8, 8, |_, _| 0);
        assert_eq!(icon_color(&clear), None);
    }

    #[test]
    fn minimized_group_icon_keeps_a_count_and_stays_bounded() {
        let bmp = minimized_icon(48.0, 12);
        assert_eq!((bmp.width, bmp.height), (48, 48));
        assert!(bmp.pixels().iter().any(|&p| p >> 24 > 200));
        let empty = minimized_icon(8.0, 0);
        assert_eq!(empty.width, 24);
        assert!(empty.pixels().iter().any(|&p| p >> 24 != 0));
    }

    #[test]
    fn lightweight_glow_matches_a_dot() {
        let cfg = RunningConfig {
            indicator: true,
            shape: crate::config::IndicatorShape::Glow,
            ..RunningConfig::default()
        };
        let summary = Summary {
            count: 1,
            active: false,
            minimized: false,
        };
        let icon = rectf(24.0, 24.0, 72.0, 72.0);
        let draw = |lightweight: bool, shape| {
            let mut style = cfg.clone();
            style.shape = shape;
            let mut look = marks(&style, Edge::Bottom);
            look.lightweight = lightweight;
            let mut bmp = blank();
            look.draw(&mut bmp.canvas(), summary, target(icon));
            bmp.pixels().to_vec()
        };
        assert_eq!(
            draw(true, crate::config::IndicatorShape::Glow),
            draw(true, crate::config::IndicatorShape::Dot)
        );
        assert_ne!(
            draw(false, crate::config::IndicatorShape::Glow),
            draw(false, crate::config::IndicatorShape::Dot)
        );
    }
}
