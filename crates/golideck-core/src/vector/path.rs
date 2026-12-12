//! SVG path/shape flattening into bounded device-space polylines.

use super::Matrix;
use super::xml::{Nums, Tag, parse_len};

const MAX_PATH_POINTS: usize = 50_000;
const MAX_PATH_SUBPATHS: usize = 4_096;

#[derive(Default)]
pub(crate) struct SubPath {
    pub(crate) pts: Vec<(f32, f32)>,
    pub(crate) closed: bool,
}

/// Flattens path geometry into polylines in device space.
struct Builder {
    xf: Matrix,
    tol: f32,
    subs: Vec<SubPath>,
    cur: SubPath,
    /// After `"z"`, the next segment starts at the start of the closed subpath.
    restart: Option<(f32, f32)>,
    total_pts: usize,
}

impl Builder {
    fn new(xf: Matrix) -> Self {
        Builder {
            xf,
            tol: 0.15,
            subs: Vec::new(),
            cur: SubPath::default(),
            restart: None,
            total_pts: 0,
        }
    }
    fn dev(&self, p: (f32, f32)) -> (f32, f32) {
        self.xf.apply(p.0, p.1)
    }
    fn push_pt(&mut self, d: (f32, f32)) {
        if self.total_pts < MAX_PATH_POINTS && d.0.is_finite() && d.1.is_finite() {
            self.cur.pts.push(d);
            self.total_pts += 1;
        }
    }
    fn flush(&mut self) {
        if !self.cur.pts.is_empty() && self.subs.len() < MAX_PATH_SUBPATHS {
            self.subs.push(std::mem::take(&mut self.cur));
        } else {
            self.cur.pts.clear();
            self.cur.closed = false;
        }
    }
    fn start_at(&mut self, d: (f32, f32)) {
        if self.cur.pts.is_empty() {
            let s = self.restart.take().unwrap_or(d);
            self.push_pt(s);
        }
    }
    fn move_to(&mut self, p: (f32, f32)) {
        self.flush();
        self.restart = None;
        let d = self.dev(p);
        self.push_pt(d);
    }
    fn line_to(&mut self, p: (f32, f32)) {
        let d = self.dev(p);
        self.start_at(d);
        self.push_pt(d);
    }
    fn close(&mut self) {
        if !self.cur.pts.is_empty() {
            self.cur.closed = true;
            let first = self.cur.pts[0];
            self.flush();
            self.restart = Some(first);
        }
    }
    fn cubic(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
        if self.total_pts >= MAX_PATH_POINTS {
            return;
        }
        let (d0, d1, d2, d3) = (self.dev(p0), self.dev(p1), self.dev(p2), self.dev(p3));
        let len = dist(d0, d1) + dist(d1, d2) + dist(d2, d3);
        if !len.is_finite() {
            return;
        }
        let n = ((len / self.tol.max(0.01)).sqrt() * 0.6)
            .ceil()
            .clamp(1.0, 200.0) as usize;
        self.start_at(d0);
        for i in 1..=n {
            if self.total_pts >= MAX_PATH_POINTS {
                break;
            }
            let t = i as f32 / n as f32;
            let mt = 1.0 - t;
            let a = mt * mt * mt;
            let b = 3.0 * mt * mt * t;
            let c = 3.0 * mt * t * t;
            let d = t * t * t;
            self.push_pt((
                a * d0.0 + b * d1.0 + c * d2.0 + d * d3.0,
                a * d0.1 + b * d1.1 + c * d2.1 + d * d3.1,
            ));
        }
    }
    fn quad(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) {
        let c1 = (
            p0.0 + (p1.0 - p0.0) * 2.0 / 3.0,
            p0.1 + (p1.1 - p0.1) * 2.0 / 3.0,
        );
        let c2 = (
            p2.0 + (p1.0 - p2.0) * 2.0 / 3.0,
            p2.1 + (p1.1 - p2.1) * 2.0 / 3.0,
        );
        self.cubic(p0, c1, c2, p2);
    }
    /// Elliptical arc in user space (SVG endpoint parameterization).
    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        p0: (f32, f32),
        rx: f32,
        ry: f32,
        rot_deg: f32,
        large: bool,
        sweep: bool,
        p1: (f32, f32),
    ) {
        if self.total_pts >= MAX_PATH_POINTS {
            return;
        }
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx < 1e-6 || ry < 1e-6 || dist(p0, p1) < 1e-6 {
            self.line_to(p1);
            return;
        }
        let (sin, cos) = rot_deg.to_radians().sin_cos();
        let dx = (p0.0 - p1.0) * 0.5;
        let dy = (p0.1 - p1.1) * 0.5;
        let x1 = cos * dx + sin * dy;
        let y1 = -sin * dx + cos * dy;
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            let s = lambda.sqrt();
            rx *= s;
            ry *= s;
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut k = if den > 0.0 {
            (num / den).max(0.0).sqrt()
        } else {
            0.0
        };
        if large == sweep {
            k = -k;
        }
        let cx1 = k * rx * y1 / ry;
        let cy1 = -k * ry * x1 / rx;
        let cx = cos * cx1 - sin * cy1 + (p0.0 + p1.0) * 0.5;
        let cy = sin * cx1 + cos * cy1 + (p0.1 + p1.1) * 0.5;
        let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
            let dot = ux * vx + uy * vy;
            let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
            let a = (dot / len.max(1e-12)).clamp(-1.0, 1.0).acos();
            if ux * vy - uy * vx < 0.0 { -a } else { a }
        };
        let t1 = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
        let mut dt = angle(
            (x1 - cx1) / rx,
            (y1 - cy1) / ry,
            (-x1 - cx1) / rx,
            (-y1 - cy1) / ry,
        );
        let tau = std::f32::consts::TAU;
        if !sweep && dt > 0.0 {
            dt -= tau;
        } else if sweep && dt < 0.0 {
            dt += tau;
        }
        let r_dev = rx.max(ry) * self.xf.scale_factor();
        let n = ((dt.abs() * r_dev.sqrt() * 1.6).ceil() as usize).clamp(2, 400);
        for i in 1..=n {
            if self.total_pts >= MAX_PATH_POINTS {
                break;
            }
            let t = t1 + dt * i as f32 / n as f32;
            let (st, ct) = t.sin_cos();
            let x = cos * rx * ct - sin * ry * st + cx;
            let y = sin * rx * ct + cos * ry * st + cy;
            if i == n {
                self.line_to(p1);
            } else {
                self.line_to((x, y));
            }
        }
    }
    fn finish(mut self) -> Vec<SubPath> {
        self.flush();
        self.subs.retain(|s| s.pts.len() > 1 || s.closed);
        self.subs
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn path_data(b: &mut Builder, d: &str) {
    let mut n = Nums::new(d);
    let mut cmd = b' ';
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_cmd = b' ';
    loop {
        if b.total_pts >= MAX_PATH_POINTS {
            break;
        }
        let Some(c) = n.peek() else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            n.i += 1;
            if cmd == b'z' || cmd == b'Z' {
                b.close();
                cur = start;
                last_ctrl = None;
                last_cmd = cmd;
                continue;
            }
        } else if !n.at_number() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur } else { (0.0, 0.0) };
        let pt = |n: &mut Nums| -> Option<(f32, f32)> {
            Some((n.number()? + base.0, n.number()? + base.1))
        };
        let ok = (|| -> Option<()> {
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    let p = pt(&mut n)?;
                    b.move_to(p);
                    cur = p;
                    start = p;
                    cmd = if rel { b'l' } else { b'L' };
                    last_ctrl = None;
                }
                b'L' => {
                    let p = pt(&mut n)?;
                    b.line_to(p);
                    cur = p;
                    last_ctrl = None;
                }
                b'H' => {
                    let x = n.number()? + if rel { cur.0 } else { 0.0 };
                    cur = (x, cur.1);
                    b.line_to(cur);
                    last_ctrl = None;
                }
                b'V' => {
                    let y = n.number()? + if rel { cur.1 } else { 0.0 };
                    cur = (cur.0, y);
                    b.line_to(cur);
                    last_ctrl = None;
                }
                b'C' => {
                    let c1 = pt(&mut n)?;
                    let c2 = pt(&mut n)?;
                    let p = pt(&mut n)?;
                    b.cubic(cur, c1, c2, p);
                    last_ctrl = Some(c2);
                    cur = p;
                }
                b'S' => {
                    let c1 = match (last_ctrl, last_cmd.to_ascii_uppercase()) {
                        (Some(lc), b'C' | b'S') => (2.0 * cur.0 - lc.0, 2.0 * cur.1 - lc.1),
                        _ => cur,
                    };
                    let c2 = pt(&mut n)?;
                    let p = pt(&mut n)?;
                    b.cubic(cur, c1, c2, p);
                    last_ctrl = Some(c2);
                    cur = p;
                }
                b'Q' => {
                    let c1 = pt(&mut n)?;
                    let p = pt(&mut n)?;
                    b.quad(cur, c1, p);
                    last_ctrl = Some(c1);
                    cur = p;
                }
                b'T' => {
                    let c1 = match (last_ctrl, last_cmd.to_ascii_uppercase()) {
                        (Some(lc), b'Q' | b'T') => (2.0 * cur.0 - lc.0, 2.0 * cur.1 - lc.1),
                        _ => cur,
                    };
                    let p = pt(&mut n)?;
                    b.quad(cur, c1, p);
                    last_ctrl = Some(c1);
                    cur = p;
                }
                b'A' => {
                    let rx = n.number()?;
                    let ry = n.number()?;
                    let rot = n.number()?;
                    let large = n.flag()?;
                    let sweep = n.flag()?;
                    let p = pt(&mut n)?;
                    b.arc(cur, rx, ry, rot, large, sweep, p);
                    cur = p;
                    last_ctrl = None;
                }
                _ => return None,
            }
            Some(())
        })();
        if ok.is_none() {
            break;
        }
        last_cmd = cmd;
    }
}

fn attr_num(tag: &Tag, k: &str) -> f32 {
    tag.get(k).and_then(parse_len).unwrap_or(0.0)
}

fn points_attr(b: &mut Builder, v: &str, close: bool) {
    let mut n = Nums::new(v);
    let mut first = true;
    while let (Some(x), Some(y)) = (n.number(), n.number()) {
        if b.total_pts >= MAX_PATH_POINTS {
            break;
        }
        if first {
            b.move_to((x, y));
            first = false;
        } else {
            b.line_to((x, y));
        }
    }
    if close && !first {
        b.close();
    }
}

fn ellipse(b: &mut Builder, cx: f32, cy: f32, rx: f32, ry: f32) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    b.move_to((cx + rx, cy));
    b.arc((cx + rx, cy), rx, ry, 0.0, false, true, (cx - rx, cy));
    b.arc((cx - rx, cy), rx, ry, 0.0, false, true, (cx + rx, cy));
    b.close();
}

/// Geometry of a shape element, or `None` for elements that draw nothing.
pub(crate) fn shape(tag: &Tag, xf: Matrix) -> Option<Vec<SubPath>> {
    let mut b = Builder::new(xf);
    match tag.name.as_str() {
        "path" => path_data(&mut b, tag.get("d")?),
        "rect" => {
            let (x, y, w, h) = (
                attr_num(tag, "x"),
                attr_num(tag, "y"),
                attr_num(tag, "width"),
                attr_num(tag, "height"),
            );
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let mut rx = tag.get("rx").and_then(parse_len);
            let mut ry = tag.get("ry").and_then(parse_len);
            if rx.is_none() {
                rx = ry;
            }
            if ry.is_none() {
                ry = rx;
            }
            let rx = rx.unwrap_or(0.0).clamp(0.0, w * 0.5);
            let ry = ry.unwrap_or(0.0).clamp(0.0, h * 0.5);
            if rx > 0.0 && ry > 0.0 {
                b.move_to((x + rx, y));
                b.line_to((x + w - rx, y));
                b.arc((x + w - rx, y), rx, ry, 0.0, false, true, (x + w, y + ry));
                b.line_to((x + w, y + h - ry));
                b.arc(
                    (x + w, y + h - ry),
                    rx,
                    ry,
                    0.0,
                    false,
                    true,
                    (x + w - rx, y + h),
                );
                b.line_to((x + rx, y + h));
                b.arc((x + rx, y + h), rx, ry, 0.0, false, true, (x, y + h - ry));
                b.line_to((x, y + ry));
                b.arc((x, y + ry), rx, ry, 0.0, false, true, (x + rx, y));
            } else {
                b.move_to((x, y));
                b.line_to((x + w, y));
                b.line_to((x + w, y + h));
                b.line_to((x, y + h));
            }
            b.close();
        }
        "circle" => {
            let r = attr_num(tag, "r");
            ellipse(&mut b, attr_num(tag, "cx"), attr_num(tag, "cy"), r, r);
        }
        "ellipse" => ellipse(
            &mut b,
            attr_num(tag, "cx"),
            attr_num(tag, "cy"),
            attr_num(tag, "rx"),
            attr_num(tag, "ry"),
        ),
        "line" => {
            b.move_to((attr_num(tag, "x1"), attr_num(tag, "y1")));
            b.line_to((attr_num(tag, "x2"), attr_num(tag, "y2")));
        }
        "polyline" => points_attr(&mut b, tag.get("points")?, false),
        "polygon" => points_attr(&mut b, tag.get("points")?, true),
        _ => return None,
    }
    let subs = b.finish();
    (!subs.is_empty()).then_some(subs)
}
