//! "Show desktop" (Win+D or the end of the taskbar) for a dock at the bottom of the
//! window order.
//!
//! Explorer shows the desktop by raising the desktop window above all normal windows, so
//! it also covers the dock. The foreground window does not tell: a click on the wallpaper
//! activates the desktop too, but leaves it at the bottom. Therefore a hidden marker
//! window rests at the bottom, right above the usual place of the desktop. The desktop is
//! shown while it is above that marker.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, GW_CHILD, GW_HWNDNEXT, GetWindow, HWND_BOTTOM,
    IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, w};

use super::fullscreen::class_name;
use super::state::Dock;
use crate::config::Layering;

pub(super) struct Marker(HWND);

impl Marker {
    fn new() -> Option<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("Static"),
                w!("GoliDeck desktop marker"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        };
        match hwnd {
            Ok(hwnd) => {
                let marker = Self(hwnd);
                marker.sink();
                Some(marker)
            }
            Err(e) => {
                crate::util::log(&format!("desktop marker: {e}"));
                None
            }
        }
    }

    /// Back to the bottom, e.g. after Explorer restarted with a new desktop window.
    pub(super) fn sink(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.0,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn below_desktop(&self) -> bool {
        let mut search = Search {
            marker: self.0,
            desktop_first: false,
        };
        unsafe {
            let _ = EnumWindows(
                Some(find_first),
                LPARAM(&mut search as *mut Search as isize),
            );
        }
        search.desktop_first
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Search {
    marker: HWND,
    desktop_first: bool,
}

/// Goes through the windows from the top and stops at the marker or the desktop.
unsafe extern "system" fn find_first(h: HWND, lp: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lp.0 as *mut Search) };
    if h == search.marker {
        return BOOL(0);
    }
    if is_desktop(h) {
        search.desktop_first = true;
        return BOOL(0);
    }
    BOOL(1)
}

/// The top-level window that holds the desktop icons: `Progman`, or a `WorkerW` on
/// systems where Explorer moved them there.
fn is_desktop(h: HWND) -> bool {
    if !matches!(class_name(h).as_str(), "Progman" | "WorkerW")
        || !unsafe { IsWindowVisible(h) }.as_bool()
    {
        return false;
    }
    let mut child = unsafe { GetWindow(h, GW_CHILD) };
    while let Ok(c) = child {
        if class_name(c) == "SHELLDLL_DefView" {
            return true;
        }
        child = unsafe { GetWindow(c, GW_HWNDNEXT) };
    }
    false
}

impl Dock {
    pub(super) fn watches_desktop(&self) -> bool {
        self.cfg.position.layering == Layering::Bottom && self.cfg.behavior.visible_on_show_desktop
    }

    /// True if the dock belongs below all windows right now.
    pub(super) fn rests_at_bottom(&self) -> bool {
        self.cfg.position.layering == Layering::Bottom && !self.settings_open && !self.desktop_shown
    }

    /// Brings the dock to the front while the desktop is shown and back down afterwards.
    pub(super) fn check_desktop(&mut self) {
        if !self.watches_desktop() || self.offscreen {
            self.desktop_marker = None;
        } else if self.desktop_marker.is_none() {
            self.desktop_marker = Marker::new();
        }
        let shown = self
            .desktop_marker
            .as_ref()
            .is_some_and(Marker::below_desktop);
        if shown != self.desktop_shown {
            self.desktop_shown = shown;
            self.apply_layering();
        }
    }
}
