//! The search field of a folder stack: a real Windows edit control, so that every IME,
//! the clipboard and the usual editing keys work. It is a small window of its own in front
//! of the popup, because a layered window does not show child windows. It exists only
//! while searching.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLIP_DEFAULT_PRECIS, CreateFontW, DC_BRUSH, DEFAULT_CHARSET, DEFAULT_QUALITY, DeleteObject,
    GetStockObject, HDC, HFONT, OUT_DEFAULT_PRECIS, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SetFocus, VIRTUAL_KEY, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::keys::ImeGuard;

/// The edit control of the open search (0 = none).
static EDIT: AtomicIsize = AtomicIsize::new(0);
static TEXT_COLOR: AtomicU32 = AtomicU32::new(0);
static BACK_COLOR: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// Window procedure of Windows' edit control.
    static ORIGINAL: Cell<WNDPROC> = const { Cell::new(None) };
    static IME: RefCell<ImeGuard> = RefCell::default();
}

pub(super) fn hwnd() -> isize {
    EDIT.load(Ordering::SeqCst)
}

/// Answer to `WM_CTLCOLOREDIT`.
pub(super) fn colors(dc: WPARAM) -> LRESULT {
    let dc = HDC(dc.0 as *mut _);
    let back = COLORREF(BACK_COLOR.load(Ordering::Relaxed));
    unsafe {
        SetTextColor(dc, COLORREF(TEXT_COLOR.load(Ordering::Relaxed)));
        SetBkColor(dc, back);
        SetDCBrushColor(dc, back);
        LRESULT(GetStockObject(DC_BRUSH).0 as isize)
    }
}

pub(super) struct Look<'a> {
    pub family: &'a str,
    pub px: f32,
    pub text: [u8; 3],
    pub back: [u8; 3],
}

pub(crate) struct Field {
    hwnd: HWND,
    font: HFONT,
}

impl Field {
    /// Opens the field with the keyboard focus. `at` = screen position.
    pub(super) fn open(popup: HWND, at: RECT, look: &Look, text: &str) -> Option<Self> {
        let rgb = |c: [u8; 3]| u32::from_le_bytes([c[0], c[1], c[2], 0]);
        TEXT_COLOR.store(rgb(look.text), Ordering::Relaxed);
        BACK_COLOR.store(rgb(look.back), Ordering::Relaxed);
        IME.with(|ime| *ime.borrow_mut() = ImeGuard::default());
        unsafe {
            let mut class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                ..Default::default()
            };
            GetClassInfoExW(None, w!("EDIT"), &mut class).ok()?;
            ORIGINAL.set(class.lpfnWndProc);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("EDIT"),
                PCWSTR::null(),
                WS_POPUP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                Some(popup),
                None,
                None,
                None,
            )
            .inspect_err(|e| crate::util::log(&format!("search field: {e}")))
            .ok()?;
            let font = CreateFontW(
                -(look.px.round() as i32),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                DEFAULT_QUALITY,
                0,
                &HSTRING::from(look.family),
            );
            let field = Field { hwnd, font };
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            let _ = SetWindowTextW(hwnd, &HSTRING::from(text));
            let end = text.encode_utf16().count();
            SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, field_proc as *const () as isize);
            EDIT.store(hwnd.0 as isize, Ordering::SeqCst);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            Some(field)
        }
    }

    pub(super) fn place(&self, at: RECT) {
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.hwnd, None, at.left, at.top, w, h, flags);
        }
    }

    pub(super) fn focus(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub(super) fn text(&self) -> String {
        let mut text = [0u16; 512];
        unsafe { GetWindowTextW(self.hwnd, &mut text) };
        crate::util::from_wide(&text)
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        // First: losing the focus by being destroyed must not close the popup.
        EDIT.store(0, Ordering::SeqCst);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
        }
    }
}

fn held(key: VIRTUAL_KEY) -> bool {
    super::super::key_down(key.0 as i32) || unsafe { GetAsyncKeyState(key.0 as i32) } < 0
}

unsafe extern "system" fn field_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_IME_STARTCOMPOSITION => IME.with(|ime| ime.borrow_mut().started()),
        WM_IME_ENDCOMPOSITION => {
            let held = held(VK_RETURN) || held(VK_ESCAPE);
            IME.with(|ime| ime.borrow_mut().ended(held));
        }
        WM_KEYUP => IME.with(|ime| ime.borrow_mut().key_up()),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let taken = IME.with(|ime| ime.borrow().takes(wp.0 as u16));
            if !taken && super::on_key(wp, lp, true) {
                return LRESULT(0);
            }
        }
        // Enter, Esc, Tab, Ctrl+Enter and Ctrl+F are commands: as text they only beep.
        WM_CHAR if matches!(wp.0, 0x0D | 0x1B | 0x09 | 0x0A | 0x06) => return LRESULT(0),
        WM_MOUSEWHEEL => {
            super::on_wheel(wp);
            return LRESULT(0);
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && super::search::hwnd() != 0 => {
            super::focus_lost(lp.0);
        }
        WM_CLOSE => {
            super::request_close();
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { CallWindowProcW(ORIGINAL.get(), hwnd, msg, wp, lp) }
}
