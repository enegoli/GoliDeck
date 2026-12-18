//! Detection of fullscreen / borderless fullscreen windows on a monitor.
//!
//! Walks the top-level windows in z-order (top first) and looks at the first
//! "real" window that belongs to the monitor:
//! * topmost windows only count if they cover the whole monitor (so small
//!   always-on-top tools or overlays do not hide a fullscreen game below them)
//! * the first normal window decides: fullscreen if it covers the whole monitor
//!   and is not just a maximized captioned window.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub hwnd: isize,
    pub class: String,
    pub exe: String,
    pub rect: RECT,
    pub fullscreen: bool,
}

struct Ctx<'a> {
    monitor: HMONITOR,
    mon_rect: RECT,
    own_pid: u32,
    ignore: &'a [String],
    result: Option<Finding>,
    trace: Option<&'a mut Vec<String>>,
}

pub(super) const SHELL_CLASSES: [&str; 5] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "GoliDeck.Dock",
];

pub(super) fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Full path of the executable of a process ("" if unknown, e.g. for protected processes).
pub fn process_path(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if ok.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

/// True if an entry of the "never fullscreen" list matches an executable: a bare name
/// ("game.exe") matches that name in any folder, a path matches only that file.
pub fn ignore_matches(entry: &str, exe_path: &str) -> bool {
    let entry = entry.trim();
    if entry.is_empty() || exe_path.is_empty() {
        return false;
    }
    if entry.contains(['\\', '/']) {
        let e = crate::util::expand_env(entry).replace('/', "\\");
        e.eq_ignore_ascii_case(exe_path)
    } else {
        crate::util::file_name_lower(exe_path) == entry.to_lowercase()
    }
}

pub(super) fn is_cloaked(h: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok()
            && cloaked != 0
    }
}

fn covers(r: &RECT, m: &RECT) -> bool {
    r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}

unsafe extern "system" fn enum_proc(h: HWND, lp: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lp.0 as *mut Ctx) };
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TRANSPARENT.0 != 0 {
            return BOOL(1); // click-through overlays
        }
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return BOOL(1);
        }
        if ex & WS_EX_NOACTIVATE.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == ctx.own_pid {
            return BOOL(1);
        }
        if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != ctx.monitor {
            return BOOL(1);
        }
        let class = class_name(h);
        if SHELL_CLASSES.iter().any(|c| c.eq_ignore_ascii_case(&class)) {
            return BOOL(1);
        }
        if is_cloaked(h) {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || r.right - r.left < 2 || r.bottom - r.top < 2 {
            return BOOL(1);
        }
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        let captioned_max = IsZoomed(h).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0;
        let full = covers(&r, &ctx.mon_rect) && !captioned_max;
        let topmost = ex & WS_EX_TOPMOST.0 != 0;
        if let Some(t) = ctx.trace.as_deref_mut() {
            t.push(format!(
                "  hwnd={:#x} class={class} rect=({},{})-({},{}) topmost={topmost} covers={} captioned_max={captioned_max}",
                h.0 as isize, r.left, r.top, r.right, r.bottom, covers(&r, &ctx.mon_rect)
            ));
        }
        if topmost && !full {
            return BOOL(1); // small always-on-top window: look further down
        }
        let path = process_path(pid);
        let exe = crate::util::file_name_lower(&path);
        let ignored = ctx.ignore.iter().any(|i| ignore_matches(i, &path));
        if ignored {
            return BOOL(1);
        }
        ctx.result = Some(Finding {
            hwnd: h.0 as isize,
            class,
            exe,
            rect: r,
            fullscreen: full,
        });
        BOOL(0) // stop
    }
}

/// Returns the window that decides the state of the monitor (if any).
pub fn check(
    monitor: HMONITOR,
    mon_rect: RECT,
    ignore: &[String],
    trace: Option<&mut Vec<String>>,
) -> Option<Finding> {
    let mut ctx = Ctx {
        monitor,
        mon_rect,
        own_pid: std::process::id(),
        ignore,
        result: None,
        trace,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.result
}

/// True if a fullscreen window is shown on the monitor.
pub fn is_fullscreen(monitor: HMONITOR, mon_rect: RECT, ignore: &[String]) -> bool {
    check(monitor, mon_rect, ignore, None)
        .map(|f| f.fullscreen)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_rules() {
        let p = r"C:\Games\A\game.exe";
        assert!(ignore_matches("game.exe", p));
        assert!(ignore_matches("GAME.EXE", p));
        assert!(ignore_matches(r"c:\games\a\game.exe", p));
        assert!(!ignore_matches(r"C:\Games\B\game.exe", p));
        assert!(!ignore_matches("other.exe", p));
        assert!(!ignore_matches("", p));
    }
}
