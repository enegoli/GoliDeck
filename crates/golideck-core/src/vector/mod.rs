//! A small, bounded SVG renderer for icons (zero `unsafe`, zero Win32 dependencies).

mod path;
mod raster;
mod xml;

use path::shape;
use raster::{RenderBudget, fill_coverage, stroke_coverage};
use xml::{Nums, TagKind, gradient_colors, parse_len, tokenize};

const MAX_SVG_DEPTH: usize = 64;
const MAX_SHAPE_OPS: usize = 2_048;
// Pixel visits and scanline edge checks, across all shapes in one icon.
const MAX_RASTER_WORK: usize = 96 * 1024 * 1024;

/// Premultiplied RGBA image buffer (shared with Win32 image loader).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Paint {
    None,
    Color([u8; 3]),
    Current,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Cap {
    Butt,
    Round,
    Square,
}

/// Affine transform: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrix {
    pub(crate) a: f32,
    pub(crate) b: f32,
    pub(crate) c: f32,
    pub(crate) d: f32,
    pub(crate) e: f32,
    pub(crate) f: f32,
}

impl Matrix {
    pub(crate) const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };
    pub(crate) fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
    pub(crate) fn then(&self, m: &Matrix) -> Matrix {
        Matrix {
            a: self.a * m.a + self.c * m.b,
            b: self.b * m.a + self.d * m.b,
            c: self.a * m.c + self.c * m.d,
            d: self.b * m.c + self.d * m.d,
            e: self.a * m.e + self.c * m.f + self.e,
            f: self.b * m.e + self.d * m.f + self.f,
        }
    }
    pub(crate) fn scale_factor(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Style {
    pub(crate) fill: Paint,
    pub(crate) stroke: Paint,
    pub(crate) fill_opacity: f32,
    pub(crate) stroke_opacity: f32,
    pub(crate) opacity: f32,
    pub(crate) stroke_width: f32,
    pub(crate) cap: Cap,
    pub(crate) even_odd: bool,
    pub(crate) xf: Matrix,
    pub(crate) hidden: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            fill: Paint::Color([0, 0, 0]),
            stroke: Paint::None,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            opacity: 1.0,
            stroke_width: 1.0,
            cap: Cap::Butt,
            even_odd: false,
            xf: Matrix::IDENTITY,
            hidden: false,
        }
    }
}

const SKIPPED: [&str; 14] = [
    "defs",
    "clipPath",
    "mask",
    "symbol",
    "title",
    "desc",
    "style",
    "metadata",
    "pattern",
    "linearGradient",
    "radialGradient",
    "filter",
    "text",
    "marker",
];

/// Renders an SVG into a `px` x `px` image (premultiplied RGBA), fitted and centered.
/// `color` is used for `currentColor` (black when `None`).
pub fn render_svg(svg: &str, px: u32, color: Option<[u8; 3]>) -> Option<Rgba> {
    render_with_budget(svg, px, color, RenderBudget(MAX_RASTER_WORK))
}

fn render_with_budget(
    svg: &str,
    px: u32,
    color: Option<[u8; 3]>,
    mut budget: RenderBudget,
) -> Option<Rgba> {
    let tags = tokenize(svg);
    let root = tags
        .iter()
        .find(|t| t.name == "svg" && t.kind != TagKind::Close)?;
    let vb: Vec<f32> = root
        .get("viewBox")
        .map(|v| {
            let mut n = Nums::new(v);
            std::iter::from_fn(|| n.number()).take(4).collect()
        })
        .unwrap_or_default();
    let (vx, vy, vw, vh) = if vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0 {
        (vb[0], vb[1], vb[2], vb[3])
    } else {
        let w = root
            .get("width")
            .and_then(parse_len)
            .filter(|v| *v > 0.0)
            .unwrap_or(24.0);
        let h = root
            .get("height")
            .and_then(parse_len)
            .filter(|v| *v > 0.0)
            .unwrap_or(w);
        (0.0, 0.0, w, h)
    };
    let size = px.clamp(1, 2048) as usize;
    let k = size as f32 / vw.max(vh);
    let base = Matrix {
        a: k,
        b: 0.0,
        c: 0.0,
        d: k,
        e: -vx * k + (size as f32 - vw * k) * 0.5,
        f: -vy * k + (size as f32 - vh * k) * 0.5,
    };
    let gradients = gradient_colors(&tags);
    let current = color.unwrap_or([0, 0, 0]);
    let mut out = vec![0u8; size * size * 4];
    let mut cov = vec![0f32; size * size];
    let mut drawn = false;

    let mut stack: Vec<(String, Style, bool)> = Vec::new();
    let mut root_seen = false;
    let mut shape_ops = 0usize;
    for t in &tags {
        if t.kind == TagKind::Close {
            if let Some(pos) = stack.iter().rposition(|(n, _, _)| *n == t.name) {
                stack.truncate(pos);
            }
            continue;
        }
        let (parent, parent_skip) = match stack.last() {
            Some((_, s, skip)) => (s.clone(), *skip),
            None => (
                Style {
                    xf: base,
                    ..Style::default()
                },
                false,
            ),
        };
        let skip = parent_skip
            || stack.len() >= MAX_SVG_DEPTH
            || SKIPPED.contains(&t.name.as_str())
            || (t.name == "svg" && root_seen);
        if t.name == "svg" {
            root_seen = true;
        }
        let style = if skip {
            parent
        } else {
            parent.child(t, &gradients)
        };
        if !skip && !style.hidden && shape_ops < MAX_SHAPE_OPS
            && let Some(subs) = shape(t, style.xf) {
                shape_ops += 1;
                let resolve = |p: Paint| match p {
                    Paint::None => None,
                    Paint::Color(c) => Some(c),
                    Paint::Current => Some(current),
                };
                if let Some(rgb) = resolve(style.fill) {
                    let a = style.fill_opacity * style.opacity;
                    if a.is_finite() && a > 0.0 {
                        let bounds = fill_coverage(&subs, size, size, style.even_odd, &mut cov, &mut budget)?;
                        bounds.composite(&mut out, &mut cov, size, rgb, a);
                        drawn = true;
                    }
                }
                if let Some(rgb) = resolve(style.stroke) {
                    let a = style.stroke_opacity * style.opacity;
                    let wdt = (style.stroke_width * style.xf.scale_factor()).min(size as f32 * 2.0);
                    if a.is_finite() && a > 0.0 && wdt.is_finite() && wdt > 0.0 {
                        let bounds = stroke_coverage(&subs, size, size, wdt, style.cap, &mut cov, &mut budget)?;
                        bounds.composite(&mut out, &mut cov, size, rgb, a);
                        drawn = true;
                    }
                }
            }
        if t.kind == TagKind::Open && stack.len() < MAX_SVG_DEPTH {
            stack.push((t.name.clone(), style, skip));
        }
    }
    drawn.then_some(Rgba {
        width: size as u32,
        height: size as u32,
        pixels: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(img: &Rgba, x: usize, y: usize) -> u8 {
        img.pixels[(y * img.width as usize + x) * 4 + 3]
    }

    #[test]
    fn strokes_share_one_document_budget() {
        let line = r#"<path fill="none" stroke="black" stroke-width="20" d="M0 0L10 10"/>"#;
        let render = |paths: &str| {
            let svg = format!(r#"<svg viewBox="0 0 10 10">{paths}</svg>"#);
            render_with_budget(&svg, 10, None, RenderBudget(200))
        };
        assert!(render(line).is_some());
        assert!(render(&line.repeat(2)).is_none());
    }

    #[test]
    fn narrow_full_height_shapes_fit_the_document_budget() {
        let mut svg = String::from(r#"<svg viewBox="0 0 1024 1024">"#);
        for x in (0..1024).step_by(32) {
            svg.push_str(&format!(r#"<rect x="{x}" width="1" height="1024"/>"#));
        }
        svg.push_str("</svg>");
        let img = render_svg(&svg, 1024, None).unwrap();
        assert_eq!(alpha(&img, 0, 0), 255);
        assert_eq!(alpha(&img, 992, 1023), 255);
        assert_eq!(alpha(&img, 993, 1023), 0);
    }

    #[test]
    fn fills_charge_both_pixels_and_scanline_edge_checks() {
        let svg = r#"<svg viewBox="0 0 10 10"><rect width="10" height="10"/></svg>"#;
        // 100 composite pixels + 10 rows * 5 samples * (10 pixels + 2 edges).
        assert!(render_with_budget(svg, 10, None, RenderBudget(700)).is_some());
        assert!(render_with_budget(svg, 10, None, RenderBudget(699)).is_none());
    }

    #[test]
    fn clipped_stroke_does_not_leave_coverage_for_the_next_fill() {
        let svg = r#"<svg viewBox="0 0 100 100">
            <path fill="none" stroke="red" stroke-width="2" d="M97 50H105"/>
            <rect x="98.5" y="49" width="2" height="2" fill="blue" opacity="0.5"/>
        </svg>"#;
        let img = render_with_budget(svg, 100, None, RenderBudget(200)).unwrap();
        let pixel = |x: usize, y: usize| &img.pixels[(y * 100 + x) * 4..(y * 100 + x + 1) * 4];
        assert_eq!(pixel(97, 50), [255, 0, 0, 255]);
        assert_eq!(pixel(98, 50), [191, 0, 64, 255]);
        assert_eq!(pixel(99, 50), [128, 0, 128, 255]);
        assert_eq!(alpha(&img, 99, 51), 0);
    }

    #[test]
    fn fills_a_square() {
        let svg = r##"<svg viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></svg>"##;
        let img = render_svg(svg, 10, None).unwrap();
        assert_eq!(alpha(&img, 5, 5), 255);
        assert_eq!(alpha(&img, 0, 0), 0);
        assert_eq!(img.pixels[(5 * 10 + 5) * 4], 255);
    }

    #[test]
    fn current_color_and_strokes() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 12h16"/></g></svg>"#;
        let img = render_svg(svg, 24, Some([0, 255, 0])).unwrap();
        let i = (12 * 24 + 12) * 4;
        assert!(img.pixels[i + 3] > 200);
        assert!(img.pixels[i + 1] > 200 && img.pixels[i] < 30);
        assert_eq!(alpha(&img, 12, 3), 0);
    }

    #[test]
    fn even_odd_hole() {
        let svg = r#"<svg viewBox="0 0 20 20"><path fill-rule="evenodd" d="M0 0h20v20H0z M5 5h10v10H5z"/></svg>"#;
        let img = render_svg(svg, 20, None).unwrap();
        assert_eq!(alpha(&img, 10, 10), 0);
        assert_eq!(alpha(&img, 2, 2), 255);
    }

    #[test]
    fn compact_numbers_and_arcs() {
        let svg = r#"<svg viewBox="0 0 24 24"><path d="M12 2a10 10 0 110 20 10 10 0 010-20z"/></svg>"#;
        let img = render_svg(svg, 24, None).unwrap();
        assert_eq!(alpha(&img, 12, 12), 255);
        assert!(alpha(&img, 1, 1) < 10);
        let mut n = Nums::new("1.5.5-2e1");
        assert_eq!(n.number(), Some(1.5));
        assert_eq!(n.number(), Some(0.5));
        assert_eq!(n.number(), Some(-20.0));
    }

    #[test]
    fn transforms_and_circles() {
        let svg = r#"<svg width="10" height="10"><g transform="translate(5 5)"><circle r="3" fill="black"/></g></svg>"#;
        let img = render_svg(svg, 10, None).unwrap();
        assert_eq!(alpha(&img, 5, 5), 255);
        assert_eq!(alpha(&img, 0, 0), 0);
    }

    #[test]
    fn hidden_and_broken_input() {
        assert!(render_svg("not svg", 16, None).is_none());
        assert!(
            render_svg(
                r#"<svg viewBox="0 0 10 10"><path d="M0 0 L x"/></svg>"#,
                16,
                None
            )
            .is_none()
        );
        let svg = r#"<svg viewBox="0 0 10 10"><defs><path id="p" d="M0 0h10v10H0z"/></defs></svg>"#;
        assert!(render_svg(svg, 10, None).is_none());
    }

    #[test]
    fn security_multibyte_hex_color_does_not_panic() {
        // "#ああ" has UTF-8 byte length 6; slicing &h[0..2] would panic without is_ascii check.
        let svg = r##"<svg viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="#ああ"/></svg>"##;
        let _ = render_svg(svg, 16, None);
    }

    #[test]
    fn security_deep_nesting_and_extreme_transform_are_bounded() {
        let mut svg = String::from(r#"<svg viewBox="0 0 10 10">"#);
        for _ in 0..200 {
            svg.push_str(r#"<g transform="scale(1e20)">"#);
        }
        svg.push_str(r#"<rect x="0" y="0" width="10" height="10" stroke="black" stroke-width="1e9"/>"#);
        for _ in 0..200 {
            svg.push_str("</g>");
        }
        svg.push_str("</svg>");
        let _ = render_svg(&svg, 32, None);
    }
}
