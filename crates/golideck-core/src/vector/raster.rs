//! Scanline fill, distance-field stroke, and premultiplied RGBA compositing.

use std::ops::Range;

use super::Cap;
use super::path::SubPath;

/// Shared by every paint in one document. Charge before entering costly pixel loops.
pub(super) struct RenderBudget(pub(super) usize);

impl RenderBudget {
    fn charge(&mut self, units: usize) -> Option<()> {
        self.0 = self.0.checked_sub(units)?;
        Some(())
    }
}

/// Clipped device-space bounds of a paint, including any stroke padding.
pub(super) struct Bounds {
    x: Range<usize>,
    y: Range<usize>,
}

impl Bounds {
    fn new(
        points: impl Iterator<Item = (f32, f32)>,
        w: usize,
        h: usize,
        pad: f32,
        budget: &mut RenderBudget,
    ) -> Option<Self> {
        let (mut left, mut top) = (f32::MAX, f32::MAX);
        let (mut right, mut bottom) = (f32::MIN, f32::MIN);
        for (x, y) in points {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        let x = clipped_range(left, right, pad, w);
        let y = clipped_range(top, bottom, pad, h);
        budget.charge(x.len().checked_mul(y.len())?)?;
        Some(Self { x, y })
    }

    /// Only these pixels can have changed. Reset them as we composite so the
    /// shared coverage mask is clean for the next paint, even when bounds overlap.
    pub(super) fn composite(self, out: &mut [u8], cov: &mut [f32], w: usize, rgb: [u8; 3], alpha: f32) {
        if self.x.is_empty() {
            return;
        }
        for y in self.y {
            let start = y * w + self.x.start;
            let end = y * w + self.x.end;
            composite_row(&mut out[start * 4..end * 4], &mut cov[start..end], rgb, alpha);
        }
    }
}

fn clipped_range(lo: f32, hi: f32, pad: f32, limit: usize) -> Range<usize> {
    ((lo - pad).floor() as usize).min(limit)..((hi + pad).ceil() as usize).min(limit)
}

/// Coverage (0..1) of the filled shape, per pixel.
pub(super) fn fill_coverage(
    subs: &[SubPath],
    w: usize,
    h: usize,
    even_odd: bool,
    cov: &mut [f32],
    budget: &mut RenderBudget,
) -> Option<Bounds> {
    struct Edge {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        dir: i32,
    }
    let mut edges = Vec::new();
    for s in subs {
        let n = s.pts.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let a = s.pts[i];
            let b = s.pts[(i + 1) % n];
            if (a.1 - b.1).abs() < 1e-9 {
                continue;
            }
            let (dir, (x0, y0), (x1, y1)) = if a.1 < b.1 { (1, a, b) } else { (-1, b, a) };
            edges.push(Edge { x0, y0, x1, y1, dir });
        }
    }
    let points = edges.iter().flat_map(|e| [(e.x0, e.y0), (e.x1, e.y1)]);
    let bounds = Bounds::new(points, w, h, 0.0, budget)?;
    if bounds.x.is_empty() || bounds.y.is_empty() {
        return Some(bounds);
    }
    const SS: usize = 5;
    let samples = bounds.y.len().checked_mul(SS)?;
    budget.charge(samples.checked_mul(bounds.x.len() + edges.len())?)?;
    let mut xs: Vec<(f32, i32)> = Vec::new();
    for y in bounds.y.clone() {
        let row = &mut cov[y * w..(y + 1) * w];
        for s in 0..SS {
            let sy = y as f32 + (s as f32 + 0.5) / SS as f32;
            xs.clear();
            for e in &edges {
                if sy >= e.y0 && sy < e.y1 {
                    let t = (sy - e.y0) / (e.y1 - e.y0);
                    let x = e.x0 + (e.x1 - e.x0) * t;
                    if x.is_finite() {
                        xs.push((x, e.dir));
                    }
                }
            }
            if xs.len() < 2 {
                continue;
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for k in 0..xs.len() - 1 {
                wind += xs[k].1;
                let inside = if even_odd { wind % 2 != 0 } else { wind != 0 };
                if !inside {
                    continue;
                }
                let xa = xs[k].0.max(bounds.x.start as f32);
                let xb = xs[k + 1].0.min(bounds.x.end as f32);
                if xb <= xa {
                    continue;
                }
                let (ia, ib) = (xa.floor() as usize, (xb.ceil() as usize).min(w));
                for (px, slot) in row.iter_mut().enumerate().take(ib).skip(ia) {
                    let c = (xb.min(px as f32 + 1.0) - xa.max(px as f32)).clamp(0.0, 1.0);
                    *slot += c;
                }
            }
        }
        for c in &mut row[bounds.x.clone()] {
            *c = (*c / SS as f32).min(1.0);
        }
    }
    Some(bounds)
}

/// Coverage of the stroked outline: distance to the polyline, so joins are round.
pub(super) fn stroke_coverage(
    subs: &[SubPath],
    w: usize,
    h: usize,
    width: f32,
    cap: Cap,
    cov: &mut [f32],
    budget: &mut RenderBudget,
) -> Option<Bounds> {
    let r = width * 0.5;
    let (r_draw, alpha) = if width < 1.0 {
        (0.5, width.max(0.0))
    } else {
        (r, 1.0)
    };
    let pad = r_draw + 1.0;
    let points = subs.iter().flat_map(|s| s.pts.iter().copied());
    let bounds = Bounds::new(points, w, h, pad, budget)?;
    if bounds.x.is_empty() || bounds.y.is_empty() {
        return Some(bounds);
    }
    for s in subs {
        let mut pts = s.pts.clone();
        if s.closed && pts.len() > 1 && pts.first() != pts.last() {
            pts.push(pts[0]);
        }
        let n = pts.len();
        if n == 0 {
            continue;
        }
        let segs: Vec<((f32, f32), (f32, f32))> = if n == 1 {
            vec![(pts[0], pts[0])]
        } else {
            (0..n - 1).map(|i| (pts[i], pts[i + 1])).collect()
        };
        let last = segs.len() - 1;
        for (k, &(a, b)) in segs.iter().enumerate() {
            let open_start = !s.closed && k == 0;
            let open_end = !s.closed && k == last;
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 1e-6 {
                (dx / len, dy / len)
            } else {
                (1.0, 0.0)
            };
            let ext0 = if open_start && cap == Cap::Square {
                r_draw
            } else {
                0.0
            };
            let ext1 = if open_end && cap == Cap::Square {
                r_draw
            } else {
                0.0
            };
            let flat0 = open_start && cap != Cap::Round;
            let flat1 = open_end && cap != Cap::Round;
            if len < 1e-6 && cap == Cap::Butt && !s.closed {
                continue;
            }
            let xs = clipped_range(a.0.min(b.0), a.0.max(b.0), pad, w);
            let ys = clipped_range(a.1.min(b.1), a.1.max(b.1), pad, h);
            if xs.is_empty() || ys.is_empty() {
                continue;
            }
            budget.charge(xs.len().checked_mul(ys.len())?)?;
            for y in ys {
                let py = y as f32 + 0.5;
                for x in xs.clone() {
                    let px = x as f32 + 0.5;
                    let (qx, qy) = (px - a.0, py - a.1);
                    let t = qx * ux + qy * uy;
                    let perp = (qx * uy - qy * ux).abs();
                    let c = if (flat0 && t < 0.0) || (flat1 && t > len) {
                        let over = if t < 0.0 { -t - ext0 } else { t - len - ext1 };
                        (r_draw - perp + 0.5).clamp(0.0, 1.0) * (0.5 - over).clamp(0.0, 1.0)
                    } else {
                        let d = if t < 0.0 {
                            (qx * qx + qy * qy).sqrt()
                        } else if t > len {
                            ((px - b.0).powi(2) + (py - b.1).powi(2)).sqrt()
                        } else {
                            perp
                        };
                        (r_draw - d + 0.5).clamp(0.0, 1.0)
                    };
                    if c > 0.0 {
                        let o = &mut cov[y * w + x];
                        *o = o.max(c * alpha);
                    }
                }
            }
        }
    }
    Some(bounds)
}

/// Source-over of a coverage mask in one color onto premultiplied RGBA.
fn composite_row(out: &mut [u8], cov: &mut [f32], rgb: [u8; 3], alpha: f32) {
    for (i, slot) in cov.iter_mut().enumerate() {
        let c = std::mem::take(slot);
        if c <= 0.0 {
            continue;
        }
        let a = (c * alpha).clamp(0.0, 1.0);
        let p = &mut out[i * 4..i * 4 + 4];
        let inv = 1.0 - a;
        for k in 0..3 {
            p[k] = (rgb[k] as f32 * a + p[k] as f32 * inv)
                .round()
                .min(255.0) as u8;
        }
        p[3] = (255.0 * a + p[3] as f32 * inv).round().min(255.0) as u8;
    }
}
