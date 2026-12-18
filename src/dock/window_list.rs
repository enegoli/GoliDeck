//! Modeless window picker. Filtering, sorting, hover delay and the window operation
//! stay with the parent. This module shows one stable snapshot. Live DWM thumbnails
//! are never copied out or written to disk.

mod layout;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, DC_BRUSH, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FF_DONTCARE, FW_NORMAL, FillRect, GetMonitorInfoW, GetStockObject, HDC, HFONT, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    SRCCOPY, SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, TRANSPARENT,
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
    SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::fullscreen::is_cloaked;
use super::running::{Operation, Window};
use super::{Dock, WM_APP_WINDOWS_CLOSE, launch, with_dock};
use crate::config::{Config, WindowList};
use crate::i18n::tr;
use layout::{Hit, Layout, contains, rect};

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
    icons: Vec<Option<Icon>>,
    thumbs: Vec<Option<Thumb>>,
    layout: Layout,
    selected: usize,
    hover: Option<Hit>,
    dark: bool,
    hover_mode: bool,
    entered: bool,
    left_at: Option<Instant>,
    buttons_down: bool,
    escape_down: bool,
    done: bool,
    choice: Option<Choice>,
    font: HFONT,
    tracking: bool,
}

impl Popup {
    fn page_changed(&mut self) {
        self.icons.clear();
        self.thumbs.clear();
        self.icons.resize_with(self.rows.len(), || None);
        self.thumbs.resize_with(self.rows.len(), || None);
        for i in self.layout.page(self.selected, self.rows.len()) {
            self.gone[i] = !alive(&self.rows[i]);
            if !self.gone[i] {
                self.icons[i] = load_icon(&self.rows[i]);
                self.thumbs[i] = self.register(i);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn register(&self, i: usize) -> Option<Thumb> {
        let preview = self.layout.preview(self.layout.cell(i))?;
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
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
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
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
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

fn load_icon(row: &Window) -> Option<Icon> {
    let h = HWND(row.hwnd as _);
    for kind in [ICON_SMALL2, ICON_SMALL, ICON_BIG] {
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
    for class in [GCLP_HICONSM, GCLP_HICON] {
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
    file_icon(&row.path).or_else(|| unsafe {
        LoadIconW(None, IDI_APPLICATION).ok().map(|handle| Icon {
            handle,
            owned: false,
        })
    })
}

fn file_icon(path: &str) -> Option<Icon> {
    if path.is_empty() || path.starts_with("\\\\") || path.contains('\0') {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    let wide = HSTRING::from(path);
    let ok = unsafe {
        SHGetFileInfoW(
            &wide,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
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

fn point(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE if with_popup(|p| p.hover_mode).unwrap_or(false) => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_PAINT => {
            with_popup(paint);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            with_popup(|p| on_key(p, wp.0 as u16));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lp);
            with_popup(|p| on_move(p, x, y));
            return LRESULT(0);
        }
        WM_MOUSELEAVE_MSG => {
            with_popup(|p| {
                p.tracking = false;
                p.hover = None;
                if p.hover_mode && p.entered {
                    p.left_at = Some(Instant::now());
                }
                unsafe {
                    let _ = InvalidateRect(Some(p.hwnd), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = point(lp);
            with_popup(|p| {
                let w = p.layout.bounds.right - p.layout.bounds.left;
                let h = p.layout.bounds.bottom - p.layout.bounds.top;
                if x < 0 || y < 0 || x >= w || y >= h {
                    p.finish(None);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lp);
            with_popup(|p| {
                if let Some(hit) = p.layout.hit(&p.minimized, p.selected, (x, y)) {
                    p.apply(hit);
                }
            });
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            let (x, y) = point(lp);
            with_popup(|p| {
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
    if p.hover != hit {
        p.hover = hit;
        unsafe {
            let _ = InvalidateRect(Some(p.hwnd), None, false);
        }
    }
    if p.hover_mode {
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
        unsafe {
            let _ = InvalidateRect(Some(p.hwnd), None, false);
        }
    }
}

fn paint(p: &mut Popup) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(p.hwnd, &mut ps);
        let w = p.layout.bounds.right - p.layout.bounds.left;
        let h = p.layout.bounds.bottom - p.layout.bounds.top;
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
        let old_bmp = SelectObject(mem, bmp.into());
        let old_font = SelectObject(mem, p.font.into());
        draw(p, mem, w, h);
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old_font);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(p.hwnd, &ps);
    }
}

fn draw(p: &Popup, hdc: HDC, w: i32, h: i32) {
    let (bg, fg, muted, sel) = if p.dark {
        (
            [32, 34, 40],
            [236, 236, 236],
            [168, 172, 180],
            [58, 74, 104],
        )
    } else {
        (
            [246, 247, 249],
            [28, 30, 36],
            [90, 96, 108],
            [214, 226, 244],
        )
    };
    fill(hdc, rect(0, 0, w, h), bg);
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, rgb(fg));
    }
    let page = p.layout.page(p.selected, p.rows.len());
    for i in page.clone() {
        let cell = p.layout.cell(i);
        let hot = p.hover.is_some_and(|hit| {
            matches!(
                hit,
                Hit::Choose(Choice::Activate(j) | Choice::Minimize(j) | Choice::Close(j)) if j == i
            )
        });
        if i == p.selected || hot {
            fill(hdc, cell, sel);
        }
        draw_row(p, hdc, i, cell, fg, muted);
    }
    if let Some(r) = p.layout.launch {
        if p.hover == Some(Hit::Choose(Choice::Launch)) {
            fill(hdc, r, sel);
        }
        text(hdc, r, tr("Launch", "起動"), true);
    }
    let pages = p.rows.len().div_ceil(p.layout.capacity.max(1)).max(1);
    let current = p.selected / p.layout.capacity.max(1) + 1;
    let mid = rect(
        p.layout.prev.right,
        p.layout.prev.top,
        (p.layout.next.left - p.layout.prev.right).max(0),
        p.layout.line,
    );
    text(hdc, mid, &format!("{current} / {pages}"), true);
    if page.start > 0 {
        text(hdc, p.layout.prev, "<", true);
    }
    if page.end < p.rows.len() {
        text(hdc, p.layout.next, ">", true);
    }
}

fn draw_row(p: &Popup, hdc: HDC, i: usize, cell: RECT, fg: [u8; 3], muted: [u8; 3]) {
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
    unsafe {
        SetTextColor(hdc, rgb(if gone || row.minimized { muted } else { fg }));
    }
    let buttons = p.layout.line * (1 + i32::from(p.layout.close));
    match p.layout.kind {
        WindowList::Text | WindowList::Details => {
            let icon = p.layout.icon.min(cell.bottom - cell.top - 4).max(1);
            let ix = cell.left + 4;
            let iy = cell.top + (cell.bottom - cell.top - icon) / 2;
            draw_icon(p, hdc, i, ix, iy, icon);
            let left = ix + icon + 6;
            let right = cell.right - buttons - 4;
            if p.layout.kind == WindowList::Details {
                let mut title_rc = RECT {
                    left,
                    top: cell.top + 2,
                    right,
                    bottom: cell.top + p.layout.line,
                };
                text_in(hdc, &mut title_rc, &title, false);
                let detail = if mark.is_empty() {
                    short_path(&row.path)
                } else {
                    format!("{mark}  {}", short_path(&row.path))
                };
                let mut detail_rc = RECT {
                    left,
                    top: title_rc.bottom,
                    right,
                    bottom: cell.bottom - 2,
                };
                unsafe {
                    SetTextColor(hdc, rgb(muted));
                }
                text_in(hdc, &mut detail_rc, &detail, false);
            } else {
                let label = if mark.is_empty() {
                    title
                } else {
                    format!("{title}  ({mark})")
                };
                let mut rc = RECT {
                    left,
                    top: cell.top,
                    right,
                    bottom: cell.bottom,
                };
                text_in(hdc, &mut rc, &label, false);
            }
        }
        WindowList::Strip | WindowList::Grid | WindowList::Icons => {
            if let Some(preview) = p.layout.preview(cell) {
                let live = p.thumbs.get(i).and_then(|t| t.as_ref()).is_some();
                if !live {
                    fill(
                        hdc,
                        preview,
                        if p.dark {
                            [22, 24, 30]
                        } else {
                            [228, 230, 234]
                        },
                    );
                    let side = p
                        .layout
                        .icon
                        .min(preview.bottom - preview.top)
                        .min(preview.right - preview.left)
                        .max(1);
                    let x = preview.left + (preview.right - preview.left - side) / 2;
                    let y = preview.top + (preview.bottom - preview.top - side) / 2;
                    draw_icon(p, hdc, i, x, y, side);
                }
            } else {
                let side = p.layout.icon;
                let x = cell.left + (cell.right - cell.left - side) / 2;
                let y = cell.top + p.layout.line + 2;
                draw_icon(p, hdc, i, x, y, side);
            }
            if p.layout.titles || gone {
                let mut rc = RECT {
                    left: cell.left + 2,
                    top: cell.bottom - p.layout.line,
                    right: cell.right - 2,
                    bottom: cell.bottom,
                };
                text_in(hdc, &mut rc, &title, true);
            }
        }
    }
    if !gone && !row.minimized {
        text(hdc, p.layout.button(cell, false), "–", true);
    }
    if p.layout.close && !gone {
        text(hdc, p.layout.button(cell, true), "×", true);
    }
}

fn draw_icon(p: &Popup, hdc: HDC, i: usize, x: i32, y: i32, side: i32) {
    if let Some(icon) = p.icons.get(i).and_then(|v| v.as_ref()) {
        unsafe {
            let _ = DrawIconEx(hdc, x, y, icon.handle, side, side, 0, None, DI_NORMAL);
        }
    }
}

fn short_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn text(hdc: HDC, rc: RECT, s: &str, center: bool) {
    let mut rc = rc;
    text_in(hdc, &mut rc, s, center);
}

fn text_in(hdc: HDC, rc: &mut RECT, s: &str, center: bool) {
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    let mut flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
    if center {
        flags |= DT_CENTER;
    }
    unsafe {
        DrawTextW(hdc, &mut wide, rc, flags);
    }
}

fn fill(hdc: HDC, rc: RECT, color: [u8; 3]) {
    unsafe {
        SetDCBrushColor(hdc, rgb(color));
        let brush = windows::Win32::Graphics::Gdi::HBRUSH(GetStockObject(DC_BRUSH).0);
        let _ = FillRect(hdc, &rc, brush);
    }
}

fn rgb(c: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(c[0]) | (u32::from(c[1]) << 8) | (u32::from(c[2]) << 16))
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
            if !self.popup.font.is_invalid() {
                let _ = DeleteObject(self.popup.font.into());
                self.popup.font = HFONT::default();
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

/// Opens the picker. `None` means cancel, reentry, or a work area that cannot fit a row.
fn open(
    owner: HWND,
    rows: &[Window],
    cfg: &Config,
    dark: bool,
    can_launch: bool,
    hover: bool,
    source: Source,
) -> Option<Picker> {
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
    let Some(layout) = Layout::new(cfg, rows.len().max(1), can_launch, cursor, work, dpi) else {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    };
    if !ensure_class() {
        OPEN.store(false, Ordering::SeqCst);
        return None;
    }

    let snapshot = rows.to_vec();
    let selected = snapshot
        .iter()
        .position(|w| w.active && !w.minimized)
        .unwrap_or(0)
        .min(snapshot.len().saturating_sub(1));
    let font = unsafe {
        CreateFontW(
            -((12 * dpi as i32 + 48) / 96),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            u32::from(FF_DONTCARE.0),
            &HSTRING::from("Yu Gothic UI"),
        )
    };
    let ex = if hover {
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE
    } else {
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST
    };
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
        if !font.is_invalid() {
            unsafe {
                let _ = DeleteObject(font.into());
            }
        }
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
        dark,
        hover_mode: hover,
        entered: false,
        left_at: None,
        buttons_down: buttons_down(),
        escape_down: unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0,
        done: false,
        choice: None,
        font,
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
            self.hwnd, &rows, &self.cfg, self.dark, can_launch, hover, source,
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
                true,
                false,
                Source::Minimized
            )
            .is_none()
        );
        OPEN.store(false, Ordering::SeqCst);
    }
}
