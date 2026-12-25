//! Bitmaps built once and reused every frame: icons with their background plate
//! (seven shapes, gradient, border, shadow, glass), the glow behind a hovered icon,
//! the "liquid glass" dock background and the mini previews of groups and stacks.
//!
//! Signed distance functions keep the edges antialiased at every size. The lighting
//! is cached; only refraction of the changing image under a plate is sampled live.

use std::sync::OnceLock;

use super::gfx::{Bitmap, BlurSample, Canvas, RectF, blend_px, color, fade_px, rectf};
use crate::config::{Edge, IconColorMode, IconShape, IconStyle, parse_color, try_parse_color};
pub use golideck_core::shapes::{bevel_bend, coverage, fresnel_weight, plate_frame, shape_sdf};

/// Shared cool-white specular tint for dock and icon hover glints.
pub(super) const GLINT_RGB: [u8; 3] = [244, 250, 255];

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2])]
}

fn bilerp_rgb(tl: [u8; 3], tr: [u8; 3], bl: [u8; 3], br: [u8; 3], u: f32, v: f32) -> [u8; 3] {
    mix(mix(tl, tr, u), mix(bl, br, u), v)
}

/// Replaces the colors of a picture by one color, keeping its shape and transparency.
fn recolor(b: &mut Bitmap, rgb: [u8; 3]) {
    for p in b.pixels_mut() {
        let a = (*p >> 24) as f32 / 255.0;
        *p = color(rgb, a);
    }
}

/// Soft shadow of a picture's alpha: a box-blurred copy, offset downward.
fn picture_shadow(pic: &Bitmap, radius: usize, strength: f32) -> Bitmap {
    let (w, h) = (pic.width as usize, pic.height as usize);
    let mut a: Vec<f32> = pic.pixels().iter().map(|p| (*p >> 24) as f32 / 255.0).collect();
    let mut tmp = vec![0.0f32; a.len()];
    let r = radius.max(1);
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let (x0, x1) = (x.saturating_sub(r), (x + r).min(w - 1));
                let s: f32 = a[y * w + x0..=y * w + x1].iter().sum();
                tmp[y * w + x] = s / (2 * r + 1) as f32;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - 1));
                let s: f32 = (y0..=y1).map(|yy| tmp[yy * w + x]).sum();
                a[y * w + x] = s / (2 * r + 1) as f32;
            }
        }
    }
    Bitmap::from_fn(pic.width, pic.height, |x, y| {
        let i = (y as usize) * w + x as usize;
        color([0, 0, 0], a[i] * strength)
    })
}

/// Where the background plate of an icon or of a widget lies. One that is wider than high
/// is the same shape with its middle drawn out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub cx: f32,
    pub cy: f32,
    /// Half of its height.
    pub h: f32,
    /// What is added to the width on either side.
    pub stretch: f32,
}

/// Room around the tile of a widget, as a part of its height: tiles side by side do not touch.
const TILE_MARGIN: f32 = 2.0 / 48.0;

impl Plate {
    /// Of an icon composed into the square at `left`, `top` of `size` pixels.
    pub fn icon(style: &IconStyle, left: f32, top: f32, size: f32) -> Plate {
        let (fx, fy, fh) = plate_frame(style);
        Plate { cx: left + fx * size, cy: top + fy * size, h: fh * size, stretch: 0.0 }
    }

    /// Of a widget that is drawn into `dst`.
    pub fn tile(dst: &RectF) -> Plate {
        Plate {
            cx: (dst.left + dst.right) * 0.5,
            cy: (dst.top + dst.bottom) * 0.5,
            h: dst.height() * (0.5 - TILE_MARGIN),
            stretch: ((dst.width() - dst.height()) * 0.5).max(0.0),
        }
    }

    /// Signed distance to its outline, negative inside.
    fn distance(&self, style: &IconStyle, x: f32, y: f32) -> f32 {
        let along = (x - self.cx).clamp(-self.stretch, self.stretch);
        shape_sdf(style.shape, x - along, y, self.cx, self.cy, self.h, style.corner as f32 / 100.0)
    }
}

/// Colors of a plate without one of its own, on a light and on a dark dock.
pub const CLEAR: [[u8; 3]; 2] = [[255; 3], [30, 36, 48]];

/// `dark`: the dock behind a plate that has no color of its own.
fn plate_look(style: &IconStyle, dark: bool) -> GlassLook {
    let own = try_parse_color(&style.bg_color);
    let tint = own.unwrap_or(CLEAR[usize::from(dark)]);
    // White glass uses the theme palette; colored plates keep their own tint.
    let luma = (tint[0] as u32 * 299 + tint[1] as u32 * 587 + tint[2] as u32 * 114) / 1000;
    let neutral = !style.gradient && (own.is_none() || tint.iter().all(|c| *c > 235));
    GlassLook {
        tint,
        custom_tint: !neutral,
        tint_alpha: if style.glass && !style.gradient { style.bg_opacity as f32 / 100.0 } else { 0.0 },
        highlight: 0.80,
        border: 0.82,
        shadow: 0.0,
        dark: luma < 128,
    }
}

/// The background of an icon or a widget in a bitmap of `w` x `h` pixels. `blur`: how far
/// its shadow reaches.
fn draw_plate(style: &IconStyle, plate: Plate, look: &GlassLook, (w, h): (u32, u32), blur: f32, scale: f32) -> Bitmap {
    let bg = look.tint;
    let bg2 = try_parse_color(&style.bg_color2).unwrap_or(bg);
    let bg_a = style.bg_opacity as f32 / 100.0;
    let border = try_parse_color(&style.border_color).unwrap_or([255, 255, 255]);
    let bw = if style.border { (style.border_width * scale).max(0.5) } else { 0.0 };
    let shadow = if style.shadow { style.shadow_strength as f32 / 100.0 } else { 0.0 };
    let (half, top) = (plate.h + plate.stretch, plate.cy - plate.h);
    let left = plate.cx - half;
    let edge = (plate.h * 0.32).clamp(3.0 * scale.max(1.0), 16.0 * scale.max(1.0));
    let sdf = |x: f32, y: f32| plate.distance(style, x, y);
    Bitmap::from_fn(w, h, |x, y| {
        let d = sdf(x, y);
        let mut p = 0u32;
        if shadow > 0.0 {
            let a = (1.0 - smoothstep(-blur, blur, sdf(x, y - blur * 0.5))) * shadow * 0.55;
            p = color([0, 0, 0], a);
        }
        let cov = coverage(d);
        if cov <= 0.0 {
            return p;
        }
        let u = ((x - left) / (2.0 * half)).clamp(0.0, 1.0);
        let t = ((y - top) / (2.0 * plate.h)).clamp(0.0, 1.0);
        if style.glass {
            let light = LiquidLight {
                d,
                u,
                t,
                normal: sdf_normal(&sdf, x, y),
                edge,
                scale: scale.max(1.0),
                rim_scale: 0.96,
                look,
            };
            let fill = if style.gradient { color(mix(bg, bg2, t), bg_a) } else { 0 };
            let pane = liquid_glass_px(fill, &light);
            // Keep the drop shadow outside the translucent plate.
            p = blend_px(fade_px(p, 1.0 - cov), fade_px(pane, cov));
        } else {
            let fill = if style.gradient { mix(bg, bg2, t) } else { bg };
            p = blend_px(p, color(fill, bg_a * cov));
        }
        if bw > 0.0 {
            let band = coverage(d) - coverage(d + bw);
            p = blend_px(p, color(border, band.max(0.0)));
        }
        p
    })
}

/// The ground of a widget, as large as the widget itself. `dark`: how the dock looks.
pub fn tile_ground(style: &IconStyle, dark: bool, w: u32, h: u32, scale: f32) -> Bitmap {
    let dst = rectf(0.0, 0.0, w as f32, h as f32);
    draw_plate(style, Plate::tile(&dst), &plate_look(style, dark), (w, h), h as f32 * TILE_MARGIN, scale)
}

/// The icon picture `pic` drawn with a style into a square bitmap of `px` pixels.
/// `scale` is the display scaling (for border widths).
pub fn compose_icon(pic: Option<&Bitmap>, style: &IconStyle, px: u32, scale: f32) -> Bitmap {
    let px = px.max(4);
    let n = px as f32;
    let mut out = Bitmap::from_fn(px, px, |_, _| 0);
    let has_plate = style.shape != IconShape::None;
    let plate = Plate::icon(style, 0.0, 0.0, n);
    let Plate { cx, cy, h, .. } = plate;

    if has_plate {
        out = draw_plate(style, plate, &plate_look(style, false), (px, px), n * 0.07, scale);
    }

    if let Some(pic) = pic {
        let mut pic_bmp;
        let mut src = pic;
        if style.color_mode == IconColorMode::Mono {
            pic_bmp = Bitmap::from_fn(pic.width, pic.height, |x, y| pic.pixels()[(y as usize) * pic.width as usize + x as usize]);
            recolor(&mut pic_bmp, parse_color(&style.color));
            src = &pic_bmp;
        }
        let pad = if has_plate { style.padding as f32 / 100.0 * 2.0 * h } else { 0.0 };
        let side = ((2.0 * h - 2.0 * pad) * style.scale as f32 / 100.0).max(1.0);
        let (bw, bh) = src.size();
        let k = side / bw.max(bh).max(1.0);
        let (w, hh) = (bw * k, bh * k);
        let dst = rectf(cx - w * 0.5, cy - hh * 0.5, cx + w * 0.5, cy + hh * 0.5);
        let opacity = style.opacity as f32 / 100.0;
        if !has_plate && style.shadow {
            let sh = picture_shadow(src, (bw.max(bh) * 0.04).ceil() as usize, style.shadow_strength as f32 / 100.0 * 0.8);
            let off = n * 0.03;
            let mut cv = out.canvas();
            cv.draw_bitmap(&sh, &rectf(dst.left, dst.top + off, dst.right, dst.bottom + off), opacity, None);
        }
        let mut cv = out.canvas();
        cv.draw_bitmap(src, &dst, opacity, None);
    }
    out
}

/// A radial glow (soft disc of light) of `px` pixels.
pub fn glow(rgb: [u8; 3], strength: f32, px: u32) -> Bitmap {
    let r = px as f32 * 0.5;
    Bitmap::from_fn(px, px, |x, y| {
        let d = (((x - r).powi(2) + (y - r).powi(2)).sqrt() / r).min(1.0);
        let a = (1.0 - d).powi(2) * strength;
        color(rgb, a)
    })
}

/// Colors of the glass dock background for a light or dark theme.
pub struct GlassLook {
    pub tint: [u8; 3],
    /// False uses the multi-tone liquid glass palette (subtle cool-crystal / aqua /
    /// lavender depth); true derives optical shading from `tint`.
    pub custom_tint: bool,
    pub tint_alpha: f32,
    pub highlight: f32,
    pub border: f32,
    pub shadow: f32,
    pub dark: bool,
}

/// The glass dock background, drawn for the bottom edge: `len` x `thick` plus `pad`
/// pixels on every side for the shadow. Only the middle strip is stretched when it is
/// drawn as a 9-slice image, so `len` can be small while still carrying subtle
/// horizontal color depth across the dock.
#[cfg(test)]
pub fn glass_background(look: &GlassLook, len: u32, thick: u32, radius: f32, pad: u32, scale: f32) -> Bitmap {
    glass_background_for_edge(look, len, thick, radius, pad, scale, Edge::Bottom)
}

/// Maps local bottom-edge `(u, t)`, outward normal, and downward drop-shadow offset
/// into screen space so lighting stays consistent after `skin_transform()` rotates or
/// flips the dock onto `edge`.
fn screen_space_for_edge(
    edge: Edge,
    u: f32,
    t: f32,
    normal: (f32, f32),
) -> (f32, f32, (f32, f32)) {
    match edge {
        Edge::Bottom => (u, t, normal),
        Edge::Top => (u, 1.0 - t, (normal.0, -normal.1)),
        Edge::Left => (1.0 - t, u, (-normal.1, normal.0)),
        Edge::Right => (t, u, (normal.1, normal.0)),
    }
}

/// The glass dock background baked in bottom-edge local coordinates, with screen-space
/// lighting and drop shadow oriented for `edge`.
pub fn glass_background_for_edge(
    look: &GlassLook,
    len: u32,
    thick: u32,
    radius: f32,
    pad: u32,
    scale: f32,
    edge: Edge,
) -> Bitmap {
    let (w, h) = (len + 2 * pad, thick + 2 * pad);
    let (bw, bh) = (len as f32, thick as f32);
    let p = pad as f32;
    let (cx, cy) = (p + bw * 0.5, p + bh * 0.5);
    let r = radius.clamp(0.0, bw.min(bh) * 0.5);
    let sdf = |x: f32, y: f32| {
        let qx = (x - cx).abs() - (bw * 0.5 - r);
        let qy = (y - cy).abs() - (bh * 0.5 - r);
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
    };
    let blur = (8.0 * scale).max(2.0);
    let shift = blur * 0.25;
    // Screen downward (+y) mapped back into bottom-edge local coordinates.
    let (sdx, sdy) = match edge {
        Edge::Bottom => (0.0, -shift),
        Edge::Top => (0.0, shift),
        Edge::Left | Edge::Right => (-shift, 0.0),
    };
    let edge_band = (r * 0.65).max(6.0 * scale).min(bh * 0.44);
    Bitmap::from_fn(w, h, |x, y| {
        let d = sdf(x, y);
        let mut px = 0u32;
        if look.shadow > 0.0 {
            let ds = sdf(x + sdx, y + sdy);
            let a = (1.0 - smoothstep(-blur * 0.5, blur, ds)) * look.shadow * 0.5;
            px = color([0, 0, 0], a);
        }
        let cov = coverage(d);
        if cov <= 0.0 {
            return px;
        }
        // Everything inside the glass replaces the shadow (it is under the glass).
        px = fade_px(px, 1.0 - cov);
        let lu = ((x - p) / bw).clamp(0.0, 1.0);
        let lt = ((y - p) / bh).clamp(0.0, 1.0);
        let lnormal = sdf_normal(&sdf, x, y);
        let (u, t, normal) = screen_space_for_edge(edge, lu, lt, lnormal);
        let pane = liquid_glass_px(
            0,
            &LiquidLight {
                d,
                u,
                t,
                normal,
                edge: edge_band,
                scale,
                rim_scale: 1.0,
                look,
            },
        );
        blend_px(px, fade_px(pane, cov))
    })
}

const PLATE_BEVEL: f32 = 0.36;

/// A moving reflection on the straight lip facing the icons. Draw in the same
/// bottom-edge coordinates as the dock, without regenerating its cached pane.
pub fn glass_glint(cv: &mut Canvas, bg: RectF, radius: f32, pointer: f32, scale: f32, opacity: f32) {
    let half = (bg.height() * 1.1).min(bg.width() * 0.5 - radius);
    if half < 4.0 * scale || opacity <= 0.0 {
        return;
    }
    static GLINT: OnceLock<Bitmap> = OnceLock::new();
    let glint = GLINT.get_or_init(|| {
        Bitmap::from_fn(160, 8, |x, y| {
            let focus = (1.0 - ((x - 80.0) / 80.0).powi(2)).powi(3);
            let fade = (1.0 - y / 8.0).powi(3);
            color(GLINT_RGB, focus * (0.44 * coverage(y - 1.0) + 0.28 * fade))
        })
    });
    let travel = (bg.width() * 0.5 - radius - half).max(0.0);
    let center = (bg.left + bg.right) * 0.5;
    let cx = pointer.clamp(center - travel, center + travel);
    let height = (8.0 * scale).min(bg.height() * 0.5);
    cv.draw_bitmap(glint, &rectf(cx - half, bg.top, cx + half, bg.top + height), opacity, None);
}

/// The ordinary plate only bends the already drawn dock.
pub fn plate_filter(style: &IconStyle, plate: Plate) -> impl Fn(f32, f32) -> BlurSample {
    plate_lens(style, plate, false, None)
}

/// Same inward bend as the dock lens, following each shape's distance field.
/// The hover reflection follows the pointer along the dock's long axis.
pub fn plate_lens(
    style: &IconStyle, plate: Plate, live: bool, hover: Option<(bool, f32, f32)>,
) -> impl Fn(f32, f32) -> BlurSample {
    let h = plate.h;
    let edge = if live { (h * 0.45).min(36.0) } else { h * PLATE_BEVEL };
    let sdf = move |x, y| plate.distance(style, x, y);
    move |x, y| {
        if !style.glass {
            return BlurSample { coverage: coverage(sdf(x, y)), ..Default::default() };
        }
        let d = sdf(x, y);
        let coverage = coverage(d);
        if coverage == 0.0 || edge <= 0.0 || d <= -edge {
            return BlurSample { coverage, ..Default::default() };
        }
        let (nx, ny) = sdf_normal(&sdf, x, y);
        let bend = bevel_bend((-d).max(0.0), edge, live);
        let glint = hover.map_or(0.0, |(horizontal, pointer, opacity)| {
            let distance = (if horizontal { x } else { y }) - pointer;
            let focus = (1.0 - (distance / (0.85 * h)).powi(2)).max(0.0).powi(3);
            let rim = (1.0 + d.min(0.0) / (edge * 0.50)).max(0.0).powi(3);
            opacity * focus * rim * 0.62
        });
        BlurSample { coverage, offset: (-nx * bend, -ny * bend), glint }
    }
}

/// Direction pointing out of a shape at (x, y), from its distance field.
fn sdf_normal(sdf: &impl Fn(f32, f32) -> f32, x: f32, y: f32) -> (f32, f32) {
    let e = 0.5;
    let (gx, gy) = (sdf(x + e, y) - sdf(x - e, y), sdf(x, y + e) - sdf(x, y - e));
    let len = (gx * gx + gy * gy).sqrt();
    if len < 1e-5 { (0.0, -1.0) } else { (gx / len, gy / len) }
}

/// Where a pixel lies on a piece of liquid glass.
struct LiquidLight<'a> {
    /// Signed distance to the outline (negative inside).
    d: f32,
    /// Horizontal position in screen space, 0 at the left and 1 at the right.
    u: f32,
    /// Vertical position in screen space, 0 at the top and 1 at the bottom.
    t: f32,
    /// Outward surface normal in screen space.
    normal: (f32, f32),
    /// Width of the thick, light-bending band along the edge.
    edge: f32,
    scale: f32,
    /// Multiplier for rim thickness (slightly finer on small icon plates).
    rim_scale: f32,
    look: &'a GlassLook,
}

/// Keep the theme tint neutral and crystal-clear so the backdrop supplies the color.
/// A user-selected tint is not recolored by the default palette.
fn liquid_body_color(look: &GlassLook, u: f32, t: f32) -> [u8; 3] {
    if look.custom_tint {
        look.tint
    } else if look.dark {
        bilerp_rgb([38, 44, 56], [32, 40, 50], [22, 26, 36], [28, 32, 42], u, t)
    } else {
        bilerp_rgb([246, 250, 255], [244, 251, 254], [238, 242, 249], [244, 244, 250], u, t)
    }
}

/// Subtle crystal dispersion along the thick glass edge: crisp white primary
/// reflection with a whisper of cool ice on the entry side and opal on the exit.
fn prism_edge_color(normal: (f32, f32), u: f32, t: f32, dark: bool) -> [u8; 3] {
    let sweep = (0.5 + 0.35 * (normal.0 * 0.7 + normal.1 * 0.7) + 0.15 * (u + t - 1.0)).clamp(0.0, 1.0);
    let cool = if dark { [214, 238, 255] } else { [226, 244, 255] };
    let mid = [252, 254, 255];
    let warm = if dark { [236, 226, 252] } else { [244, 238, 254] };
    if sweep < 0.5 {
        mix(cool, mid, sweep * 2.0)
    } else {
        mix(mid, warm, (sweep - 0.5) * 2.0)
    }
}

/// Shade a fully covered point. Apply silhouette coverage once to the finished
/// pane, not to every layer (which makes antialiased corners too opaque).
fn liquid_glass_px(mut px: u32, l: &LiquidLight) -> u32 {
    let look = l.look;
    let (u, t) = (l.u, l.t);
    let depth = (-l.d).max(0.0);
    let z = (depth / l.edge.max(1.0)).min(1.0);
    let curve = (1.0 - z).powi(2);

    // Keep the center clearer and let perceived thickness rise toward the rim;
    // 100% opacity stays fully opaque and 0% stays transparent.
    if look.tint_alpha > 0.0 {
        let density = 1.0 - 0.24 * (1.0 - look.tint_alpha) * (1.0 - curve);
        px = blend_px(px, color(liquid_body_color(look, u, t), look.tint_alpha * density));
    }

    // Restrained upper specular veil that fades well before the center.
    let gloss = (1.0 - t / 0.36).max(0.0).powi(2) * (1.0 - 0.38 * u);
    px = blend_px(px, color([250, 253, 255], gloss * look.highlight * if look.dark { 0.075 } else { 0.11 }));
    let rim_width = (1.15 * l.scale * l.rim_scale).max(1.0);
    let rim = 1.0 - coverage(l.d + rim_width);
    if z >= 1.0 && rim == 0.0 {
        return px;
    }

    // Directional grazing reflection: primary highlight on the top-left entry edge
    // and a tighter internal bounce on the opposite corner.
    let facing = -0.58 * l.normal.0 - 0.81 * l.normal.1;
    let entry = facing.max(0.0).powi(3) * (1.0 - 0.42 * u);
    let exit = (-facing).max(0.0).powi(4) * (0.45 + 0.55 * u);
    let prism = prism_edge_color(l.normal, u, t, look.dark);

    // Shallow dark trough inside the rim gives crisp glass thickness on bright
    // wallpapers without clouding the center.
    let trough = smoothstep(0.06, 0.30, z) * (1.0 - smoothstep(0.30, 0.80, z));
    let shade = trough * look.highlight * if look.dark { 0.10 } else { 0.14 };
    px = blend_px(px, color([16, 24, 40], shade));

    // Fresnel-weighted edge glow plus a subtle opposite-side caustic arc.
    let fresnel = ((fresnel_weight(z) - 0.04) / 0.96).clamp(0.0, 1.0);
    let caustic = 1.0 - smoothstep(0.0, 0.16, (z - 0.19).abs());
    let shine = fresnel * (0.10 + 0.28 * entry) + caustic * (0.04 + 0.24 * exit);
    px = blend_px(px, color(prism, shine * look.highlight));

    // On light themes, add a faint dark contour beneath the specular rim so glass
    // edges remain legible over pure-white wallpapers.
    if !look.dark && rim > 0.0 && look.border > 0.0 {
        px = blend_px(px, color([18, 28, 46], rim * look.border * 0.16));
    }

    let spec = (0.30 + 0.92 * entry + 0.70 * exit).min(1.0);
    let rim_rgb = mix(prism, [255; 3], 0.78 + 0.22 * entry);
    blend_px(px, color(rim_rgb, rim * look.border * spec))
}

/// Preview of a group or folder: up to nine small pictures on a liquid glass plate.
pub fn mini_preview(pics: &[Bitmap], px: u32, dark: bool) -> Bitmap {
    let n = px as f32;
    let mut out = Bitmap::from_fn(px, px, |_, _| 0);
    let h = n * 0.47;
    let c = n * 0.5;
    let corner = 0.24;
    let look = GlassLook {
        tint: if dark { [30, 34, 46] } else { [240, 246, 255] },
        custom_tint: false,
        tint_alpha: if dark { 0.48 } else { 0.46 },
        highlight: 0.76,
        border: 0.74,
        shadow: 0.0,
        dark,
    };
    let sdf = |x: f32, y: f32| shape_sdf(IconShape::Rounded, x, y, c, c, h, corner);
    let scale = (n / 48.0).max(1.0);
    let plate_edge = (h * 0.32).clamp(3.0 * scale, 16.0 * scale);
    let plate_bmp = Bitmap::from_fn(px, px, |x, y| {
        let d = sdf(x, y);
        let cov = coverage(d);
        if cov <= 0.0 {
            return 0;
        }
        let u = ((x - (c - h)) / (2.0 * h)).clamp(0.0, 1.0);
        let t = ((y - (c - h)) / (2.0 * h)).clamp(0.0, 1.0);
        let normal = sdf_normal(&sdf, x, y);
        let light = LiquidLight {
            d,
            u,
            t,
            normal,
            edge: plate_edge,
            scale,
            rim_scale: 0.92,
            look: &look,
        };
        fade_px(liquid_glass_px(0, &light), cov)
    });
    let mut cv = out.canvas();
    cv.draw_bitmap(&plate_bmp, &rectf(0.0, 0.0, n, n), 1.0, None);
    let count = pics.len().min(9);
    if count == 0 {
        return out;
    }
    let cols = if count <= 1 { 1 } else if count <= 4 { 2 } else { 3 };
    let inner = 2.0 * h * 0.78;
    let gap = inner * 0.08;
    let cell = (inner - gap * (cols as f32 - 1.0)) / cols as f32;
    let origin = c - inner * 0.5;
    for (i, pic) in pics.iter().take(count).enumerate() {
        let (r, col) = (i / cols, i % cols);
        let x = origin + col as f32 * (cell + gap);
        let y = origin + r as f32 * (cell + gap);
        let (bw, bh) = pic.size();
        let k = cell / bw.max(bh).max(1.0);
        let (w, hh) = (bw * k, bh * k);
        let dst = rectf(x + (cell - w) * 0.5, y + (cell - hh) * 0.5, x + (cell + w) * 0.5, y + (cell + hh) * 0.5);
        cv.draw_bitmap(pic, &dst, 1.0, None);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use golideck_core::shapes::plate_coverage;
    use crate::dock::gfx::Desktop;
    use windows::Win32::Foundation::RECT;
    use windows_numerics::Matrix3x2;


    fn assert_premultiplied(b: &Bitmap, what: &str) {
        for (i, p) in b.pixels().iter().enumerate() {
            let a = p >> 24;
            let (r, g, bl) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
            assert!(r <= a && g <= a && bl <= a, "{what}: pixel {i} {p:08X} not premultiplied");
        }
    }

    #[test]
    fn everything_is_premultiplied() {
        let pic = Bitmap::from_fn(40, 40, |x, y| {
            let a = ((x + y) * 3.0).min(255.0) as u32;
            (a << 24) | ((a * 200 / 255) << 16) | ((a * 90 / 255) << 8) | (a * 30 / 255)
        });
        for shape in IconShape::ALL {
            for (glass, gradient, border, shadow, mono) in [
                (true, true, true, true, false),
                (false, false, false, true, true),
                (true, false, true, false, true),
            ] {
                let style = IconStyle {
                    shape,
                    glass,
                    gradient,
                    border,
                    shadow,
                    bg_opacity: 60,
                    opacity: 80,
                    scale: 140,
                    color_mode: if mono { IconColorMode::Mono } else { IconColorMode::Original },
                    ..IconStyle::default()
                };
                for (px, k) in [(48, 1.0), (96, 2.0), (31, 1.25)] {
                    let out = compose_icon(Some(&pic), &style, px, k);
                    assert_premultiplied(&out, &format!("{shape:?} glass={glass} px={px}"));
                }
            }
        }
        assert_premultiplied(&glow([255, 255, 255], 1.0, 64), "glow");
        assert_premultiplied(&glow([160, 210, 255], 1.6, 64), "glow strong");
        for dark in [false, true] {
            for custom_tint in [false, true] {
                let look = GlassLook { tint: [250, 250, 255], custom_tint, tint_alpha: 0.5, highlight: 1.0, border: 1.0, shadow: 1.0, dark };
                assert_premultiplied(&glass_background(&look, 40, 60, 16.0, 12, 1.5), "glass");
            }
            let pics: Vec<Bitmap> = (0..4).map(|_| Bitmap::from_fn(40, 40, |x, y| pic.pixels()[(y as usize) * 40 + x as usize])).collect();
            assert_premultiplied(&mini_preview(&pics, 96, dark), "mini");
        }
    }
    #[test]
    fn shapes_have_inside_and_outside() {
        for shape in IconShape::ALL {
            let center = shape_sdf(shape, 50.0, 50.0, 50.0, 50.0, 40.0, 0.22);
            let far = shape_sdf(shape, 99.0, 99.0, 50.0, 50.0, 40.0, 0.22);
            assert!(center < 0.0, "{shape:?} center {center}");
            assert!(far > 0.0, "{shape:?} corner {far}");
            // The middle of the top edge is on or near the outline (hexagons have a point there).
            let top = shape_sdf(shape, 50.0, 10.0, 50.0, 50.0, 40.0, 0.22);
            assert!(top.abs() < 6.0, "{shape:?} top {top}");
        }
    }

    #[test]
    fn plain_style_keeps_the_picture() {
        let pic = Bitmap::from_fn(8, 8, |_, _| 0xFF00_FF00);
        let out = compose_icon(Some(&pic), &IconStyle::default(), 8, 1.0);
        assert_eq!(out.pixels()[4 * 8 + 4], 0xFF00_FF00);
    }

    #[test]
    fn plate_and_mono() {
        let pic = Bitmap::from_fn(16, 16, |x, _| if x < 8.0 { 0xFFFF_0000 } else { 0 });
        let style = IconStyle {
            shape: IconShape::Circle,
            bg_color: "#0000FF".into(),
            bg_opacity: 100,
            glass: false,
            color_mode: IconColorMode::Mono,
            color: "#FFFFFF".into(),
            padding: 0,
            scale: 50,
            ..IconStyle::default()
        };
        let out = compose_icon(Some(&pic), &style, 32, 1.0);
        let p = |x: usize, y: usize| out.pixels()[y * 32 + x];
        assert_eq!(p(0, 0) >> 24, 0, "outside the circle");
        assert_eq!(p(16, 4), 0xFF00_00FF, "plate color");
        assert_eq!(p(13, 16), 0xFFFF_FFFF, "picture recolored white");
    }

    #[test]
    fn liquid_glass_plate_is_clear_with_a_bright_rim() {
        let mut style = IconStyle { shape: IconShape::Rounded, ..IconStyle::default() };
        style.use_liquid_glass();
        style.shadow = false;
        let out = compose_icon(None, &style, 64, 1.0);
        let p = |x: usize, y: usize| out.pixels()[y * 64 + x];
        let middle = p(32, 32) >> 24;
        assert!(middle > 0 && middle < 140, "see-through body, alpha {middle}");
        // The light comes from the top left: the rim there is brighter than the body.
        let rim = (p(32, 1) >> 24).max(p(32, 2) >> 24);
        assert!(rim > middle + 40, "rim {rim}, body {middle}");
        let top = p(32, 12) >> 24;
        let bottom = p(32, 52) >> 24;
        assert!(top > bottom, "gloss at the top: {top} vs {bottom}");
    }

    #[test]
    fn plate_coverage_matches_the_drawn_plate() {
        let style = IconStyle { shape: IconShape::Circle, shadow: false, ..IconStyle::default() };
        assert!(plate_coverage(&style, 10.0, 20.0, 64.0, 42.0, 52.0) > 0.99);
        assert!(plate_coverage(&style, 10.0, 20.0, 64.0, 11.0, 21.0) < 0.01);
    }

    #[test]
    fn glass_dock_has_a_thin_rim_and_clear_shoulders() {
        for dark in [false, true] {
            for scale in [1, 2] {
                let look = GlassLook { tint: [0; 3], custom_tint: false, tint_alpha: 0.2, highlight: 0.76, border: 0.72, shadow: 0.0, dark };
                let b = glass_background(&look, 176 * scale, 64 * scale, 24.0 * scale as f32, 0, scale as f32);
                let alpha = |x: u32, y: u32| b.pixels()[((y * scale) * b.width + x * scale) as usize] >> 24;
                let center = alpha(88, 32);
                let shoulder = alpha(88, 5);
                assert!(center > 30 && center < 60, "body {center}");
                assert!(shoulder < center + 45, "milky upper edge: {shoulder} vs {center}");
                assert!(alpha(88, 0) > shoulder + 65, "thin, distinct rim");
                assert!(alpha(88, 0) > alpha(0, 32), "directional light");
                assert_eq!(alpha(0, 0), 0, "no light outside the rounded corner");
            }
        }
    }

    #[test]
    fn glass_glint_tracks_the_pointer_without_spilling_into_corners() {
        let draw = |pointer, opacity| {
            let mut b = Bitmap::from_fn(320, 48, |_, _| 0);
            glass_glint(&mut b.canvas(), rectf(8.0, 4.0, 312.0, 44.0), 16.0, pointer, 1.0, opacity);
            b
        };
        for x in [80, 240] {
            let b = draw(x as f32, 1.0);
            assert!(b.pixels()[4 * 320 + x] >> 24 > 120);
            assert_eq!(b.pixels()[4 * 320 + (320 - x)], 0);
        }
        for pointer in [-10.0, 330.0] {
            let b = draw(pointer, 1.0);
            for (i, &p) in b.pixels().iter().enumerate() {
                if !(24..296).contains(&(i % 320)) || !(4..12).contains(&(i / 320)) {
                    assert_eq!(p, 0);
                }
            }
        }
        assert!(draw(160.0, 0.0).pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn glass_tint_respects_opaque_and_disabled_settings() {
        let mut look = GlassLook { tint: [42, 123, 197], custom_tint: true, tint_alpha: 1.0, highlight: 0.0, border: 0.0, shadow: 0.0, dark: false };
        let b = glass_background(&look, 96, 48, 12.0, 0, 1.0);
        assert_eq!(b.pixels()[24 * 96 + 48], color(look.tint, 1.0));
        look.tint_alpha = 0.0;
        let clear = glass_background(&look, 96, 48, 12.0, 8, 1.0);
        assert!(clear.pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn glass_plate_refracts_the_dock_only_at_the_curved_edge() {
        let render = |glass| {
            let style = IconStyle { shape: IconShape::Circle, glass, ..IconStyle::default() };
            let mut b = Bitmap::from_fn(64, 64, |x, _| color([(x * 4.0) as u8; 3], 1.0));
            b.canvas().blur_under(&rectf(0.0, 0.0, 64.0, 64.0), 5, plate_filter(&style, Plate::icon(&style, 0.0, 0.0, 64.0)));
            b
        };
        let flat = render(false);
        let glass = render(true);
        let pixel = |b: &Bitmap, x: usize| b.pixels()[32 * 64 + x];
        assert_eq!(glass.pixels()[0], flat.pixels()[0], "outside the circle");
        assert_eq!(pixel(&glass, 32), pixel(&flat, 32), "flat center");
        assert!((pixel(&glass, 2) & 255) > (pixel(&flat, 2) & 255) + 8, "left edge bends inward");
        assert!((pixel(&glass, 61) & 255) + 8 < (pixel(&flat, 61) & 255), "right edge bends inward");
        let left = pixel(&glass, 2);
        assert!((left & 255) > (left >> 16 & 255), "blue bends more than red");
        assert_premultiplied(&glass, "refracted plate");
    }

    #[test]
    fn live_icon_lens_tracks_the_desktop_and_masks_each_shape() {
        let bounds = RECT { left: 8, top: 8, right: 72, bottom: 72 };
        let data: Vec<_> = (0..64u8).flat_map(|y| (0..64u8).flat_map(move |x| [x * 4, y * 4, x * 4, 0])).collect();
        let scene = Desktop { bounds, pixels: &data };
        for shape in IconShape::ALL {
            let style = IconStyle { shape, live_refraction: true, ..Default::default() };
            if !style.wants_refraction() { continue; }
            let draw = |hover, fill| {
                let mut b = Bitmap::from_fn(80, 80, |_, _| fill);
                let mut cv = b.canvas();
                cv.set_clip(Some(&rectf(0.0, 0.0, 64.0, 80.0)));
                cv.blur_plate(&rectf(8.0, 8.0, 72.0, 72.0), 4, Some(scene), plate_lens(&style, Plate::icon(&style, 8.0, 8.0, 64.0), true, hover));
                b
            };
            let b = draw(None, 0);
            let p = |x: usize, y: usize| b.pixels()[y * 80 + x];
            assert_eq!(p(40, 40), 0xff808080);
            assert_eq!(p(65, 40), 0, "scroll clip");
            for y in 8..72 {
                for x in 8..64 {
                    if plate_coverage(&style, 8.0, 8.0, 64.0, x as f32 + 0.5, y as f32 + 0.5) == 0.0 {
                        assert_eq!(p(x, y), 0);
                    }
                }
            }
            let row = (8..40).find(|&y| p(40, y) >> 24 == 255).unwrap();
            assert!((p(40, row) >> 8 & 255) > (row as u32 - 8) * 4 + 16, "{shape:?}");
            let lit = draw(Some((true, 40.0, 1.0)), 0);
            assert_ne!(lit.pixels()[row * 80 + 40], p(40, row));
            assert_eq!(lit.pixels()[40 * 80 + 40], p(40, 40));
            let opaque = draw(None, 0xff112233);
            assert!(opaque.pixels().iter().all(|&p| p == 0xff112233));
            assert_premultiplied(&b, "live icon plate");
        }
    }

    #[test]
    fn clipped_glass_plates_preserve_transparency_and_clip_bounds() {
        for shape in IconShape::ALL {
            let style = IconStyle { shape, shadow: true, ..IconStyle::default() };
            if !style.wants_blur() {
                continue;
            }
            let mut b = Bitmap::from_fn(48, 48, |x, y| if x < y { 0xFFFF_FFFF } else { 0 });
            let original = b.pixels().to_vec();
            let mut cv = b.canvas();
            cv.set_clip(Some(&rectf(8.0, 0.0, 38.0, 48.0)));
            cv.blur_under(&rectf(-16.0, -8.0, 48.0, 56.0), 5, plate_filter(&style, Plate::icon(&style, -16.0, -8.0, 64.0)));
            assert_premultiplied(&b, "clipped glass");
            assert_ne!(original, b.pixels());
            for (i, &p) in b.pixels().iter().enumerate() {
                if !(8..38).contains(&(i % 48)) {
                    assert_eq!(p, original[i]);
                }
            }
        }
    }

    #[test]
    fn glass_is_opaque_enough_and_shadowed() {
        let look = GlassLook { tint: [30, 30, 40], custom_tint: false, tint_alpha: 0.4, highlight: 0.5, border: 0.4, shadow: 0.4, dark: true };
        let b = glass_background(&look, 60, 40, 12.0, 8, 1.0);
        assert_eq!((b.width, b.height), (76, 56));
        let mid = b.pixels()[(8 + 20) * 76 + 38] >> 24;
        assert!(mid > 75, "body alpha {mid}");
        let below = b.pixels()[(8 + 40 + 3) * 76 + 38] >> 24;
        assert!(below > 0, "shadow under the glass");
        // Multi-tone palette varies across the pane rather than being a flat solid color.
        let left_px = b.pixels()[(8 + 16) * 76 + (8 + 14)];
        let right_px = b.pixels()[(8 + 28) * 76 + (8 + 46)];
        assert_ne!(left_px, right_px, "liquid glass varies optically across the surface");
    }

    #[test]
    fn glass_dock_keeps_screen_space_light_on_all_edges() {
        let look = GlassLook {
            tint: [30, 34, 46],
            custom_tint: false,
            tint_alpha: 0.2,
            highlight: 0.76,
            border: 0.72,
            shadow: 0.6,
            dark: true,
        };
        let (len, thick, pad) = (160u32, 60u32, 12u32);
        let (bw, bh) = ((len + 2 * pad) as f32, (thick + 2 * pad) as f32);
        for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
            let local = glass_background_for_edge(&look, len, thick, 18.0, pad, 1.0, edge);
            assert_premultiplied(&local, &format!("glass_background_for_edge {edge:?}"));
            let (cw, ch, xf) = match edge {
                Edge::Bottom => (
                    len + 2 * pad,
                    thick + 2 * pad,
                    Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 0.0, m32: 0.0 },
                ),
                Edge::Top => (
                    len + 2 * pad,
                    thick + 2 * pad,
                    Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: -1.0, m31: 0.0, m32: bh },
                ),
                Edge::Left => (
                    thick + 2 * pad,
                    len + 2 * pad,
                    Matrix3x2 { m11: 0.0, m12: 1.0, m21: -1.0, m22: 0.0, m31: bh, m32: 0.0 },
                ),
                Edge::Right => (
                    thick + 2 * pad,
                    len + 2 * pad,
                    Matrix3x2 { m11: 0.0, m12: 1.0, m21: 1.0, m22: 0.0, m31: 0.0, m32: 0.0 },
                ),
            };
            let mut screen = Bitmap::from_fn(cw, ch, |_, _| 0);
            {
                let mut cv = screen.canvas();
                cv.set_transform(xf);
                cv.draw_bitmap(&local, &rectf(0.0, 0.0, bw, bh), 1.0, None);
            }
            let px = |x: u32, y: u32| screen.pixels()[(y * cw + x) as usize];
            let luma = |p: u32| ((p >> 16) & 0xFF) + ((p >> 8) & 0xFF) + (p & 0xFF);
            // Screen-space top rim is brighter than bottom rim on every dock edge.
            let mid_x = cw / 2;
            let top_rim = luma(px(mid_x, pad)).max(luma(px(mid_x, pad + 1)));
            let bot_rim = luma(px(mid_x, ch - pad - 1)).max(luma(px(mid_x, ch - pad - 2)));
            assert!(
                top_rim > bot_rim,
                "{edge:?}: screen top rim {top_rim} should exceed bottom rim {bot_rim}"
            );
            // Screen-space downward shadow is stronger below the bar than above it.
            let above_sh = px(mid_x, pad - 4) >> 24;
            let below_sh = px(mid_x, ch - pad + 3) >> 24;
            assert!(
                below_sh > above_sh,
                "{edge:?}: screen bottom shadow {below_sh} should exceed top shadow {above_sh}"
            );
        }
    }

    #[test]
    fn icon_plate_refraction_has_no_foldover_across_shapes() {
        for shape in IconShape::ALL {
            let style = IconStyle { shape, glass: true, live_refraction: true, shadow: false, ..IconStyle::default() };
            if !style.wants_refraction() {
                continue;
            }
            for live in [false, true] {
                let mut b = Bitmap::from_fn(64, 64, |x, _| color([(x * 3.8).min(255.0) as u8; 3], 1.0));
                b.canvas().blur_under(&rectf(0.0, 0.0, 64.0, 64.0), 3, plate_lens(&style, Plate::icon(&style, 0.0, 0.0, 64.0), live, None));
                let row = |x: usize| (b.pixels()[32 * 64 + x] >> 8) & 0xFF;
                let mut xs = (0..64).filter(|&x| plate_coverage(&style, 0.0, 0.0, 64.0, x as f32 + 0.5, 32.5) > 0.99);
                let Some(first) = xs.next() else { continue };
                let mut prev = row(first);
                for x in xs {
                    let cur = row(x);
                    assert!(
                        cur + 2 >= prev,
                        "{shape:?} live={live}: fold-over at x={x} ({cur} < {prev})"
                    );
                    prev = cur;
                }
            }
        }
    }
}
