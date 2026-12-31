//! Typing on a panel: a real Windows edit control, so that every IME and the clipboard
//! work. It is a small window in front of the panel, as in the search of a folder stack.

use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLIP_DEFAULT_PRECIS, CreateFontW, DC_BRUSH, DEFAULT_CHARSET, DEFAULT_QUALITY, DeleteObject,
    GetStockObject, HDC, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::scene::Rgb;

/// The edit control of the open panel (0 = none).
static EDIT: AtomicIsize = AtomicIsize::new(0);
static TEXT_COLOR: AtomicU32 = AtomicU32::new(0);
static BACK_COLOR: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static ORIGINAL: Cell<WNDPROC> = const { Cell::new(None) };
    /// The IME is converting text, or the key that ended it is still down.
    static COMPOSING: Cell<bool> = const { Cell::new(false) };
    static LINES: Cell<bool> = const { Cell::new(false) };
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

pub(super) struct Field {
    hwnd: HWND,
    font: HFONT,
    pub(super) lines: bool,
    at: RECT,
}

impl Field {
    /// `at` = screen position. The field gets the keyboard.
    pub(super) fn open(panel: HWND, at: RECT, px: f32, lines: bool, limit: usize, text: &str) -> Option<Field> {
        COMPOSING.set(false);
        LINES.set(lines);
        unsafe {
            let mut class = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, ..Default::default() };
            GetClassInfoExW(None, w!("EDIT"), &mut class).ok()?;
            ORIGINAL.set(class.lpfnWndProc);
            let style = if lines { ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN } else { ES_AUTOHSCROLL };
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("EDIT"),
                PCWSTR::null(),
                WS_POPUP | WINDOW_STYLE(style as u32),
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                Some(panel),
                None,
                None,
                None,
            )
            .inspect_err(|e| crate::util::log(&format!("panel field: {e}")))
            .ok()?;
            let font = CreateFontW(
                -(px.round() as i32),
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
                &HSTRING::from(crate::i18n::current().text_font()),
            );
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            SendMessageW(hwnd, EM_SETLIMITTEXT, Some(WPARAM(limit)), None);
            let field = Field { hwnd, font, lines, at };
            field.set_text(text);
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, field_proc as *const () as isize);
            // From here on changes are reported.
            EDIT.store(hwnd.0 as isize, Ordering::SeqCst);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            field.focus();
            Some(field)
        }
    }

    pub(super) fn set_colors(text: Rgb, back: Rgb) {
        let rgb = |c: Rgb| u32::from_le_bytes([c[0], c[1], c[2], 0]);
        let old = (TEXT_COLOR.swap(rgb(text), Ordering::Relaxed), BACK_COLOR.swap(rgb(back), Ordering::Relaxed));
        let edit = hwnd();
        if edit != 0 && old != (rgb(text), rgb(back)) {
            unsafe {
                let _ = InvalidateRect(Some(HWND(edit as *mut _)), None, true);
            }
        }
    }

    pub(super) fn place(&mut self, at: RECT) {
        if self.at == at {
            return;
        }
        self.at = at;
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, at.left, at.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    pub(super) fn focus(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub(super) fn text(&self) -> String {
        let len = unsafe { GetWindowTextLengthW(self.hwnd) }.max(0) as usize;
        let mut text = vec![0u16; len + 1];
        unsafe { GetWindowTextW(self.hwnd, &mut text) };
        crate::util::from_wide(&text).replace("\r\n", "\n")
    }

    pub(super) fn set_text(&self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let end = text.encode_utf16().count();
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(text));
            SendMessageW(self.hwnd, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
        }
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        // First: losing the focus by being destroyed must not close the panel again.
        EDIT.store(0, Ordering::SeqCst);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
        }
    }
}

unsafe extern "system" fn field_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let key = wp.0 as u16;
    match msg {
        WM_IME_STARTCOMPOSITION => COMPOSING.set(true),
        // The Enter that accepts a word can arrive after the end of the conversion.
        WM_KEYUP => COMPOSING.set(false),
        WM_KEYDOWN if !COMPOSING.get() && key == VK_ESCAPE.0 => {
            super::request_close();
            return LRESULT(0);
        }
        WM_KEYDOWN if !COMPOSING.get() && key == VK_RETURN.0 && !LINES.get() => {
            // Held down it would add the same line again and again.
            if lp.0 & (1 << 30) == 0 {
                super::enter_pressed();
            }
            return LRESULT(0);
        }
        // As text they only beep.
        WM_CHAR if matches!(wp.0, 0x1B | 0x09) || (matches!(wp.0, 0x0D | 0x0A) && !LINES.get()) => return LRESULT(0),
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && self::hwnd() != 0 => super::focus_lost(lp.0),
        WM_CLOSE => {
            super::request_close();
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { CallWindowProcW(ORIGINAL.get(), hwnd, msg, wp, lp) }
}
