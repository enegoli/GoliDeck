//! Display monitor enumeration.

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::BOOL;

#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: HMONITOR,
    /// Device name, e.g. `\\.\DISPLAY1`.
    pub name: String,
    pub bounds: RECT,
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    pub fn describe(&self, index: usize) -> String {
        let w = self.bounds.right - self.bounds.left;
        let h = self.bounds.bottom - self.bounds.top;
        format!(
            "{}: {} ({}x{}{})",
            index + 1,
            self.name.trim_start_matches("\\\\.\\"),
            w,
            h,
            if self.primary {
                crate::i18n::tr(", Primary", ", メイン")
            } else {
                ""
            }
        )
    }
}

unsafe extern "system" fn enum_proc(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(h, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        let mut dx = 96;
        let mut dy = 96;
        let _ = unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        list.push(Monitor {
            handle: h,
            name: crate::util::from_wide(&info.szDevice),
            bounds: info.monitorInfo.rcMonitor,
            work: info.monitorInfo.rcWork,
            dpi: dx.max(48),
            primary: info.monitorInfo.dwFlags & 1 != 0,
        });
    }
    BOOL(1)
}

pub fn enumerate() -> Vec<Monitor> {
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_proc), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// Picks the monitor named in the config, falling back to the index, then the primary monitor.
pub fn pick(list: &[Monitor], name: &str, index: usize) -> Option<Monitor> {
    if list.is_empty() {
        return None;
    }
    if !name.is_empty()
        && let Some(m) = list.iter().find(|m| m.name.eq_ignore_ascii_case(name)) {
            return Some(m.clone());
        }
    if name.is_empty()
        && let Some(m) = list.get(index) {
            return Some(m.clone());
        }
    list.iter().find(|m| m.primary).or(list.first()).cloned()
}

pub fn index_of(list: &[Monitor], name: &str) -> Option<usize> {
    list.iter().position(|m| m.name.eq_ignore_ascii_case(name))
}

pub fn from_point(x: i32, y: i32) -> HMONITOR {
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }
}
