//! Draws scenes on a canvas. Text and signs are kept, as most of them stay the same from
//! one picture to the next.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_LINE_SPACING_METHOD_DEFAULT,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP, IDWriteFontCollection,
};
use windows::core::{HSTRING, w};

use super::theme::{Ground, Theme};
use super::{Align, Draw, Ink, KNOB, Node, Rect, Rgb, Scene, Surface, Weight};
use crate::dock::gfx::{Bitmap, Bmp, Canvas, Gfx, Mask, RectF, rectf};
use crate::dock::shapes;
use crate::dock::window_list::halo;
use crate::config::IconShape;
use crate::i18n::{Lang, current};
use crate::live::media::Art;
use crate::vector::render_svg;

/// Which spot the pointer is on, which one is held down, and which one the keyboard has.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Touch {
    pub hover: Option<usize>,
    pub down: Option<usize>,
    pub focus: Option<usize>,
}

/// Size in quarters of a pixel, weight, width in pixels, lines and the text.
type LabelKey = (Lang, i32, Weight, i32, u32, String);

struct Label {
    mask: Mask,
    halo: Mask,
    width: f32,
    height: f32,
}

type Glows = HashMap<(String, u32), Option<Rc<Mask>>>;
type Pictures = HashMap<(usize, u32, i32), (Arc<Art>, Bmp)>;

#[derive(Default)]
pub struct Painter {
    labels: RefCell<HashMap<LabelKey, Option<Rc<Label>>>>,
    signs: RefCell<HashMap<(String, u32, Rgb), Option<Bmp>>>,
    /// The halos of signs.
    glows: RefCell<Glows>,
    grounds: RefCell<HashMap<(String, u32, u32), Bmp>>,
    pictures: RefCell<Pictures>,
    latin: RefCell<Option<&'static str>>,
}

/// More than any panel shows. A clock would otherwise collect a text for every second.
const KEPT: usize = 400;

/// Where a scene goes on the canvas.
#[derive(Clone, Copy)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    /// Pixels for one unit.
    pub scale: f32,
}

impl Place {
    fn rect(self, r: Rect) -> RectF {
        let at = |v: f32, origin: f32| (origin + v * self.scale).round();
        rectf(at(r.x, self.x), at(r.y, self.y), at(r.right(), self.x), at(r.bottom(), self.y))
    }
}

fn is_latin(text: &str) -> bool {
    text.chars().all(|c| (c as u32) < 0x2E80)
}

impl Painter {
    /// The newer font of Windows 11 has better shapes at large sizes.
    fn latin_font(&self, gfx: &Gfx) -> &'static str {
        self.latin.borrow_mut().get_or_insert_with(|| unsafe {
            let mut fonts: Option<IDWriteFontCollection> = None;
            let (mut index, mut exists) = (0, windows::core::BOOL::default());
            let found = gfx.dwrite.GetSystemFontCollection(&mut fonts, false).is_ok()
                && fonts.is_some_and(|f| {
                    f.FindFamilyName(w!("Segoe UI Variable Display"), &mut index, &mut exists).is_ok()
                });
            if found && exists.as_bool() { "Segoe UI Variable Display" } else { "Segoe UI" }
        })
    }

    fn label(&self, gfx: &Gfx, text: &str, size: f32, weight: Weight, width: f32, lines: u32) -> Option<Rc<Label>> {
        if text.is_empty() || width < 1.0 || size < 1.0 {
            return None;
        }
        let key = (current(), (size * 4.0).round() as i32, weight, width.round() as i32, lines, text.to_string());
        let mut labels = self.labels.borrow_mut();
        if labels.len() > KEPT {
            labels.clear();
        }
        labels.entry(key).or_insert_with(|| self.make_label(gfx, text, size, weight, width, lines).map(Rc::new)).clone()
    }

    fn make_label(&self, gfx: &Gfx, text: &str, size: f32, weight: Weight, width: f32, lines: u32) -> Option<Label> {
        let lang = current();
        let family = if is_latin(text) || !lang.is_wide() { self.latin_font(gfx) } else { lang.font() };
        let weight = DWRITE_FONT_WEIGHT(match weight {
            Weight::Light => 350,
            Weight::Regular => 400,
            Weight::Semibold => 600,
        });
        unsafe {
            let format = gfx
                .dwrite
                .CreateTextFormat(
                    &HSTRING::from(family),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &HSTRING::from(lang.locale()),
                )
                .ok()?;
            let wrap = if lines > 1 { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP };
            format.SetWordWrapping(wrap).ok()?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_DEFAULT, 0.0, 0.0).ok()?;
            let sign = gfx.dwrite.CreateEllipsisTrimmingSign(&format).ok()?;
            let trimming =
                DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trimming, &sign).ok()?;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let height = size * 1.5 * lines as f32;
            let layout = gfx.dwrite.CreateTextLayout(&wide, &format, width, height).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mask = gfx.rasterize(&layout)?;
            Some(Label { halo: halo(&mask), mask, width: m.width.min(width), height: m.height })
        }
    }

    fn svg(&self, svg: String, px: u32, rgb: Rgb) -> Option<Bmp> {
        let mut signs = self.signs.borrow_mut();
        if signs.len() > KEPT {
            signs.clear();
        }
        signs
            .entry((svg, px, rgb))
            .or_insert_with_key(|(svg, px, rgb)| {
                let image = render_svg(svg, *px, Some(*rgb))?;
                Some(Rc::new(Bitmap::from_rgba(image.width, image.height, image.pixels)))
            })
            .clone()
    }

    fn glow(&self, svg: &str, px: u32) -> Option<Rc<Mask>> {
        let mut glows = self.glows.borrow_mut();
        if glows.len() > KEPT {
            glows.clear();
        }
        glows
            .entry((svg.to_string(), px))
            .or_insert_with(|| {
                let image = render_svg(svg, px, Some([0; 3]))?;
                let data = image.pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                let shape = Mask { x: 0, y: 0, w: image.width as i32, h: image.height as i32, data };
                Some(Rc::new(halo(&shape)))
            })
            .clone()
    }

    fn ground(&self, ground: &Ground, w: u32, h: u32, scale: f32) -> Bmp {
        let mut grounds = self.grounds.borrow_mut();
        if grounds.len() > 60 {
            grounds.clear();
        }
        let key = (format!("{ground:?}{scale}"), w, h);
        let make = || Rc::new(shapes::tile_ground(&ground.style, ground.dark, w, h, scale));
        grounds.entry(key).or_insert_with(make).clone()
    }

    fn picture(&self, art: &Arc<Art>, px: u32, radius: f32) -> Bmp {
        let mut pictures = self.pictures.borrow_mut();
        if pictures.len() > 24 {
            pictures.clear();
        }
        let key = (Arc::as_ptr(art) as usize, px, radius.round() as i32);
        // The picture is kept with its copy, so no other one can take its address.
        let (_, copy) = pictures.entry(key).or_insert_with(|| {
            let image = Bitmap::from_bgra(art.size, art.size, &art.bgra);
            (art.clone(), Rc::new(rounded(&image, px, radius)))
        });
        copy.clone()
    }

    fn square(&self, cv: &mut Canvas, svg: String, r: &RectF, rgb: Rgb, alpha: f32) {
        let side = r.width().min(r.height()).max(1.0);
        if let Some(image) = self.svg(svg, side as u32, rgb) {
            let (x, y) = ((r.left + r.right - side) * 0.5, (r.top + r.bottom - side) * 0.5);
            let (x, y) = (x.round(), y.round());
            cv.draw_bitmap(&image, &rectf(x, y, x + side, y + side), alpha, None);
        }
    }

    pub fn draw<A>(&self, gfx: &Gfx, cv: &mut Canvas, scene: &Scene<A>, theme: &Theme, at: Place, touch: Touch) {
        for node in &scene.nodes {
            self.node(gfx, cv, node, theme, at, touch);
        }
        if let Some(spot) = touch.focus.and_then(|i| scene.spots.get(i)) {
            let r = at.rect(spot.rect.inset(-2.0, -2.0));
            let radius = (spot.radius + 2.0) * at.scale;
            for i in 0..(2.0 * at.scale).round() as i32 {
                let i = i as f32;
                let r = rectf(r.left + i, r.top + i, r.right - i, r.bottom - i);
                cv.stroke_round_rect(&r, radius - i, theme.accent, 1.0);
            }
        }
    }

    fn node(&self, gfx: &Gfx, cv: &mut Canvas, node: &Node, theme: &Theme, at: Place, touch: Touch) {
        let r = at.rect(node.rect);
        let k = at.scale;
        let hot = node.spot.is_some() && touch.hover == node.spot;
        let down = node.spot.is_some() && touch.down == node.spot;
        match &node.draw {
            Draw::Tile => {
                if let Some(ground) = theme.ground.as_ref().filter(|g| g.style.shape != IconShape::None) {
                    let pane = self.ground(ground, r.width() as u32, r.height() as u32, k);
                    cv.draw_bitmap(&pane, &r, 1.0, None);
                }
            }
            Draw::Fill { ink, alpha, radius } => {
                cv.fill_round_rect(&r, (radius * k).min(r.height() * 0.5), theme.ink(*ink), *alpha);
            }
            Draw::Surface { surface, radius } => {
                let radius = (radius * k).min(r.height() * 0.5);
                let (rest, lit) = theme.glass;
                let pressed = if down { 0.06 } else { 0.0 };
                match surface {
                    Surface::Quiet if hot => cv.fill_round_rect(&r, radius, theme.tint, lit * 0.8 + pressed),
                    Surface::Quiet => {}
                    Surface::Glass => {
                        cv.fill_round_rect(&r, radius, theme.tint, pressed + if hot { lit } else { rest });
                        cv.stroke_round_rect(&r, radius, [255; 3], theme.rim * 0.6);
                    }
                    Surface::On => {
                        cv.fill_round_rect(&r, radius, theme.accent, 1.0);
                        if hot {
                            cv.fill_round_rect(&r, radius, [255; 3], 0.14 - pressed);
                        }
                    }
                }
            }
            Draw::Text { text, size, weight, ink, align, lines } => {
                let Some(label) = self.label(gfx, text, size * k, *weight, r.width(), *lines) else { return };
                let free = r.width() - label.width;
                let x = match align {
                    Align::Start => r.left,
                    Align::Center => r.left + free * 0.5,
                    Align::End => r.left + free,
                };
                let y = if *lines > 1 { r.top } else { r.top + (r.height() - label.height) * 0.5 };
                let (halo, strength) = theme.halo;
                // On the accent color it is readable by itself.
                if *ink != Ink::OnAccent && strength > 0.0 {
                    cv.draw_mask(&label.halo, x, y, halo, strength);
                }
                cv.draw_mask(&label.mask, x, y, theme.ink(*ink), 1.0);
            }
            Draw::Sign { sign, ink, alpha } => {
                let svg = sign.svg();
                let (halo, strength) = theme.halo;
                let side = r.width().min(r.height()).max(1.0);
                // On a panel it is large enough by itself.
                if theme.ground.is_some()
                    && strength > 0.0
                    && let Some(glow) = self.glow(&svg, side as u32)
                {
                    let (x, y) = ((r.left + r.right - side) * 0.5, (r.top + r.bottom - side) * 0.5);
                    cv.draw_mask(&glow, x.round(), y.round(), halo, strength * alpha);
                }
                self.square(cv, svg, &r, theme.ink(*ink), *alpha);
            }
            Draw::Ring { value, ink, width } => {
                self.square(cv, ring(1.0, *width), &r, theme.tint, 0.16);
                if *value > 0.004 {
                    self.square(cv, ring(*value, *width), &r, theme.ink(*ink), 1.0);
                }
            }
            Draw::Slider { value, dim } => {
                let knob = KNOB * k * if hot || down { 1.0 } else { 0.86 };
                let middle = (r.top + r.bottom) * 0.5;
                let thick = 3.0 * k;
                let track = rectf(r.left, middle - thick, r.right, middle + thick);
                cv.fill_round_rect(&track, thick, theme.tint, 0.18);
                let x = r.left + KNOB * k + value * (r.width() - 2.0 * KNOB * k);
                let (rgb, alpha) = if *dim { (theme.tint, 0.34) } else { (theme.accent, 1.0) };
                let filled = rectf(r.left, track.top, x, track.bottom);
                cv.fill_round_rect(&filled, thick, rgb, alpha);
                let circle = |grow: f32| {
                    let side = knob + grow;
                    rectf(x - side, middle - side, x + side, middle + side)
                };
                cv.fill_round_rect(&circle(1.0 * k), knob + k, [0; 3], if theme.dark { 0.30 } else { 0.16 });
                cv.fill_round_rect(&circle(0.0), knob, if *dim && theme.dark { theme.muted } else { [255; 3] }, 1.0);
                if !theme.dark {
                    let edge = if *dim { theme.muted } else { theme.accent };
                    cv.stroke_round_rect(&circle(0.0), knob, edge, 0.55);
                }
            }
            Draw::Field { radius } => {
                cv.fill_round_rect(&r, radius * k, theme.field, 1.0);
                cv.stroke_round_rect(&r, radius * k, theme.tint, 0.22);
            }
            Draw::Bar { value, ink } => {
                let radius = r.height() * 0.5;
                cv.fill_round_rect(&r, radius, theme.tint, 0.18);
                let w = r.width() * value.clamp(0.0, 1.0);
                if w > 0.5 {
                    // A small value is a dot, not a sliver.
                    let filled = rectf(r.left, r.top, r.left + w.max(r.height()), r.bottom);
                    cv.fill_round_rect(&filled, radius, theme.ink(*ink), 1.0);
                }
            }
            Draw::Graph { values, ink } => {
                const PLACES: usize = crate::live::system::System::KEPT;
                let step = r.width() / PLACES as f32;
                let thin = (step * 0.62).max(1.0);
                for (i, v) in values.iter().rev().take(PLACES).enumerate() {
                    let x = r.right - (i as f32 + 1.0) * step;
                    let h = (r.height() * v.clamp(0.0, 1.0)).max(1.0);
                    let bar = rectf(x, r.bottom - h, x + thin, r.bottom);
                    // The past fades away.
                    let age = 1.0 - 0.62 * i as f32 / PLACES as f32;
                    cv.fill_round_rect(&bar, thin * 0.5, theme.ink(*ink), age);
                }
            }
            Draw::Art { art, radius } => {
                let side = r.width().min(r.height()).max(1.0) as u32;
                let image = self.picture(art, side, radius * k);
                let end = (r.left + side as f32, r.top + side as f32);
                cv.draw_bitmap(&image, &rectf(r.left, r.top, end.0, end.1), 1.0, None);
            }
            Draw::Hands { hour, minute, second } => {
                self.square(cv, hand(*hour, 24.0, 7.5), &r, theme.text, 1.0);
                self.square(cv, hand(*minute, 36.0, 5.5), &r, theme.text, 1.0);
                if let Some(second) = second {
                    self.square(cv, hand(*second, 38.0, 2.6), &r, theme.accent, 1.0);
                }
                let dot = rectf(0.0, 0.0, r.width() * 0.09, 0.0).width();
                let (x, y) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
                let dot_rect = rectf(x - dot * 0.5, y - dot * 0.5, x + dot * 0.5, y + dot * 0.5);
                cv.fill_round_rect(&dot_rect, dot * 0.5, theme.text, 1.0);
            }
        }
    }
}

/// Place on a circle of a field of 100 x 100, `turn` from the top clockwise.
fn on_circle(turn: f32, radius: f32) -> (f32, f32) {
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    (50.0 + radius * sin, 50.0 - radius * cos)
}

fn ring(value: f32, width: f32) -> String {
    // Steps too small to see would only fill the memory.
    let value = (value.clamp(0.0, 1.0) * 200.0).round() / 200.0;
    let radius = 50.0 - width * 0.5;
    let line = format!(r#"fill="none" stroke="currentColor" stroke-width="{width}" stroke-linecap="round""#);
    let shape = if value >= 0.999 {
        format!(r#"<circle cx="50" cy="50" r="{radius}" {line}/>"#)
    } else {
        let (x, y) = on_circle(value, radius);
        let large = u8::from(value > 0.5);
        format!(r#"<path d="M50 {} A{radius} {radius} 0 {large} 1 {x:.2} {y:.2}" {line}/>"#, width * 0.5)
    };
    format!(r#"<svg viewBox="0 0 100 100">{shape}</svg>"#)
}

fn hand(turn: f32, length: f32, width: f32) -> String {
    let turn = (turn.rem_euclid(1.0) * 720.0).round() / 720.0;
    let (x, y) = on_circle(turn, length);
    format!(
        r#"<svg viewBox="0 0 100 100"><path d="M50 50L{x:.2} {y:.2}" fill="none" stroke="currentColor" stroke-width="{width}" stroke-linecap="round"/></svg>"#
    )
}

/// The picture at this size with round corners.
fn rounded(image: &Bitmap, px: u32, radius: f32) -> Bitmap {
    let all = rectf(0.0, 0.0, px as f32, px as f32);
    let mut shape = Bitmap::empty(px, px);
    shape.canvas().fill_round_rect(&all, radius, [255; 3], 1.0);
    let mut out = Bitmap::empty(px, px);
    out.canvas().draw_bitmap(image, &all, 1.0, None);
    for (p, s) in out.pixels_mut().iter_mut().zip(shape.pixels()) {
        *p = crate::dock::gfx::fade_px(*p, (s >> 24) as f32 / 255.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_and_hands_are_drawn_at_any_value() {
        let drawn = |svg: String| {
            let image = render_svg(&svg, 60, Some([255; 3])).unwrap();
            image.pixels.chunks(4).filter(|p| p[3] > 100).count()
        };
        let amounts: Vec<usize> = [0.05, 0.3, 0.5, 0.51, 0.8, 1.0].map(|v| drawn(ring(v, 12.0))).to_vec();
        assert!(amounts.is_sorted() && amounts[0] > 10, "{amounts:?}");
        // Half a ring is half of the whole one.
        assert!((amounts[2] as f32 / amounts[5] as f32 - 0.5).abs() < 0.08, "{amounts:?}");
        assert_eq!(ring(7.0, 12.0), ring(1.0, 12.0));
        for turn in [0.0, 0.25, 0.999, 3.5, -0.2] {
            assert!(drawn(hand(turn, 36.0, 6.0)) > 40);
        }
        let (x, y) = on_circle(0.25, 40.0);
        assert!((x - 90.0).abs() < 1e-3 && (y - 50.0).abs() < 1e-3);
    }

    #[test]
    fn corners_of_pictures_are_cut_off() {
        let image = Bitmap::from_fn(8, 8, |_, _| 0xFFFF_FFFF);
        let out = rounded(&image, 40, 12.0);
        assert_eq!(out.pixels()[0], 0);
        assert_eq!(out.pixels()[20 * 40 + 20], 0xFFFF_FFFF);
    }

    #[test]
    fn a_place_keeps_neighbors_together() {
        let at = Place { x: 3.0, y: 1.0, scale: 1.25 };
        let (a, b) = (super::super::rect(0.0, 0.0, 10.3, 5.0), super::super::rect(10.3, 0.0, 7.0, 5.0));
        assert_eq!(at.rect(a).right, at.rect(b).left);
    }
}
