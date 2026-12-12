//! Bitmaps built once and reused every frame: icons with their background plate
//! (seven shapes, gradient, border, shadow, glass), the glow behind a hovered icon,
//! the "liquid glass" dock background and the mini previews of groups and stacks.
//!
//! Everything here is computed with signed distance functions, so the edges are
//! antialiased at every size, and is cached by the caller: drawing a frame only
//! copies bitmaps.

use super::gfx::{Bitmap, blend_px, color, fade_px, rectf};
use crate::config::{IconColorMode, IconShape, IconStyle, parse_color, try_parse_color};
pub use golideck_core::shapes::{coverage, plate_coverage, plate_frame, shape_sdf};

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

/// The icon picture `pic` drawn with a style into a square bitmap of `px` pixels.
/// `scale` is the display scaling (for border widths).
pub fn compose_icon(pic: Option<&Bitmap>, style: &IconStyle, px: u32, scale: f32) -> Bitmap {
    let px = px.max(4);
    let n = px as f32;
    let mut out = Bitmap::from_fn(px, px, |_, _| 0);
    let has_plate = style.shape != IconShape::None;
    let (fx, fy, fh) = plate_frame(style);
    let h = n * fh;
    let (cx, cy) = (n * fx, n * fy);
    let corner = style.corner as f32 / 100.0;

    if has_plate {
        let bg = parse_color(&style.bg_color);
        let bg2 = try_parse_color(&style.bg_color2).unwrap_or(bg);
        let bg_a = style.bg_opacity as f32 / 100.0;
        let border = try_parse_color(&style.border_color).unwrap_or([255, 255, 255]);
        let bw = if style.border { (style.border_width * scale).max(0.5) } else { 0.0 };
        let shadow = if style.shadow { style.shadow_strength as f32 / 100.0 } else { 0.0 };
        let blur = n * 0.07;
        let left = cx - h;
        let top = cy - h;
        let glass = style.glass;
        // Liquid glass lighting over the plate's own fill: bright where the fill is dark,
        // gentler on light glass. Neutral white glass uses the multi-tone crystal palette;
        // chosen colors keep their hue with optical depth and prism dispersion.
        let luma = (bg[0] as u32 * 299 + bg[1] as u32 * 587 + bg[2] as u32 * 114) / 1000;
        let neutral_crystal = !style.gradient && bg[0] > 235 && bg[1] > 235 && bg[2] > 235;
        let look = GlassLook {
            tint: bg,
            custom_tint: !neutral_crystal,
            tint_alpha: if glass && !style.gradient { bg_a } else { 0.0 },
            highlight: 0.92,
            border: 0.88,
            shadow: 0.0,
            dark: luma < 128,
        };
        let sdf = |x: f32, y: f32| shape_sdf(style.shape, x, y, cx, cy, h, corner);
        let plate = Bitmap::from_fn(px, px, |x, y| {
            let d = shape_sdf(style.shape, x, y, cx, cy, h, corner);
            let mut p = 0u32;
            if shadow > 0.0 {
                let ds = shape_sdf(style.shape, x, y - blur * 0.5, cx, cy, h, corner);
                let a = (1.0 - smoothstep(-blur, blur, ds)) * shadow * 0.55;
                p = color([0, 0, 0], a);
            }
            let cov = coverage(d);
            if cov <= 0.0 {
                return p;
            }
            let u = ((x - left) / (2.0 * h)).clamp(0.0, 1.0);
            let t = ((y - top) / (2.0 * h)).clamp(0.0, 1.0);
            if !glass || style.gradient {
                let fill = if style.gradient { mix(bg, bg2, t) } else { bg };
                p = blend_px(p, color(fill, bg_a * cov));
            }
            if glass {
                let normal = sdf_normal(&sdf, x, y);
                let light = LiquidLight { d, cov, u, t, normal, edge: h * 0.36, scale: scale.max(1.0), look: &look };
                p = liquid_glass_px(p, &light);
            }
            if bw > 0.0 {
                let band = coverage(d) - coverage(d + bw);
                p = blend_px(p, color(border, band.max(0.0)));
            }
            p
        });
        out = plate;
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
pub fn glass_background(look: &GlassLook, len: u32, thick: u32, radius: f32, pad: u32, scale: f32) -> Bitmap {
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
    let edge = (r * 0.65).max(6.0 * scale).min(bh * 0.44);
    Bitmap::from_fn(w, h, |x, y| {
        let d = sdf(x, y);
        let mut px = 0u32;
        if look.shadow > 0.0 {
            let ds = sdf(x, y - blur * 0.25);
            let a = (1.0 - smoothstep(-blur * 0.5, blur, ds)) * look.shadow * 0.5;
            px = color([0, 0, 0], a);
        }
        let cov = coverage(d);
        if cov <= 0.0 {
            return px;
        }
        // Everything inside the glass replaces the shadow (it is under the glass).
        px = fade_px(px, 1.0 - cov);
        let u = ((x - p) / bw).clamp(0.0, 1.0);
        let t = ((y - p) / bh).clamp(0.0, 1.0);
        let normal = sdf_normal(&sdf, x, y);
        liquid_glass_px(px, &LiquidLight { d, cov, u, t, normal, edge, scale, look })
    })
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
    /// Coverage of the pixel by the shape.
    cov: f32,
    /// Horizontal position in the shape, 0 at the left and 1 at the right.
    u: f32,
    /// Height in the shape, 0 at the top and 1 at the bottom.
    t: f32,
    /// Direction out of the shape.
    normal: (f32, f32),
    /// Width of the thick, light-bending band along the edge.
    edge: f32,
    scale: f32,
    look: &'a GlassLook,
}

/// Multi-tone liquid glass body color: avoids a flat solid tint by shifting softly across
/// the pane (cool ice / crystal clear / delicate aqua & lavender), or modulating a chosen
/// tint color with top-left cool light and lower-right optical depth.
fn liquid_body_color(look: &GlassLook, u: f32, t: f32) -> [u8; 3] {
    if !look.custom_tint {
        if look.dark {
            // Deep sapphire top-left, ocean-teal top-right, midnight-indigo bottom-left,
            // violet-slate bottom-right (subtle at ~20% glass opacity, never flat gray).
            bilerp_rgb([38, 72, 128], [22, 66, 92], [34, 30, 78], [68, 36, 98], u, t)
        } else {
            // Crystal ice-cyan top-left, aqua-mint top-right, soft lavender bottom-left,
            // pale rose-pearl bottom-right.
            bilerp_rgb([192, 228, 255], [206, 246, 252], [218, 208, 255], [252, 214, 240], u, t)
        }
    } else {
        let base = look.tint;
        let cool_hi = mix(base, [202, 236, 255], if look.dark { 0.28 } else { 0.30 });
        let aqua_tr = mix(base, [196, 244, 252], if look.dark { 0.20 } else { 0.24 });
        let deep_bl = mix(base, if look.dark { [18, 20, 54] } else { [212, 204, 250] }, 0.26);
        let warm_br = mix(base, if look.dark { [62, 30, 86] } else { [248, 210, 238] }, 0.26);
        bilerp_rgb(cool_hi, aqua_tr, deep_bl, warm_br, u, t)
    }
}

/// Subtle chromatic dispersion along the thick glass edge: cool ice-cyan where light
/// enters from the upper left, shifting toward pale lavender-opal on the exit side.
fn prism_edge_color(normal: (f32, f32), u: f32, t: f32, dark: bool) -> [u8; 3] {
    let sweep = (0.5 + 0.35 * (normal.0 * 0.7 + normal.1 * 0.7) + 0.15 * (u + t - 1.0)).clamp(0.0, 1.0);
    let cool = if dark { [164, 228, 255] } else { [184, 234, 255] };
    let mid = [250, 253, 255];
    let warm = if dark { [218, 186, 255] } else { [232, 204, 255] };
    if sweep < 0.5 {
        mix(cool, mid, sweep * 2.0)
    } else {
        mix(mid, warm, (sweep - 0.5) * 2.0)
    }
}

/// Apple Liquid Glass over `px`: a clear multi-tone optical body (clearest at the center,
/// richer near the curved rim), subtle inner refraction depth, chromatic-dispersion edge
/// band, curved top specular gloss with a faint diagonal sheen, bottom caustic bounce,
/// and a crisp specular rim with opposite-corner exit glint.
fn liquid_glass_px(mut px: u32, l: &LiquidLight) -> u32 {
    let look = l.look;
    let (cov, u, t) = (l.cov, l.u, l.t);
    let depth = (-l.d).max(0.0);
    let hl = look.highlight;
    let band = (1.0 - smoothstep(0.0, l.edge, depth)).powf(1.75);

    // Optical body: multi-tone crystal tint, clearer in the center and slightly denser at the thick edge.
    if look.tint_alpha > 0.0 {
        let base = liquid_body_color(look, u, t);
        let lift = if look.dark { 0.14 } else { 0.08 } * hl;
        let body = mix(base, [242, 249, 255], lift * (1.0 - t));
        let optical_density = 0.78 + 0.22 * band;
        px = blend_px(px, color(body, look.tint_alpha * optical_density * cov));
    }

    // Subtle inner depth shadow just inside the lower/right rim to give rounded glass thickness.
    let inner_dip = smoothstep(l.scale, l.edge * 0.55, depth) * (1.0 - smoothstep(l.edge * 0.55, l.edge * 1.15, depth));
    let shadow_bias = (0.35 + 0.65 * (0.4 * u + 0.6 * t)).clamp(0.0, 1.0);
    let dip_a = inner_dip * shadow_bias * hl * if look.dark { 0.09 } else { 0.06 };
    if dip_a > 0.0 {
        let dip_rgb = if look.dark { [6, 10, 22] } else { [36, 48, 80] };
        px = blend_px(px, color(dip_rgb, dip_a * cov));
    }

    // Refractive meniscus band along the thick edge, tinted with subtle chromatic dispersion.
    let prism = prism_edge_color(l.normal, u, t, look.dark);
    let band_a = band * hl * if look.dark { 0.20 } else { 0.28 };
    px = blend_px(px, color(prism, band_a * cov));

    // Curved top specular gloss.
    let gloss = (1.0 - t / 0.46).max(0.0).powf(2.1) * hl * if look.dark { 0.18 } else { 0.28 };
    let gloss_rgb = mix([236, 247, 255], [255, 255, 255], 1.0 - u * 0.45);
    px = blend_px(px, color(gloss_rgb, gloss * cov));

    // Soft diagonal liquid shimmer across the curved pane.
    let diag = 1.0 - ((u * 0.55 + t * 0.75 - 0.34).abs() / 0.34).clamp(0.0, 1.0);
    let sheen = diag * diag * (1.0 - t * 0.45) * hl * if look.dark { 0.08 } else { 0.11 };
    if sheen > 0.0 {
        px = blend_px(px, color([236, 248, 255], sheen * cov));
    }

    // Caustic light refracted through the glass and bouncing up from the bottom curve.
    let bounce = smoothstep(0.66, 1.0, t) * (0.35 + 0.65 * band) * hl * if look.dark { 0.20 } else { 0.26 };
    if bounce > 0.0 {
        let caustic_rgb = mix([172, 234, 255], [228, 198, 255], u);
        px = blend_px(px, color(caustic_rgb, bounce * cov));
    }

    // Primary specular rim + opposite-corner exit glint, with dispersion near grazing angles.
    let (lx, ly) = (-0.45f32, -0.89f32);
    let facing = l.normal.0 * lx + l.normal.1 * ly;
    let entry = facing.max(0.0).powf(1.45);
    let exit = (-facing).max(0.0).powf(1.9);
    let spec = (0.24 + 0.76 * entry + 0.52 * exit).min(1.0);
    let rim_rgb = mix(prism, [255, 255, 255], (entry * 0.72 + 0.22).clamp(0.0, 1.0));
    let rim_w = (1.25 * l.scale).max(1.0);
    let rim = (coverage(l.d) - coverage(l.d + rim_w)).max(0.0);
    px = blend_px(px, color(rim_rgb, rim * look.border * spec));

    // Inner bevel highlight right inside the rim (rounded glass shoulder).
    let inner = (coverage(l.d + rim_w) - coverage(l.d + rim_w * 2.8)).max(0.0);
    px = blend_px(px, color(prism, inner * look.border * spec * 0.34));

    // Fine outer hairline to keep the glass silhouette crisp against any wallpaper.
    let outer = (coverage(l.d - rim_w) - coverage(l.d)).max(0.0);
    let outer_a = if look.dark { 0.14 } else { 0.22 };
    px = blend_px(px, color([10, 14, 24], outer * look.border * outer_a));
    px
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
        tint_alpha: if dark { 0.50 } else { 0.48 },
        highlight: 0.88,
        border: 0.85,
        shadow: 0.0,
        dark,
    };
    let sdf = |x: f32, y: f32| shape_sdf(IconShape::Rounded, x, y, c, c, h, corner);
    let plate_bmp = Bitmap::from_fn(px, px, |x, y| {
        let d = sdf(x, y);
        let cov = coverage(d);
        if cov <= 0.0 {
            return 0;
        }
        let u = ((x - (c - h)) / (2.0 * h)).clamp(0.0, 1.0);
        let t = ((y - (c - h)) / (2.0 * h)).clamp(0.0, 1.0);
        let normal = sdf_normal(&sdf, x, y);
        let light = LiquidLight { d, cov, u, t, normal, edge: h * 0.36, scale: (n / 48.0).max(1.0), look: &look };
        liquid_glass_px(0, &light)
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
}
