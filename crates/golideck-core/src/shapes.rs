//! Pure signed distance functions and geometry helpers for icon plates.

use crate::config::{IconShape, IconStyle};

/// Signed distance (px, negative inside) from (x, y) to a shape centered at (cx, cy)
/// whose bounding square has the half size `h`. `corner` is the radius of rounded
/// shapes as a fraction of the size (0..=0.5).
pub fn shape_sdf(
    shape: IconShape,
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    h: f32,
    corner: f32,
) -> f32 {
    let (px, py) = (x - cx, y - cy);
    let rounded_box = |hw: f32, hh: f32, r: f32| {
        let r = r.clamp(0.0, hw.min(hh));
        let qx = px.abs() - (hw - r);
        let qy = py.abs() - (hh - r);
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
    };
    match shape {
        IconShape::None | IconShape::Square => rounded_box(h, h, h * 0.04),
        IconShape::Rounded => rounded_box(h, h, h * 2.0 * corner.clamp(0.0, 0.5)),
        IconShape::Circle => (px * px + py * py).sqrt() - h,
        IconShape::Squircle => {
            // Superellipse |x|^n + |y|^n = h^n, distance normalized by the gradient.
            let n = 5.0f32;
            let (ax, ay) = (px.abs() / h, py.abs() / h);
            let f = (ax.powf(n) + ay.powf(n)).powf(1.0 / n);
            if f < 1e-4 {
                return -h;
            }
            let gx = ax.powf(n - 1.0) / f.powf(n - 1.0);
            let gy = ay.powf(n - 1.0) / f.powf(n - 1.0);
            let g = (gx * gx + gy * gy).sqrt().max(0.5);
            (f - 1.0) * h / g
        }
        IconShape::Hexagon => {
            // Pointy-top regular hexagon with slightly rounded corners.
            let round = h * 0.08;
            let r = h * 0.866 - round; // inradius of the flat-sided direction
            let (kx, ky, kz) = (-0.866_025_4f32, 0.5f32, 0.577_350_3f32);
            let (mut qx, mut qy) = (py.abs(), px.abs()); // swapped: points up and down
            let d = (kx * qx + ky * qy).min(0.0);
            qx -= 2.0 * d * kx;
            qy -= 2.0 * d * ky;
            qx -= qx.clamp(-kz * r, kz * r);
            qy -= r;
            (qx * qx + qy * qy).sqrt() * qy.signum() - round
        }
        IconShape::Diamond => {
            let round = h * 0.1;
            (px.abs() + py.abs() - (h - round * 1.414)) * std::f32::consts::FRAC_1_SQRT_2 - round
        }
    }
}

/// Linear edge coverage (0..=1) for signed distance `d`.
#[inline]
pub fn coverage(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Monotonic inward refraction displacement (px) at distance `depth` inside a rounded
/// glass bevel of width `band`.
///
/// The resulting sample coordinate `depth + bevel_bend(depth, band, live)` is
/// monotonically non-decreasing across `0..=band` (preventing fold-over / mirror
/// inversion artifacts at the rim) and meets the flat center (`depth >= band`) with
/// zero displacement and zero slope.
#[inline]
pub fn bevel_bend(depth: f32, band: f32, live: bool) -> f32 {
    if !depth.is_finite() || !band.is_finite() || band <= 0.0 || depth <= 0.0 || depth >= band {
        return 0.0;
    }
    let u = depth / band;
    if live {
        // s_sample(u) = band * (0.80 + 0.20 * u^5), ds_sample/d(depth) = u^4 >= 0.
        let u2 = u * u;
        band * (0.80 - u + 0.20 * u2 * u2 * u)
    } else {
        // Gentle C1 bevel for static dock-under-icon bending: max slope <= 1.0.
        let amp = (band * 0.5).min(10.0);
        let t = 1.0 - u;
        amp * t * t
    }
}

/// Schlick Fresnel reflection weight for glass (n ≈ 1.5, F0 = 0.04) across a curved
/// bevel where `z = 0` at the outer rim (grazing) and `z = 1` on the flat center.
#[inline]
pub fn fresnel_weight(z: f32) -> f32 {
    if !z.is_finite() {
        return 0.04;
    }
    let z = z.clamp(0.0, 1.0);
    let tilt = 1.0 - z;
    let nz = (1.0 - tilt * tilt).max(0.0).sqrt();
    let m = 1.0 - nz;
    let m2 = m * m;
    0.04 + 0.96 * m2 * m2 * m
}

/// Where the plate lies in a composed icon, as fractions of its size: center x, center
/// y and half size (it is made smaller to leave room for the shadow).
pub fn plate_frame(style: &IconStyle) -> (f32, f32, f32) {
    let inset = if style.shadow { 0.06 } else { 0.0 };
    (0.5, 0.5 - inset * 0.4, 0.5 - inset)
}

/// Coverage (0..=1) of the plate of an icon composed into the square `dst`, at the
/// device pixel center (x, y).
pub fn plate_coverage(
    style: &IconStyle,
    dst_left: f32,
    dst_top: f32,
    size: f32,
    x: f32,
    y: f32,
) -> f32 {
    let (fx, fy, fh) = plate_frame(style);
    let d = shape_sdf(
        style.shape,
        x,
        y,
        dst_left + fx * size,
        dst_top + fy * size,
        fh * size,
        style.corner as f32 / 100.0,
    );
    coverage(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_have_inside_and_outside() {
        for shape in IconShape::ALL {
            let center = shape_sdf(shape, 50.0, 50.0, 50.0, 50.0, 40.0, 0.22);
            let far = shape_sdf(shape, 99.0, 99.0, 50.0, 50.0, 40.0, 0.22);
            assert!(center < 0.0, "{shape:?} center {center}");
            assert!(far > 0.0, "{shape:?} corner {far}");
            let top = shape_sdf(shape, 50.0, 10.0, 50.0, 50.0, 40.0, 0.22);
            assert!(top.abs() < 6.0, "{shape:?} top {top}");
        }
    }

    #[test]
    fn plate_coverage_matches_the_drawn_plate() {
        let style = IconStyle {
            shape: IconShape::Circle,
            shadow: false,
            ..IconStyle::default()
        };
        assert!(plate_coverage(&style, 10.0, 20.0, 64.0, 42.0, 52.0) > 0.99);
        assert!(plate_coverage(&style, 10.0, 20.0, 64.0, 11.0, 21.0) < 0.01);
    }

    #[test]
    fn bevel_bend_is_monotonic_bounded_and_safe() {
        for live in [false, true] {
            for band in [0.0, -4.0, 1.0, 14.0, 36.0, f32::NAN] {
                assert_eq!(bevel_bend(0.0, band, live), 0.0);
                assert_eq!(bevel_bend(-2.0, band, live), 0.0);
                if band.is_finite() && band > 0.0 {
                    assert_eq!(bevel_bend(band, band, live), 0.0);
                    assert_eq!(bevel_bend(band + 5.0, band, live), 0.0);
                    let mut prev_sample = 0.0f32;
                    for step in 1..=200 {
                        let depth = band * (step as f32 / 200.0);
                        let bend = bevel_bend(depth, band, live);
                        assert!(bend.is_finite() && bend >= 0.0);
                        let sample = depth + bend;
                        assert!(
                            sample + 1e-4 >= prev_sample,
                            "fold-over at depth={depth}, band={band}, live={live}: {sample} < {prev_sample}"
                        );
                        assert!(sample <= band + 1e-4, "sample {sample} exceeded band {band}");
                        prev_sample = sample;
                    }
                } else {
                    assert_eq!(bevel_bend(1.0, band, live), 0.0);
                }
            }
        }
    }

    #[test]
    fn fresnel_weight_matches_glass_boundary_values() {
        assert!((fresnel_weight(1.0) - 0.04).abs() < 1e-5);
        assert!((fresnel_weight(0.0) - 1.0).abs() < 1e-5);
        // nz = 0.5 occurs when 1 - (1 - z)^2 = 0.25 => 1 - z = sqrt(0.75)
        let z_half = 1.0 - 0.75f32.sqrt();
        assert!((fresnel_weight(z_half) - 0.07).abs() < 1e-4);
        assert!(fresnel_weight(f32::NAN).is_finite());
    }
}
