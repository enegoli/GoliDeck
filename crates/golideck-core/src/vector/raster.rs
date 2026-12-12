//! Scanline fill, distance-field stroke, and premultiplied RGBA compositing.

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

/// Coverage (0..1) of the filled shape, per pixel.
pub(super) fn fill_coverage(
    subs: &[SubPath],
    w: usize,
    h: usize,
    even_odd: bool,
    cov: &mut [f32],
    budget: &mut RenderBudget,
) -> Option<()> {
    budget.charge(cov.len())?;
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
    if edges.is_empty() {
        return Some(());
    }
    let ymin = edges
        .iter()
        .map(|e| e.y0)
        .fold(f32::MAX, f32::min)
        .floor()
        .clamp(0.0, h as f32) as usize;
    let ymax = (edges
        .iter()
        .map(|e| e.y1)
        .fold(f32::MIN, f32::max)
        .ceil()
        .clamp(0.0, h as f32) as usize)
        .min(h);
    const SS: usize = 5;
    budget.charge((ymax - ymin).checked_mul(SS)?.checked_mul(w + edges.len())?)?;
    let mut xs: Vec<(f32, i32)> = Vec::new();
    let mut row = vec![0f32; w + 1];
    for y in ymin..ymax {
        row.iter_mut().for_each(|v| *v = 0.0);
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
                let (xa, xb) = (xs[k].0.max(0.0), xs[k + 1].0.min(w as f32));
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
        let line = &mut cov[y * w..(y + 1) * w];
        for (o, r) in line.iter_mut().zip(row.iter()) {
            *o = (*o + r / SS as f32).min(1.0);
        }
    }
    Some(())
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
) -> Option<()> {
    budget.charge(cov.len())?;
    let r = width * 0.5;
    let (r_draw, alpha) = if width < 1.0 {
        (0.5, width.max(0.0))
    } else {
        (r, 1.0)
    };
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
            let pad = r_draw + 1.0;
            let x0 = ((a.0.min(b.0) - pad).floor().clamp(0.0, w as f32)) as usize;
            let y0 = ((a.1.min(b.1) - pad).floor().clamp(0.0, h as f32)) as usize;
            let x1 = ((a.0.max(b.0) + pad).ceil().clamp(0.0, w as f32) as usize).min(w);
            let y1 = ((a.1.max(b.1) + pad).ceil().clamp(0.0, h as f32) as usize).min(h);
            budget.charge((x1 - x0) * (y1 - y0))?;
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                for x in x0..x1 {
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
    Some(())
}

/// Source-over of a coverage mask in one color onto premultiplied RGBA.
pub(crate) fn composite(out: &mut [u8], cov: &[f32], rgb: [u8; 3], alpha: f32) {
    for (i, &c) in cov.iter().enumerate() {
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
