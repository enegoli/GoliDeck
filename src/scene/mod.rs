//! Small pictures with places to click, described before they are drawn: the widgets on the
//! dock, their panels, and the pictures of widgets in the settings.
//!
//! A scene knows no pixels and no windows, so what is on it can be tested as it is. Its
//! unit is a pixel at 100% scaling. [`paint::Painter`] draws it at any size.

pub mod paint;
pub mod theme;

use std::sync::Arc;

use crate::live::media::Art;
use crate::widget_icons::Sign;

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// A smaller one inside (negative: a larger one around).
    pub fn inset(self, x: f32, y: f32) -> Rect {
        rect(self.x + x, self.y + y, (self.w - 2.0 * x).max(0.0), (self.h - 2.0 * y).max(0.0))
    }

    /// A square of this size in the middle.
    pub fn middle(self, side: f32) -> Rect {
        rect(self.x + (self.w - side) * 0.5, self.y + (self.h - side) * 0.5, side, side)
    }

    /// `count` equal parts side by side.
    pub fn columns(self, count: usize, gap: f32) -> impl Iterator<Item = Rect> {
        let w = (self.w - gap * (count - 1) as f32) / count as f32;
        (0..count).map(move |i| rect(self.x + (w + gap) * i as f32, self.y, w, self.h))
    }

    /// Cuts a part off at the left, and another one at the right.
    pub fn cut_left(&mut self, w: f32) -> Rect {
        let part = rect(self.x, self.y, w.min(self.w), self.h);
        self.x += part.w;
        self.w -= part.w;
        part
    }

    pub fn cut_right(&mut self, w: f32) -> Rect {
        let w = w.min(self.w);
        self.w -= w;
        rect(self.right(), self.y, w, self.h)
    }
}

/// The part a color plays. The theme decides what it looks like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink {
    Text,
    Muted,
    /// For what does not matter now. Not for anything that has to be read.
    Faint,
    Accent,
    OnAccent,
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Weight {
    Light,
    Regular,
    Semibold,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Surface {
    /// Nothing until the pointer is on it.
    Quiet,
    /// A piece of glass.
    Glass,
    /// Filled with the accent color: switched on, or the main button.
    On,
}

#[derive(Clone, Debug)]
pub enum Draw {
    /// The tile that a widget on the dock lies on.
    Tile,
    Fill { ink: Ink, alpha: f32, radius: f32 },
    Surface { surface: Surface, radius: f32 },
    Text { text: String, size: f32, weight: Weight, ink: Ink, align: Align, lines: u32 },
    Sign { sign: Sign, ink: Ink, alpha: f32 },
    /// A circle that is filled clockwise from the top.
    Ring { value: f32, ink: Ink, width: f32 },
    /// `dim`: muted, or not known.
    Slider { value: f32, dim: bool },
    /// Ground for a text field.
    Field { radius: f32 },
    /// Like a slider, but only to look at.
    Bar { value: f32, ink: Ink },
    Graph { values: Vec<f32>, ink: Ink },
    Art { art: Arc<Art>, radius: f32 },
    /// Hands of a clock, as parts of a full turn. The second hand has the accent color.
    Hands { hour: f32, minute: f32, second: Option<f32> },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub rect: Rect,
    pub draw: Draw,
    /// The spot it belongs to: it looks different under the pointer.
    pub spot: Option<usize>,
}

/// A place that can be clicked, or a slider that can be moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot<A> {
    pub rect: Rect,
    pub act: A,
    /// Value of a slider.
    pub slider: Option<f32>,
    pub radius: f32,
}

#[derive(Clone, Debug)]
pub struct Scene<A> {
    pub w: f32,
    pub h: f32,
    pub nodes: Vec<Node>,
    pub spots: Vec<Spot<A>>,
}

/// Half of the width of a slider's knob: it stays inside of the track.
pub const KNOB: f32 = 9.0;

/// Where a slider stands when the pointer is at `x`.
pub fn slider_value(rect: Rect, x: f32) -> f32 {
    let w = (rect.w - 2.0 * KNOB).max(1.0);
    ((x - rect.x - KNOB) / w).clamp(0.0, 1.0)
}

impl<A> Scene<A> {
    pub fn new(w: f32, h: f32) -> Self {
        Scene { w, h, nodes: Vec::new(), spots: Vec::new() }
    }

    pub fn add(&mut self, rect: Rect, draw: Draw) {
        self.nodes.push(Node { rect, draw, spot: None });
    }

    pub fn text(&mut self, rect: Rect, text: impl Into<String>, size: f32, weight: Weight, ink: Ink, align: Align) {
        self.add(rect, Draw::Text { text: text.into(), size, weight, ink, align, lines: 1 });
    }

    pub fn sign(&mut self, rect: Rect, sign: Sign, ink: Ink) {
        self.add(rect, Draw::Sign { sign, ink, alpha: 1.0 });
    }

    pub fn fill(&mut self, rect: Rect, radius: f32, ink: Ink, alpha: f32) {
        self.add(rect, Draw::Fill { ink, alpha, radius });
    }

    /// An empty button. What is drawn next lies on it.
    pub fn button(&mut self, rect: Rect, surface: Surface, radius: f32, act: A) {
        let spot = Some(self.spots.len());
        self.nodes.push(Node { rect, draw: Draw::Surface { surface, radius }, spot });
        self.spots.push(Spot { rect, act, slider: None, radius });
    }

    pub fn sign_button(&mut self, rect: Rect, surface: Surface, sign: Sign, side: f32, act: A) {
        self.button(rect, surface, rect.h * 0.5, act);
        let ink = if surface == Surface::On { Ink::OnAccent } else { Ink::Text };
        self.sign(rect.middle(side), sign, ink);
    }

    pub fn text_button(&mut self, rect: Rect, surface: Surface, text: impl Into<String>, act: A) {
        self.button(rect, surface, (rect.h * 0.5).min(10.0), act);
        let ink = if surface == Surface::On { Ink::OnAccent } else { Ink::Text };
        self.text(rect.inset(6.0, 0.0), text, 12.5, Weight::Semibold, ink, Align::Center);
    }

    pub fn slider(&mut self, rect: Rect, value: f32, dim: bool, act: A) {
        let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let spot = Some(self.spots.len());
        self.nodes.push(Node { rect, draw: Draw::Slider { value, dim }, spot });
        self.spots.push(Spot { rect, act, slider: Some(value), radius: rect.h * 0.5 });
    }

    /// Draws a slider at another value than the one it was made with.
    pub fn move_slider(&mut self, spot: usize, to: f32) {
        if let Some(slider) = self.spots.get_mut(spot).and_then(|s| s.slider.as_mut()) {
            *slider = to;
        }
        for node in self.nodes.iter_mut().filter(|n| n.spot == Some(spot)) {
            if let Draw::Slider { value, .. } = &mut node.draw {
                *value = to;
            }
        }
    }

    /// The topmost spot at a place.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.spots.iter().rposition(|s| s.rect.contains(x, y))
    }

    /// Whether all of it lies inside and no two places to click overlap.
    #[cfg(test)]
    pub fn check(&self) -> Result<(), String>
    where
        A: std::fmt::Debug,
    {
        let inside = |r: Rect| r.x >= -0.01 && r.y >= -0.01 && r.right() <= self.w + 0.01 && r.bottom() <= self.h + 0.01;
        for n in &self.nodes {
            if !inside(n.rect) || !n.rect.w.is_finite() || !n.rect.h.is_finite() {
                return Err(format!("outside of {} x {}: {n:?}", self.w, self.h));
            }
            if n.rect.w <= 0.0 || n.rect.h <= 0.0 {
                return Err(format!("empty: {n:?}"));
            }
        }
        for (i, a) in self.spots.iter().enumerate() {
            for b in &self.spots[i + 1..] {
                let apart = a.rect.right() <= b.rect.x + 0.01
                    || b.rect.right() <= a.rect.x + 0.01
                    || a.rect.bottom() <= b.rect.y + 0.01
                    || b.rect.bottom() <= a.rect.y + 0.01;
                if !apart {
                    return Err(format!("{a:?} overlaps {b:?}"));
                }
            }
        }
        Ok(())
    }

    /// Everything that can be read on it.
    #[cfg(test)]
    pub fn words(&self) -> String {
        let text = |n: &Node| if let Draw::Text { text, .. } = &n.draw { Some(text.clone()) } else { None };
        self.nodes.iter().filter_map(text).collect::<Vec<_>>().join("|")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_are_divided_without_a_rest() {
        let r = rect(10.0, 5.0, 100.0, 20.0);
        let parts: Vec<Rect> = r.columns(3, 5.0).collect();
        assert_eq!((parts[0].x, parts[2].right()), (10.0, 110.0));
        assert_eq!(parts[1].x - parts[0].right(), 5.0);
        let mut rest = r;
        assert_eq!(rest.cut_left(30.0), rect(10.0, 5.0, 30.0, 20.0));
        assert_eq!(rest.cut_right(20.0), rect(90.0, 5.0, 20.0, 20.0));
        assert_eq!(rest, rect(40.0, 5.0, 50.0, 20.0));
        assert_eq!(rest.cut_left(500.0).w, 50.0);
        assert_eq!(rest.w, 0.0);
        assert_eq!(r.middle(10.0), rect(55.0, 10.0, 10.0, 10.0));
    }

    #[test]
    fn a_slider_follows_the_pointer_and_stops_at_its_ends() {
        let r = rect(20.0, 0.0, 118.0, 20.0);
        assert_eq!(slider_value(r, 79.0), 0.5);
        assert_eq!(slider_value(r, -500.0), 0.0);
        assert_eq!(slider_value(r, 137.0), 1.0);
        assert_eq!(slider_value(rect(0.0, 0.0, 5.0, 5.0), 900.0), 1.0);
    }

    #[test]
    fn the_topmost_place_is_hit() {
        let mut s = Scene::new(100.0, 100.0);
        s.button(rect(0.0, 0.0, 60.0, 60.0), Surface::Glass, 5.0, "below");
        s.button(rect(40.0, 40.0, 60.0, 60.0), Surface::Glass, 5.0, "above");
        assert_eq!(s.hit(50.0, 50.0).map(|i| s.spots[i].act), Some("above"));
        assert_eq!(s.hit(10.0, 10.0).map(|i| s.spots[i].act), Some("below"));
        assert_eq!(s.hit(99.0, 1.0), None);
        assert!(s.check().is_err());
        s.slider(rect(0.0, 0.0, 10.0, 5.0), f32::NAN, false, "slider");
        assert_eq!(s.spots[2].slider, Some(0.0));
        s.move_slider(2, 0.3);
        s.move_slider(0, 0.3);
        assert_eq!((s.spots[2].slider, s.spots[0].slider), (Some(0.3), None));
        assert!(matches!(s.nodes[2].draw, Draw::Slider { value: 0.3, .. }));
    }
}
