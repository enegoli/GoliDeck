//! Software rendering into 32-bit DIBs that are pushed to layered windows
//! with `UpdateLayeredWindowIndirect` (per-pixel alpha, per-pixel hit testing).
//!
//! Drawing is done on the CPU by a small rasterizer: bitmaps with bilinear
//! filtering, antialiased (rounded) rectangles, and text masks rasterized by
//! DirectWrite. Direct2D is deliberately not used: its software path (WARP)
//! starts a thread pool and keeps megabytes of shader and texture caches,
//! which is far too much for a dock that is idle most of the time.
//!
//! All pixels are premultiplied BGRA, stored as `u32` (0xAARRGGBB).

use std::rc::Rc;

use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFactory2,
    IDWriteRenderingParams, IDWriteTextLayout,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
    GdiFlush, GetDC, ReleaseDC, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICConvertBitmapSource,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{UPDATELAYEREDWINDOWINFO, ULW_ALPHA, UpdateLayeredWindowIndirect};
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

// ---------------------------------------------------------------------------
// Geometry and pixels
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }
    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

pub fn rectf(l: f32, t: f32, r: f32, b: f32) -> RectF {
    RectF { left: l, top: t, right: r, bottom: b }
}

/// Fraction of a pixel covered by the plate, and where to sample the frosted image
/// relative to that pixel's center. A flat plate has zero displacement.
#[derive(Default)]
pub struct BlurSample {
    pub coverage: f32,
    pub offset: (f32, f32),
    pub glint: f32,
}

/// Borrowed BGRA pixels, in device coordinates. The desktop DIB's high byte
/// is undefined; only the three color channels contribute to the image.
#[derive(Clone, Copy)]
pub(super) struct Desktop<'a> {
    pub bounds: RECT,
    pub pixels: &'a [u8],
}

impl Desktop<'_> {
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        let r = self.bounds;
        let col = x.clamp(r.left, r.right - 1) - r.left;
        let row = y.clamp(r.top, r.bottom - 1) - r.top;
        let i = ((row * (r.right - r.left) + col) * 4) as usize;
        u32::from_le_bytes([self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], 255])
    }
}

/// Premultiplied color from RGB and an alpha of 0..1.
pub fn color(rgb: [u8; 3], a: f32) -> u32 {
    let a = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    let m = |c: u8| (c as u32 * a + 127) / 255;
    (a << 24) | (m(rgb[0]) << 16) | (m(rgb[1]) << 8) | m(rgb[2])
}

/// Multiplies two 8-bit channels packed at bits 0..8 and 16..24 by `a` / 255.
#[inline(always)]
fn mul_pair(c: u32, a: u32) -> u32 {
    let t = (c & 0x00FF_00FF) * a + 0x0080_0080;
    ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
}

/// Scales a premultiplied pixel by `a` / 255.
#[inline(always)]
fn scale_px(c: u32, a: u32) -> u32 {
    mul_pair(c, a) | (mul_pair(c >> 8, a) << 8)
}

/// Source-over blending of premultiplied pixels.
#[inline(always)]
fn blend(d: u32, s: u32) -> u32 {
    let sa = s >> 24;
    if sa == 0 {
        // Premultiplied: a transparent source has no color either.
        return d;
    }
    if sa == 255 {
        return s;
    }
    s + scale_px(d, 255 - sa)
}

/// Blends one premultiplied pixel over a run of pixels.
fn blend_span(row: &mut [u32], s: u32) {
    match s >> 24 {
        0 => {}
        255 => row.fill(s),
        a => {
            for px in row {
                *px = s + scale_px(*px, 255 - a);
            }
        }
    }
}

/// Linear interpolation of two pixels with a weight of 0..=256 for `b`.
#[inline(always)]
fn lerp_px(a: u32, b: u32, t: u32) -> u32 {
    let it = 256 - t;
    let rb = (((a & 0x00FF_00FF) * it + (b & 0x00FF_00FF) * t) >> 8) & 0x00FF_00FF;
    let ag = ((((a >> 8) & 0x00FF_00FF) * it + ((b >> 8) & 0x00FF_00FF) * t) >> 8) & 0x00FF_00FF;
    rb | (ag << 8)
}

/// How much of the pixel span [p, p + 1] lies inside [lo, hi].
#[inline(always)]
fn span_cover(p: i32, lo: f32, hi: f32) -> f32 {
    let p = p as f32;
    (hi.min(p + 1.0) - lo.max(p)).clamp(0.0, 1.0)
}

/// A bitmap in premultiplied BGRA.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    px: Vec<u32>,
}

/// Shared handle to a bitmap (icons are referenced from several caches).
pub type Bmp = Rc<Bitmap>;

impl Bitmap {
    /// From premultiplied BGRA bytes. Color channels above the alpha (scalers with
    /// sharpening filters produce them at hard edges) are clamped, so blending can
    /// never overflow.
    pub fn from_bgra(width: u32, height: u32, bytes: &[u8]) -> Bitmap {
        let px = bytes
            .as_chunks::<4>().0.iter()
            .map(|c| {
                let a = c[3];
                u32::from_le_bytes([c[0].min(a), c[1].min(a), c[2].min(a), a])
            })
            .collect();
        Bitmap { width, height, px }
    }

    /// From premultiplied RGBA bytes (what the SVG renderer makes).
    pub fn from_rgba(width: u32, height: u32, mut bytes: Vec<u8>) -> Bitmap {
        for p in bytes.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        Bitmap::from_bgra(width, height, &bytes)
    }

    /// Copies a WIC image (any pixel format).
    pub fn from_wic(src: &IWICBitmapSource) -> Option<Bitmap> {
        unsafe {
            let conv = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, src).ok()?;
            let (mut w, mut h) = (0u32, 0u32);
            conv.GetSize(&mut w, &mut h).ok()?;
            let mut buf = vec![0u8; crate::util::image_bytes(w, h)?];
            conv.CopyPixels(std::ptr::null(), w * 4, &mut buf).ok()?;
            Some(Bitmap::from_bgra(w, h, &buf))
        }
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }

    /// Where to draw this bitmap so that it fills the square `dst` but keeps its shape.
    /// At its own size it is aligned to whole pixels, so unscaled icons stay crisp.
    pub fn fit(&self, dst: &RectF) -> RectF {
        let (bw, bh) = self.size();
        let k = dst.width().abs() / bw.max(bh);
        let (w, h) = (bw * k, bh * k);
        let (cx, cy) = ((dst.left + dst.right) * 0.5, (dst.top + dst.bottom) * 0.5);
        let (left, top) = (cx - w * 0.5, cy - h * 0.5);
        if (w - bw).abs() < 0.01 && (h - bh).abs() < 0.01 {
            return rectf(left.round(), top.round(), left.round() + bw, top.round() + bh);
        }
        rectf(left, top, cx + w * 0.5, cy + h * 0.5)
    }

    /// A bitmap whose pixels are computed by `f(x, y)` (pixel centers, premultiplied 0xAARRGGBB).
    pub fn from_fn(width: u32, height: u32, f: impl Fn(f32, f32) -> u32) -> Bitmap {
        let mut px = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                px.push(f(x as f32 + 0.5, y as f32 + 0.5));
            }
        }
        Bitmap { width, height, px }
    }

    /// Premultiplied pixels (0xAARRGGBB).
    pub fn pixels(&self) -> &[u32] {
        &self.px
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.px
    }

    /// A transparent bitmap.
    pub fn empty(width: u32, height: u32) -> Bitmap {
        Bitmap { width, height, px: vec![0; width as usize * height as usize] }
    }
}

/// Source-over blending of premultiplied pixels (for code that builds bitmaps).
pub fn blend_px(d: u32, s: u32) -> u32 {
    blend(d, s)
}

/// Scales a premultiplied pixel by `k` (0..=1).
pub fn fade_px(c: u32, k: f32) -> u32 {
    let a = (k.clamp(0.0, 1.0) * 255.0).round() as u32;
    scale_px(c, a)
}

/// Adds two premultiplied pixels, channel by channel.
#[inline(always)]
fn add_px(a: u32, b: u32) -> u32 {
    let clamp = |p: u32| {
        let over = p & 0x0100_0100;
        (p | (over - (over >> 8))) & 0x00FF_00FF
    };
    let rb = clamp((a & 0x00FF_00FF) + (b & 0x00FF_00FF));
    let ag = clamp(((a >> 8) & 0x00FF_00FF) + ((b >> 8) & 0x00FF_00FF));
    rb | (ag << 8)
}

/// One row or column of a picture that is seen in perspective.
#[derive(Clone, Copy, Debug)]
pub struct WarpLine {
    /// Which row or column of the bitmap it shows (in bitmap pixels, like a device pixel
    /// center), and how many of them fall on this one.
    pub src: f32,
    pub step: f32,
    /// Its length compared to that of the bitmap.
    pub scale: f32,
    /// 1 = as it is, less = darker.
    pub shade: f32,
    /// Strength of a white highlight.
    pub light: f32,
    pub opacity: f32,
}

/// Opacity that changes linearly across the canvas, e.g. a reflection fading out.
/// `along_y`: the ramp follows device y (else device x); the opacity goes from `a0`
/// at device coordinate `from` to `a1` at `to`, clamped outside.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    pub along_y: bool,
    pub from: f32,
    pub to: f32,
    pub a0: f32,
    pub a1: f32,
}

impl Ramp {
    pub(super) fn opacity(&self, x: f32, y: f32) -> f32 {
        self.at(if self.along_y { y } else { x }) as f32 / 256.0
    }

    fn at(&self, p: f32) -> u32 {
        let span = self.to - self.from;
        let t = if span.abs() < 1e-3 { 1.0 } else { ((p - self.from) / span).clamp(0.0, 1.0) };
        cover_256((self.a0 + (self.a1 - self.a0) * t).clamp(0.0, 1.0))
    }
}

/// Text coverage (0..255) rasterized by DirectWrite. `x`, `y` is the top-left
/// of the mask relative to the origin of the text layout it was made from.
pub struct Mask {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub(crate) data: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Surface: a DIB selected into a memory DC
// ---------------------------------------------------------------------------

/// A 32bpp top-down DIB selected into a memory DC.
pub struct Surface {
    mem_dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new() -> Self {
        Surface {
            mem_dc: unsafe { CreateCompatibleDC(None) },
            dib: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        }
    }

    /// Lightweight empty placeholder used while temporarily moving a `Surface` out of
    /// its owner so a lifetime-checked `Canvas<'_>` can borrow it without aliasing.
    pub fn detached() -> Self {
        Surface {
            mem_dc: HDC::default(),
            dib: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        }
    }

    /// Makes sure the bitmap has the given size. Returns true if it was recreated.
    pub fn ensure_size(&mut self, w: i32, h: i32) -> Result<bool> {
        let w = w.max(1);
        let h = h.max(1);
        let Some(byte_len) = crate::util::image_bytes(w as u32, h as u32) else {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG));
        };
        if w == self.width && h == self.height && !self.dib.is_invalid() {
            return Ok(false);
        }
        unsafe {
            self.release();
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(self.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            self.old = SelectObject(self.mem_dc, dib.into());
            self.dib = dib;
            self.bits = bits as *mut u8;
            self.width = w;
            self.height = h;
            // Start fully transparent.
            std::ptr::write_bytes(self.bits, 0, byte_len);
        }
        Ok(true)
    }

    /// Frees the bitmap (the surface can be used again after `ensure_size`).
    pub fn free(&mut self) {
        unsafe { self.release() };
        self.width = 0;
        self.height = 0;
    }

    /// Read the visible dock rectangle for opt-in live refraction. Call only
    /// after the layered dock itself has been excluded from the source.
    pub(super) fn read_backdrop(&mut self, x: i32, y: i32) -> bool {
        if self.bits.is_null() || self.mem_dc.is_invalid() || self.old.is_invalid() {
            return false;
        }
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return false;
            }
            let copied = BitBlt(self.mem_dc, 0, 0, self.width, self.height, Some(screen), x, y, SRCCOPY);
            let flushed = GdiFlush().as_bool();
            ReleaseDC(None, screen);
            copied.is_ok() && flushed
        }
    }

    unsafe fn release(&mut self) {
        if !self.dib.is_invalid() {
            unsafe {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.dib.into());
            }
            self.dib = HBITMAP::default();
            self.bits = std::ptr::null_mut();
        }
    }

    /// A canvas that exclusively borrows this surface's pixel buffer for drawing.
    pub fn canvas(&mut self) -> Canvas<'_> {
        if self.bits.is_null() {
            return Canvas::new(&mut [], 0, 0);
        }
        let Some(pixels) = (self.width as usize).checked_mul(self.height as usize) else {
            return Canvas::new(&mut [], 0, 0);
        };
        let slice = unsafe { std::slice::from_raw_parts_mut(self.bits as *mut u32, pixels) };
        Canvas::new(slice, self.width, self.height)
    }
}

impl Bitmap {
    /// A canvas that exclusively borrows this bitmap's pixel buffer for drawing.
    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(&mut self.px, self.width as i32, self.height as i32)
    }
}

impl Surface {
    /// Pushes the bitmap to a layered window, made more transparent as a whole by
    /// `alpha` (fade transitions cost nothing extra this way).
    pub fn present_alpha(&self, hwnd: HWND, pos: POINT, dirty: Option<RECT>, alpha: u8) -> Result<()> {
        unsafe {
            let size = SIZE { cx: self.width, cy: self.height };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let dirty_rc = dirty.unwrap_or(RECT { left: 0, top: 0, right: self.width, bottom: self.height });
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: HDC::default(),
                pptDst: &pos,
                psize: &size,
                hdcSrc: self.mem_dc,
                pptSrc: &src,
                crKey: Default::default(),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty_rc,
            };
            UpdateLayeredWindowIndirect(hwnd, &info).ok()
        }
    }

    /// Raw BGRA (premultiplied) pixels.
    pub fn pixels(&self) -> &[u8] {
        if self.bits.is_null() {
            return &[];
        }
        let Some(len) = crate::util::image_bytes(self.width.max(0) as u32, self.height.max(0) as u32) else {
            return &[];
        };
        unsafe { std::slice::from_raw_parts(self.bits, len) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            self.release();
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Canvas: the rasterizer
// ---------------------------------------------------------------------------

/// Draws on a surface. Shapes are given in user space and mapped by the current
/// transform, which must keep rectangles axis-aligned (translations, mirroring
/// and 90-degree rotations).
pub struct Canvas<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
    xf: Matrix3x2,
    /// Device-space clip rectangle: x0, y0, x1, y1.
    clip: [i32; 4],
}

impl<'a> Canvas<'a> {
    fn new(px: &'a mut [u32], w: i32, h: i32) -> Canvas<'a> {
        let (w, h) = if w > 0 && h > 0 && (w as usize).checked_mul(h as usize).is_some_and(|n| n <= px.len()) {
            (w, h)
        } else {
            (0, 0)
        };
        Canvas { px, w, h, xf: Matrix3x2::identity(), clip: [0, 0, w, h] }
    }

    pub fn set_transform(&mut self, m: Matrix3x2) {
        self.xf = m;
    }

    /// Restricts drawing to a user-space rectangle (rounded out to whole pixels),
    /// or to the whole canvas with None. Does not apply to `clear`.
    pub fn set_clip(&mut self, r: Option<&RectF>) {
        self.clip = match r {
            None => [0, 0, self.w, self.h],
            Some(r) => {
                let d = self.map_rect(r);
                [
                    (d.left.floor() as i32).clamp(0, self.w),
                    (d.top.floor() as i32).clamp(0, self.h),
                    (d.right.ceil() as i32).clamp(0, self.w),
                    (d.bottom.ceil() as i32).clamp(0, self.h),
                ]
            }
        };
    }

    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.xf;
        (x * m.m11 + y * m.m21 + m.m31, x * m.m12 + y * m.m22 + m.m32)
    }

    /// Device-space bounds of a user-space rectangle.
    fn map_rect(&self, r: &RectF) -> RectF {
        let (x0, y0) = self.map(r.left, r.top);
        let (x1, y1) = self.map(r.right, r.bottom);
        rectf(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))
    }

    /// Integer pixel range covered by a device-space rectangle, clipped to the canvas.
    fn pixel_range(&self, d: &RectF) -> Option<(i32, i32, i32, i32)> {
        let x0 = (d.left.floor() as i32).max(self.clip[0]);
        let y0 = (d.top.floor() as i32).max(self.clip[1]);
        let x1 = (d.right.ceil() as i32).min(self.clip[2]);
        let y1 = (d.bottom.ceil() as i32).min(self.clip[3]);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }

    #[inline(always)]
    fn row(&mut self, y: i32) -> &mut [u32] {
        let start = (y as usize) * (self.w as usize);
        &mut self.px[start..start + self.w as usize]
    }

    /// Sets a device-space rectangle to fully transparent.
    pub fn clear(&mut self, r: RECT) {
        let x0 = r.left.clamp(0, self.w);
        let x1 = r.right.clamp(0, self.w);
        for y in r.top.clamp(0, self.h)..r.bottom.clamp(0, self.h) {
            self.row(y)[x0 as usize..x1 as usize].fill(0);
        }
    }

    /// Fills a rectangle (antialiased edges).
    pub fn fill_rect(&mut self, r: &RectF, rgb: [u8; 3], a: f32) {
        let c = color(rgb, a);
        if c >> 24 == 0 && a > 0.0 {
            // Keep "almost transparent" fills (used for hit testing) at alpha 1.
            return self.fill_rect_px(r, 1 << 24);
        }
        self.fill_rect_px(r, c);
    }

    fn fill_rect_px(&mut self, r: &RectF, c: u32) {
        if c >> 24 == 0 {
            return;
        }
        let d = self.map_rect(r);
        let Some((x0, y0, x1, y1)) = self.pixel_range(&d) else { return };
        let shade = |k: u32| if k >= 256 { c } else { lerp_px(0, c, k) };
        // Only the first and the last column can be partly covered.
        let in0 = (d.left.ceil() as i32).clamp(x0, x1);
        let in1 = (d.right.floor() as i32).clamp(in0, x1);
        for y in y0..y1 {
            let cy = cover_256(span_cover(y, d.top, d.bottom));
            let row = self.row(y);
            for x in (x0..in0).chain(in1..x1) {
                let cx = cover_256(span_cover(x, d.left, d.right));
                row[x as usize] = blend(row[x as usize], shade((cx * cy) >> 8));
            }
            blend_span(&mut row[in0 as usize..in1 as usize], shade(cy));
        }
    }

    /// Fills a rounded rectangle.
    pub fn fill_round_rect(&mut self, r: &RectF, radius: f32, rgb: [u8; 3], a: f32) {
        let c = color(rgb, a);
        let d = self.map_rect(r);
        self.round_rect_px(&d, radius, None, c);
    }

    /// Strokes the inside 1px border of a rounded rectangle.
    pub fn stroke_round_rect(&mut self, r: &RectF, radius: f32, rgb: [u8; 3], a: f32) {
        let c = color(rgb, a);
        let d = self.map_rect(r);
        self.round_rect_px(&d, radius, Some(1.0), c);
    }

    /// Rounded rectangle coverage from a signed distance field. With `stroke`,
    /// only a band of that width inside the edge is covered.
    fn round_rect_px(&mut self, d: &RectF, radius: f32, stroke: Option<f32>, c: u32) {
        if c >> 24 == 0 || d.width() <= 0.0 || d.height() <= 0.0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_range(d) else { return };
        let (cx, cy) = ((d.left + d.right) * 0.5, (d.top + d.bottom) * 0.5);
        let (hw, hh) = (d.width() * 0.5, d.height() * 0.5);
        let r = radius.clamp(0.0, hw.min(hh));
        // Signed distance from the pixel center to a rounded box.
        let sdf = |px: f32, py: f32, hw: f32, hh: f32, r: f32| -> f32 {
            let qx = (px - cx).abs() - (hw - r);
            let qy = (py - cy).abs() - (hh - r);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            outside + qx.max(qy).min(0.0) - r
        };
        let coverage = |px: f32, py: f32| -> f32 {
            let mut cov = (0.5 - sdf(px, py, hw, hh, r)).clamp(0.0, 1.0);
            if let Some(wd) = stroke {
                let inner = (0.5 - sdf(px, py, hw - wd, hh - wd, (r - wd).max(0.0))).clamp(0.0, 1.0);
                cov = (cov - inner).max(0.0);
            }
            cov
        };
        // Rows between the corners have straight left and right edges.
        let band_top = d.top + r + 1.0;
        let band_bottom = d.bottom - r - 1.0;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let straight = y as f32 >= band_top && (y + 1) as f32 <= band_bottom;
            let row = self.row(y);
            if straight {
                // Only the pixels near the left and right edges need the distance field.
                let inner_l = ((d.left + 1.0 + stroke.unwrap_or(0.0)).ceil() as i32).max(x0);
                let inner_r = ((d.right - 1.0 - stroke.unwrap_or(0.0)).floor() as i32).min(x1);
                for x in (x0..inner_l.min(x1)).chain(inner_r.max(inner_l).max(x0)..x1) {
                    let cov = coverage(x as f32 + 0.5, py);
                    if cov > 0.0 {
                        row[x as usize] = blend(row[x as usize], lerp_px(0, c, cover_256(cov)));
                    }
                }
                if stroke.is_none() && inner_l < inner_r {
                    blend_span(&mut row[inner_l as usize..inner_r as usize], c);
                }
                continue;
            }
            for x in x0..x1 {
                let cov = coverage(x as f32 + 0.5, py);
                if cov > 0.0 {
                    row[x as usize] = blend(row[x as usize], lerp_px(0, c, cover_256(cov)));
                }
            }
        }
    }

    /// Draws (part of) a bitmap stretched to `dst`, with bilinear filtering.
    /// `src` is in bitmap pixels; samples never come from outside of it.
    pub fn draw_bitmap(&mut self, b: &Bitmap, dst: &RectF, opacity: f32, src: Option<&RectF>) {
        self.draw_bitmap_ramp(b, dst, opacity, src, None);
    }

    /// `draw_bitmap` with an opacity that changes across the canvas.
    pub fn draw_bitmap_ramp(&mut self, b: &Bitmap, dst: &RectF, opacity: f32, src: Option<&RectF>, ramp: Option<Ramp>) {
        let full = rectf(0.0, 0.0, b.width as f32, b.height as f32);
        let src = src.copied().unwrap_or(full);
        if dst.width() <= 0.0 || dst.height() <= 0.0 || src.width() <= 0.0 || src.height() <= 0.0 || opacity <= 0.0 {
            return;
        }
        let op = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
        let d = self.map_rect(dst);
        let Some((x0, y0, x1, y1)) = self.pixel_range(&d) else { return };

        // Device pixel center -> source coordinates is affine: s = o + x * dx + y * dy.
        let m = &self.xf;
        let det = m.m11 * m.m22 - m.m12 * m.m21;
        if det.abs() < 1e-6 {
            return;
        }
        let (i11, i12, i21, i22) = (m.m22 / det, -m.m12 / det, -m.m21 / det, m.m11 / det);
        let (i31, i32) = (-(m.m31 * i11 + m.m32 * i21), -(m.m31 * i12 + m.m32 * i22));
        let kx = src.width() / dst.width();
        let ky = src.height() / dst.height();
        let sdx = (i11 * kx, i12 * ky); // per device x
        let sdy = (i21 * kx, i22 * ky); // per device y
        let so = ((i31 - dst.left) * kx + src.left, (i32 - dst.top) * ky + src.top);

        // Only transforms that keep rectangles axis-aligned are supported (see `Canvas`):
        // then one source axis depends on the device column only, the other on the row only.
        let swapped = sdx.0.abs() < 1e-6 && sdy.1.abs() < 1e-6;
        if !swapped && (sdx.1.abs() > 1e-6 || sdy.0.abs() > 1e-6) {
            return;
        }
        // Valid texel range (sampling is clamped to the source rectangle).
        let tx = ((src.left.floor() as i32).clamp(0, b.width as i32 - 1), 0);
        let tx = (tx.0, ((src.right.ceil() as i32) - 1).clamp(tx.0, b.width as i32 - 1));
        let ty = ((src.top.floor() as i32).clamp(0, b.height as i32 - 1), 0);
        let ty = (ty.0, ((src.bottom.ceil() as i32) - 1).clamp(ty.0, b.height as i32 - 1));
        // (origin, step, texel range) of the source axis that follows device x, and of the one that follows y.
        let (col_axis, row_axis) = if swapped {
            ((so.1, sdx.1, ty), (so.0, sdy.0, tx))
        } else {
            ((so.0, sdx.0, tx), (so.1, sdy.1, ty))
        };
        let col_taps = |x: i32| axis_taps(col_axis.0 + (x as f32 + 0.5) * col_axis.1, col_axis.1, col_axis.2);
        let col_ramp = |x: i32| match ramp {
            Some(r) if !r.along_y => r.at(x as f32 + 0.5),
            _ => 256,
        };
        let cols: Vec<(Taps, u32)> = (x0..x1)
            .map(|x| (col_taps(x), (cover_256(span_cover(x, d.left, d.right)) * col_ramp(x)) >> 8))
            .collect();
        let w = b.width as usize;
        // Nearly everything is drawn unscaled or magnified: one sample per pixel.
        let single = !swapped && cols.iter().all(|(t, _)| t.n == 1);
        let mut lines = [Line::default(), Line::default()];
        for y in y0..y1 {
            let mut cy = cover_256(span_cover(y, d.top, d.bottom));
            if let Some(r) = ramp.filter(|r| r.along_y) {
                cy = (cy * r.at(y as f32 + 0.5)) >> 8;
                if cy == 0 {
                    continue;
                }
            }
            let rt = axis_taps(row_axis.0 + (y as f32 + 0.5) * row_axis.1, row_axis.1, row_axis.2);
            let k_row = op * cy;
            let row = &mut self.row(y)[x0 as usize..x1 as usize];
            if single && rt.n == 1 {
                let tap = rt.t[0];
                if lines[0].row != Some(tap.i0) {
                    // Going down (or, mirrored, up) the bitmap, the other line is often this one.
                    lines.swap(0, 1);
                    lines[0].load(b, tap.i0, &cols);
                }
                if tap.f == 0 {
                    draw_line(row, &cols, k_row, lines[0].px.iter().copied());
                } else {
                    lines[1].load(b, tap.i1, &cols);
                    let [top, bottom] = &lines;
                    let mixed = top.px.iter().zip(&bottom.px).map(|(&a, &b)| lerp_px(a, b, tap.f));
                    draw_line(row, &cols, k_row, mixed);
                }
                continue;
            }
            for (px, (ct, cx)) in row.iter_mut().zip(&cols) {
                let (xt, yt) = if swapped { (&rt, ct) } else { (ct, &rt) };
                let mut s = sample(b, w, xt, yt);
                let k = (k_row * cx) >> 16;
                if k < 256 {
                    s = lerp_px(0, s, k);
                }
                *px = blend(*px, s);
            }
        }
    }

    /// Adds (part of) a bitmap, stretched to a device-space rectangle and scaled by
    /// `weight`. Two pictures whose weights add up to one are mixed, so that what is the
    /// same in both does not get more transparent in between.
    pub fn add_bitmap(&mut self, b: &Bitmap, dst: &RectF, weight: f32, src: &RectF) {
        let k = cover_256(weight.clamp(0.0, 1.0));
        if k == 0 || dst.width() <= 0.0 || dst.height() <= 0.0 || src.width() <= 0.0 || src.height() <= 0.0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_range(dst) else { return };
        let axis = |from: f32, to: f32, len: u32| {
            let lo = (from.floor() as i32).clamp(0, len as i32 - 1);
            (lo, (to.ceil() as i32 - 1).clamp(lo, len as i32 - 1))
        };
        let (tx, ty) = (axis(src.left, src.right, b.width), axis(src.top, src.bottom, b.height));
        let (kx, ky) = (src.width() / dst.width(), src.height() / dst.height());
        let cols: Vec<(Taps, u32)> = (x0..x1)
            .map(|x| {
                let s = src.left + (x as f32 + 0.5 - dst.left) * kx;
                (axis_taps(s, kx, tx), cover_256(span_cover(x, dst.left, dst.right)))
            })
            .collect();
        let w = b.width as usize;
        for y in y0..y1 {
            let rt = axis_taps(src.top + (y as f32 + 0.5 - dst.top) * ky, ky, ty);
            let k_row = k * cover_256(span_cover(y, dst.top, dst.bottom));
            let row = &mut self.row(y)[x0 as usize..x1 as usize];
            for (px, (ct, cx)) in row.iter_mut().zip(&cols) {
                let s = sample(b, w, ct, &rt);
                if s != 0 {
                    *px = add_px(*px, lerp_px(0, s, (k_row * cx) >> 16));
                }
            }
        }
    }

    /// Draws a bitmap line by line, each with its own length, place and brightness: rows
    /// if `rows`, else columns. `line` tells what the device line with this center shows.
    /// The point `mid_src` of every line is drawn at the device position `mid_dst`.
    /// The bitmap needs a transparent border.
    pub fn draw_warped(
        &mut self,
        b: &Bitmap,
        rows: bool,
        mid_dst: f32,
        mid_src: f32,
        line: impl Fn(f32) -> Option<WarpLine>,
    ) {
        struct Ready {
            taps: Taps,
            /// Bitmap pixels per device pixel.
            step: f32,
            shade: u32,
            light: u32,
            opacity: u32,
        }
        let [x0, y0, x1, y1] = self.clip;
        let (len, depth) = if rows { (b.width as f32, b.height) } else { (b.height as f32, b.width) };
        let (from, to) = if rows { (y0, y1) } else { (x0, x1) };
        // How far from `mid_dst` the longest line goes to both sides.
        let mut reach = (0.0f32, 0.0f32);
        let lines: Vec<Option<Ready>> = (from..to)
            .map(|i| {
                let l = line(i as f32 + 0.5)?;
                if l.scale <= 0.01 || l.opacity <= 0.0 || l.src < 0.0 || l.src > depth as f32 {
                    return None;
                }
                reach = (reach.0.max(mid_src * l.scale), reach.1.max((len - mid_src) * l.scale));
                Some(Ready {
                    taps: axis_taps(l.src, l.step, (0, depth as i32 - 1)),
                    step: 1.0 / l.scale,
                    shade: cover_256(l.shade.clamp(0.0, 1.0)),
                    light: cover_256(l.light.clamp(0.0, 1.0)),
                    opacity: cover_256(l.opacity.min(1.0)),
                })
            })
            .collect();
        let (lo, hi) = ((mid_dst - reach.0).floor() as i32, (mid_dst + reach.1).ceil() as i32);
        let (x0, x1, y0, y1) = if rows {
            (x0.max(lo), x1.min(hi), y0, y1)
        } else {
            (x0, x1, y0.max(lo), y1.min(hi))
        };
        if x0 >= x1 {
            return;
        }
        let w = b.width as usize;
        let along = (0, len as i32 - 1);
        let pixel = |px: &mut u32, l: &Ready, p: i32| {
            let s = mid_src + (p as f32 + 0.5 - mid_dst) * l.step;
            if s < 0.0 || s > len {
                return;
            }
            let t = axis_taps(s, l.step, along);
            let mut c = if rows { sample(b, w, &t, &l.taps) } else { sample(b, w, &l.taps, &t) };
            if c == 0 {
                return;
            }
            if l.shade < 256 {
                c = (c & 0xFF00_0000) | (lerp_px(0, c, l.shade) & 0x00FF_FFFF);
            }
            if l.light > 0 {
                c = lerp_px(c, (c >> 24) * 0x0101_0101, l.light);
            }
            if l.opacity < 256 {
                c = lerp_px(0, c, l.opacity);
            }
            *px = blend(*px, c);
        };
        for y in y0..y1 {
            let row = &mut self.row(y)[x0 as usize..x1 as usize];
            if rows {
                if let Some(l) = &lines[(y - from) as usize] {
                    for (px, x) in row.iter_mut().zip(x0..) {
                        pixel(px, l, x);
                    }
                }
            } else {
                for ((px, l), _) in row.iter_mut().zip(&lines).zip(x0..) {
                    if let Some(l) = l {
                        pixel(px, l, y);
                    }
                }
            }
        }
    }

    /// Copies what is drawn inside a device-space rectangle, trimmed to what is visible,
    /// with a transparent border of one pixel. Returns its place on the canvas, too.
    /// An empty part is a border around nothing.
    pub fn cut(&self, r: RECT) -> (Bitmap, (i32, i32)) {
        let (x0, x1) = (r.left.clamp(0, self.w), r.right.clamp(0, self.w));
        let (y0, y1) = (r.top.clamp(0, self.h), r.bottom.clamp(0, self.h));
        let line = |y: i32| &self.px[(y * self.w + x0) as usize..(y * self.w + x1.max(x0)) as usize];
        let shown = |y: &i32| line(*y).iter().any(|&p| p != 0);
        let (Some(top), Some(bottom)) = ((y0..y1).find(shown), (y0..y1).rfind(shown)) else {
            return (Bitmap::empty(2, 2), (x0 - 1, y0 - 1));
        };
        let (mut left, mut right) = (x1 - x0, 0);
        for y in top..=bottom {
            let row = line(y);
            if let Some(a) = row.iter().position(|&p| p != 0) {
                left = left.min(a as i32);
            }
            if let Some(b) = row.iter().rposition(|&p| p != 0) {
                right = right.max(b as i32 + 1);
            }
        }
        let mut b = Bitmap::empty((right - left + 2) as u32, (bottom - top + 3) as u32);
        let w = b.width as usize;
        for (y, to) in (top..=bottom).zip(b.px.chunks_exact_mut(w).skip(1)) {
            to[1..w - 1].copy_from_slice(&line(y)[left as usize..right as usize]);
        }
        (b, (x0 + left - 1, top - 1))
    }

    /// Blurs what is already drawn under a device-space rectangle (three box blurs,
    /// close to a gaussian of about `radius`). The plate samples this snapshot at
    /// device pixel centers. Pixels outside the rectangle are read but not changed.
    pub fn blur_under(&mut self, r: &RectF, radius: usize, plate: impl Fn(f32, f32) -> BlurSample) {
        self.blur_plate(r, radius, None, plate);
    }

    /// Composite the sampled desktop *behind* the existing dock/skin before
    /// filtering. Only covered pixels are written back, never a square patch.
    pub(super) fn blur_plate(&mut self, r: &RectF, radius: usize, desktop: Option<Desktop<'_>>, plate: impl Fn(f32, f32) -> BlurSample) {
        let Some((x0, y0, x1, y1)) = self.pixel_range(r) else { return };
        if radius == 0 {
            return;
        }
        let k = radius as i32;
        let (sx0, sy0) = ((x0 - k).max(0), (y0 - k).max(0));
        let (sx1, sy1) = ((x1 + k).min(self.w), (y1 + k).min(self.h));
        let (w, h) = ((sx1 - sx0) as usize, (sy1 - sy0) as usize);
        let mut buf: Vec<[f32; 4]> = Vec::with_capacity(w * h);
        for y in sy0..sy1 {
            let row = &self.row(y)[sx0 as usize..sx1 as usize];
            buf.extend(row.iter().enumerate().map(|(i, &p)| {
                let p = match desktop {
                    Some(scene) if p >> 24 != 255 => blend(scene.pixel(sx0 + i as i32, y), p),
                    _ => p,
                };
                [(p >> 24) as f32, ((p >> 16) & 0xFF) as f32, ((p >> 8) & 0xFF) as f32, (p & 0xFF) as f32]
            }));
        }
        let mut tmp = vec![[0.0f32; 4]; buf.len()];
        // Three passes of half the radius: about the spread of a gaussian of `radius`.
        let pass = (radius / 2).max(1);
        for _ in 0..3 {
            blur_rows(&buf, &mut tmp, w, pass);
            blur_columns(&tmp, &mut buf, w, pass);
        }
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let by = (y - sy0) as usize;
            let row = self.row(y);
            for x in x0..x1 {
                let sample = plate(x as f32 + 0.5, py);
                let m = sample.coverage.clamp(0.0, 1.0);
                if m <= 0.0 {
                    continue;
                }
                let bx = (x - sx0) as usize;
                let b = if sample.offset == (0.0, 0.0) {
                    buf[by * w + bx]
                } else {
                    refract(&buf, w, h, bx, by, sample.offset)
                };
                let a = round_channel(b[0]).min(255);
                let ch = |v: f32| round_channel(v).min(a);
                let mut blurred = (a << 24) | (ch(b[1]) << 16) | (ch(b[2]) << 8) | ch(b[3]);
                if sample.glint > 0.0 {
                    blurred = blend(blurred, color(super::shapes::GLINT_RGB, sample.glint));
                }
                row[x as usize] = lerp_px(row[x as usize], blurred, cover_256(m));
            }
        }
    }

    /// Draws a text mask whose layout origin is at (`x`, `y`) in user space
    /// (rounded to whole pixels; only the translation of the transform is used).
    pub fn draw_mask(&mut self, m: &Mask, x: f32, y: f32, rgb: [u8; 3], a: f32) {
        let c = color(rgb, a);
        if c >> 24 == 0 || m.w <= 0 || m.h <= 0 {
            return;
        }
        let (dx, dy) = self.map(x, y);
        let (ox, oy) = (dx.round() as i32 + m.x, dy.round() as i32 + m.y);
        let [cx0, cy0, cx1, cy1] = self.clip;
        // The part of the mask inside the clip rectangle.
        let (mx0, mx1) = ((cx0 - ox).clamp(0, m.w), (cx1 - ox).clamp(0, m.w));
        if mx0 >= mx1 {
            return;
        }
        for my in (cy0 - oy).clamp(0, m.h)..(cy1 - oy).clamp(0, m.h) {
            let src = &m.data[(my * m.w + mx0) as usize..(my * m.w + mx1) as usize];
            let row = &mut self.row(oy + my)[(ox + mx0) as usize..(ox + mx1) as usize];
            for (px, &cov) in row.iter_mut().zip(src) {
                if cov != 0 {
                    *px = blend(*px, scale_px(c, cov as u32));
                }
            }
        }
    }
}

/// Approximate dispersion with two bilinear samples. Blue bends a little farther
/// than red; green and alpha follow the midpoint. Clamp to the captured region
/// even when a scrolling plate is clipped at the edge of the canvas.
fn refract(buf: &[[f32; 4]], w: usize, h: usize, x: usize, y: usize, offset: (f32, f32)) -> [f32; 4] {
    let sample = |k: f32| -> [f32; 4] {
        let tx = axis_tap(x as f32 + 0.5 + k * offset.0, (0, w as i32 - 1));
        let ty = axis_tap(y as f32 + 0.5 + k * offset.1, (0, h as i32 - 1));
        let (fx, fy) = (tx.f as f32 / 256.0, ty.f as f32 / 256.0);
        std::array::from_fn(|c| {
            let horizontal = |row: u32| {
                let i = row as usize * w;
                buf[i + tx.i0 as usize][c] * (1.0 - fx) + buf[i + tx.i1 as usize][c] * fx
            };
            horizontal(ty.i0) * (1.0 - fy) + horizontal(ty.i1) * fy
        })
    };
    let red = sample(0.94);
    let blue = sample(1.06);
    [(red[0] + blue[0]) * 0.5, red[1], (red[2] + blue[2]) * 0.5, blue[3]]
}

/// One box blur along the rows of an image that is `w` wide. The edges are extended.
fn blur_rows(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, radius: usize) {
    let r = radius as isize;
    let norm = 1.0 / (2 * radius + 1) as f32;
    for (src, dst) in src.chunks_exact(w).zip(dst.chunks_exact_mut(w)) {
        let at = |i: isize| src[i.clamp(0, w as isize - 1) as usize];
        let mut sum = [0.0f32; 4];
        for i in -r..=r {
            slide(&mut sum, at(i), [0.0; 4]);
        }
        for (i, out) in dst.iter_mut().enumerate() {
            *out = sum.map(|v| v * norm);
            slide(&mut sum, at(i as isize + r + 1), at(i as isize - r));
        }
    }
}

/// One box blur along the columns, which goes through the image row by row with one sum
/// per column and channel. That way the compiler can work on several columns at once.
fn blur_columns(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, radius: usize) {
    let r = radius as isize;
    let norm = 1.0 / (2 * radius + 1) as f32;
    let last = (src.len() / w) as isize - 1;
    let row = |i: isize| src[i.clamp(0, last) as usize * w..][..w].as_flattened();
    let mut sums = vec![0.0f32; w * 4];
    for i in -r..=r {
        for (sum, add) in sums.iter_mut().zip(row(i)) {
            *sum += add;
        }
    }
    for (i, dst) in dst.chunks_exact_mut(w).enumerate() {
        for (out, sum) in dst.as_flattened_mut().iter_mut().zip(&sums) {
            *out = sum * norm;
        }
        let (add, sub) = (row(i as isize + r + 1), row(i as isize - r));
        for ((sum, add), sub) in sums.iter_mut().zip(add).zip(sub) {
            *sum += add - sub;
        }
    }
}

/// `f32::round` for color channels, without its function call per pixel.
#[inline(always)]
fn round_channel(v: f32) -> u32 {
    let whole = v as u32;
    whole + (v - whole as f32 >= 0.5) as u32
}

/// Moves a running sum on by one pixel.
#[inline(always)]
fn slide(sum: &mut [f32; 4], add: [f32; 4], sub: [f32; 4]) {
    for c in 0..4 {
        sum[c] += add[c] - sub[c];
    }
}

/// Coverage 0..1 -> 0..=256.
#[inline(always)]
fn cover_256(c: f32) -> u32 {
    (c * 256.0 + 0.5) as u32
}

/// Bilinear sample position along one bitmap axis: texels `i0` and `i1`, weight of `i1` (0..=256).
#[derive(Clone, Copy)]
struct Tap {
    i0: u32,
    i1: u32,
    f: u32,
}

/// One or two sample positions along an axis (two when shrinking, to avoid aliasing).
#[derive(Clone, Copy)]
struct Taps {
    t: [Tap; 2],
    n: u8,
}

fn axis_tap(s: f32, range: (i32, i32)) -> Tap {
    let u = (s - 0.5).clamp(range.0 as f32, range.1 as f32);
    let i = u as i32;
    let f = ((u - i as f32) * 256.0) as u32;
    Tap { i0: i as u32, i1: (i + 1).min(range.1) as u32, f }
}

/// Taps for a device pixel whose center maps to `s`; `step` is the source distance per device pixel.
fn axis_taps(s: f32, step: f32, range: (i32, i32)) -> Taps {
    if step.abs() > 1.4 {
        let o = step * 0.25;
        Taps { t: [axis_tap(s - o, range), axis_tap(s + o, range)], n: 2 }
    } else {
        let t = axis_tap(s, range);
        Taps { t: [t, t], n: 1 }
    }
}

#[inline(always)]
fn bilerp(b: &Bitmap, w: usize, x: &Tap, y: &Tap) -> u32 {
    let r0 = y.i0 as usize * w;
    if x.f == 0 && y.f == 0 {
        return b.px[r0 + x.i0 as usize];
    }
    let r1 = y.i1 as usize * w;
    let top = lerp_px(b.px[r0 + x.i0 as usize], b.px[r0 + x.i1 as usize], x.f);
    if y.f == 0 {
        return top;
    }
    let bot = lerp_px(b.px[r1 + x.i0 as usize], b.px[r1 + x.i1 as usize], x.f);
    lerp_px(top, bot, y.f)
}

/// One bitmap row resampled to the columns of the canvas. A magnified bitmap uses each of
/// its rows for several lines of the canvas.
#[derive(Default)]
struct Line {
    row: Option<u32>,
    px: Vec<u32>,
}

impl Line {
    fn load(&mut self, b: &Bitmap, row: u32, cols: &[(Taps, u32)]) {
        if self.row.replace(row) == Some(row) {
            return;
        }
        let w = b.width as usize;
        let src = &b.px[row as usize * w..][..w];
        self.px.clear();
        self.px.extend(cols.iter().map(|(taps, _)| {
            let t = &taps.t[0];
            lerp_px(src[t.i0 as usize], src[t.i1 as usize], t.f)
        }));
    }
}

/// Blends samples over a line of the canvas; `k_row` is the opacity of the line (0..=65536).
#[inline(always)]
fn draw_line(row: &mut [u32], cols: &[(Taps, u32)], k_row: u32, samples: impl Iterator<Item = u32>) {
    for ((px, (_, cx)), s) in row.iter_mut().zip(cols).zip(samples) {
        let k = (k_row * cx) >> 16;
        *px = blend(*px, if k < 256 { lerp_px(0, s, k) } else { s });
    }
}

/// Bilinear sample, averaged over 2 or 4 positions when shrinking.
#[inline(always)]
fn sample(b: &Bitmap, w: usize, x: &Taps, y: &Taps) -> u32 {
    if x.n == 1 && y.n == 1 {
        return bilerp(b, w, &x.t[0], &y.t[0]);
    }
    let (mut rb, mut ag) = (0u32, 0u32);
    for yt in &y.t[..y.n as usize] {
        for xt in &x.t[..x.n as usize] {
            let p = bilerp(b, w, xt, yt);
            rb += p & 0x00FF_00FF;
            ag += (p >> 8) & 0x00FF_00FF;
        }
    }
    let shift = (x.n + y.n - 2) as u32;
    ((rb >> shift) & 0x00FF_00FF) | (((ag >> shift) & 0x00FF_00FF) << 8)
}

// ---------------------------------------------------------------------------
// Gfx: shared factories and the dock surface
// ---------------------------------------------------------------------------

pub struct Gfx {
    pub dwrite: IDWriteFactory,
    dwrite2: Option<IDWriteFactory2>,
    text_contrast: f32,
    pub wic: IWICImagingFactory,
    /// The dock's own surface.
    pub surf: Surface,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let dwrite2 = dwrite.cast::<IDWriteFactory2>().ok();
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let text_contrast = dwrite
                .CreateRenderingParams()
                .ok()
                .map(|p: IDWriteRenderingParams| p.GetEnhancedContrast())
                .unwrap_or(1.0)
                .clamp(0.0, 2.0);
            Ok(Self { dwrite, dwrite2, text_contrast, wic, surf: Surface::new() })
        }
    }

    pub fn ensure_size(&mut self, w: i32, h: i32) -> Result<bool> {
        self.surf.ensure_size(w, h)
    }

    pub fn present(&self, hwnd: HWND, pos: POINT, dirty: Option<RECT>, alpha: u8) -> Result<()> {
        self.surf.present_alpha(hwnd, pos, dirty, alpha)
    }

    #[cfg(all(test, feature = "live-os-tests"))]
    pub fn pixels(&self) -> &[u8] {
        self.surf.pixels()
    }

    /// Rasterizes a text layout (drawn at origin 0, 0) into a coverage mask.
    pub fn rasterize(&self, layout: &IDWriteTextLayout) -> Option<Mask> {
        let factory = self.dwrite2.as_ref()?;
        super::text::rasterize_layout(factory, self.text_contrast, layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blending() {
        assert_eq!(blend(0, color([255, 0, 0], 1.0)), 0xFFFF_0000);
        let half = color([255, 255, 255], 0.5);
        assert_eq!(half >> 24, 128);
        let out = blend(0xFF00_0000, half);
        assert_eq!(out >> 24, 255);
        assert!(((out >> 16) & 0xFF).abs_diff(128) <= 1);
        assert_eq!(scale_px(0xFFFF_FFFF, 0), 0);
        assert_eq!(scale_px(0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(lerp_px(0, 0xFFFF_FFFF, 256), 0xFFFF_FFFF);
        assert_eq!(lerp_px(0x8040_2010, 0x8040_2010, 77), 0x8040_2010);
    }

    fn canvas(buf: &mut [u32], w: i32, h: i32) -> Canvas<'_> {
        Canvas::new(buf, w, h)
    }

    #[test]
    fn channels_round_like_the_standard_library() {
        for i in 0..=1024 {
            let v = i as f32 / 4.0;
            for v in [v, v.next_down(), v.next_up(), -v] {
                assert_eq!(round_channel(v), v.round() as u32, "{v}");
            }
        }
    }

    #[test]
    fn rect_edges_are_antialiased() {
        let mut buf = vec![0u32; 16];
        let mut c = canvas(&mut buf, 4, 4);
        c.fill_rect(&rectf(0.5, 0.0, 3.0, 4.0), [255, 255, 255], 1.0);
        assert!((buf[0] >> 24).abs_diff(128) <= 1, "half covered: {}", buf[0] >> 24);
        assert_eq!(buf[1] >> 24, 255);
        assert_eq!(buf[3], 0);
    }

    #[test]
    fn blur_under_softens_only_the_masked_area() {
        // Left half white, right half transparent.
        let (w, h) = (16, 8);
        let mut buf: Vec<u32> = (0..w * h).map(|i| if i % w < 8 { 0xFFFF_FFFF } else { 0 }).collect();
        let mut c = canvas(&mut buf, w as i32, h as i32);
        c.blur_under(&rectf(4.0, 0.0, 12.0, 4.0), 4, |_, y| BlurSample {
            coverage: if y < 2.0 { 1.0 } else { 0.0 },
            ..Default::default()
        });
        let a = |x: usize, y: usize| buf[y * w + x] >> 24;
        // Next to the edge it is now partly covered on both sides...
        assert!(a(7, 0) < 255 && a(8, 0) > 0, "{} {}", a(7, 0), a(8, 0));
        // ...but not where the mask is 0 or outside the rectangle.
        assert_eq!((a(7, 3), a(8, 3)), (255, 0));
        assert_eq!(a(2, 0), 255);
        // Still premultiplied.
        assert!(buf.iter().all(|&p| (p >> 16 & 0xFF) <= p >> 24));
    }

    #[test]
    fn bitmap_identity_copy_and_mirror() {
        let src = Bitmap { width: 2, height: 1, px: vec![0xFFFF_0000, 0xFF00_00FF] };
        let mut buf = vec![0u32; 2];
        let mut c = canvas(&mut buf, 2, 1);
        c.draw_bitmap(&src, &rectf(0.0, 0.0, 2.0, 1.0), 1.0, None);
        assert_eq!(buf, vec![0xFFFF_0000, 0xFF00_00FF]);
        // Mirrored horizontally.
        let mut buf = vec![0u32; 2];
        let mut c = canvas(&mut buf, 2, 1);
        c.set_transform(Matrix3x2 { m11: -1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 2.0, m32: 0.0 });
        c.draw_bitmap(&src, &rectf(0.0, 0.0, 2.0, 1.0), 1.0, None);
        assert_eq!(buf, vec![0xFF00_00FF, 0xFFFF_0000]);
    }

    #[test]
    fn source_rect_does_not_bleed() {
        // Stretch the left texel only: the right one must never show up.
        let src = Bitmap { width: 2, height: 1, px: vec![0xFFFF_FFFF, 0xFF00_0000] };
        let mut buf = vec![0u32; 8];
        let mut c = canvas(&mut buf, 8, 1);
        c.draw_bitmap(&src, &rectf(0.0, 0.0, 8.0, 1.0), 1.0, Some(&rectf(0.0, 0.0, 1.0, 1.0)));
        assert!(buf.iter().all(|&p| p == 0xFFFF_FFFF));
    }

    #[test]
    fn round_rect_corners() {
        let mut buf = vec![0u32; 100];
        let mut c = canvas(&mut buf, 10, 10);
        c.fill_round_rect(&rectf(0.0, 0.0, 10.0, 10.0), 4.0, [255, 255, 255], 1.0);
        assert_eq!(buf[0], 0, "corner pixel is outside");
        assert_eq!(buf[5 * 10 + 5] >> 24, 255, "center is covered");
        assert_eq!(buf[5 * 10] >> 24, 255, "middle of the left edge is covered");
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// Rough cost of one dock frame (run with --release --ignored --nocapture).
    #[test]
    #[ignore]
    fn frame_cost() {
        let (w, h) = (2560i32, 188i32);
        let mut buf = vec![0u32; (w * h) as usize];
        let icon = Bitmap { width: 98, height: 98, px: vec![0xC080_6040; 98 * 98] };
        let small = Bitmap { width: 48, height: 48, px: vec![0xC080_6040; 48 * 48] };
        let skin = Bitmap { width: 64, height: 64, px: vec![0x8040_4040; 64 * 64] };
        let frames = 200;
        let t = std::time::Instant::now();
        for f in 0..frames {
            let mut c = Canvas::new(&mut buf, w, h);
            c.clear(RECT { left: 590, top: 0, right: 1970, bottom: h });
            c.fill_rect(&rectf(595.0, 0.0, 1965.0, 150.0), [0, 0, 0], 1.0 / 255.0);
            // 9-slice background.
            for (s, d) in [
                (rectf(0.0, 0.0, 16.0, 64.0), rectf(595.0, 90.0, 611.0, 150.0)),
                (rectf(16.0, 0.0, 48.0, 64.0), rectf(611.0, 90.0, 1949.0, 150.0)),
                (rectf(48.0, 0.0, 64.0, 64.0), rectf(1949.0, 90.0, 1965.0, 150.0)),
            ] {
                c.draw_bitmap(&skin, &d, 1.0, Some(&s));
            }
            // 27 icons, a few of them magnified.
            let shift = (f % 48) as f32 * 0.37;
            for i in 0..27 {
                let x = 600.0 + i as f32 * 50.0 + shift;
                if (10..15).contains(&i) {
                    let px = 60.0 + (i - 10) as f32 * 8.0;
                    c.draw_bitmap(&icon, &rectf(x, 140.0 - px, x + px, 140.0), 1.0, None);
                } else {
                    c.draw_bitmap(&small, &rectf(x.round(), 92.0, x.round() + 48.0, 140.0), 1.0, None);
                }
            }
        }
        let per = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("frame cost: {per:.2} ms");
    }
}

#[cfg(test)]
mod golden {
    use super::*;

    struct Random(u32);

    impl Random {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.0 >> 8) % n
        }

        /// Whole, half and arbitrary positions.
        fn place(&mut self, lo: i32, hi: i32) -> f32 {
            let v = lo as f32 + self.below((hi - lo) as u32) as f32;
            match self.below(3) {
                0 => v,
                1 => v + 0.5,
                _ => v + self.below(1000) as f32 / 1000.0,
            }
        }

        fn rect(&mut self, w: i32, h: i32, size: i32) -> RectF {
            let (l, t) = (self.place(-20, w), self.place(-20, h));
            rectf(l, t, l + self.place(0, size), t + self.place(0, size))
        }

        fn opacity(&mut self) -> f32 {
            [1.0, 1.0 / 255.0, 0.0, 0.35, 0.7, 0.999][self.below(6) as usize]
        }

        fn rgb(&mut self) -> [u8; 3] {
            [self.below(256) as u8, self.below(256) as u8, self.below(256) as u8]
        }

        fn bitmap(&mut self, w: u32, h: u32) -> Bitmap {
            let px = (0..w * h).map(|_| {
                let a = [0, 255, 255, self.below(256)][self.below(4) as usize];
                scale_px(0xFF00_0000 | self.below(1 << 24), a)
            });
            Bitmap { width: w, height: h, px: px.collect() }
        }
    }

    /// Checksum of 400 random drawings of one kind on a colorful canvas.
    fn checksum(kind: u32) -> u64 {
        let (w, h) = (160, 96);
        let mut rnd = Random(kind + 1);
        let mut px = rnd.bitmap(w as u32, h as u32).px;
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for _ in 0..400 {
            let mut cv = Canvas::new(&mut px, w, h);
            if rnd.below(3) == 0 {
                let clip = rnd.rect(w, h, 120);
                cv.set_clip(Some(&clip));
            }
            let (fw, fh) = (w as f32, h as f32);
            let m = |m11, m12, m21, m22, m31, m32| Matrix3x2 { m11, m12, m21, m22, m31, m32 };
            cv.set_transform([
                Matrix3x2::identity(),
                m(1.0, 0.0, 0.0, -1.0, 0.0, fh),
                m(-1.0, 0.0, 0.0, 1.0, fw, 0.0),
                m(0.0, 1.0, -1.0, 0.0, fw, 0.0),
                m(0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
                m(1.0, 0.0, 0.0, 1.0, 3.25, -2.5),
            ][rnd.below(6) as usize]);
            let (rgb, a) = (rnd.rgb(), rnd.opacity());
            match kind {
                0 => cv.fill_rect(&rnd.rect(w, h, 120), rgb, a),
                1 => cv.fill_round_rect(&rnd.rect(w, h, 120), rnd.place(0, 30), rgb, a),
                2 => cv.stroke_round_rect(&rnd.rect(w, h, 120), rnd.place(0, 30), rgb, a),
                3 | 4 => {
                    let (bw, bh) = (1 + rnd.below(40), 1 + rnd.below(40));
                    let b = rnd.bitmap(bw, bh);
                    let mut dst = rnd.rect(w, h, 120);
                    if rnd.below(3) == 0 {
                        dst.right = dst.left + bw as f32;
                        dst.bottom = dst.top + bh as f32;
                    }
                    let (sx, sy) = (rnd.below(bw), rnd.below(bh));
                    let part = rectf(sx as f32, sy as f32, bw as f32, bh as f32 - rnd.below(bh - sy) as f32);
                    let ramp = Ramp {
                        along_y: rnd.below(2) == 0,
                        from: rnd.place(0, 90),
                        to: rnd.place(0, 90),
                        a0: rnd.opacity(),
                        a1: rnd.opacity(),
                    };
                    let src = (rnd.below(2) == 0).then_some(&part);
                    cv.draw_bitmap_ramp(&b, &dst, a, src, (kind == 4).then_some(ramp));
                }
                5 => {
                    let (mw, mh) = (rnd.below(50) as i32, rnd.below(30) as i32);
                    let data = (0..mw * mh)
                        .map(|_| {
                            let some = rnd.below(256) as u8;
                            [0, 255, some][rnd.below(3) as usize]
                        })
                        .collect();
                    let (x, y) = (rnd.below(9) as i32 - 4, rnd.below(9) as i32 - 4);
                    let mask = Mask { x, y, w: mw, h: mh, data };
                    cv.draw_mask(&mask, rnd.place(-60, w + 20), rnd.place(-40, h + 20), rgb, a);
                }
                _ => {
                    let (r, radius, bend) = (rnd.rect(w, h, 60), rnd.below(25) as usize, rnd.place(-9, 9));
                    cv.blur_under(&r, radius, |x, y| BlurSample {
                        coverage: (x - r.left) * 0.1,
                        offset: if y > 40.0 { (bend, -bend) } else { (0.0, 0.0) },
                        glint: a,
                    });
                }
            }
            for &p in &px {
                sum = (sum ^ p as u64).wrapping_mul(0x0100_0000_01b3);
            }
        }
        sum
    }

    /// The checksums come from the plain loops that computed every pixel on its own.
    /// Faster code must give the same picture, bit by bit.
    #[test]
    fn drawing_stays_bit_identical() {
        let found: Vec<String> = (0..7).map(|kind| format!("{:016x}", checksum(kind))).collect();
        let expected = [
            "426772e4f4046652",
            "6ad61267b2699516",
            "540c94a529389c23",
            "03df7634081b0052",
            "7653db079c4ef837",
            "bc8f9e4eb6caf247",
            "6fee9720354c9e22",
        ];
        assert_eq!(found, expected, "fill, round, stroke, bitmap, ramp, mask, blur");
    }
}
