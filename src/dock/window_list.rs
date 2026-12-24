//! Modeless window picker. Filtering, sorting, hover delay and the window operation
//! stay with the parent. This module shows one stable snapshot. Live DWM thumbnails
//! are never copied out or written to disk.

pub(crate) mod colors;
mod layout;
mod render;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_M, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::fullscreen::is_cloaked;
use super::gfx::Bmp;
use super::glass::{Backdrop, BlurRegion, BlurShape};
use super::running::{Operation, Window};
use super::{Dock, WM_APP_WINDOWS_CLOSE, launch, with_dock};
use crate::config::{BlurMode, Config, try_parse_color};
use crate::i18n::tr;
use layout::{Hit, Layout, contains, rect};
use render::{Material, Painter, draw, pane_radius};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Activate(usize),
    Minimize(usize),
    Close(usize),
    Launch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Item { index: usize, child: Option<usize> },
    Minimized,
}

/// An open picker. Dropping it without `close` still releases the popup.
pub(super) struct Picker {
    pub hover: bool,
    source: Source,
    popup: Box<Popup>,
}

const CLASS: PCWSTR = w!("GoliDeck.WindowList");
const TIMER: usize = 1;
const TITLE_MAX: usize = 240;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

static OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static STATE: RefCell<Option<*mut Popup>> = const { RefCell::new(None) };
}

struct Icon {
    handle: HICON,
    owned: bool,
}

impl Drop for Icon {
    fn drop(&mut self) {
        if self.owned && !self.handle.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.handle);
            }
        }
    }
}

struct Thumb(isize);

impl Drop for Thumb {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                let _ = DwmUnregisterThumbnail(self.0);
            }
            self.0 = 0;
        }
    }
}

struct Popup {
    hwnd: HWND,
    owner: HWND,
    rows: Vec<Window>,
    minimized: Vec<bool>,
    gone: Vec<bool>,
    icons: Vec<Option<Bmp>>,
    thumbs: Vec<Option<Thumb>>,
    layout: Layout,
    selected: usize,
    hover: Option<Hit>,
    /// Where the pointer is along the pane, for the moving reflection.
    pointer: Option<i32>,
    reflects: bool,
    hover_mode: bool,
    entered: bool,
    left_at: Option<Instant>,
    buttons_down: bool,
    escape_down: bool,
    done: bool,
    choice: Option<Choice>,
    painter: Painter,
    backdrop: Rc<RefCell<Backdrop>>,
    tracking: bool,
}

impl Popup {
    fn redraw(&mut self) {
        if self.done {
            return;
        }
        draw(self);
        let pos = POINT {
            x: self.layout.bounds.left - self.painter.pad,
            y: self.layout.bounds.top - self.painter.pad,
        };
        if let Err(e) = self.painter.gfx.present(self.hwnd, pos, None, 255) {
            crate::util::log(&format!("window list present failed: {e}"));
        }
    }

    /// Blurs the desktop under the pane.
    fn blur(&self, dark: bool) {
        let b = self.layout.bounds;
        // Stay just inside the antialiased rim, like the dock.
        let region = BlurRegion {
            left: b.left as f32 + 1.0,
            top: b.top as f32 + 1.0,
            right: b.right as f32 - 1.0,
            bottom: b.bottom as f32 - 1.0,
            shape: BlurShape::Rounded(pane_radius(&self.layout) - 1.0),
        };
        self.backdrop
            .borrow_mut()
            .update(BlurMode::Blur, dark, &[region], self.hwnd);
    }

    fn page_changed(&mut self) {
        self.painter.forget_labels();
        self.icons.clear();
        self.thumbs.clear();
        self.icons.resize_with(self.rows.len(), || None);
        self.thumbs.resize_with(self.rows.len(), || None);
        for i in self.layout.page(self.selected, self.rows.len()) {
            self.gone[i] = !alive(&self.rows[i]);
            if !self.gone[i] {
                let large = self.layout.icon > self.layout.px(16);
                self.icons[i] =
                    load_icon(&self.rows[i], large).and_then(|icon| self.painter.icon(icon.handle));
                self.thumbs[i] = self.register(i);
            }
        }
        self.redraw();
    }

    fn register(&self, i: usize) -> Option<Thumb> {
        let preview = self.layout.preview(self.layout.cell(i))?;
        let pad = self.painter.pad;
        let preview = rect(
            preview.left + pad,
            preview.top + pad,
            preview.right - preview.left,
            preview.bottom - preview.top,
        );
        if self.gone[i] || self.rows[i].minimized || protected(self.rows[i].hwnd) {
            return None;
        }
        let id = unsafe { DwmRegisterThumbnail(self.hwnd, HWND(self.rows[i].hwnd as _)) }.ok()?;
        if place_thumb(id, preview) {
            Some(Thumb(id))
        } else {
            unsafe {
                let _ = DwmUnregisterThumbnail(id);
            }
            None
        }
    }

    fn finish(&mut self, choice: Option<Choice>) {
        if self.done {
            return;
        }
        self.choice = choice;
        self.done = true;
        self.thumbs.clear();
        self.icons.clear();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            self.backdrop.borrow_mut().hide();
            let _ = PostMessageW(Some(self.owner), WM_APP_WINDOWS_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    fn choose(&mut self, choice: Choice) {
        let index = match choice {
            Choice::Activate(i) | Choice::Minimize(i) | Choice::Close(i) => Some(i),
            Choice::Launch => None,
        };
        if let Some(i) = index {
            if i >= self.rows.len() || self.gone[i] {
                return;
            }
            match still_current(&self.rows[i]) {
                Some(true) => {}
                Some(false) => {
                    self.gone[i] = true;
                    self.thumbs[i] = None;
                    self.redraw();
                    return;
                }
                None => return,
            }
            self.selected = i;
        }
        self.finish(Some(choice));
    }

    fn move_sel(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let next = (self.selected as isize + delta).rem_euclid(self.rows.len() as isize) as usize;
        let before = self.layout.page(self.selected, self.rows.len());
        self.selected = next;
        if self.layout.page(self.selected, self.rows.len()) != before {
            self.page_changed();
        } else {
            self.redraw();
        }
    }

    fn turn(&mut self, forward: bool) {
        let next = self.layout.turn(self.selected, self.rows.len(), forward);
        if next != self.selected {
            self.selected = next;
            self.page_changed();
        }
    }

    fn apply(&mut self, hit: Hit) {
        match hit {
            Hit::Page(forward) => self.turn(forward),
            Hit::Choose(choice) => self.choose(choice),
        }
    }
}

fn still_current(row: &Window) -> Option<bool> {
    if !row.valid() {
        return Some(false);
    }
    with_dock(|d| d.running.current(row))
}

fn alive(row: &Window) -> bool {
    // Opening the list borrows the dock, so a missing borrow keeps a valid row.
    still_current(row).unwrap_or_else(|| row.valid())
}

fn protected(hwnd: isize) -> bool {
    let h = HWND(hwnd as _);
    if h.is_invalid() || unsafe { !IsWindow(Some(h)).as_bool() } || is_cloaked(h) {
        return true;
    }
    let mut affinity = 0u32;
    unsafe { GetWindowDisplayAffinity(h, &mut affinity).is_err() || affinity != WDA_NONE.0 }
}

fn place_thumb(id: isize, dest: RECT) -> bool {
    let Ok(src) = (unsafe { DwmQueryThumbnailSourceSize(id) }) else {
        return false;
    };
    if src.cx <= 0 || src.cy <= 0 {
        return false;
    }
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION
            | DWM_TNP_VISIBLE
            | DWM_TNP_OPACITY
            | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: fit(dest, src),
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
        ..Default::default()
    };
    unsafe { DwmUpdateThumbnailProperties(id, &props).is_ok() }
}

fn fit(dest: RECT, src: SIZE) -> RECT {
    let dw = (dest.right - dest.left).max(1);
    let dh = (dest.bottom - dest.top).max(1);
    let scale = (dw as f32 / src.cx as f32).min(dh as f32 / src.cy as f32);
    let w = ((src.cx as f32 * scale).round() as i32).clamp(1, dw);
    let h = ((src.cy as f32 * scale).round() as i32).clamp(1, dh);
    rect(dest.left + (dw - w) / 2, dest.top + (dh - h) / 2, w, h)
}

fn clip_title(title: &str) -> String {
    let mut out = String::new();
    for (n, ch) in title.chars().enumerate() {
        if n >= TITLE_MAX {
            break;
        }
        if ch != '\0' {
            out.push(if ch.is_control() { ' ' } else { ch });
        }
    }
    if out.trim().is_empty() {
        tr("(Untitled)", "（無題）").to_string()
    } else {
        out
    }
}

/// `large` picks the big icon first, so it is not a stretched 16 px image.
fn load_icon(row: &Window, large: bool) -> Option<Icon> {
    let h = HWND(row.hwnd as _);
    let kinds = if large {
        [ICON_BIG, ICON_SMALL2, ICON_SMALL]
    } else {
        [ICON_SMALL2, ICON_SMALL, ICON_BIG]
    };
    for kind in kinds {
        let mut result = 0usize;
        let sent = unsafe {
            SendMessageTimeoutW(
                h,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                40,
                Some(&mut result),
            )
        };
        if sent.0 != 0
            && result != 0
            && let Ok(copy) = unsafe { CopyIcon(HICON(result as _)) }
        {
            return Some(Icon {
                handle: copy,
                owned: true,
            });
        }
    }
    let classes = if large {
        [GCLP_HICON, GCLP_HICONSM]
    } else {
        [GCLP_HICONSM, GCLP_HICON]
    };
    for class in classes {
        let raw = unsafe { GetClassLongPtrW(h, class) };
        if raw != 0
            && let Ok(copy) = unsafe { CopyIcon(HICON(raw as _)) }
        {
            return Some(Icon {
                handle: copy,
                owned: true,
            });
        }
    }
    file_icon(&row.path, large).or_else(|| unsafe {
        LoadIconW(None, IDI_APPLICATION).ok().map(|handle| Icon {
            handle,
            owned: false,
        })
    })
}

fn file_icon(path: &str, large: bool) -> Option<Icon> {
    if path.is_empty() || path.starts_with("\\\\") || path.contains('\0') {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    let wide = HSTRING::from(path);
    let size = if large {
        SHGFI_LARGEICON
    } else {
        SHGFI_SMALLICON
    };
    let ok = unsafe {
        SHGetFileInfoW(
            &wide,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | size | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (ok != 0 && !info.hIcon.is_invalid()).then_some(Icon {
        handle: info.hIcon,
        owned: true,
    })
}

fn with_popup<R>(f: impl FnOnce(&mut Popup) -> R) -> Option<R> {
    STATE.with(|slot| {
        // DestroyWindow re-enters the wndproc while finish() still holds the popup.
        let ptr = (*slot.try_borrow().ok()?)?;
        Some(f(unsafe { &mut *ptr }))
    })
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Client coordinates relative to the pane. The window also holds the shadow around it.
fn point(p: &Popup, lp: LPARAM) -> (i32, i32) {
    let (x, y) = lparam_xy(lp);
    (x - p.painter.pad, y - p.painter.pad)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The shadow is not part of the list: the pointer belongs to what lies under it.
        WM_NCHITTEST => {
            let (x, y) = lparam_xy(lp);
            if with_popup(|p| !contains(p.layout.bounds, x, y)).unwrap_or(false) {
                return LRESULT(HTTRANSPARENT as isize);
            }
        }
        WM_MOUSEACTIVATE if with_popup(|p| p.hover_mode).unwrap_or(false) => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            with_popup(|p| on_key(p, wp.0 as u16));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            with_popup(|p| {
                let (x, y) = point(p, lp);
                on_move(p, x, y);
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE_MSG => {
            with_popup(|p| {
                p.tracking = false;
                p.hover = None;
                p.pointer = None;
                if p.hover_mode && p.entered {
                    p.left_at = Some(Instant::now());
                }
                p.redraw();
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            with_popup(|p| {
                let (x, y) = point(p, lp);
                let w = p.layout.bounds.right - p.layout.bounds.left;
                let h = p.layout.bounds.bottom - p.layout.bounds.top;
                if x < 0 || y < 0 || x >= w || y >= h {
                    p.finish(None);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_popup(|p| {
                let (x, y) = point(p, lp);
                if let Some(hit) = p.layout.hit(&p.minimized, p.selected, (x, y)) {
                    p.apply(hit);
                }
            });
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            with_popup(|p| {
                let (x, y) = point(p, lp);
                if let Some(Hit::Choose(
                    Choice::Activate(i) | Choice::Minimize(i) | Choice::Close(i),
                )) = p.layout.hit(&p.minimized, p.selected, (x, y))
                    && i < p.rows.len()
                    && !p.rows[i].minimized
                {
                    p.choose(Choice::Minimize(i));
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as u16) as i16;
            with_popup(|p| p.turn(delta < 0));
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                with_popup(|p| {
                    if !p.hover_mode {
                        p.finish(None);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            with_popup(on_timer);
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_popup(|p| p.finish(None));
            return LRESULT(0);
        }
        WM_CLOSE => {
            with_popup(|p| p.finish(None));
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn on_key(p: &mut Popup, key: u16) {
    let cols = p.layout.columns.max(1) as isize;
    match key {
        k if k == VK_ESCAPE.0 => p.finish(None),
        k if k == VK_RETURN.0 || k == VK_SPACE.0 => {
            if p.selected < p.rows.len() {
                p.choose(Choice::Activate(p.selected));
            }
        }
        k if k == VK_LEFT.0 => p.move_sel(-1),
        k if k == VK_RIGHT.0 => p.move_sel(1),
        k if k == VK_UP.0 => p.move_sel(-cols),
        k if k == VK_DOWN.0 => p.move_sel(cols),
        k if k == VK_PRIOR.0 => p.turn(false),
        k if k == VK_NEXT.0 => p.turn(true),
        k if k == VK_M.0 && p.selected < p.rows.len() && !p.rows[p.selected].minimized => {
            p.choose(Choice::Minimize(p.selected));
        }
        k if k == VK_DELETE.0 && p.layout.close && p.selected < p.rows.len() => {
            p.choose(Choice::Close(p.selected));
        }
        _ => {}
    }
}

fn on_move(p: &mut Popup, x: i32, y: i32) {
    let hit = p.layout.hit(&p.minimized, p.selected, (x, y));
    let (w, h) = p.layout.size();
    // A clicked list captures the mouse and also hears about moves far outside.
    let inside = contains(rect(0, 0, w, h), x, y);
    let pointer = (p.reflects && inside).then_some(x);
    let moved = match (p.pointer, pointer) {
        (Some(old), Some(new)) => old.abs_diff(new) >= 2,
        (old, new) => old != new,
    };
    if moved {
        p.pointer = pointer;
    }
    if moved || p.hover != hit {
        p.hover = hit;
        p.redraw();
    }
    if p.hover_mode && inside {
        p.entered = true;
        p.left_at = None;
    }
    if !p.tracking {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: p.hwnd,
            dwHoverTime: 0,
        };
        if unsafe { TrackMouseEvent(&mut tme).is_ok() } {
            p.tracking = true;
        }
    }
}

fn buttons_down() -> bool {
    unsafe { GetAsyncKeyState(1) < 0 || GetAsyncKeyState(2) < 0 || GetAsyncKeyState(4) < 0 }
}

fn on_timer(p: &mut Popup) {
    if unsafe { !IsWindow(Some(p.owner)).as_bool() } {
        p.finish(None);
        return;
    }
    let escape = unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0;
    if escape && !p.escape_down {
        p.finish(None);
        return;
    }
    p.escape_down = escape;

    let mut cursor = POINT::default();
    let _ = unsafe { GetCursorPos(&mut cursor) };
    let inside = contains(p.layout.bounds, cursor.x, cursor.y);
    if inside {
        p.entered = true;
        p.left_at = None;
    } else if p.hover_mode && p.entered && p.left_at.is_none() {
        p.left_at = Some(Instant::now());
    }
    if p.hover_mode
        && p.left_at
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(280))
    {
        p.finish(None);
        return;
    }
    let down = buttons_down();
    if p.hover_mode && down && !p.buttons_down && !inside {
        p.finish(None);
        return;
    }
    p.buttons_down = down;

    let mut dirty = false;
    for i in p.layout.page(p.selected, p.rows.len()) {
        let gone = !alive(&p.rows[i]);
        if gone != p.gone[i] {
            p.gone[i] = gone;
            dirty = true;
            if gone {
                p.thumbs[i] = None;
                p.icons[i] = None;
            }
        }
    }
    if dirty {
        p.redraw();
    }
}

fn ensure_class() -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::SeqCst) {
        return true;
    }
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return false;
        };
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            let err = windows::core::Error::from_thread();
            if err.code() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return false;
            }
        }
        DONE.store(true, Ordering::SeqCst);
        true
    }
}

fn work_area(cursor: POINT) -> Option<(RECT, u32)> {
    unsafe {
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let mut dx = 96u32;
        let mut dy = 96u32;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some((info.rcWork, dx.max(48)))
    }
}

impl Picker {
    fn hwnd(&self) -> HWND {
        self.popup.hwnd
    }

    fn contains_cursor(&self) -> bool {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        contains(self.popup.layout.bounds, cursor.x, cursor.y)
    }

    fn close(mut self) -> (Source, Option<Choice>, Vec<Window>) {
        self.popup.finish(self.popup.choice);
        let choice = self.popup.choice;
        let rows = std::mem::take(&mut self.popup.rows);
        self.release();
        (self.source, choice, rows)
    }

    fn release(&mut self) {
        STATE.with(|slot| *slot.borrow_mut() = None);
        OPEN.store(false, Ordering::SeqCst);
        self.popup.thumbs.clear();
        self.popup.icons.clear();
        unsafe {
            if IsWindow(Some(self.popup.hwnd)).as_bool() {
                let _ = DestroyWindow(self.popup.hwnd);
            }
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        if OPEN.load(Ordering::SeqCst) {
            self.release();
        }
    }
}

/// How the picker was asked for.
struct Request {
    source: Source,
    can_launch: bool,
    hover: bool,
}

/// Opens the picker. `None` means cancel, reentry, or a work area that cannot fit a row.
fn open(
    owner: HWND,
    rows: &[Window],
    cfg: &Config,
    dark: bool,
    request: Request,
    backdrop: Rc<RefCell<Backdrop>>,
) -> Option<Picker> {
    let Request {
        source,
        can_launch,
        hover,
    } = request;
    if OPEN.swap(true, Ordering::SeqCst) {
        return None;
    }
    if (rows.is_empty() && !can_launch) || unsafe { !IsWindow(Some(owner)).as_bool() } {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    }
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    }
    let Some((work, dpi)) = work_area(cursor) else {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    };
    let Some(layout) = Layout::new(cfg, rows.len(), can_launch, cursor, work, dpi) else {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    };
    if !ensure_class() {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    }
    let lightweight = cfg.effects.lightweight;
    let material = Material {
        dark,
        color: try_parse_color(&cfg.running.list_color),
        opacity: f32::from(cfg.running.list_opacity) / 100.0,
        lightweight,
    };
    let painter = match Painter::new(&layout, material) {
        Ok(painter) => painter,
        Err(e) => {
            crate::util::log(&format!("window list: {e}"));
            OPEN.store(false, Ordering::SeqCst);
            return None;
        }
    };

    let snapshot = rows.to_vec();
    let selected = snapshot
        .iter()
        .position(|w| w.active && !w.minimized)
        .unwrap_or(0)
        .min(snapshot.len().saturating_sub(1));
    let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    if hover {
        ex |= WS_EX_NOACTIVATE;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            CLASS,
            w!("GoliDeck"),
            WS_POPUP,
            layout.bounds.left,
            layout.bounds.top,
            layout.bounds.right - layout.bounds.left,
            layout.bounds.bottom - layout.bounds.top,
            Some(owner),
            None,
            None,
            None,
        )
    }
    .ok()
    .or_else(|| {
        OPEN.store(false, Ordering::SeqCst);
        None
    })?;

    let mut popup = Box::new(Popup {
        hwnd,
        owner,
        minimized: snapshot.iter().map(|w| w.minimized).collect(),
        gone: vec![false; snapshot.len()],
        icons: Vec::new(),
        thumbs: Vec::new(),
        rows: snapshot,
        layout,
        selected,
        hover: None,
        pointer: None,
        reflects: !lightweight,
        hover_mode: hover,
        entered: false,
        left_at: None,
        buttons_down: buttons_down(),
        escape_down: unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0,
        done: false,
        choice: None,
        painter,
        backdrop,
        tracking: false,
    });
    STATE.with(|slot| *slot.borrow_mut() = Some(popup.as_mut() as *mut Popup));
    popup.page_changed();
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER, 50, None);
        if hover {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = SetCapture(hwnd);
        }
    }
    if !lightweight {
        // After activation, so nothing can slip between the list and its blur.
        popup.blur(dark);
    }
    Some(Picker {
        hover,
        source,
        popup,
    })
}

impl Dock {
    pub(super) fn open_item_windows(&mut self, idx: usize, hover: bool) {
        self.open_windows(
            Source::Item {
                index: idx,
                child: None,
            },
            hover,
        );
    }

    pub(super) fn open_child_windows(&mut self, owner: usize, child: usize, hover: bool) {
        self.open_windows(
            Source::Item {
                index: owner,
                child: Some(child),
            },
            hover,
        );
    }

    pub(super) fn open_minimized_windows(&mut self, hover: bool) {
        self.open_windows(Source::Minimized, hover);
    }

    fn open_windows(&mut self, source: Source, hover: bool) {
        if !self.cfg.running.management || self.modal_open {
            return;
        }
        self.close_stack();
        self.close_window_list();
        let (rows, can_launch, shown) = match source {
            Source::Item { index, child } => {
                let rows = match child {
                    Some(child) => self.filtered_windows(self.running.child_windows(index, child)),
                    None => self.filtered_windows(self.running.item_windows(index)),
                };
                let can_launch = self.cfg.items.get(index).is_some_and(|item| match child {
                    Some(child) => item
                        .children
                        .get(child)
                        .is_some_and(super::running::can_launch_item),
                    None => super::running::can_launch_item(item),
                });
                (rows, can_launch, Some(index))
            }
            Source::Minimized => (
                self.filtered_windows(self.running.minimized_windows()),
                false,
                None,
            ),
        };
        if rows.is_empty() && !can_launch {
            return;
        }
        let Some(picker) = open(
            self.hwnd,
            &rows,
            &self.cfg,
            self.dark,
            Request {
                source,
                can_launch,
                hover,
            },
            self.windows_backdrop.clone(),
        ) else {
            return;
        };
        self.windows_hwnd = picker.hwnd();
        self.running.shown = shown;
        self.window_list = Some(picker);
    }

    pub(super) fn close_window_list(&mut self) {
        let Some(picker) = self.window_list.take() else {
            self.windows_hwnd = HWND::default();
            self.running.shown = None;
            return;
        };
        let (source, choice, rows) = picker.close();
        self.windows_hwnd = HWND::default();
        self.running.shown = None;
        let Some(choice) = choice else { return };
        match choice {
            Choice::Activate(i) | Choice::Minimize(i) | Choice::Close(i) => {
                let Some(row) = rows.get(i) else { return };
                let op = match choice {
                    Choice::Activate(_) => Operation::Activate,
                    Choice::Minimize(_) => Operation::Minimize,
                    Choice::Close(_) => Operation::Close,
                    Choice::Launch => return,
                };
                if !self.running.operate(row, op) {
                    self.open_windows(source, false);
                }
            }
            Choice::Launch => {
                if let Source::Item { index, child } = source {
                    let item = match child {
                        Some(child) => self
                            .cfg
                            .items
                            .get(index)
                            .and_then(|g| g.children.get(child))
                            .cloned(),
                        None => self.cfg.items.get(index).cloned(),
                    };
                    if let Some(item) = item
                        && super::running::can_launch_item(&item)
                    {
                        launch::launch(&item, Vec::new());
                    }
                }
            }
        }
    }

    pub(super) fn update_window_hover(&mut self) {
        let hover_ms = self.cfg.running.hover_ms;
        if !self.cfg.running.management || hover_ms == 0 || self.modal_open || self.drag.is_some() {
            if self.window_list.as_ref().is_some_and(|p| p.hover) {
                self.close_window_list();
            }
            self.running.hover = None;
            return;
        }
        if let Some(picker) = &self.window_list {
            if !picker.hover {
                return;
            }
            let item = self.item_at(self.mouse_along);
            if picker.contains_cursor() || (self.hovering && item == self.running.shown) {
                return;
            }
            self.close_window_list();
            self.running.hover = None;
            return;
        }
        if !self.hovering {
            self.running.hover = None;
            return;
        }
        let Some(item) = self.item_at(self.mouse_along) else {
            self.running.hover = None;
            return;
        };
        if self
            .cfg
            .items
            .get(item)
            .is_none_or(|i| i.kind.is_divider() || i.kind.is_container())
        {
            self.running.hover = None;
            return;
        }
        let now = Instant::now();
        match self.running.hover {
            Some((current, since)) if current == item => {
                if now.duration_since(since) < Duration::from_millis(hover_ms as u64) {
                    return;
                }
            }
            _ => {
                self.running.hover = Some((item, now));
                return;
            }
        }
        let windows = self.filtered_windows(self.running.item_windows(item));
        if windows.is_empty() || (self.cfg.running.hover_multiple && windows.len() < 2) {
            return;
        }
        self.open_item_windows(item, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_clipped_without_control_characters() {
        let title = format!("A\n{}\0tail", "あ".repeat(300));
        let clipped = clip_title(&title);
        assert!(!clipped.contains('\n') && !clipped.contains('\0'));
        assert!(clipped.chars().count() <= TITLE_MAX);
        assert_eq!(clip_title("   "), tr("(Untitled)", "（無題）"));
    }

    #[test]
    fn thumbnail_fit_stays_inside_the_preview() {
        let dest = rect(10, 20, 160, 90);
        let fitted = fit(dest, SIZE { cx: 1920, cy: 1080 });
        assert!(fitted.left >= dest.left && fitted.top >= dest.top);
        assert!(fitted.right <= dest.right && fitted.bottom <= dest.bottom);
        assert_eq!(fitted.right - fitted.left, 160);
    }

    #[test]
    fn nested_open_is_rejected_before_creating_a_window() {
        OPEN.store(true, Ordering::SeqCst);
        let cfg = Config::default();
        assert!(
            open(
                HWND::default(),
                &[],
                &cfg,
                true,
                Request {
                    source: Source::Minimized,
                    can_launch: true,
                    hover: false,
                },
                Rc::new(RefCell::new(Backdrop::new())),
            )
            .is_none()
        );
        OPEN.store(false, Ordering::SeqCst);
    }
}
