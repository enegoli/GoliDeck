//! Shows a change of decks with two made-up decks. It is drawn with the code that moves the
//! dock (`dock::motion`), but has nothing to do with the dock that is running.

use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, TextureHandle, Vec2, pos2};

use super::anim_preview::backdrop_texture;
use crate::config::{DeckMotion, DeckScope, Edge};
use crate::dock::gfx::{Bitmap, Canvas, RectF, rectf};
use crate::dock::motion::{Face, Path, Stage};
use crate::i18n::tr;

/// What the pictures depend on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Look {
    pub scope: DeckScope,
    /// Whether the shared icons are there.
    pub shared: bool,
    pub edge: Edge,
    pub dark: bool,
}

/// Sizes in points. The dock lies at the edge of the picture, with room for what rises.
const ICON: f32 = 32.0;
const GAP: f32 = 8.0;
const PAD: f32 = 9.0;
const MARGIN: f32 = 8.0;
const DEPTH: f32 = 128.0;
const LENGTH: f32 = 400.0;

/// The icons that belong to each deck: a color and a mark.
const OWN: [&[([u8; 3], u8)]; 2] = [
    &[
        ([58, 134, 255], 0),
        ([34, 170, 153], 1),
        ([90, 104, 220], 2),
        ([24, 150, 200], 3),
        ([70, 180, 110], 4),
    ],
    &[([240, 138, 36], 2), ([226, 74, 92], 4), ([190, 88, 200], 1), ([232, 178, 30], 0)],
];
const SHARED: [u8; 3] = [112, 122, 138];

/// One deck at rest.
struct Rest {
    face: Face,
    /// The bar, and the shared icon at either end of it.
    bar: (f32, f32),
    ends: (f32, f32),
}

struct Scene {
    look: Look,
    scale: f32,
    size: (u32, u32),
    stage: Stage,
    decks: [Rest; 2],
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Scene {
    fn new(look: Look, scale: f32) -> Scene {
        let across = look.edge.is_horizontal();
        let px = |v: f32| (v * scale).round();
        let (long, deep) = (px(LENGTH), px(DEPTH));
        let thick = px(ICON + PAD * 2.0);
        let (bar, brink) = match look.edge {
            Edge::Bottom | Edge::Right => ((deep - px(MARGIN) - thick, deep - px(MARGIN)), deep),
            Edge::Top | Edge::Left => ((px(MARGIN), px(MARGIN) + thick), 0.0),
        };
        let stage = Stage {
            scope: look.scope,
            edge: look.edge,
            bar,
            icons: (bar.0 + px(PAD), bar.0 + px(PAD) + px(ICON)),
            brink,
            room: long,
            scale,
        };
        let size = if across { (long as u32, deep as u32) } else { (deep as u32, long as u32) };
        let mut scene = Scene {
            look,
            scale,
            size,
            stage,
            decks: [0, 1].map(|_| Rest {
                face: Face { pic: Rc::new(Bitmap::empty(1, 1)), at: (0, 0), span: (0.0, 0.0), cells: Vec::new() },
                bar: (0.0, 0.0),
                ends: (0.0, 0.0),
            }),
        };
        for deck in 0..2 {
            scene.decks[deck] = scene.rest(deck);
        }
        scene
    }

    fn area(&self, a: (f32, f32), v: (f32, f32)) -> RectF {
        if self.look.edge.is_horizontal() { rectf(a.0, v.0, a.1, v.1) } else { rectf(v.0, a.0, v.1, a.1) }
    }

    fn rest(&self, deck: usize) -> Rest {
        let px = |v: f32| (v * self.scale).round();
        let step = px(ICON) + px(GAP);
        let own = OWN[deck].len();
        let count = own + if self.look.shared { 2 } else { 0 };
        let len = step * count as f32 - px(GAP) + px(PAD) * 2.0;
        let start = ((px(LENGTH) - len) * 0.5).round();
        let bar = (start, start + len);
        let slot = |i: usize| start + px(PAD) + step * i as f32;
        let first = self.look.shared as usize;
        let cells: Vec<(f32, f32)> =
            (first..first + own).map(|i| (slot(i), slot(i) + px(ICON))).collect();
        let ends = (slot(0), slot(count - 1));
        let whole = self.look.scope == DeckScope::Dock;
        let mut pic = Bitmap::empty(self.size.0, self.size.1);
        let mut cv = pic.canvas();
        if whole {
            self.draw_bar(&mut cv, bar);
            self.draw_ends(&mut cv, ends);
        }
        for (cell, (rgb, mark)) in cells.iter().zip(OWN[deck]) {
            self.draw_icon(&mut cv, cell.0, *rgb, *mark);
        }
        let everything = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: self.size.0 as i32,
            bottom: self.size.1 as i32,
        };
        let (pic, at) = cv.cut(everything);
        let own_span = (cells[0].0, cells[own - 1].1);
        let face = Face {
            pic: Rc::new(pic),
            at,
            span: if whole { bar } else { own_span },
            cells: if whole { Vec::new() } else { cells },
        };
        Rest { face, bar, ends }
    }

    fn draw_bar(&self, cv: &mut Canvas, bar: (f32, f32)) {
        let r = self.area(bar, self.stage.bar);
        let radius = 13.0 * self.scale;
        let (fill, rim) = if self.look.dark {
            (([30, 36, 50], 0.86), ([190, 210, 240], 0.30))
        } else {
            (([246, 249, 255], 0.86), ([255, 255, 255], 0.95))
        };
        cv.fill_round_rect(&r, radius, fill.0, fill.1);
        cv.stroke_round_rect(&r, radius, rim.0, rim.1);
    }

    fn draw_ends(&self, cv: &mut Canvas, ends: (f32, f32)) {
        if self.look.shared {
            self.draw_icon(cv, ends.0, SHARED, 5);
            self.draw_icon(cv, ends.1, SHARED, 5);
        }
    }

    /// A colored tile with a simple white mark. It has a clear top and bottom, so that a
    /// movement that turns it over is seen.
    fn draw_icon(&self, cv: &mut Canvas, along: f32, rgb: [u8; 3], mark: u8) {
        let size = (ICON * self.scale).round();
        let r = self.area((along, along + size), self.stage.icons);
        cv.fill_round_rect(&r, size * 0.24, rgb, 1.0);
        let part = |x0: f32, y0: f32, x1: f32, y1: f32| {
            rectf(r.left + size * x0, r.top + size * y0, r.left + size * x1, r.top + size * y1)
        };
        cv.fill_round_rect(&part(0.05, 0.05, 0.95, 0.42), size * 0.2, [255, 255, 255], 0.16);
        let mut white = |x0: f32, y0: f32, x1: f32, y1: f32, round: f32| {
            cv.fill_round_rect(&part(x0, y0, x1, y1), size * round, [255, 255, 255], 0.95);
        };
        match mark {
            0 => white(0.30, 0.30, 0.70, 0.70, 0.20),
            1 => (0..3).for_each(|i| {
                let y = 0.30 + 0.16 * i as f32;
                white(0.28, y, 0.72 - 0.10 * i as f32, y + 0.08, 0.04);
            }),
            2 => (0..3).for_each(|i| {
                let x = 0.28 + 0.17 * i as f32;
                white(x, 0.60 - 0.14 * i as f32, x + 0.11, 0.72, 0.03);
            }),
            3 => {
                white(0.28, 0.32, 0.72, 0.62, 0.05);
                white(0.42, 0.66, 0.58, 0.72, 0.02);
            }
            4 => (0..4).for_each(|i| {
                let (x, y) = (0.30 + 0.22 * (i % 2) as f32, 0.30 + 0.22 * (i / 2) as f32);
                white(x, y, x + 0.17, y + 0.17, 0.04);
            }),
            _ => {
                white(0.44, 0.28, 0.56, 0.72, 0.05);
                white(0.28, 0.44, 0.72, 0.56, 0.05);
            }
        }
    }

    /// The way from the deck `from` to the other one. `forward`: it is the next one.
    fn draw(&self, layer: &mut Option<Bitmap>, motion: DeckMotion, lo: usize, f: f32) -> Bitmap {
        let mut frame = Bitmap::empty(self.size.0, self.size.1);
        let mut cv = frame.canvas();
        let (a, b) = (&self.decks[lo], &self.decks[1 - lo]);
        if self.look.scope == DeckScope::Dock {
            self.stage.compose(&mut cv, motion, &a.face, &b.face, f);
            return frame;
        }
        // The bar and the shared icons go straight to their new places.
        let m = |x: (f32, f32), y: (f32, f32)| (mix(x.0, y.0, f), mix(x.1, y.1, f));
        self.draw_bar(&mut cv, m(a.bar, b.bar));
        self.draw_ends(&mut cv, m(a.ends, b.ends));
        self.stage.compose_middle(&mut cv, layer, self.size, motion, &a.face, &b.face, f);
        frame
    }
}

/// The deck that comes first on the way, and the movement along it.
struct Run {
    lo: usize,
    path: Path,
    motion: DeckMotion,
}

#[derive(Default)]
pub(super) struct MotionPreview {
    scene: Option<Scene>,
    layer: Option<Bitmap>,
    /// The deck that is shown at rest.
    shown: usize,
    run: Option<Run>,
    texture: Option<TextureHandle>,
}

impl MotionPreview {
    /// Goes to the next or the previous deck.
    pub fn play(&mut self, motion: DeckMotion, ms: u32, forward: bool) {
        // Which of the two comes first is the only difference between the directions.
        let from = self.shown;
        self.shown = 1 - from;
        self.texture = None;
        self.run = (motion != DeckMotion::None).then(|| {
            let time = Duration::from_millis(ms as u64);
            let (lo, a, b) = if forward { (from, 0, 1) } else { (1 - from, 1, 0) };
            Run { lo, path: Path::new(a, b, Instant::now(), time), motion }
        });
    }

    /// Draws the picture, and goes on drawing while something moves.
    pub fn show(&mut self, ui: &mut egui::Ui, look: Look) {
        let across = look.edge.is_horizontal();
        let size = if across { Vec2::new(LENGTH, DEPTH) } else { Vec2::new(DEPTH, LENGTH) };
        let fit = (ui.available_width() / size.x).min(1.0);
        let (rect, resp) = ui.allocate_exact_size(size * fit, Sense::hover());
        let name = tr("Preview of the motion", "モーションのプレビュー");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
        let scale = (ui.ctx().pixels_per_point() * fit).clamp(0.5, 4.0);
        if self.scene.as_ref().is_none_or(|s| s.look != look || s.scale != scale) {
            self.scene = Some(Scene::new(look, scale));
            self.layer = None;
            self.texture = None;
        }
        let Some(scene) = &self.scene else { return };
        let now = Instant::now();
        if self.run.as_ref().is_some_and(|r| r.path.done(now)) {
            self.run = None;
            self.layer = None;
            self.texture = None;
        }
        let frame = match &self.run {
            Some(run) => {
                ui.ctx().request_repaint();
                Some(scene.draw(&mut self.layer, run.motion, run.lo, run.path.at(now)))
            }
            None if self.texture.is_none() => {
                Some(scene.draw(&mut self.layer, DeckMotion::None, self.shown, 0.0))
            }
            None => None,
        };
        if let Some(frame) = frame {
            let pixels = frame
                .pixels()
                .iter()
                .map(|p| {
                    Color32::from_rgba_premultiplied((p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8)
                })
                .collect();
            let image = egui::ColorImage::new([frame.width as usize, frame.height as usize], pixels);
            match &mut self.texture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => {
                    let made = ui.ctx().load_texture("motion-preview", image, egui::TextureOptions::LINEAR);
                    self.texture = Some(made);
                }
            }
        }
        if ui.is_rect_visible(rect) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let back = backdrop_texture(ui.ctx(), look.dark);
            let shape = egui::epaint::RectShape::filled(rect, 12.0, Color32::WHITE);
            ui.painter().add(shape.with_texture(back.id(), uv));
            if let Some(t) = &self.texture {
                ui.painter().image(t.id(), rect, uv, Color32::WHITE);
            }
            let rim = Color32::from_white_alpha(if look.dark { 36 } else { 150 });
            ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.0, rim), StrokeKind::Inside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks() -> impl Iterator<Item = Look> {
        Edge::ALL.into_iter().flat_map(|edge| {
            [(DeckScope::Items, true), (DeckScope::Dock, true), (DeckScope::Dock, false)]
                .map(|(scope, shared)| Look { scope, shared, edge, dark: false })
        })
    }

    #[test]
    fn every_motion_goes_from_one_deck_to_the_other() {
        for look in looks() {
            let scene = Scene::new(look, 1.0);
            let mut layer = None;
            let rest = [0, 1].map(|deck| scene.draw(&mut None, DeckMotion::None, deck, 0.0));
            assert_ne!(rest[0].pixels(), rest[1].pixels());
            for &motion in look.scope.motions().iter().filter(|m| **m != DeckMotion::None) {
                for lo in 0..2 {
                    let mut at = |f: f32| scene.draw(&mut layer, motion, lo, f);
                    assert!(at(0.0).pixels() == rest[lo].pixels(), "{look:?} {motion:?} start");
                    let middle = at(0.4);
                    assert!(middle.pixels() != rest[0].pixels() && middle.pixels() != rest[1].pixels());
                    assert!(middle.pixels().iter().any(|p| p >> 24 > 0), "{look:?} {motion:?} is never empty");
                    assert!(at(1.0).pixels() == rest[1 - lo].pixels(), "{look:?} {motion:?} end");
                }
            }
        }
    }

    /// All that rises stays in the picture: nothing touches the side away from the edge.
    #[test]
    fn the_picture_has_room_for_every_motion() {
        for look in looks() {
            let scene = Scene::new(look, 1.0);
            let (w, h) = (scene.size.0 as usize, scene.size.1 as usize);
            for &motion in look.scope.motions() {
                for i in 1..10 {
                    let frame = scene.draw(&mut None, motion, 0, i as f32 / 10.0);
                    let px = frame.pixels();
                    let clear = |mut line: Box<dyn Iterator<Item = usize>>| line.all(|p| px[p] >> 24 == 0);
                    let far: Box<dyn Iterator<Item = usize>> = match look.edge {
                        Edge::Bottom => Box::new(0..w),
                        Edge::Top => Box::new((h - 1) * w..h * w),
                        Edge::Left => Box::new((0..h).map(move |y| y * w + w - 1)),
                        Edge::Right => Box::new((0..h).map(move |y| y * w)),
                    };
                    assert!(clear(far), "{look:?} {motion:?} {i}");
                }
            }
        }
    }

    #[test]
    fn both_directions_end_at_the_other_deck() {
        let mut preview = MotionPreview::default();
        preview.play(DeckMotion::Slide, 220, true);
        let run = preview.run.as_ref().unwrap();
        assert_eq!((preview.shown, run.lo, run.path.to), (1, 0, 1));
        preview.play(DeckMotion::Slide, 220, false);
        // Back to the first one: the same way with a shrinking position.
        let run = preview.run.as_ref().unwrap();
        assert_eq!((preview.shown, run.lo, run.path.to), (0, 0, 0));
        preview.play(DeckMotion::None, 220, true);
        assert_eq!((preview.shown, preview.run.is_none()), (1, true));
    }
}
