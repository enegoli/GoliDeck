//! Liquid Glass window background, translucent card surfaces, prism outlines, and mesh builders.

use std::sync::Arc;

use eframe::egui;
use egui::epaint::{ColorMode, Mesh, PathShape, PathStroke, Shadow, Shape};
use egui::{Color32, Margin, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{Look, bilerp4, ink, look, mix3, mix4, rgba, rgba4, white};

/// Corner radius Windows 11 gives the bottom corners of the client area (the top corners
/// meet the native title bar squarely and stay sharp).
const WINDOW_RADIUS: f32 = 8.0;

/// The window background: either a clear Apple Liquid Glass pane over the blurred desktop
/// (translucent mode), or a layered multi-tone liquid glass backdrop with soft color spots.
pub fn paint_background(ctx: &egui::Context, look: Look) {
    let rect = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    if look.translucent {
        let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
        let bottom_r = if maximized { 0.0 } else { WINDOW_RADIUS };
        painter.add(liquid_window(rect, look.dark, bottom_r));
        return;
    }
    let (tl, tr, bl, br, center) = if look.dark {
        (
            [18, 28, 48, 255],
            [14, 26, 38, 255],
            [20, 18, 38, 255],
            [30, 20, 44, 255],
            [16, 20, 32, 255],
        )
    } else {
        (
            [222, 236, 254, 255],
            [228, 246, 250, 255],
            [234, 228, 252, 255],
            [248, 232, 246, 255],
            [238, 244, 254, 255],
        )
    };
    painter.add(Shape::mesh(liquid_mesh_tb(
        rect, 0.0, 0.0, tl, tr, bl, br, center,
    )));
    let size = rect.width().max(rect.height());
    let spots: [(f32, f32, f32, [u8; 3], u8); 3] = if look.dark {
        [
            (0.08, 0.04, 0.58, [56, 134, 255], 76),
            (0.95, 0.24, 0.50, [154, 96, 255], 60),
            (0.50, 1.04, 0.62, [24, 186, 212], 50),
        ]
    } else {
        [
            (0.06, 0.02, 0.58, [96, 168, 255], 82),
            (0.96, 0.28, 0.52, [196, 136, 255], 64),
            (0.50, 1.05, 0.62, [74, 212, 228], 56),
        ]
    };
    for (fx, fy, fr, c, alpha) in spots {
        let center = pos2(
            rect.left() + fx * rect.width(),
            rect.top() + fy * rect.height(),
        );
        painter.add(spot(center, fr * size, c, alpha));
    }
    let gloss = if look.dark {
        rgba([215, 236, 255], 16)
    } else {
        rgba([255, 255, 255], 64)
    };
    painter.add(Shape::mesh(vgradient_tb(
        rect,
        0.0,
        0.0,
        gloss,
        Color32::TRANSPARENT,
        0.34,
    )));
}

/// The whole window as a clear pane of Apple Liquid Glass over the blurred desktop.
fn liquid_window(rect: Rect, dark: bool, bottom_r: f32) -> Shape {
    let (tl, tr, bl, br, center) = if dark {
        (
            [28, 52, 98, 66],
            [18, 48, 72, 52],
            [30, 26, 66, 60],
            [54, 30, 82, 66],
            [14, 18, 30, 34],
        )
    } else {
        (
            [206, 232, 255, 78],
            [216, 246, 252, 62],
            [226, 218, 255, 72],
            [250, 222, 244, 78],
            [244, 248, 255, 40],
        )
    };
    let mut shapes = vec![Shape::mesh(liquid_mesh_tb(
        rect, 0.0, bottom_r, tl, tr, bl, br, center,
    ))];
    let size = rect.width().max(rect.height());
    let spots: [(f32, f32, f32, [u8; 3], u8); 2] = if dark {
        [
            (0.10, 0.06, 0.52, [74, 158, 255], 26),
            (0.92, 0.88, 0.50, [176, 114, 255], 22),
        ]
    } else {
        [
            (0.08, 0.05, 0.52, [110, 188, 255], 30),
            (0.92, 0.88, 0.50, [208, 148, 255], 24),
        ]
    };
    for (fx, fy, fr, c, alpha) in spots {
        let p = pos2(
            rect.left() + fx * rect.width(),
            rect.top() + fy * rect.height(),
        );
        shapes.push(Shape::mesh(spot(p, fr * size, c, alpha)));
    }
    let gloss = if dark {
        rgba([216, 238, 255], 18)
    } else {
        rgba([244, 251, 255], 50)
    };
    shapes.push(Shape::mesh(vgradient_tb(
        rect,
        0.0,
        bottom_r,
        gloss,
        Color32::TRANSPARENT,
        0.34,
    )));
    let bounce_h = (rect.height() * 0.10).min(64.0);
    let bounce = Rect::from_min_max(pos2(rect.left(), rect.bottom() - bounce_h), rect.max);
    let caustic = if dark {
        rgba([184, 224, 255], 18)
    } else {
        rgba([230, 242, 255], 38)
    };
    shapes.push(Shape::mesh(vgradient_tb(
        bounce,
        0.0,
        bottom_r,
        Color32::TRANSPARENT,
        caustic,
        1.0,
    )));
    let band = 18;
    let band_a = if dark { 22.0 } else { 54.0 };
    for i in (0..band).step_by(2) {
        let f = 1.0 - i as f32 / band as f32;
        let a = band_a * f * f * f;
        let d = i as f32 + 1.0;
        let inner = Rect::from_min_max(
            pos2(rect.left() + d, rect.top()),
            pos2(rect.right() - d, rect.bottom() - d),
        );
        if inner.width() > 2.0 && inner.height() > 2.0 {
            shapes.push(prism_open_u_outline(
                inner,
                (bottom_r - i as f32).max(0.0),
                2.0,
                a,
                a * 0.45,
                dark,
            ));
        }
    }
    let (lit, glint) = if dark { (128.0, 62.0) } else { (235.0, 142.0) };
    let rim_rect = Rect::from_min_max(
        pos2(rect.left() + 0.5, rect.top()),
        pos2(rect.right() - 0.5, rect.bottom() - 0.5),
    );
    shapes.push(prism_open_u_outline(
        rim_rect, bottom_r, 1.5, lit, glint, dark,
    ));
    Shape::Vec(shapes)
}

/// Open U-shaped path tracing the left edge from top-left (square), around the bottom
/// corners (rounded by `r_bottom`), and back up the right edge to top-right (square).
fn open_u_points(rect: Rect, r_bottom: f32) -> Vec<Pos2> {
    const SEG: usize = 8;
    let max_r = (rect.width() * 0.5).min(rect.height()).max(0.0);
    let rb = r_bottom.clamp(0.0, max_r);
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut pts = Vec::with_capacity(SEG * 2 + 4);
    let pi = std::f32::consts::PI;
    pts.push(pos2(l, t));
    if rb > 0.01 {
        for i in 0..=SEG {
            let a = pi - 0.5 * pi * (i as f32 / SEG as f32);
            pts.push(pos2(l + rb + rb * a.cos(), b - rb + rb * a.sin()));
        }
        for i in 0..=SEG {
            let a = 0.5 * pi * (1.0 - i as f32 / SEG as f32);
            pts.push(pos2(r - rb + rb * a.cos(), b - rb + rb * a.sin()));
        }
    } else {
        pts.push(pos2(l, b));
        pts.push(pos2(r, b));
    }
    pts.push(pos2(r, t));
    pts
}

/// Prism-tinted specular outline along the left, bottom, and right edges of the window
/// (open at the top so the client area flows cleanly into the native title bar).
fn prism_open_u_outline(
    rect: Rect,
    r_bottom: f32,
    width: f32,
    lit: f32,
    glint: f32,
    dark: bool,
) -> Shape {
    let points = open_u_points(rect, r_bottom);
    let color = ColorMode::UV(Arc::new(move |b: Rect, p: Pos2| {
        let u = ((p.x - b.left()) / b.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((p.y - b.top()) / b.height().max(1.0)).clamp(0.0, 1.0);
        let t = (u * 0.42 + v * 0.58).clamp(0.0, 1.0);
        let entry = (1.0 - t).powi(2);
        let exit = t.powi(5);
        let a = lit * entry + glint * exit;
        let cool = if dark {
            [176, 230, 255]
        } else {
            [204, 240, 255]
        };
        let mid = [250, 253, 255];
        let warm = if dark {
            [222, 194, 255]
        } else {
            [236, 214, 255]
        };
        let base_rgb = if t < 0.5 {
            mix3(cool, mid, t * 2.0)
        } else {
            mix3(mid, warm, (t - 0.5) * 2.0)
        };
        let rgb = mix3(base_rgb, [255, 255, 255], (entry * 0.60).clamp(0.0, 1.0));
        rgba(rgb, a.round().clamp(0.0, 255.0) as u8)
    }));
    Shape::Path(PathShape {
        points,
        closed: false,
        fill: Color32::TRANSPARENT,
        stroke: PathStroke {
            width,
            color,
            kind: StrokeKind::Middle,
        },
    })
}

/// Closed path of a rectangle with separate top and bottom corner radii.
fn rounded_rect_points(rect: Rect, r_top: f32, r_bottom: f32) -> Vec<Pos2> {
    const SEG: usize = 8;
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let rt = r_top.clamp(0.0, max_r);
    let rb = r_bottom.clamp(0.0, max_r);
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut pts = Vec::with_capacity(SEG * 4 + 4);
    let push_arc = |pts: &mut Vec<Pos2>, cx: f32, cy: f32, rad: f32, a0: f32, a1: f32| {
        for i in 0..=SEG {
            let a = a0 + (a1 - a0) * (i as f32 / SEG as f32);
            pts.push(pos2(cx + rad * a.cos(), cy + rad * a.sin()));
        }
    };
    let pi = std::f32::consts::PI;
    if rt > 0.01 {
        push_arc(&mut pts, l + rt, t + rt, rt, pi, 1.5 * pi);
    } else {
        pts.push(pos2(l, t));
    }
    if rt > 0.01 {
        push_arc(&mut pts, r - rt, t + rt, rt, 1.5 * pi, 2.0 * pi);
    } else {
        pts.push(pos2(r, t));
    }
    if rb > 0.01 {
        push_arc(&mut pts, r - rb, b - rb, rb, 0.0, 0.5 * pi);
    } else {
        pts.push(pos2(r, b));
    }
    if rb > 0.01 {
        push_arc(&mut pts, l + rb, b - rb, rb, 0.5 * pi, pi);
    } else {
        pts.push(pos2(l, b));
    }
    pts
}

/// Outline of a rounded rectangle with subtle chromatic dispersion, lit from the top left
/// (`lit`) with an exit glint at the bottom right (`glint`).
fn prism_outline(rect: Rect, r: f32, width: f32, lit: f32, glint: f32, dark: bool) -> Shape {
    let points = rounded_rect_points(rect, r, r);
    let color = ColorMode::UV(Arc::new(move |b: Rect, p: Pos2| {
        let u = ((p.x - b.left()) / b.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((p.y - b.top()) / b.height().max(1.0)).clamp(0.0, 1.0);
        let t = (u * 0.38 + v * 0.62).clamp(0.0, 1.0);
        let entry = (1.0 - t).powi(2);
        let exit = t.powi(5);
        let a = lit * entry + glint * exit;
        let cool = if dark {
            [180, 232, 255]
        } else {
            [208, 242, 255]
        };
        let mid = [250, 253, 255];
        let warm = if dark {
            [224, 196, 255]
        } else {
            [236, 214, 255]
        };
        let base_rgb = if t < 0.5 {
            mix3(cool, mid, t * 2.0)
        } else {
            mix3(mid, warm, (t - 0.5) * 2.0)
        };
        let rgb = mix3(base_rgb, [255, 255, 255], (entry * 0.65).clamp(0.0, 1.0));
        rgba(rgb, a.round().clamp(0.0, 255.0) as u8)
    }));
    Shape::Path(PathShape {
        points,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke: PathStroke {
            width,
            color,
            kind: StrokeKind::Inside,
        },
    })
}

/// A round spot of color fading out to its edge.
fn spot(center: Pos2, radius: f32, c: [u8; 3], a: u8) -> Mesh {
    const N: u32 = 48;
    const RINGS: [(f32, f32); 4] = [(0.2, 0.85), (0.45, 0.55), (0.72, 0.22), (1.0, 0.0)];
    let mut m = Mesh::default();
    m.colored_vertex(center, rgba(c, a));
    for (rf, af) in RINGS {
        let col = rgba(c, (a as f32 * af) as u8);
        for i in 0..N {
            let t = i as f32 / N as f32 * std::f32::consts::TAU;
            m.colored_vertex(center + vec2(t.cos(), t.sin()) * radius * rf, col);
        }
    }
    for i in 0..N {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % N);
    }
    for ring in 0..RINGS.len() as u32 - 1 {
        let a0 = 1 + ring * N;
        let a1 = a0 + N;
        for i in 0..N {
            let j = (i + 1) % N;
            m.add_triangle(a0 + i, a0 + j, a1 + i);
            m.add_triangle(a0 + j, a1 + j, a1 + i);
        }
    }
    m
}

/// Horizontal inset of a rectangle with separate top and bottom corner radii at height `y`.
fn inset_at_tb(rect: Rect, r_top: f32, r_bottom: f32, y: f32) -> f32 {
    let from_top = y - rect.top();
    let from_bottom = rect.bottom() - y;
    let (r, d) = if r_top > 0.0 && from_top < r_top {
        (r_top, r_top - from_top)
    } else if r_bottom > 0.0 && from_bottom < r_bottom {
        (r_bottom, r_bottom - from_bottom)
    } else {
        return 0.0;
    };
    r - (r * r - d * d).max(0.0).sqrt()
}

/// Sample row offsets dense around curved top/bottom corners up to `h`.
fn corner_ys(rect_h: f32, r_top: f32, r_bottom: f32, h: f32) -> Vec<f32> {
    let mut ys = Vec::with_capacity(28);
    if r_top > 0.01 {
        for i in 0..=8 {
            let d = (i as f32 / 8.0).powi(2) * r_top;
            if d < h {
                ys.push(d);
            }
        }
    } else {
        ys.push(0.0);
    }
    let mid_h = (rect_h - r_top - r_bottom).max(0.0);
    for i in 1..=6 {
        let d = r_top + mid_h * i as f32 / 6.0;
        if d < h {
            ys.push(d);
        }
    }
    if r_bottom > 0.01 {
        for i in 1..=8 {
            let d = rect_h - r_bottom + r_bottom * (1.0 - (1.0 - i as f32 / 8.0).powi(2));
            if d < h {
                ys.push(d);
            }
        }
    }
    ys.push(h);
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    ys
}

/// A multi-tone mesh filling a rounded rectangle (separate top/bottom corner radii) by
/// smoothly blending four corner colors and a clearer center tone.
#[allow(clippy::too_many_arguments)]
fn liquid_mesh_tb(
    rect: Rect,
    r_top: f32,
    r_bottom: f32,
    tl: [u8; 4],
    tr: [u8; 4],
    bl: [u8; 4],
    br: [u8; 4],
    center: [u8; 4],
) -> Mesh {
    const COLS: usize = 4;
    let max_r = (rect.height() * 0.5).min(rect.width() * 0.5).max(0.0);
    let rt = r_top.clamp(0.0, max_r);
    let rb = r_bottom.clamp(0.0, max_r);
    let rect_h = rect.height().max(0.0);
    let ys = corner_ys(rect_h, rt, rb, rect_h);
    let stride = (COLS + 1) as u32;
    let mut m = Mesh::default();
    for (k, d) in ys.iter().enumerate() {
        let y = rect.top() + d;
        let v = if rect_h > 0.0 {
            (d / rect_h).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let inset = inset_at_tb(rect, rt, rb, y);
        let x0 = rect.left() + inset;
        let x1 = (rect.right() - inset).max(x0);
        for c in 0..=COLS {
            let frac = c as f32 / COLS as f32;
            let x = x0 + (x1 - x0) * frac;
            let u = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            let edge = bilerp4(tl, tr, bl, br, u, v);
            let cw = ((1.0 - (2.0 * u - 1.0).powi(2)) * (1.0 - (2.0 * v - 1.0).powi(2)))
                .clamp(0.0, 1.0);
            let col = rgba4(mix4(edge, center, cw));
            m.colored_vertex(pos2(x, y), col);
        }
        if k > 0 {
            let cur = (k as u32) * stride;
            let prev = cur - stride;
            for c in 0..COLS as u32 {
                m.add_triangle(prev + c, prev + c + 1, cur + c);
                m.add_triangle(prev + c + 1, cur + c + 1, cur + c);
            }
        }
    }
    m
}

/// A vertical gradient filling a rounded rectangle (separate top/bottom corner radii) from
/// its top down to `frac` of its height (`top` there, `bottom` at that point).
fn vgradient_tb(
    rect: Rect,
    r_top: f32,
    r_bottom: f32,
    top: Color32,
    bottom: Color32,
    frac: f32,
) -> Mesh {
    let max_r = (rect.height() * 0.5).min(rect.width() * 0.5).max(0.0);
    let rt = r_top.clamp(0.0, max_r);
    let rb = r_bottom.clamp(0.0, max_r);
    let h = rect.height() * frac.clamp(0.0, 1.0);
    let ys = corner_ys(rect.height(), rt, rb, h);
    let mut m = Mesh::default();
    for (k, d) in ys.iter().enumerate() {
        let y = rect.top() + d;
        let inset = inset_at_tb(rect, rt, rb, y);
        let t = if h > 0.0 { d / h } else { 1.0 };
        let col = top.lerp_to_gamma(bottom, t);
        m.colored_vertex(pos2(rect.left() + inset, y), col);
        m.colored_vertex(pos2(rect.right() - inset, y), col);
        if k > 0 {
            let i = (2 * k) as u32;
            m.add_triangle(i - 2, i - 1, i);
            m.add_triangle(i - 1, i + 1, i);
        }
    }
    m
}

pub(super) fn vgradient(rect: Rect, r: f32, top: Color32, bottom: Color32, frac: f32) -> Mesh {
    vgradient_tb(rect, r, r, top, bottom, frac)
}

/// Outline of a rounded rectangle, bright at the top and fainter at the bottom (the
/// light catching the edge of the glass).
pub(super) fn rim(rect: Rect, r: f32, top: Color32, bottom: Color32) -> Shape {
    let points = rounded_rect_points(rect, r, r);
    let color = ColorMode::UV(Arc::new(move |b: Rect, p: Pos2| {
        let t = ((p.y - b.top()) / b.height().max(1.0)).clamp(0.0, 1.0);
        top.lerp_to_gamma(bottom, t)
    }));
    Shape::Path(PathShape {
        points,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke: PathStroke {
            width: 1.0,
            color,
            kind: StrokeKind::Inside,
        },
    })
}

/// A glass surface: soft shadow, multi-tone translucent fill, curved top sheen and a
/// prism specular rim. `raised` surfaces (the sidebar) float lightly over the glass.
pub fn glass_shape(rect: Rect, r: f32, look: Look, raised: bool) -> Shape {
    if look.translucent {
        return layer_shape(rect, r, look.dark, raised);
    }
    let shadow = if look.dark {
        Shadow {
            offset: [0, 10],
            blur: 30,
            spread: 0,
            color: Color32::from_black_alpha(105),
        }
    } else {
        Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: rgba([30, 50, 110], 26),
        }
    };
    let (tl, tr, bl, br, center) = match (look.dark, raised) {
        (true, false) => (
            [42, 54, 80, 42],
            [32, 48, 68, 34],
            [34, 34, 60, 38],
            [46, 36, 68, 42],
            [28, 34, 48, 28],
        ),
        (true, true) => (
            [48, 64, 94, 52],
            [36, 56, 78, 44],
            [38, 38, 68, 48],
            [52, 40, 76, 54],
            [34, 42, 58, 38],
        ),
        (false, false) => (
            [242, 249, 255, 168],
            [244, 252, 255, 156],
            [244, 242, 255, 164],
            [252, 244, 252, 168],
            [248, 251, 255, 146],
        ),
        (false, true) => (
            [246, 251, 255, 186],
            [248, 253, 255, 174],
            [246, 244, 255, 182],
            [254, 246, 253, 186],
            [250, 252, 255, 166],
        ),
    };
    let sheen = if look.dark {
        rgba([224, 242, 255], 20)
    } else {
        rgba([255, 255, 255], 118)
    };
    let (lit, glint) = if look.dark { (76.0, 28.0) } else { (255.0, 128.0) };
    let mut shapes = vec![
        Shape::from(shadow.as_shape(rect, r)),
        Shape::mesh(liquid_mesh_tb(rect, r, r, tl, tr, bl, br, center)),
        Shape::mesh(vgradient(rect, r, sheen, Color32::TRANSPARENT, 0.50)),
    ];
    if !look.dark {
        shapes.push(Shape::rect_stroke(
            rect,
            r,
            Stroke::new(1.0, ink(18)),
            StrokeKind::Outside,
        ));
    }
    shapes.push(prism_outline(rect, r, 1.0, lit, glint, look.dark));
    Shape::Vec(shapes)
}

fn layer_shape(rect: Rect, r: f32, dark: bool, raised: bool) -> Shape {
    if raised {
        let (tl, tr, bl, br, center) = if dark {
            (
                [34, 48, 76, 54],
                [26, 44, 62, 44],
                [28, 30, 56, 48],
                [40, 32, 62, 54],
                [22, 26, 40, 34],
            )
        } else {
            (
                [238, 247, 255, 92],
                [242, 251, 255, 76],
                [240, 236, 255, 86],
                [252, 240, 250, 92],
                [248, 251, 255, 64],
            )
        };
        let gloss = if dark {
            rgba([224, 242, 255], 16)
        } else {
            rgba([255, 255, 255], 68)
        };
        let (lit, glint) = if dark { (64.0, 26.0) } else { (235.0, 110.0) };
        let edge = if dark { white(18) } else { ink(14) };
        return Shape::Vec(vec![
            Shape::mesh(liquid_mesh_tb(rect, r, r, tl, tr, bl, br, center)),
            Shape::mesh(vgradient(rect, r, gloss, Color32::TRANSPARENT, 0.38)),
            Shape::rect_stroke(rect, r, Stroke::new(1.0, edge), StrokeKind::Outside),
            prism_outline(rect, r, 1.0, lit, glint, dark),
        ]);
    }
    let (tl, tr, bl, br, center) = if dark {
        (
            [42, 50, 70, 178],
            [34, 46, 62, 168],
            [32, 34, 52, 178],
            [42, 36, 60, 182],
            [30, 34, 46, 164],
        )
    } else {
        (
            [246, 251, 255, 194],
            [248, 253, 255, 184],
            [246, 244, 254, 192],
            [253, 245, 252, 196],
            [248, 250, 255, 178],
        )
    };
    let edge = if dark { white(20) } else { ink(16) };
    let shadow = Shadow {
        offset: [0, 3],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 42 } else { 15 }),
    };
    let gloss = if dark {
        rgba([224, 242, 255], 16)
    } else {
        rgba([255, 255, 255], 76)
    };
    let (lit, glint) = if dark { (62.0, 24.0) } else { (255.0, 110.0) };
    Shape::Vec(vec![
        Shape::from(shadow.as_shape(rect, r)),
        Shape::mesh(liquid_mesh_tb(rect, r, r, tl, tr, bl, br, center)),
        Shape::mesh(vgradient(rect, r, gloss, Color32::TRANSPARENT, 0.36)),
        Shape::rect_stroke(rect, r, Stroke::new(1.0, edge), StrokeKind::Outside),
        prism_outline(rect, r, 1.0, lit, glint, dark),
    ])
}

/// Lays out `add` on a glass surface.
pub fn surface<R>(
    ui: &mut Ui,
    r: f32,
    margin: Margin,
    raised: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let look = look(ui.ctx());
    let behind = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(margin).show(ui, add);
    ui.painter()
        .set(behind, glass_shape(inner.response.rect, r, look, raised));
    inner
}

/// A frame for dialogs: the same glass, more opaque (nothing is blurred behind it).
pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    let dark = look(ctx).dark;
    egui::Frame::new()
        .fill(if dark {
            Color32::from_rgba_unmultiplied(30, 35, 48, 240)
        } else {
            Color32::from_rgba_unmultiplied(248, 251, 255, 244)
        })
        .stroke(Stroke::new(
            1.0,
            if dark {
                rgba([215, 236, 255], 44)
            } else {
                white(255)
            },
        ))
        .corner_radius(20)
        .inner_margin(Margin::same(20))
        .shadow(Shadow {
            offset: [0, 16],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 140 } else { 60 }),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_window_top_corners_are_square_and_bottom_rounded() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        let pts = rounded_rect_points(rect, 0.0, WINDOW_RADIUS);
        assert_eq!(pts[0], pos2(0.0, 0.0));
        assert_eq!(pts[1], pos2(800.0, 0.0));
        let u_pts = open_u_points(rect, WINDOW_RADIUS);
        assert_eq!(u_pts.first(), Some(&pos2(0.0, 0.0)));
        assert_eq!(u_pts.last(), Some(&pos2(800.0, 0.0)));
        assert_eq!(inset_at_tb(rect, 0.0, WINDOW_RADIUS, 0.0), 0.0);
        assert_eq!(inset_at_tb(rect, 0.0, WINDOW_RADIUS, 2.0), 0.0);
        assert!(inset_at_tb(rect, 0.0, WINDOW_RADIUS, 600.0) > 7.5);
        assert!(pts.len() > 4);
    }

    #[test]
    fn liquid_window_background_is_translucent_and_multi_tone() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
        for dark in [false, true] {
            let Shape::Vec(shapes) = liquid_window(rect, dark, WINDOW_RADIUS) else {
                panic!("expected Shape::Vec");
            };
            let Shape::Mesh(mesh) = &shapes[0] else {
                panic!("expected base liquid mesh");
            };
            let top_verts: Vec<_> = mesh.vertices.iter().filter(|v| v.pos.y == 0.0).collect();
            assert_eq!(top_verts.first().unwrap().pos.x, 0.0);
            assert_eq!(top_verts.last().unwrap().pos.x, 800.0);
            let min_a = mesh.vertices.iter().map(|v| v.color.a()).min().unwrap();
            let max_a = mesh.vertices.iter().map(|v| v.color.a()).max().unwrap();
            assert!(min_a < 55, "dark={dark}: center alpha {min_a} should be very clear");
            assert!(max_a < 95, "dark={dark}: max corner alpha {max_a} should stay translucent");
            assert!(
                max_a > min_a + 15,
                "dark={dark}: glass should vary optically ({min_a}..{max_a})"
            );
        }
    }
}
