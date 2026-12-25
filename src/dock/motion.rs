//! How the picture of one deck gives way to that of the next one. The dock and the preview
//! in the settings window draw with this, so both show the same.
//!
//! Every motion is a path between two pictures: `lo`, the deck that comes first on it, and
//! `hi`, the one after it. `f` = 0 shows only `lo`, exactly where it rests, `f` = 1 only
//! `hi`. The next deck is reached with a growing `f`, the previous one with a shrinking one:
//! that is what makes "previous" the same way back.

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;

use super::animation::ease;
use super::gfx::{Bitmap, Bmp, Canvas, Ramp, RectF, WarpLine, rectf};
use crate::config::{DeckMotion, DeckScope, Edge};

/// A still picture of a deck, or only of its own items.
#[derive(Clone)]
pub struct Face {
    pub pic: Bmp,
    /// Where the picture rests on the canvas (left, top).
    pub at: (i32, i32),
    /// Start and end of the bar along the dock, or of the part with the deck's own items.
    pub span: (f32, f32),
    /// Start and end of every item in it.
    pub cells: Vec<(f32, f32)>,
}

impl Face {
    fn mid(&self) -> f32 {
        (self.span.0 + self.span.1) * 0.5
    }

    fn len(&self) -> f32 {
        self.span.1 - self.span.0
    }
}

/// What both pictures have in common, in pixels of the canvas.
#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub scope: DeckScope,
    pub edge: Edge,
    /// The bar across the dock (smaller coordinate first).
    pub bar: (f32, f32),
    /// The icons across the dock.
    pub icons: (f32, f32),
    /// The edge of the screen, and how much room there is along it.
    pub brink: f32,
    pub room: f32,
    pub scale: f32,
}

/// Which way the revolver sees its prism: six faces, seen from six times the bar's
/// thickness away.
const TURN: f32 = PI / 3.0;
const APOTHEM: f32 = 0.866_025_4;
const EYE: f32 = 6.0;

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The time at which `ease` has come this far.
fn unease(f: f32) -> f32 {
    0.5 - ((1.0 - 2.0 * f.clamp(0.0, 1.0)).asin() / 3.0).sin()
}

/// One side of the revolver, turned by `angle` toward the inside of the screen.
struct Side {
    thick: f32,
    sin: f32,
    cos: f32,
    /// Moved toward the inside of the screen, away from its edge.
    shift: f32,
}

impl Side {
    fn new(thick: f32, angle: f32, shift: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Side { thick, sin, cos, shift }
    }

    fn scale(&self, s: f32) -> f32 {
        let (r, eye) = (APOTHEM * self.thick, EYE * self.thick);
        eye / (eye + r * (1.0 - self.cos) + s * self.sin)
    }

    /// Where the point at distance `s` from the middle of the bar is seen.
    fn project(&self, s: f32) -> f32 {
        (APOTHEM * self.thick * self.sin + s * self.cos) * self.scale(s) + self.shift
    }

    /// The point that is seen at `y`.
    fn unproject(&self, y: f32) -> f32 {
        let y = y - self.shift;
        let (r, eye) = (APOTHEM * self.thick, EYE * self.thick);
        (eye * r * self.sin - y * (eye + r * (1.0 - self.cos))) / (y * self.sin - eye * self.cos)
    }

    fn shade(&self) -> f32 {
        1.0 - 0.64 * (1.0 - self.cos)
    }
}

/// One picture of the carousel, `away` (0..1) from the front.
struct Panel {
    len: f32,
    sin: f32,
    cos: f32,
    x: f32,
    z: f32,
    away: f32,
}

impl Panel {
    fn new(len: f32, away: f32) -> Self {
        let (sin, cos) = (74.0f32.to_radians() * away.powf(1.35)).sin_cos();
        let x = 1.06 * len * (44.0f32.to_radians() * away).sin();
        Panel { len, sin, cos, x, z: 0.48 * len * away.powf(1.08), away }
    }

    fn eye(&self) -> f32 {
        0.95 * self.len
    }

    /// `s`: distance from the middle of the bar, positive on the side it moves to.
    fn scale(&self, s: f32) -> f32 {
        self.eye() / (self.eye() + self.z + s * self.sin)
    }

    fn project(&self, s: f32) -> f32 {
        (self.x + s * self.cos) * self.scale(s)
    }

    /// The point that is seen at `x`, unless the picture shows its back there.
    fn unproject(&self, x: f32) -> Option<f32> {
        let facing = self.eye() * self.cos - x * self.sin;
        let s = (x * (self.eye() + self.z) - self.eye() * self.x) / facing;
        (facing > 0.0 && self.eye() + self.z + s * self.sin > 0.0).then_some(s)
    }

    /// False once it is seen from behind.
    fn facing(&self) -> bool {
        self.cos * (self.eye() + self.z) > self.sin * self.x
    }

    fn opacity(&self) -> f32 {
        if self.facing() { ease((0.9 - self.away) / 0.2) } else { 0.0 }
    }
}

/// A part of the glass that is seen this frame, for the blur behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub area: RectF,
    /// Compared to the resting glass; 0 = square corners.
    pub corner: f32,
}

impl Stage {
    fn across(&self) -> bool {
        self.edge.is_horizontal()
    }

    /// Canvas direction toward the inside of the screen.
    fn inward(&self) -> f32 {
        match self.edge {
            Edge::Bottom | Edge::Right => -1.0,
            Edge::Top | Edge::Left => 1.0,
        }
    }

    fn center(&self) -> f32 {
        (self.bar.0 + self.bar.1) * 0.5
    }

    fn thick(&self) -> f32 {
        (self.bar.1 - self.bar.0).max(1.0)
    }

    /// Space between the bar and the edge of the screen.
    fn gap(&self) -> f32 {
        ((self.brink - self.center()).abs() - self.thick() * 0.5).max(0.0)
    }

    /// (along, across) -> canvas.
    fn rect(&self, a: (f32, f32), v: (f32, f32)) -> RectF {
        let (v0, v1) = (v.0.min(v.1), v.0.max(v.1));
        if self.across() { rectf(a.0, v0, a.1, v1) } else { rectf(v0, a.0, v1, a.1) }
    }

    /// Where a picture is drawn, scaled about a point of it and moved (along, across).
    fn place(&self, face: &Face, about: (f32, f32), k: f32, by: (f32, f32)) -> RectF {
        let (l, t) = (face.at.0 as f32, face.at.1 as f32);
        let (w, h) = face.pic.size();
        let ((px, py), (dx, dy)) = if self.across() { (about, by) } else { ((about.1, about.0), (by.1, by.0)) };
        let x = |v: f32| px + (v - px) * k + dx;
        let y = |v: f32| py + (v - py) * k + dy;
        rectf(x(l), y(t), x(l + w), y(t + h))
    }

    /// The sides of the revolver at `f`: `lo` turns away from the edge, `hi` comes from it.
    fn sides(&self, f: f32) -> (Side, Side) {
        let thick = self.thick();
        let hi = Side::new(thick, -TURN * (1.0 - f), 0.0);
        // Coming from below it needs room at the edge of the screen. Roll on that edge
        // rather than being cut off by it.
        let below = -hi.project(-thick * 0.5) - thick * 0.5 - self.gap();
        let shift = below.max(0.0) * ease(f / 0.2);
        (Side::new(thick, TURN * f, shift), Side { shift, ..hi })
    }

    fn panels(&self, lo: &Face, hi: &Face, f: f32) -> (Panel, Panel, f32, f32) {
        let len = mix(lo.len(), hi.len(), f).max(1.0);
        let panels = (Panel::new(len, f), Panel::new(len, 1.0 - f));
        let mid = mix(lo.mid(), hi.mid(), f);
        // A dock nearly as long as the screen steps back a little instead of being cut off.
        let ends = [(&panels.0, lo), (&panels.1, hi)].map(|(p, face)| {
            let half = face.len() * 0.5;
            if p.opacity() > 0.02 { p.project(half).max(-p.project(-half)) } else { 0.0 }
        });
        let free = (mid.min(self.room - mid) - 2.0).max(len * 0.5);
        let fit = (free / ends[0].max(ends[1]).max(1.0)).min(1.0);
        // The near ends are larger than the resting dock. Keep them off the edge, too.
        let near = |p: &Panel, face: &Face| if p.opacity() > 0.0 { p.scale(-face.len() * 0.5) } else { 1.0 };
        let grown = (near(&panels.0, lo).max(near(&panels.1, hi)) * fit - 1.0) * self.thick() * 0.5;
        let shift = (grown - self.gap()).max(0.0);
        (panels.0, panels.1, fit, shift)
    }

    /// How far a picture that reaches this far from the middle of the bar (toward the inside
    /// of the screen) gets at most.
    pub fn headroom(&self, motion: DeckMotion, reach: f32) -> f32 {
        match motion {
            DeckMotion::Revolver => (0..=64).fold(reach, |most, i| {
                let (lo, hi) = self.sides(i as f32 / 64.0);
                most.max(lo.project(reach)).max(hi.project(reach))
            }),
            DeckMotion::Lift => reach.max(LIFT_VIEW * self.thick()),
            // The nearest point of the carousel, and what it moves inward at most.
            DeckMotion::Carousel => reach * 1.16 + self.thick() * 0.08,
            _ => reach,
        }
    }

    /// From where to where along the dock the motion draws.
    pub fn extent(&self, motion: DeckMotion, lo: &Face, hi: &Face) -> (f32, f32) {
        let ((a0, a1), (b0, b1)) = (self.ends(lo), self.ends(hi));
        let (a, b) = (a0.min(b0), a1.max(b1));
        let more = match motion {
            DeckMotion::Carousel => 0.12,
            DeckMotion::Revolver => 0.03,
            _ => 0.0,
        };
        let more = (b - a) * more + 2.0;
        (a - more, b + more)
    }

    /// Draws the deck's own items onto a canvas that already shows the bar and the shared
    /// items. They are mixed in `layer`, which is kept for the next frame.
    #[allow(clippy::too_many_arguments)]
    pub fn compose_middle(
        &self,
        cv: &mut Canvas,
        layer: &mut Option<Bitmap>,
        (w, h): (u32, u32),
        motion: DeckMotion,
        lo: &Face,
        hi: &Face,
        f: f32,
    ) {
        let mut mixed = match layer.take() {
            Some(l) if (l.width, l.height) == (w, h) => l,
            _ => Bitmap::empty(w, h),
        };
        let (fw, fh) = (w as f32, h as f32);
        let along = |a: f32, b: f32| if self.across() { rectf(a, 0.0, b, fh) } else { rectf(0.0, a, fw, b) };
        let (a0, a1) = self.extent(motion, lo, hi);
        let area = along(a0.floor(), a1.ceil());
        let area = rectf(area.left.max(0.0), area.top.max(0.0), area.right.min(fw), area.bottom.min(fh));
        let mut under = mixed.canvas();
        under.clear(RECT {
            left: area.left as i32,
            top: area.top as i32,
            right: area.right as i32,
            bottom: area.bottom as i32,
        });
        self.compose(&mut under, motion, lo, hi, f);
        // The shared items beside it are never covered.
        let (s0, s1) = (mix(lo.span.0, hi.span.0, f), mix(lo.span.1, hi.span.1, f));
        cv.set_clip(Some(&along(s0, s1.max(s0))));
        cv.draw_bitmap(&mixed, &area, 1.0, Some(&area));
        cv.set_clip(None);
        *layer = Some(mixed);
    }

    /// Draws the pictures onto a canvas that is transparent there.
    pub fn compose(&self, cv: &mut Canvas, motion: DeckMotion, lo: &Face, hi: &Face, f: f32) {
        if f <= 0.0 || f >= 1.0 {
            let face = if f <= 0.0 { lo } else { hi };
            cv.draw_bitmap(&face.pic, &self.place(face, (0.0, 0.0), 1.0, (0.0, 0.0)), 1.0, None);
            return;
        }
        // Docks of different lengths change around a common middle.
        let mid = mix(lo.mid(), hi.mid(), f);
        let (to_lo, to_hi) = (mid - lo.mid(), mid - hi.mid());
        match motion {
            DeckMotion::None => {}
            DeckMotion::Slide => {
                let gap = self.slide_gap();
                let travel = (lo.len() + hi.len()) * 0.5 + gap;
                let ends = [lo, hi].map(|face| self.ends(face));
                self.clip(cv, (mix(ends[0].0, ends[1].0, f), mix(ends[0].1, ends[1].1, f)));
                for (face, by) in [(lo, to_lo - travel * f), (hi, to_hi + travel * (1.0 - f))] {
                    cv.draw_bitmap(&face.pic, &self.place(face, (0.0, 0.0), 1.0, (by, 0.0)), 1.0, None);
                }
                cv.set_clip(None);
            }
            DeckMotion::Crossfade => self.mix_faces(cv, lo, hi, f, (1.0, 1.0)),
            DeckMotion::Zoom => self.mix_faces(cv, lo, hi, f, (1.0 - 0.15 * f, 0.85 + 0.15 * f)),
            DeckMotion::Revolver => {
                let (a, b) = self.sides(f);
                let seam = 0.35 * (PI * f).sin();
                let shown = (ease((1.0 - f) / 0.16), ease(f / 0.16));
                // They only meet at the seam; the one that is more in front wins there.
                let draw = |cv: &mut Canvas, first: bool| {
                    if first {
                        self.draw_side(cv, lo, &a, mid, -0.5, seam, shown.0);
                    } else {
                        self.draw_side(cv, hi, &b, mid, 0.5, seam, shown.1);
                    }
                };
                draw(cv, f >= 0.5);
                draw(cv, f < 0.5);
            }
            DeckMotion::Lift => {
                for (face, by, away, inner) in [(lo, f, f, true), (hi, f - 1.0, 1.0 - f, false)] {
                    let v = by * LIFT_TRAVEL * self.thick() * self.inward();
                    let k = 1.0 - 0.11 * away;
                    let dst = self.place(face, (face.mid(), self.center()), k, (mid - face.mid(), v));
                    let opacity = ease((1.0 - away) / 0.25);
                    let ramp = self.lift_fade(face, f, inner);
                    cv.draw_bitmap_ramp(&face.pic, &dst, opacity, None, Some(ramp));
                }
            }
            DeckMotion::Carousel => {
                let (a, b, fit, shift) = self.panels(lo, hi, f);
                let draw = |cv: &mut Canvas, first: bool| {
                    let (face, panel, side) = if first { (lo, &a, -1.0) } else { (hi, &b, 1.0) };
                    self.draw_panel(cv, face, panel, side, mid, fit, shift);
                };
                draw(cv, f >= 0.5);
                draw(cv, f < 0.5);
            }
            DeckMotion::Wave => {
                let n = lo.cells.len().max(hi.cells.len());
                // Everything has changed when the time is over, however many there are.
                let (step, len) = wave_times(n);
                let t = unease(f);
                for (face, by, old) in [(lo, to_lo, true), (hi, to_hi, false)] {
                    for (i, &cell) in face.cells.iter().enumerate() {
                        let place = i as f32 / (face.cells.len() - 1).max(1) as f32;
                        let t = (t - place * step * (n - 1) as f32) / len;
                        let t = t.clamp(0.0, 1.0);
                        let turned = ease((t - 1.0 / 3.0) * 3.0);
                        let weight = if old { 1.0 - turned } else { turned };
                        let bump = (PI * t).sin();
                        let rise = 0.23 * (self.icons.1 - self.icons.0) * bump * self.inward();
                        let k = 1.0 - 0.24 * bump;
                        self.draw_cell(cv, face, cell, (k, k), (by, rise), weight, true);
                    }
                }
            }
            DeckMotion::Flip => {
                let (face, by) = if f < 0.5 { (lo, to_lo) } else { (hi, to_hi) };
                let wide = (PI * f).cos().abs();
                for &cell in &face.cells {
                    self.draw_cell(cv, face, cell, (wide, 1.0), (by, 0.0), 1.0, false);
                }
            }
            DeckMotion::Card => {
                let view = (mix(lo.span.0, hi.span.0, f), mix(lo.span.1, hi.span.1, f));
                self.clip(cv, view);
                let icons = (self.icons.0 + self.icons.1) * 0.5;
                let rise = 0.06 * (self.icons.1 - self.icons.0) * f * self.inward();
                let back = self.place(lo, (lo.mid(), icons), 1.0 - 0.22 * f, (to_lo, rise));
                cv.draw_bitmap(&lo.pic, &back, 1.0 - f, None);
                let travel = (lo.len() + hi.len()) * 0.5;
                let front = self.place(hi, (0.0, 0.0), 1.0, (to_hi + travel * (1.0 - f), 0.0));
                cv.draw_bitmap(&hi.pic, &front, 1.0, None);
                cv.set_clip(None);
            }
        }
    }

    /// Between two docks that follow each other.
    fn slide_gap(&self) -> f32 {
        if self.scope == DeckScope::Dock { 14.0 * self.scale } else { 0.0 }
    }

    /// The part along the dock that one deck may cover: wide enough for its shadow and for
    /// half of the gap to the next one.
    fn ends(&self, face: &Face) -> (f32, f32) {
        let (w, h) = face.pic.size();
        let (at, len) = if self.across() { (face.at.0, w) } else { (face.at.1, h) };
        let gap = self.slide_gap() * 0.5;
        ((at as f32).min(face.span.0 - gap), (at as f32 + len).max(face.span.1 + gap))
    }

    fn clip(&self, cv: &mut Canvas, view: (f32, f32)) {
        cv.set_clip(Some(&self.rect((view.0, view.1.max(view.0)), (-1e4, 1e5))));
    }

    /// Both pictures at once, each scaled about its own middle. The whole dock stays where
    /// each one rests; within the bar both follow the middle of the changing part.
    fn mix_faces(&self, cv: &mut Canvas, lo: &Face, hi: &Face, f: f32, k: (f32, f32)) {
        let mid = mix(lo.mid(), hi.mid(), f);
        let across = match self.scope {
            DeckScope::Dock => self.center(),
            DeckScope::Items => (self.icons.0 + self.icons.1) * 0.5,
        };
        for (face, k, weight) in [(lo, k.0, 1.0 - f), (hi, k.1, f)] {
            let by = if self.scope == DeckScope::Items { mid - face.mid() } else { 0.0 };
            let dst = self.place(face, (face.mid(), across), k, (by, 0.0));
            let (w, h) = face.pic.size();
            cv.add_bitmap(&face.pic, &dst, weight, &rectf(0.0, 0.0, w, h));
        }
    }

    /// One item, scaled about its middle (along, across).
    #[allow(clippy::too_many_arguments)]
    fn draw_cell(&self, cv: &mut Canvas, face: &Face, cell: (f32, f32), k: (f32, f32), by: (f32, f32), weight: f32, add: bool) {
        let (w, h) = face.pic.size();
        let (at_a, at_v, len, depth) = if self.across() {
            (face.at.0 as f32, face.at.1 as f32, w, h)
        } else {
            (face.at.1 as f32, face.at.0 as f32, h, w)
        };
        let (a0, a1) = (cell.0.max(at_a), cell.1.min(at_a + len));
        if a0 >= a1 || weight <= 0.0 {
            return;
        }
        let src = self.rect((a0 - at_a, a1 - at_a), (0.0, depth));
        let (ma, mv) = ((cell.0 + cell.1) * 0.5, (self.icons.0 + self.icons.1) * 0.5);
        let a = |p: f32| ma + (p - ma) * k.0 + by.0;
        let v = |p: f32| mv + (p - mv) * k.1 + by.1;
        let dst = self.rect((a(a0), a(a1)), (v(at_v), v(at_v + depth)));
        if add {
            cv.add_bitmap(&face.pic, &dst, weight, &src);
        } else {
            cv.draw_bitmap(&face.pic, &dst, weight, Some(&src));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_side(&self, cv: &mut Canvas, face: &Face, side: &Side, mid: f32, seam: f32, light: f32, opacity: f32) {
        let (inward, center) = (self.inward(), self.center());
        let (at_a, at_v) = if self.across() { face.at } else { (face.at.1, face.at.0) };
        let seam = seam * side.thick;
        let line = |v: f32| {
            let y = (v - center) * inward;
            let s = side.unproject(y);
            let step = (side.unproject(y + 0.5) - side.unproject(y - 0.5)).abs();
            // A thin light on the edge where the two sides meet.
            let near = 1.0 - (s - seam).abs() / (1.5 * self.scale * step);
            Some(WarpLine {
                src: center + s * inward - at_v as f32,
                step,
                scale: side.scale(s),
                shade: side.shade(),
                light: light * near.max(0.0),
                opacity,
            })
        };
        cv.draw_warped(&face.pic, self.across(), mid, face.mid() - at_a as f32, line);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_panel(&self, cv: &mut Canvas, face: &Face, panel: &Panel, side: f32, mid: f32, fit: f32, shift: f32) {
        let opacity = panel.opacity();
        if opacity <= 0.0 {
            return;
        }
        let center = self.center();
        let (at_a, at_v) = if self.across() { face.at } else { (face.at.1, face.at.0) };
        let seen = |a: f32| panel.unproject((a - mid) * side / fit);
        let line = |a: f32| {
            let s = seen(a)?;
            let step = (seen(a + 0.5)? - seen(a - 0.5)?).abs();
            Some(WarpLine {
                src: face.mid() + s * side - at_a as f32,
                step,
                scale: panel.scale(s) * fit,
                shade: 1.0 - 0.24 * panel.away,
                light: 0.0,
                opacity,
            })
        };
        let middle = center + shift * self.inward();
        cv.draw_warped(&face.pic, !self.across(), middle, center - at_v as f32, line);
    }

    /// The soft end of the lift that a picture passes.
    fn lift_fade(&self, face: &Face, f: f32, inner: bool) -> Ramp {
        let thick = self.thick();
        let soft = LIFT_SOFT * thick;
        let (sign, end, rest) = if inner {
            // Icons that are still magnified reach out farther than the bar.
            let (v0, v1) = if self.across() {
                (face.at.1 as f32, face.at.1 as f32 + face.pic.height as f32)
            } else {
                (face.at.0 as f32, face.at.0 as f32 + face.pic.width as f32)
            };
            let reach = if self.inward() < 0.0 { self.center() - v0 } else { v1 - self.center() };
            (1.0, (LIFT_VIEW * thick).max(reach + soft), soft)
        } else {
            let end = (LIFT_VIEW * thick).min(thick * 0.5 + self.gap());
            // At rest nothing of the bar may fade, also right at the edge of the screen.
            (-1.0, end, (end - thick * 0.5).min(soft))
        };
        let soft = mix(rest, soft, ease(f.min(1.0 - f) / 0.2)).max(0.01);
        let at = |y: f32| self.center() + y * sign * self.inward();
        Ramp { along_y: self.across(), from: at(end - soft), to: at(end), a0: 1.0, a1: 0.0 }
    }

    /// The glass of both docks as it is seen at `f`, for the blur behind it.
    pub fn panes(&self, motion: DeckMotion, lo: &Face, hi: &Face, f: f32) -> Vec<Pane> {
        let mid = mix(lo.mid(), hi.mid(), f);
        let (center, half) = (self.center(), self.thick() * 0.5);
        let pane = |m: f32, len: f32, v: (f32, f32), k: f32| Pane {
            area: self.rect((m - len * 0.5 * k, m + len * 0.5 * k), v),
            corner: k,
        };
        let front = if f < 0.5 { lo } else { hi };
        match motion {
            DeckMotion::Slide => {
                let gap = 14.0 * self.scale;
                let travel = (lo.len() + hi.len()) * 0.5 + gap;
                let view = (mix(lo.span.0, hi.span.0, f) - gap * 0.5, mix(lo.span.1, hi.span.1, f) + gap * 0.5);
                [(lo, mid - travel * f), (hi, mid + travel * (1.0 - f))]
                    .into_iter()
                    .filter_map(|(face, m)| {
                        let a = ((m - face.len() * 0.5).max(view.0), (m + face.len() * 0.5).min(view.1));
                        (a.1 - a.0 > 4.0).then(|| Pane { area: self.rect(a, self.bar), corner: 1.0 })
                    })
                    .collect()
            }
            DeckMotion::Zoom => {
                let k = if f < 0.5 { 1.0 - 0.15 * f } else { 0.85 + 0.15 * f };
                vec![pane(front.mid(), front.len(), (center - half * k, center + half * k), k)]
            }
            DeckMotion::Revolver => {
                let (a, b) = self.sides(f);
                [(lo, a, 1.0 - f), (hi, b, f)]
                    .into_iter()
                    .filter(|(_, _, shown)| *shown > 0.08)
                    .map(|(face, side, _)| {
                        let v = |s: f32| center + side.project(s) * self.inward();
                        let k = side.scale(half).min(side.scale(-half));
                        pane(mid, face.len(), (v(-half), v(half)), k)
                    })
                    .collect()
            }
            DeckMotion::Lift => {
                let (inner, outer) = (LIFT_VIEW * self.thick(), (LIFT_VIEW * self.thick()).min(half + self.gap()));
                [(lo, f, f), (hi, f - 1.0, 1.0 - f)]
                    .into_iter()
                    .filter(|(_, _, away)| *away < 0.85)
                    .filter_map(|(face, by, away)| {
                        let k = 1.0 - 0.11 * away;
                        let y = by * LIFT_TRAVEL * self.thick();
                        let (y0, y1) = ((y - half * k).max(-outer), (y + half * k).min(inner));
                        let v = (center + y0 * self.inward(), center + y1 * self.inward());
                        (y1 - y0 > 4.0).then(|| pane(mid, face.len(), v, k))
                    })
                    .collect()
            }
            DeckMotion::Carousel => {
                const STRIPS: usize = 6;
                let (a, b, fit, shift) = self.panels(lo, hi, f);
                let middle = center + shift * self.inward();
                let mut out = Vec::with_capacity(STRIPS * 2);
                for (face, panel, side) in [(lo, &a, -1.0), (hi, &b, 1.0)] {
                    if panel.opacity() < 0.5 {
                        continue;
                    }
                    let at = |i: usize| (i as f32 / STRIPS as f32 - 0.5) * (face.len() - 2.0 * self.scale);
                    for i in 0..STRIPS {
                        let (s0, s1) = (at(i), at(i + 1));
                        let k = panel.scale(s0).min(panel.scale(s1)) * fit;
                        let ends = [s0, s1].map(|s| (mid + panel.project(s) * side * fit).round());
                        let a = (ends[0].min(ends[1]), ends[0].max(ends[1]));
                        if a.1 - a.0 >= 1.0 {
                            let v = (middle - half * k, middle + half * k);
                            out.push(Pane { area: self.rect(a, v), corner: 0.0 });
                        }
                    }
                }
                out
            }
            _ => vec![pane(front.mid(), front.len(), self.bar, 1.0)],
        }
    }
}

/// The lift: how far a dock goes, how far from its middle it can still be seen, and how
/// soft the end of that is, as parts of its thickness.
const LIFT_TRAVEL: f32 = 1.12;
const LIFT_VIEW: f32 = 0.725;
const LIFT_SOFT: f32 = 0.136;

/// When the next item of a wave starts, and how long each one takes.
fn wave_times(n: usize) -> (f32, f32) {
    let others = n.saturating_sub(1).max(1) as f32;
    let step = if n < 2 { 0.0 } else { (0.58 / others).min(0.145) };
    (step, 1.0 - step * others)
}

/// The way through the pictures over time. Their places are whole numbers; `at` is
/// somewhere in between. A new destination takes over the speed of the movement, so that
/// quick changes flow into each other instead of waiting in line.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    from: f32,
    pub to: i32,
    /// Places per second at the start.
    speed: f32,
    start: Instant,
    time: Duration,
}

impl Path {
    pub fn new(from: i32, to: i32, start: Instant, time: Duration) -> Self {
        Path { from: from as f32, to, speed: 0.0, start, time }
    }

    /// Stands still at a place, for looking at a single frame.
    #[cfg(all(test, feature = "live-os-tests"))]
    pub fn hold(at: f32, to: i32) -> Self {
        let time = Duration::from_secs(100_000);
        Path { from: at, to, speed: 0.0, start: Instant::now(), time }
    }

    fn progress(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / self.time.as_secs_f32().max(0.001);
        t.min(1.0)
    }

    pub fn done(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    pub fn at(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        let way = self.to as f32 - self.from;
        let run = self.speed * self.time.as_secs_f32();
        self.from + way * ease(t) + run * t * (1.0 - t) * (1.0 - t)
    }

    /// Changes the destination on the way.
    pub fn turn(&mut self, now: Instant, to: i32, time: Duration) {
        let at = self.at(now);
        let t = self.progress(now);
        let secs = self.time.as_secs_f32().max(0.001);
        let way = self.to as f32 - self.from;
        let run = self.speed * secs;
        let speed = (way * 6.0 * t * (1.0 - t) + run * (1.0 - t) * (1.0 - 3.0 * t)) / secs;
        // Never past the destination, and never on in the direction that is given up.
        let most = 3.0 * (to as f32 - at) / time.as_secs_f32().max(0.001);
        let speed = if most >= 0.0 { speed.clamp(0.0, most) } else { speed.clamp(most, 0.0) };
        *self = Path { from: at, to, speed, start: now, time };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(edge: Edge, scope: DeckScope, gap: f32) -> Stage {
        // 40 pixels thick, in a window of 400 x 120 (or the other way round).
        let (bar, brink) = match edge {
            Edge::Bottom | Edge::Right => ((80.0 - gap, 120.0 - gap), 120.0),
            Edge::Top | Edge::Left => ((gap, 40.0 + gap), 0.0),
        };
        Stage { scope, edge, bar, icons: (bar.0 + 4.0, bar.1 - 4.0), brink, room: 400.0, scale: 1.0 }
    }

    /// An opaque bar of one color on the stage, with a border of one pixel.
    fn face(stage: &Stage, span: (f32, f32), items: usize, color: u32) -> Face {
        let r = stage.rect(span, stage.bar);
        let (w, h) = (r.width() as u32 + 2, r.height() as u32 + 2);
        let inside = |x: f32, y: f32| x > 1.0 && y > 1.0 && x < w as f32 - 1.0 && y < h as f32 - 1.0;
        let pic = super::super::gfx::Bitmap::from_fn(w, h, |x, y| if inside(x, y) { color } else { 0 });
        let step = (span.1 - span.0) / items as f32;
        let cells = (0..items).map(|i| (span.0 + step * i as f32, span.0 + step * (i + 1) as f32)).collect();
        Face { pic: std::rc::Rc::new(pic), at: (r.left as i32 - 1, r.top as i32 - 1), span, cells }
    }

    fn frame(stage: &Stage, motion: DeckMotion, lo: &Face, hi: &Face, f: f32) -> super::super::gfx::Bitmap {
        let (w, h) = if stage.edge.is_horizontal() { (400, 120) } else { (120, 400) };
        let mut b = super::super::gfx::Bitmap::empty(w, h);
        stage.compose(&mut b.canvas(), motion, lo, hi, f);
        b
    }

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;

    /// Every motion of both scopes on every edge.
    fn all() -> impl Iterator<Item = (Stage, DeckMotion)> {
        Edge::ALL.into_iter().flat_map(|edge| {
            [DeckScope::Items, DeckScope::Dock].into_iter().flat_map(move |scope| {
                let motions = scope.motions().iter().filter(|m| **m != DeckMotion::None);
                motions.map(move |&m| (stage(edge, scope, 0.0), m))
            })
        })
    }

    #[test]
    fn every_motion_starts_and_ends_exactly_at_rest() {
        for (stage, motion) in all() {
            let (lo, hi) = (face(&stage, (80.0, 320.0), 6, RED), face(&stage, (120.0, 280.0), 4, BLUE));
            let rest = |face: &Face| {
                let mut b = frame(&stage, motion, face, face, 0.0);
                b.pixels_mut().to_vec()
            };
            for (f, other, face) in [(0.0, 0.002, &lo), (1.0, 0.998, &hi)] {
                let shown = frame(&stage, motion, &lo, &hi, f);
                assert!(shown.pixels() == rest(face), "{motion:?} {:?} at {f}", stage.edge);
                // The frame next to it is nearly the same: nothing jumps.
                let near = frame(&stage, motion, &lo, &hi, other);
                let alpha = |b: &super::super::gfx::Bitmap| b.pixels().iter().map(|p| (p >> 24) as u64).sum::<u64>();
                let (a, b) = (alpha(&shown) as f64, alpha(&near) as f64);
                assert!((a - b).abs() / a < 0.05, "{motion:?} {:?} next to {f}: {a} {b}", stage.edge);
            }
        }
    }

    #[test]
    fn the_dock_is_never_empty_and_stays_on_the_screen() {
        for (stage, motion) in all() {
            let (lo, hi) = (face(&stage, (80.0, 320.0), 6, RED), face(&stage, (80.0, 320.0), 6, BLUE));
            let full = frame(&stage, motion, &lo, &hi, 0.0).pixels().iter().filter(|p| **p >> 24 > 0).count();
            for i in 1..20 {
                let f = i as f32 / 20.0;
                let shown = frame(&stage, motion, &lo, &hi, f);
                let drawn = shown.pixels().iter().filter(|p| **p >> 24 > 100).count();
                let least = if motion == DeckMotion::Flip { 0.0 } else { 0.45 };
                assert!(drawn as f64 >= full as f64 * least, "{motion:?} {:?} at {f}: {drawn}", stage.edge);
                // Premultiplied colors never exceed their alpha.
                assert!(shown.pixels().iter().all(|p| {
                    let a = p >> 24;
                    [p >> 16 & 255, p >> 8 & 255, p & 255].iter().all(|c| *c <= a)
                }));
            }
        }
    }

    /// The deck's own items never cover the shared ones beside them, and a wave or flip
    /// has all of them changed in the end.
    #[test]
    fn the_middle_stays_in_its_place() {
        for (stage, motion) in all().filter(|(s, _)| s.scope == DeckScope::Items) {
            for (a, b) in [((80.0, 320.0), (80.0, 320.0)), ((80.0, 320.0), (160.0, 240.0))] {
                let (lo, hi) = (face(&stage, a, 6, RED), face(&stage, b, 2, BLUE));
                for i in 1..10 {
                    let f = i as f32 / 10.0;
                    let view = (mix(a.0, b.0, f) - 1.0, mix(a.1, b.1, f) + 1.0);
                    let shown = frame(&stage, motion, &lo, &hi, f);
                    let w = shown.width as usize;
                    // The dock clips the rest away; sliding rows are clipped here already.
                    if matches!(motion, DeckMotion::Slide | DeckMotion::Card) || a == b {
                        for (i, _) in shown.pixels().iter().enumerate().filter(|(_, p)| **p >> 24 > 0) {
                            let along = if stage.edge.is_horizontal() { i % w } else { i / w } as f32;
                            assert!((view.0..=view.1).contains(&along), "{motion:?} at {f}: {along}");
                        }
                    }
                }
            }
        }
        for n in 1..60 {
            let (step, len) = wave_times(n);
            assert!(len > 0.4 && (step * (n.max(2) - 1) as f32 + len - 1.0).abs() < 1e-4, "{n} items");
        }
    }

    #[test]
    fn the_revolver_keeps_its_edges_together() {
        for gap in [0.0, 5.0, 24.0] {
            let stage = stage(Edge::Bottom, DeckScope::Dock, gap);
            let head = stage.headroom(DeckMotion::Revolver, 20.0);
            for i in 0..=100 {
                let f = i as f32 / 100.0;
                let (lo, hi) = stage.sides(f);
                // The lower edge of the old side is the upper edge of the new one.
                assert!((lo.project(-20.0) - hi.project(20.0)).abs() < 0.01, "at {f}");
                for s in [-20.0, -8.0, 0.0, 14.0, 20.0] {
                    assert!((lo.unproject(lo.project(s)) - s).abs() < 0.05);
                    assert!((hi.unproject(hi.project(s)) - s).abs() < 0.05);
                }
                assert!(lo.project(20.0) <= head + 0.1);
                if f >= 0.2 {
                    let below = -hi.project(-20.0) - 20.0;
                    assert!(below <= gap + 0.01, "{below} below the bar at {f}, {gap} free");
                }
            }
            let (lo, _) = stage.sides(0.5);
            assert!((lo.sin - 0.5).abs() < 1e-3, "30 degrees in the middle");
        }
    }

    #[test]
    fn the_carousel_changes_its_front_once_and_shows_no_back() {
        for f in [0.1, 0.3, 0.5, 0.7, 0.9] {
            let p = Panel::new(600.0, f);
            for s in [-300.0, -100.0, 0.0, 200.0, 300.0] {
                if p.facing() {
                    let x = p.project(s);
                    assert!(p.unproject(x).is_some_and(|b| (b - s).abs() < 0.5), "{s} at {f}");
                }
            }
        }
        assert!(!Panel::new(600.0, 1.0).facing());
        assert_eq!(Panel::new(600.0, 1.0).opacity(), 0.0);
        let (a, b) = (Panel::new(600.0, 0.5), Panel::new(600.0, 0.5));
        assert_eq!((a.scale(0.0), a.opacity()), (b.scale(0.0), b.opacity()));
        // A dock as long as the screen steps back instead of being cut off.
        let stage = stage(Edge::Bottom, DeckScope::Dock, 0.0);
        let long = face(&stage, (3.0, 397.0), 9, RED);
        for i in 1..20 {
            let shown = frame(&stage, DeckMotion::Carousel, &long, &long, i as f32 / 20.0);
            let edges = shown.pixels().chunks(400).filter(|row| row[0] >> 24 > 60 || row[399] >> 24 > 60);
            assert_eq!(edges.count(), 0, "at {i}/20");
        }
    }

    #[test]
    fn a_new_destination_takes_over_the_movement() {
        let start = Instant::now();
        let time = Duration::from_millis(320);
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut path = Path::new(0, 1, start, time);
        assert_eq!((path.at(start), path.at(at(320)), path.at(at(5000))), (0.0, 1.0, 1.0));
        assert!((path.at(at(160)) - 0.5).abs() < 1e-3);
        assert!(!path.done(at(319)) && path.done(at(320)));
        // On to the one after it, without a stop.
        let before = path;
        path.turn(at(160), 2, time);
        assert!((path.at(at(160)) - before.at(at(160))).abs() < 1e-3);
        let speed = |p: &Path, ms: u64| p.at(at(ms + 1)) - p.at(at(ms));
        assert!((speed(&path, 160) - speed(&before, 159)).abs() < 1e-3);
        let steps: Vec<f32> = (160..=480).map(|ms| path.at(at(ms))).collect();
        assert!(steps.is_sorted() && steps[320] == 2.0, "never back, and there in time");
        // Back again: it turns around where it is.
        let mut back = before;
        back.turn(at(100), 0, time);
        let steps: Vec<f32> = (100..=420).map(|ms| back.at(at(ms))).collect();
        assert_eq!(steps[0], before.at(at(100)));
        assert!(steps.iter().rev().is_sorted() && steps[320] == 0.0);
        assert!((0..=100).all(|i| (ease(unease(i as f32 / 100.0)) - i as f32 / 100.0).abs() < 1e-3));
    }
}
