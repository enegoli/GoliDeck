//! DirectWrite grayscale text rasterizer into [`super::gfx::Mask`].

use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION, DWRITE_GRID_FIT_MODE_DEFAULT, DWRITE_MATRIX,
    DWRITE_MEASURING_MODE, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_STRIKETHROUGH,
    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, DWRITE_TEXTURE_ALIASED_1x1, DWRITE_UNDERLINE,
    IDWriteFactory2, IDWriteInlineObject, IDWritePixelSnapping_Impl, IDWriteTextLayout,
    IDWriteTextRenderer, IDWriteTextRenderer_Impl,
};
use windows::core::{BOOL, Ref, Result, implement};
use windows_core::{ComObjectInterface, IUnknown};

use super::gfx::Mask;

struct GlyphRunMask {
    bounds: RECT,
    data: Vec<u8>,
}

/// A text renderer that collects grayscale coverage of every glyph run.
#[implement(IDWriteTextRenderer)]
struct GlyphCollector {
    factory: IDWriteFactory2,
    contrast: f32,
    runs: Arc<Mutex<Vec<GlyphRunMask>>>,
}

impl IDWritePixelSnapping_Impl for GlyphCollector_Impl {
    fn IsPixelSnappingDisabled(&self, _ctx: *const core::ffi::c_void) -> Result<BOOL> {
        Ok(false.into())
    }

    fn GetCurrentTransform(
        &self,
        _ctx: *const core::ffi::c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> Result<()> {
        if !transform.is_null() {
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    dx: 0.0,
                    dy: 0.0,
                };
            }
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _ctx: *const core::ffi::c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for GlyphCollector_Impl {
    fn DrawGlyphRun(
        &self,
        _ctx: *const core::ffi::c_void,
        x: f32,
        y: f32,
        measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _desc: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _effect: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let analysis = self.factory.CreateGlyphRunAnalysis(
                run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                measuring,
                DWRITE_GRID_FIT_MODE_DEFAULT,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                x,
                y,
            )?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
            if w <= 0 || h <= 0 {
                return Ok(());
            }
            let mut data = vec![0u8; (w * h) as usize];
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut data)?;
            // The same contrast enhancement Direct2D applies to grayscale text.
            let k = self.contrast;
            if k > 0.0 {
                for v in data.iter_mut() {
                    let a = *v as f32 / 255.0;
                    *v = (a * (k + 1.0) / (a * k + 1.0) * 255.0)
                        .round()
                        .min(255.0) as u8;
                }
            }
            if let Ok(mut runs) = self.runs.lock() {
                runs.push(GlyphRunMask { bounds, data });
            }
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _: *const core::ffi::c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const core::ffi::c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        ctx: *const core::ffi::c_void,
        x: f32,
        y: f32,
        object: Ref<IDWriteInlineObject>,
        sideways: BOOL,
        rtl: BOOL,
        effect: Ref<IUnknown>,
    ) -> Result<()> {
        // The ellipsis of trimmed text is an inline object that draws itself
        // through this renderer.
        let Some(object) = object.as_ref() else {
            return Ok(());
        };
        let me: windows_core::InterfaceRef<'_, IDWriteTextRenderer> = self.as_interface_ref();
        unsafe {
            object.Draw(
                Some(ctx),
                &*me,
                x,
                y,
                sideways.as_bool(),
                rtl.as_bool(),
                effect.as_ref(),
            )
        }
    }
}

/// Rasterizes a DirectWrite text layout (drawn at origin 0, 0) into a coverage mask.
pub(crate) fn rasterize_layout(
    factory: &IDWriteFactory2,
    contrast: f32,
    layout: &IDWriteTextLayout,
) -> Option<Mask> {
    let runs = Arc::new(Mutex::new(Vec::new()));
    let renderer: IDWriteTextRenderer = GlyphCollector {
        factory: factory.clone(),
        contrast,
        runs: runs.clone(),
    }
    .into();
    unsafe { layout.Draw(None, &renderer, 0.0, 0.0).ok()? };
    drop(renderer);
    let runs = std::mem::take(&mut *runs.lock().ok()?);
    let mut b = RECT {
        left: i32::MAX,
        top: i32::MAX,
        right: i32::MIN,
        bottom: i32::MIN,
    };
    for r in &runs {
        b.left = b.left.min(r.bounds.left);
        b.top = b.top.min(r.bounds.top);
        b.right = b.right.max(r.bounds.right);
        b.bottom = b.bottom.max(r.bounds.bottom);
    }
    if runs.is_empty() {
        return Some(Mask {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            data: Vec::new(),
        });
    }
    let (w, h) = (b.right - b.left, b.bottom - b.top);
    let mut data = vec![0u8; (w * h) as usize];
    for r in &runs {
        let rw = r.bounds.right - r.bounds.left;
        for (ry, line) in r.data.chunks_exact(rw as usize).enumerate() {
            let y = r.bounds.top - b.top + ry as i32;
            let x0 = r.bounds.left - b.left;
            let dst = &mut data[(y * w + x0) as usize..(y * w + x0 + rw) as usize];
            for (d, &s) in dst.iter_mut().zip(line) {
                *d = (*d).max(s);
            }
        }
    }
    Some(Mask {
        x: b.left,
        y: b.top,
        w,
        h,
        data,
    })
}
