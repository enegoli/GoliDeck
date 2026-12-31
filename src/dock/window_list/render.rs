//! Liquid glass drawing of the window list: the pane, its capsules, text and icons.
//!
//! The pane uses the dock's own glass shading over the blur of `glass::Backdrop`.
//! Nothing is read from the screen. Live thumbnails are placed on top by DWM.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{HSTRING, Interface};

use super::colors::{Colors, HIGHLIGHT, Rgb, colors};
use super::layout::{Hit, Layout, rect};
use super::{Choice, Popup, clip_title};
use crate::config::{Edge, WindowList};
use crate::dock::Dock;
use crate::dock::gfx::{Bitmap, Bmp, Canvas, Gfx, Mask, RectF, Surface, rectf};
use crate::dock::shapes::{GlassLook, glass_background_for_edge, glass_glint};
use crate::i18n::{current, tr};

const CLOSE_RED: Rgb = [208, 50, 40];
const ON_RED: Rgb = [255; 3];
const RIM: Rgb = [250, 253, 255];

const GLYPH_MINIMIZE: &str = "\u{E921}";
const GLYPH_CLOSE: &str = "\u{E8BB}";
const GLYPH_PREV: &str = "\u{E76B}";
const GLYPH_NEXT: &str = "\u{E76C}";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Font {
    Body,
    Small,
    /// The Windows symbol font, part of both Windows 10 and 11.
    Symbol,
}

/// Font, width and text.
type LabelKey = (Font, i32, String);

struct Label {
    mask: Mask,
    halo: Mask,
    width: f32,
    height: f32,
}

/// What the user chose for the glass of the list.
#[derive(Clone, Copy)]
pub(super) struct Material {
    pub dark: bool,
    /// `None` follows the theme.
    pub color: Option<Rgb>,
    pub opacity: f32,
    pub lightweight: bool,
}

impl Material {
    fn colors(&self) -> Colors {
        colors(self.dark, self.color, self.opacity)
    }
}

pub(super) struct Painter {
    pub gfx: Gfx,
    formats: [Option<IDWriteTextFormat>; 3],
    labels: RefCell<HashMap<LabelKey, Option<Rc<Label>>>>,
    colors: Colors,
    pane: Bitmap,
    /// Room around the pane for its shadow.
    pub pad: i32,
}

fn format(dwrite: &IDWriteFactory, family: &str, px: i32) -> Option<IDWriteTextFormat> {
    unsafe {
        let format = dwrite
            .CreateTextFormat(
                &HSTRING::from(family),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px as f32,
                &HSTRING::from(current().locale()),
            )
            .ok()?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        let sign = dwrite.CreateEllipsisTrimmingSign(&format).ok()?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        format.SetTrimming(&trimming, &sign).ok()?;
        Some(format)
    }
}

/// Corners of the rows. The pane's corners run parallel to them.
fn cell_radius(l: &Layout) -> f32 {
    l.px(12) as f32
}

pub(super) fn pane_radius(l: &Layout) -> f32 {
    (l.px(12) + l.margin).min(l.px(28)) as f32
}

fn build_pane(l: &Layout, m: Material, pad: i32) -> Bitmap {
    let c = m.colors();
    let look = GlassLook {
        tint: c.body,
        custom_tint: m.color.is_some(),
        // Windows sends clicks on fully transparent pixels to the window below.
        tint_alpha: m.opacity.max(0.01),
        highlight: HIGHLIGHT,
        border: 0.8,
        shadow: if m.lightweight { 0.0 } else { 0.5 },
        dark: c.dark,
    };
    let radius = pane_radius(l);
    let (w, h) = l.size();
    // Only the middle is stretched when the pane is drawn, as on the dock.
    let len = (2 * radius.ceil() as i32 + 64).min(w);
    glass_background_for_edge(
        &look,
        len as u32,
        h as u32,
        radius,
        pad as u32,
        l.px(100) as f32 / 100.0,
        Edge::Bottom,
    )
}

impl Painter {
    pub fn new(l: &Layout, material: Material) -> windows::core::Result<Self> {
        let mut gfx = Gfx::new()?;
        let pad = l.px(12);
        let (w, h) = l.size();
        gfx.ensure_size(w + 2 * pad, h + 2 * pad)?;
        let family = current().font();
        let formats = [
            format(&gfx.dwrite, family, l.px(12)),
            format(&gfx.dwrite, family, l.px(11)),
            format(&gfx.dwrite, "Segoe MDL2 Assets", l.px(10)),
        ];
        Ok(Self {
            formats,
            labels: RefCell::default(),
            colors: material.colors(),
            pane: build_pane(l, material, pad),
            pad,
            gfx,
        })
    }

    /// Titles of another page are not needed again soon.
    pub fn forget_labels(&mut self) {
        self.labels.get_mut().clear();
    }

    pub fn icon(&self, icon: HICON) -> Option<Bmp> {
        unsafe {
            let source: IWICBitmapSource =
                self.gfx.wic.CreateBitmapFromHICON(icon).ok()?.cast().ok()?;
            Bitmap::from_wic(&source).map(Rc::new)
        }
    }

    fn label(&self, font: Font, s: &str, width: i32) -> Option<Rc<Label>> {
        if s.is_empty() || width <= 0 {
            return None;
        }
        self.labels
            .borrow_mut()
            .entry((font, width, s.to_string()))
            .or_insert_with(|| {
                let format = self.formats[font as usize].as_ref()?;
                let wide: Vec<u16> = s.encode_utf16().collect();
                unsafe {
                    let layout = self
                        .gfx
                        .dwrite
                        .CreateTextLayout(&wide, format, width as f32, 1000.0)
                        .ok()?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut m).ok()?;
                    let mask = self.gfx.rasterize(&layout)?;
                    Some(Rc::new(Label {
                        halo: halo(&mask),
                        mask,
                        width: m.width.min(width as f32),
                        height: m.height,
                    }))
                }
            })
            .clone()
    }

    fn text(&self, cv: &mut Canvas, font: Font, rc: RECT, s: &str, rgb: Rgb, center: bool) {
        let Some(label) = self.label(font, s, rc.right - rc.left) else {
            return;
        };
        let free = (rc.right - rc.left) as f32 - label.width;
        let x = rc.left as f32 + if center { free * 0.5 } else { 0.0 };
        let y = rc.top as f32 + ((rc.bottom - rc.top) as f32 - label.height) * 0.5;
        self.ink(cv, &label, x, y, rgb);
    }

    fn ink(&self, cv: &mut Canvas, label: &Label, x: f32, y: f32, rgb: Rgb) {
        let (halo, strength) = self.colors.halo;
        // White on the red close button is readable by itself.
        if rgb != ON_RED {
            cv.draw_mask(&label.halo, x, y, halo, strength);
        }
        cv.draw_mask(&label.mask, x, y, rgb, 1.0);
    }
}

/// The text grown by one pixel, with a soft edge around it.
pub(crate) fn halo(text: &Mask) -> Mask {
    const GROW: i32 = 3;
    let (w, h) = (text.w + 2 * GROW, text.h + 2 * GROW);
    let at = |data: &[u8], w: i32, h: i32, x: i32, y: i32| {
        let inside = (0..w).contains(&x) && (0..h).contains(&y);
        if inside {
            u32::from(data[(y * w + x) as usize])
        } else {
            0
        }
    };
    let around = |x: i32, y: i32| (-1..=1).flat_map(move |j| (-1..=1).map(move |i| (x + i, y + j)));
    let each = |f: &dyn Fn(i32, i32) -> u32| -> Vec<u8> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y).min(255) as u8)
            .collect()
    };
    let grown = each(&|x, y| {
        around(x - GROW, y - GROW)
            .map(|(x, y)| at(&text.data, text.w, text.h, x, y))
            .max()
            .unwrap_or(0)
    });
    let soft = each(&|x, y| {
        around(x, y)
            .map(|(x, y)| at(&grown, w, h, x, y))
            .sum::<u32>()
            / 9
    });
    // Full strength next to the strokes, fading outside of them.
    let data = grown
        .iter()
        .zip(&soft)
        .map(|(grown, soft)| *grown.max(soft))
        .collect();
    Mask {
        x: text.x - GROW,
        y: text.y - GROW,
        w,
        h,
        data,
    }
}

fn to_f(r: RECT) -> RectF {
    rectf(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32)
}

/// A piece of glass lying on the pane, lit from above like the pane itself: the rim is
/// bright at the top and fades along the sides.
fn capsule(cv: &mut Canvas, r: RECT, radius: f32, fill: (Rgb, f32), rim: f32) {
    let r = to_f(r);
    cv.fill_round_rect(&r, radius, fill.0, fill.1);
    const BANDS: i32 = 6;
    let reach = (2.0 * radius).min(r.height());
    for i in 0..BANDS {
        let top = r.top + (reach * i as f32 / BANDS as f32).round();
        let bottom = if i + 1 == BANDS {
            r.bottom
        } else {
            r.top + (reach * (i + 1) as f32 / BANDS as f32).round()
        };
        let fade = 1.0 - i as f32 / (BANDS - 1) as f32;
        cv.set_clip(Some(&rectf(r.left, top, r.right, bottom)));
        cv.stroke_round_rect(&r, radius, RIM, rim * (0.16 + 0.84 * fade * fade));
    }
    cv.set_clip(None);
}

fn hovered(p: &Popup, i: usize) -> bool {
    matches!(
        p.hover,
        Some(Hit::Choose(Choice::Activate(j) | Choice::Minimize(j) | Choice::Close(j))) if j == i
    )
}

/// Draws the whole list into the painter's surface.
pub(super) fn draw(p: &mut Popup) {
    let mut surf = std::mem::replace(&mut p.painter.gfx.surf, Surface::detached());
    let (w, h) = (surf.width, surf.height);
    {
        let mut cv = surf.canvas();
        cv.clear(rect(0, 0, w, h));
        draw_pane(p, &mut cv, w, h);
        let pad = p.painter.pad as f32;
        cv.set_transform(windows_numerics::Matrix3x2::translation(pad, pad));
        draw_footer(p, &mut cv);
        if p.rows.is_empty() {
            let message = tr("No open windows", "開いているウィンドウはありません");
            let rgb = p.painter.colors.muted;
            let cell = p.layout.cell(0);
            p.painter
                .text(&mut cv, Font::Body, cell, message, rgb, true);
        }
        for i in p.layout.page(p.selected, p.rows.len()) {
            draw_plate(p, &mut cv, i);
            draw_row(p, &mut cv, i);
        }
    }
    p.painter.gfx.surf = surf;
}

fn draw_pane(p: &Popup, cv: &mut Canvas, w: i32, h: i32) {
    let l = &p.layout;
    let (pad, pane) = (p.painter.pad as f32, &p.painter.pane);
    let radius = pane_radius(l);
    let side = (pad + radius.ceil() + 2.0).min((pane.width as f32 - 2.0) * 0.5);
    let all = rectf(0.0, 0.0, w as f32, h as f32);
    Dock::draw_nine(cv, pane, [side, 0.0, side, 0.0], all, 1.0, 1.0);
    if let Some(x) = p.pointer {
        // The reflection keeps the size it has on the dock instead of growing with the pane.
        let lip = rectf(pad, pad, w as f32 - pad, pad + l.px(56) as f32);
        let scale = l.px(100) as f32 / 100.0;
        glass_glint(cv, lip, radius, pad + x as f32, scale, 0.8);
    }
}

fn draw_footer(p: &Popup, cv: &mut Canvas) {
    let (l, painter) = (&p.layout, &p.painter);
    let c = &painter.colors;
    if let Some(rule) = l.rule {
        cv.fill_rect(&to_f(rule), c.tint, 0.12);
    }
    let round = l.line as f32 * 0.5;
    if let Some(r) = l.launch {
        let hot = p.hover == Some(Hit::Choose(Choice::Launch));
        let fill = if hot { c.button } else { 0.5 * c.button };
        capsule(cv, r, round, (c.tint, fill), c.rim);
        let label = tr("Launch", "起動");
        painter.text(cv, Font::Body, r, label, c.text, true);
    }
    if !l.pager {
        return;
    }
    let page = l.page(p.selected, p.rows.len());
    let pages = p.rows.len().div_ceil(l.capacity.max(1)).max(1);
    let current = p.selected / l.capacity.max(1) + 1;
    let mid = RECT {
        left: l.prev.right,
        right: l.next.left.max(l.prev.right),
        ..l.prev
    };
    let label = format!("{current} / {pages}");
    painter.text(cv, Font::Small, mid, &label, c.muted, true);
    for (r, glyph, enabled, hit) in [
        (l.prev, GLYPH_PREV, page.start > 0, Hit::Page(false)),
        (l.next, GLYPH_NEXT, page.end < p.rows.len(), Hit::Page(true)),
    ] {
        if p.hover == Some(hit) {
            capsule(cv, r, round, (c.tint, c.button), c.rim);
        }
        let rgb = if enabled { c.text } else { c.disabled };
        painter.text(cv, Font::Symbol, r, glyph, rgb, true);
    }
}

/// Everything behind the text of one window: selection, hover, preview and buttons.
fn draw_plate(p: &Popup, cv: &mut Canvas, i: usize) {
    let l = &p.layout;
    let c = &p.painter.colors;
    let cell = l.cell(i);
    let radius = cell_radius(l);
    let hot = hovered(p, i) && !p.gone[i];
    // On hover the keyboard is not used, so only the active window stands out.
    if i == p.selected && (!p.hover_mode || p.rows[i].active) {
        capsule(cv, cell, radius, c.selected, c.rim);
        if hot {
            cv.fill_round_rect(&to_f(cell), radius, c.tint, 0.4 * c.button);
        }
    } else if hot {
        capsule(cv, cell, radius, c.hover, 0.8 * c.rim);
    }
    if let Some(preview) = l.preview(cell)
        && p.thumbs[i].is_none()
    {
        cv.fill_round_rect(&to_f(preview), l.px(7) as f32, c.well.0, c.well.1);
    }
    if p.gone[i] {
        return;
    }
    if p.rows[i].active {
        let (long, thick) = (l.px(16), l.px(3));
        let bar = if matches!(l.kind, WindowList::Text | WindowList::Details) {
            let y = cell.top + (cell.bottom - cell.top - long) / 2;
            rect(cell.left + l.px(4), y, thick, long)
        } else {
            let x = cell.left + (cell.right - cell.left - long) / 2;
            rect(x, cell.bottom - thick - l.px(1), long, thick)
        };
        cv.fill_round_rect(&to_f(bar), thick as f32 / 2.0, c.accent, 1.0);
    }
    let round = l.line as f32 * 0.5;
    if p.hover == Some(Hit::Choose(Choice::Close(i))) {
        capsule(cv, l.button(cell, true), round, (CLOSE_RED, 0.95), 0.45);
    } else if p.hover == Some(Hit::Choose(Choice::Minimize(i))) {
        let fill = (c.tint, c.button);
        capsule(cv, l.button(cell, false), round, fill, c.rim);
    }
}

fn draw_row(p: &Popup, cv: &mut Canvas, i: usize) {
    let (l, painter) = (&p.layout, &p.painter);
    let c = &painter.colors;
    let cell = l.cell(i);
    let row = &p.rows[i];
    let gone = p.gone[i];
    let title = if gone {
        tr("Unavailable", "利用できません").to_string()
    } else {
        clip_title(&row.title)
    };
    let mark = if gone {
        ""
    } else if row.minimized {
        tr("Minimized", "最小化")
    } else if row.active {
        tr("Active", "使用中")
    } else {
        ""
    };
    let rgb = if gone || row.minimized {
        c.muted
    } else {
        c.text
    };
    match l.kind {
        WindowList::Text | WindowList::Details => {
            let ix = cell.left + l.px(13);
            let iy = cell.top + (cell.bottom - cell.top - l.icon) / 2;
            draw_icon(p, cv, i, rect(ix, iy, l.icon, l.icon));
            // Both buttons keep their place, so titles and states line up.
            let mut rc = RECT {
                left: ix + l.icon + l.px(10),
                right: l.button(cell, false).left - l.px(6),
                ..cell
            };
            if l.kind == WindowList::Details {
                let middle = (cell.top + cell.bottom) / 2;
                let upper = RECT {
                    top: middle - l.px(19),
                    bottom: middle + l.px(1),
                    ..rc
                };
                painter.text(cv, Font::Body, upper, &title, rgb, false);
                let file = short_path(&row.path);
                let detail = if mark.is_empty() {
                    file
                } else {
                    format!("{mark} · {file}")
                };
                let lower = RECT {
                    top: upper.bottom,
                    bottom: middle + l.px(18),
                    ..rc
                };
                painter.text(cv, Font::Small, lower, &detail, c.muted, false);
            } else {
                // The state has its own column: a long title must not push it out.
                if let Some(label) = painter.label(Font::Small, mark, rc.right - rc.left) {
                    let state = RECT {
                        left: rc.right - label.width.ceil() as i32,
                        ..rc
                    };
                    let y =
                        state.top as f32 + ((state.bottom - state.top) as f32 - label.height) * 0.5;
                    painter.ink(cv, &label, state.left as f32, y, c.muted);
                    rc.right = state.left - l.px(8);
                }
                painter.text(cv, Font::Body, rc, &title, rgb, false);
            }
        }
        WindowList::Strip | WindowList::Grid | WindowList::Icons => {
            let image = l.preview(cell).unwrap_or_else(|| l.tile_icon(cell));
            if p.thumbs[i].is_none() {
                let (w, h) = (image.right - image.left, image.bottom - image.top);
                let side = l.icon.min(w).min(h).max(1);
                let (x, y) = (image.left + (w - side) / 2, image.top + (h - side) / 2);
                draw_icon(p, cv, i, rect(x, y, side, side));
            }
            if l.kind != WindowList::Icons {
                let state = RECT {
                    left: image.left + l.px(3),
                    top: cell.top + l.px(1),
                    right: l.button(cell, false).left,
                    bottom: image.top,
                };
                painter.text(cv, Font::Small, state, mark, c.muted, false);
            }
            if let Some(rc) = l.title(cell) {
                painter.text(cv, Font::Body, rc, &title, rgb, true);
            } else if gone {
                painter.text(cv, Font::Small, cell, &title, rgb, true);
            }
        }
    }
    if gone {
        return;
    }
    let idle = if hovered(p, i) { c.text } else { c.muted };
    if !row.minimized {
        let r = l.button(cell, false);
        painter.text(cv, Font::Symbol, r, GLYPH_MINIMIZE, idle, true);
    }
    if l.close {
        let rgb = if p.hover == Some(Hit::Choose(Choice::Close(i))) {
            ON_RED
        } else {
            idle
        };
        let r = l.button(cell, true);
        painter.text(cv, Font::Symbol, r, GLYPH_CLOSE, rgb, true);
    }
}

fn draw_icon(p: &Popup, cv: &mut Canvas, i: usize, r: RECT) {
    if let Some(icon) = &p.icons[i] {
        cv.draw_bitmap(icon, &to_f(r), 1.0, None);
    }
}

fn short_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::POINT;

    use super::*;
    use crate::config::Config;
    use crate::dock::gfx::{blend_px, color};
    use crate::dock::window_list::colors::{contrast, mix};

    pub(super) fn layout(kind: WindowList, count: usize, launch: bool, dpi: u32) -> Layout {
        let mut cfg = Config::default();
        cfg.effects.lightweight = false;
        cfg.running.list = kind;
        cfg.running.limit = 6;
        let cursor = POINT { x: 900, y: 900 };
        Layout::new(&cfg, count, launch, cursor, rect(0, 0, 2560, 1400), dpi).unwrap()
    }

    pub(super) fn over(px: u32, back: Rgb) -> Rgb {
        let a = px >> 24;
        let ch = |shift: u32, b: u8| {
            (((px >> shift) & 0xFF) + (u32::from(b) * (255 - a) + 127) / 255).min(255) as u8
        };
        [ch(16, back[0]), ch(8, back[1]), ch(0, back[2])]
    }

    /// Whatever glass is chosen, no window behind it may hide the titles, also on the
    /// row under the pointer and the selected one.
    #[test]
    fn text_stays_readable_over_white_and_black_windows() {
        let l = layout(WindowList::Details, 6, true, 96);
        let chosen = [
            None,
            Some([255, 244, 200]),
            Some([28, 108, 240]),
            Some([128, 128, 128]),
            Some([90, 10, 40]),
        ];
        for (dark, color_of_glass) in [true, false]
            .into_iter()
            .flat_map(|dark| chosen.map(|c| (dark, c)))
        {
            for opacity in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let material = Material {
                    dark,
                    color: color_of_glass,
                    opacity,
                    lightweight: false,
                };
                let c = material.colors();
                let pane = build_pane(&l, material, 12);
                let (w, h) = (pane.width as i32, pane.height as i32);
                let fills = [
                    0,
                    color(c.tint, c.button),
                    color(c.hover.0, c.hover.1),
                    color(c.selected.0, c.selected.1),
                ];
                // From the first to the last line of text.
                for y in 12 + 10..h - 12 - 10 {
                    let px = pane.pixels()[(y * w + w / 2) as usize];
                    let seen = 1.0 - (px >> 24) as f32 / 255.0;
                    assert!(seen < 1.0, "clicks would fall through");
                    assert!(seen > 0.9 * (1.0 - opacity) - 0.1, "{opacity}: {seen}");
                    for (fill, back) in fills.iter().flat_map(|f| [(*f, [0; 3]), (*f, [255; 3])]) {
                        let shown = mix(over(blend_px(px, fill), back), c.halo.0, c.halo.1);
                        for ink in [c.text, c.muted] {
                            let ratio = contrast(ink, shown);
                            assert!(
                                ratio >= 4.5,
                                "{dark} {color_of_glass:?} {opacity} y={y} {fill:x}: {ratio}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_halo_surrounds_every_stroke() {
        let mut data = vec![0; 25];
        data[12] = 200;
        let text = Mask {
            x: 4,
            y: 5,
            w: 5,
            h: 5,
            data,
        };
        let halo = halo(&text);
        let at = |x: i32, y: i32| halo.data[((y - halo.y) * halo.w + x - halo.x) as usize];
        assert_eq!((at(6, 7), at(5, 6), at(7, 8)), (200, 200, 200));
        assert!(at(4, 7) > 0 && at(4, 7) < 200);
        assert_eq!(at(3, 7), 0);
    }
}

/// These need WIC, so they are not part of the default tests.
#[cfg(all(test, feature = "live-os-tests"))]
mod offscreen_tests {
    use windows::Win32::Foundation::HWND;

    use super::super::{Backdrop, Window, load_icon, on_move};
    use super::tests::{layout, over};
    use super::*;

    fn popup(kind: WindowList, dark: bool, dpi: u32, launch: bool, count: usize) -> Popup {
        glass_popup(kind, (dark, None, 0.5), dpi, launch, count)
    }

    fn glass_popup(
        kind: WindowList,
        (dark, color, opacity): (bool, Option<Rgb>, f32),
        dpi: u32,
        launch: bool,
        count: usize,
    ) -> Popup {
        let rows: Vec<Window> = [
            ("GoliDeck – リリースノート v0.1.9 の下書き.md", true, false),
            ("設計メモ", false, false),
            (
                "2026年度の計画と予算（最終版）.xlsx - 共有フォルダ",
                false,
                true,
            ),
            ("Downloads", false, false),
            ("", false, false),
            ("Quarterly report – final review.docx", false, true),
            ("Pictures", false, false),
            ("Music", false, false),
        ]
        .into_iter()
        .take(count)
        .map(|(title, active, minimized)| {
            let mut w = Window::sample(0, r"C:\Windows\explorer.exe", active, minimized);
            w.title = title.into();
            w
        })
        .collect();
        let layout = layout(kind, count, launch, dpi);
        let material = Material {
            dark,
            color,
            opacity,
            lightweight: false,
        };
        let painter = Painter::new(&layout, material).unwrap();
        let large = layout.icon > layout.px(16);
        Popup {
            hwnd: HWND::default(),
            owner: HWND::default(),
            minimized: rows.iter().map(|w| w.minimized).collect(),
            icons: rows
                .iter()
                .map(|row| painter.icon(load_icon(row, large)?.handle))
                .collect(),
            thumbs: rows.iter().map(|_| None).collect(),
            gone: (0..count).map(|i| i == 4).collect(),
            rows,
            selected: 0,
            hover: (count > 1).then_some(Hit::Choose(Choice::Close(1))),
            pointer: Some(layout.size().0 / 2),
            layout,
            reflects: true,
            hover_mode: false,
            entered: false,
            left_at: None,
            buttons_down: false,
            escape_down: false,
            done: false,
            choice: None,
            painter,
            backdrop: Rc::new(RefCell::new(Backdrop::new())),
            tracking: false,
        }
    }

    #[test]
    #[ignore = "live Windows OS integration test"]
    fn the_shadow_does_not_count_as_entering_or_leaving_the_list() {
        crate::dock::init_process();
        let mut p = popup(WindowList::Text, true, 96, true, 3);
        // Only the pointer state is under test: do not present to a window.
        p.done = true;
        p.hover_mode = true;
        (p.hover, p.pointer) = (None, None);
        let (w, h) = p.layout.size();
        for (x, y) in [(-1, 20), (w / 2, h), (w / 2, h + 11), (w + 5, 20)] {
            on_move(&mut p, x, y);
            assert!(!p.entered && p.hover.is_none() && p.pointer.is_none());
        }
        let cell = p.layout.cell(1);
        on_move(&mut p, cell.left + 40, cell.top + 4);
        assert!(p.entered && p.pointer == Some(cell.left + 40));
        assert_eq!(p.hover, Some(Hit::Choose(Choice::Activate(1))));
        on_move(&mut p, w / 2, h + 3);
        assert!(p.hover.is_none() && p.pointer.is_none());
    }

    /// Writes every list style over a colorful gradient to `GOLIDECK_LIST_OUT`.
    #[test]
    #[ignore = "writes images for a visual check"]
    fn every_style() {
        crate::i18n::use_picture_language();
        crate::dock::init_process();
        let out = std::env::var("GOLIDECK_LIST_OUT").expect("GOLIDECK_LIST_OUT");
        for kind in WindowList::ALL {
            for (dark, dpi, launch, count) in [
                (true, 96, true, 8),
                (false, 96, false, 3),
                (true, 144, false, 3),
                (false, 144, true, 8),
                (true, 96, true, 0),
            ] {
                let mut p = popup(kind, dark, dpi, launch, count);
                let start = std::time::Instant::now();
                draw(&mut p);
                let first = start.elapsed();
                let start = std::time::Instant::now();
                draw(&mut p);
                println!(
                    "{kind:?} {dpi} {count}: {first:?}, again {:?}",
                    start.elapsed()
                );
                let theme = if dark { "dark" } else { "light" };
                let name = format!(r"{out}\{kind:?}-{theme}-{dpi}-{count}.bmp");
                save_bmp(&name, &p.painter.gfx.surf);
            }
        }
    }

    /// The same list with other glass colors and opacities.
    #[test]
    #[ignore = "writes images for a visual check"]
    fn every_glass() {
        crate::dock::init_process();
        let out = std::env::var("GOLIDECK_LIST_OUT").expect("GOLIDECK_LIST_OUT");
        let colors = [
            None,
            Some([255, 236, 190]),
            Some([28, 108, 240]),
            Some([90, 10, 40]),
        ];
        for (i, color) in colors.into_iter().enumerate() {
            for opacity in [0, 25, 50, 75, 100] {
                for dark in [true, false] {
                    if color.is_some() && !dark {
                        continue;
                    }
                    let glass = (dark, color, opacity as f32 / 100.0);
                    let mut p = glass_popup(WindowList::Details, glass, 96, true, 3);
                    draw(&mut p);
                    let name = format!(r"{out}\glass-{i}-{dark}-{opacity:03}.bmp");
                    save_bmp(&name, &p.painter.gfx.surf);
                }
            }
        }
    }

    fn save_bmp(path: &str, surf: &Surface) {
        let (w, h) = (surf.width, surf.height);
        let mut file = b"BM".to_vec();
        for v in [54 + (w * h * 4) as u32, 0, 54, 40, w as u32, -h as u32] {
            file.extend(v.to_le_bytes());
        }
        file.extend([1, 0, 32, 0]);
        file.extend([0; 24]);
        for (i, px) in surf.pixels().as_chunks::<4>().0.iter().enumerate() {
            let (u, v) = (
                (i as i32 % w) as f32 / w as f32,
                (i as i32 / w) as f32 / h as f32,
            );
            let wave = |phase: f32| {
                let angle = (u * 1.3 + v * 0.8 + phase) * std::f32::consts::TAU;
                (128.0 + 110.0 * angle.sin()) as u8
            };
            let back = [wave(0.0), wave(0.33), wave(0.66)];
            let [r, g, b] = over(u32::from_le_bytes(*px), back);
            file.extend([b, g, r, 255]);
        }
        std::fs::write(path, file).unwrap();
    }
}
