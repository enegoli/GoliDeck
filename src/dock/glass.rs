//! Blur behind the glass dock background and behind the glass plates of icons.
//!
//! The dock itself is a layered window with per-pixel alpha, which the desktop window
//! manager cannot blur directly. A second window is kept right below the dock and uses
//! the documented Windows Composition API (`CreateHostBackdropBrush`, Windows 10 1903+)
//! with antialiased geometry clips (rounded rectangles, ellipses, and rotated squares).
//! No undocumented `SetWindowCompositionAttribute` / `GetProcAddress` calls are used.

pub(super) mod refraction;

use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionEllipseGeometry, CompositionGeometricClip,
    CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
    DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCWSTR, w};
use windows_numerics::{Vector2, Vector3};

use crate::config::{BlurMode, ThemeMode};

const CLASS: PCWSTR = w!("GoliDeck.Backdrop");

fn read_personalize_dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok()
    };
    ok.then_some(value)
}

/// True if Windows apps use the dark mode.
pub fn system_dark() -> bool {
    read_personalize_dword(w!("AppsUseLightTheme")) == Some(0)
}

/// The "Transparency effects" switch of Windows (personalization -> colors).
pub fn transparency_enabled() -> bool {
    read_personalize_dword(w!("EnableTransparency")) != Some(0)
}

pub fn is_dark(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => system_dark(),
    }
}

/// Outline of a blurred area.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BlurShape {
    /// Rectangle with this corner radius (px).
    Rounded(f32),
    /// Ellipse filling the bounds.
    Ellipse,
    /// Square turned by 45 degrees, filling the bounds, with this corner radius (px).
    Diamond(f32),
}

/// An area to blur, in screen pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BlurRegion {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub shape: BlurShape,
}

impl BlurRegion {
    fn width(&self) -> f32 {
        self.right - self.left
    }
    fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

enum Clip {
    Rounded(CompositionRoundedRectangleGeometry),
    Ellipse(CompositionEllipseGeometry),
}

fn set_clip(compositor: &Compositor, v: &SpriteVisual, clip: &Clip) -> windows::core::Result<()> {
    let c: CompositionGeometricClip = match clip {
        Clip::Rounded(g) => compositor.CreateGeometricClipWithGeometry(g)?,
        Clip::Ellipse(g) => compositor.CreateGeometricClipWithGeometry(g)?,
    };
    v.SetClip(&c)
}

/// One blurred shape: the backdrop and, for acrylic, a tint over it.
struct Slot {
    blur: SpriteVisual,
    tint: SpriteVisual,
    clip: Clip,
    shown: Option<(BlurRegion, f32, f32)>,
}

/// The composition tree of the window.
struct Comp {
    _queue: Option<DispatcherQueueController>,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    backdrop: CompositionBackdropBrush,
    tint: Option<(Color, windows::UI::Composition::CompositionColorBrush)>,
    slots: Vec<Slot>,
}

impl Comp {
    fn new(hwnd: HWND) -> windows::core::Result<Comp> {
        // The compositor needs a dispatcher queue on this thread; the dock's message
        // loop pumps it. An existing queue (made by someone else) is fine too.
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })
            .ok()
        };
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let backdrop = compositor.CreateHostBackdropBrush()?;
        Ok(Comp {
            _queue: queue,
            compositor,
            _target: target,
            root,
            backdrop,
            tint: None,
            slots: Vec::new(),
        })
    }

    fn make_slot(&self, ellipse: bool) -> windows::core::Result<Slot> {
        let clip = if ellipse {
            Clip::Ellipse(self.compositor.CreateEllipseGeometry()?)
        } else {
            Clip::Rounded(self.compositor.CreateRoundedRectangleGeometry()?)
        };
        let blur = self.compositor.CreateSpriteVisual()?;
        blur.SetBrush(&self.backdrop)?;
        set_clip(&self.compositor, &blur, &clip)?;
        let tint = self.compositor.CreateSpriteVisual()?;
        tint.SetIsVisible(false)?;
        set_clip(&self.compositor, &tint, &clip)?;
        let children = self.root.Children()?;
        children.InsertAtTop(&blur)?;
        children.InsertAtTop(&tint)?;
        Ok(Slot {
            blur,
            tint,
            clip,
            shown: None,
        })
    }

    fn tint_brush(
        &mut self,
        color: Color,
    ) -> windows::core::Result<windows::UI::Composition::CompositionColorBrush> {
        if let Some((c, b)) = &self.tint
            && *c == color {
                return Ok(b.clone());
            }
        let b = self.compositor.CreateColorBrushWithColor(color)?;
        self.tint = Some((color, b.clone()));
        Ok(b)
    }

    fn show(
        &mut self,
        regions: &[BlurRegion],
        origin: (f32, f32),
        tint: Option<Color>,
    ) -> windows::core::Result<()> {
        let tint_brush = match tint {
            Some(c) => Some(self.tint_brush(c)?),
            None => None,
        };
        while self.slots.len() > regions.len() {
            if let Some(s) = self.slots.pop() {
                let children = self.root.Children()?;
                let _ = children.Remove(&s.blur);
                let _ = children.Remove(&s.tint);
            }
        }
        for (i, r) in regions.iter().enumerate() {
            let ellipse = matches!(r.shape, BlurShape::Ellipse);
            let wrong_kind = self
                .slots
                .get(i)
                .map(|s| matches!(s.clip, Clip::Ellipse(_)) != ellipse)
                .unwrap_or(true);
            if wrong_kind {
                if i < self.slots.len() {
                    let old = &self.slots[i];
                    let children = self.root.Children()?;
                    let _ = children.Remove(&old.blur);
                    let _ = children.Remove(&old.tint);
                    self.slots[i] = self.make_slot(ellipse)?;
                } else {
                    self.slots.push(self.make_slot(ellipse)?);
                }
            }
            let slot = &mut self.slots[i];
            let wanted = Some((*r, origin.0, origin.1));
            if slot.shown != wanted {
                let (w, h) = (r.width(), r.height());
                let (x, y) = (r.left - origin.0, r.top - origin.1);
                match (&slot.clip, r.shape) {
                    (Clip::Ellipse(g), BlurShape::Ellipse) => {
                        g.SetCenter(Vector2 {
                            x: w * 0.5,
                            y: h * 0.5,
                        })?;
                        g.SetRadius(Vector2 {
                            x: w * 0.5,
                            y: h * 0.5,
                        })?;
                        for v in [&slot.blur, &slot.tint] {
                            v.SetRotationAngleInDegrees(0.0)?;
                            v.SetOffset(Vector3 { x, y, z: 0.0 })?;
                            v.SetSize(Vector2 { x: w, y: h })?;
                        }
                    }
                    (Clip::Rounded(g), BlurShape::Rounded(rad)) => {
                        let rad = rad.min(w * 0.5).min(h * 0.5).max(0.0);
                        g.SetSize(Vector2 { x: w, y: h })?;
                        g.SetCornerRadius(Vector2 { x: rad, y: rad })?;
                        for v in [&slot.blur, &slot.tint] {
                            v.SetRotationAngleInDegrees(0.0)?;
                            v.SetOffset(Vector3 { x, y, z: 0.0 })?;
                            v.SetSize(Vector2 { x: w, y: h })?;
                        }
                    }
                    (Clip::Rounded(g), BlurShape::Diamond(rad)) => {
                        // A square turned 45 degrees inside the bounding box.
                        let side = w.min(h) / std::f32::consts::SQRT_2;
                        let rad = rad.min(side * 0.5).max(0.0);
                        g.SetSize(Vector2 { x: side, y: side })?;
                        g.SetCornerRadius(Vector2 { x: rad, y: rad })?;
                        let cx = x + w * 0.5;
                        let cy = y + h * 0.5;
                        for v in [&slot.blur, &slot.tint] {
                            v.SetSize(Vector2 { x: side, y: side })?;
                            v.SetCenterPoint(Vector3 {
                                x: side * 0.5,
                                y: side * 0.5,
                                z: 0.0,
                            })?;
                            v.SetRotationAngleInDegrees(45.0)?;
                            v.SetOffset(Vector3 {
                                x: cx - side * 0.5,
                                y: cy - side * 0.5,
                                z: 0.0,
                            })?;
                        }
                    }
                    _ => {}
                }
            }
            match &tint_brush {
                Some(b) => {
                    slot.tint.SetBrush(b)?;
                    slot.tint.SetIsVisible(true)?;
                }
                None => slot.tint.SetIsVisible(false)?,
            }
            slot.shown = wanted;
        }
        Ok(())
    }
}

pub struct Backdrop {
    hwnd: HWND,
    comp: Option<Comp>,
    unavailable: bool,
    mode: BlurMode,
    rect: RECT,
    shown: bool,
    /// Last reading of the Windows transparency switch, and when it was read.
    transparency: (bool, std::time::Instant),
}

impl Backdrop {
    pub fn new() -> Backdrop {
        Backdrop {
            hwnd: HWND::default(),
            comp: None,
            unavailable: false,
            mode: BlurMode::None,
            rect: RECT::default(),
            shown: false,
            transparency: (transparency_enabled(), std::time::Instant::now()),
        }
    }

    fn create_window(&self, ex: WINDOW_EX_STYLE) -> Option<HWND> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&wc);
            match CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | ex,
                CLASS,
                w!("GoliDeck Backdrop"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst.into()),
                None,
            ) {
                Ok(h) => {
                    let corner = DWMWCP_DONOTROUND;
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &corner as *const _ as *const _,
                        4,
                    );
                    Some(h)
                }
                Err(e) => {
                    crate::util::log(&format!("backdrop window: {e}"));
                    None
                }
            }
        }
    }

    fn ensure_window(&mut self) -> bool {
        if !self.hwnd.is_invalid() {
            return true;
        }
        if self.unavailable {
            return false;
        }
        if let Some(h) = self.create_window(WS_EX_NOREDIRECTIONBITMAP) {
            unsafe {
                let on = BOOL::from(true);
                let _ = DwmSetWindowAttribute(
                    h,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    &on as *const BOOL as *const _,
                    4,
                );
            }
            match Comp::new(h) {
                Ok(c) => {
                    self.hwnd = h;
                    self.comp = Some(c);
                    return true;
                }
                Err(e) => {
                    crate::util::log(&format!("backdrop composition unavailable: {e}"));
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
            }
        }
        self.unavailable = true;
        false
    }

    fn transparency_on(&mut self) -> bool {
        if self.transparency.1.elapsed() > std::time::Duration::from_secs(2) {
            self.transparency = (transparency_enabled(), std::time::Instant::now());
        }
        self.transparency.0
    }

    /// Blurs what is behind `regions` (screen coordinates), right below `above` in the
    /// z-order; or hides the blur when there is nothing to blur.
    pub fn update(&mut self, mode: BlurMode, dark: bool, regions: &[BlurRegion], above: HWND) {
        let regions: Vec<BlurRegion> = regions
            .iter()
            .copied()
            .filter(|r| r.width() > 2.0 && r.height() > 2.0)
            .collect();
        if mode == BlurMode::None || regions.is_empty() || !self.transparency_on() {
            self.hide();
            return;
        }
        if !self.ensure_window() {
            return;
        }
        self.update_composition(mode, dark, &regions, above);
    }

    fn update_composition(
        &mut self,
        mode: BlurMode,
        dark: bool,
        regions: &[BlurRegion],
        above: HWND,
    ) {
        let l = regions.iter().map(|r| r.left).fold(f32::MAX, f32::min).floor();
        let t = regions.iter().map(|r| r.top).fold(f32::MAX, f32::min).floor();
        let r = regions.iter().map(|r| r.right).fold(f32::MIN, f32::max).ceil();
        let b = regions.iter().map(|r| r.bottom).fold(f32::MIN, f32::max).ceil();
        // Acrylic: a light cool veil over the blur, like the system material.
        let tint = (mode == BlurMode::Acrylic).then_some({
            if dark {
                Color { A: 54, R: 22, G: 28, B: 42 }
            } else {
                Color { A: 62, R: 240, G: 246, B: 255 }
            }
        });
        let Some(comp) = &mut self.comp else { return };
        if let Err(e) = comp.show(regions, (l, t), tint) {
            crate::util::log(&format!("backdrop update: {e}"));
            return;
        }
        let rect = RECT {
            left: l as i32,
            top: t as i32,
            right: r as i32,
            bottom: b as i32,
        };
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(above),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | if self.shown { SWP_NOREDRAW } else { SWP_SHOWWINDOW },
            );
        }
        self.rect = rect;
        self.mode = mode;
        self.shown = true;
    }

    pub fn hide(&mut self) {
        if self.shown && !self.hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.shown = false;
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.comp = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
