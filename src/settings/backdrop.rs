//! The window's own material: on Windows 11 (22H2 and later) the desktop shows blurred
//! through the settings window via the documented DWM system acrylic backdrop, and the
//! title bar follows the light / dark theme. When Windows "Transparency effects" are off,
//! the window falls back cleanly to standard opaque theme painting.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::{BOOL, w};

pub use crate::dock::glass::transparency_enabled;

/// Windows build number (0 if unknown).
fn build() -> u32 {
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .is_ok()
    };
    if !ok {
        return 0;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n]).trim().parse().unwrap_or(0)
}

/// Whether the system backdrop can be used at all (Windows 11 22H2 = build 22621).
pub fn supported() -> bool {
    build() >= 22621
}

/// Sets the title bar theme and the documented DWM system backdrop. Returns true if
/// the blurred backdrop is active (the window may then be painted translucent).
pub fn apply(hwnd: isize, glass: bool, dark: bool) -> bool {
    if hwnd == 0 {
        return false;
    }
    let h = HWND(hwnd as *mut _);
    let system = glass && transparency_enabled();
    unsafe {
        let dark = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const BOOL as *const _,
            4,
        );
        // The system backdrop is drawn only under the window frame: with the frame spread
        // over the whole window it shows wherever the window paints transparent pixels.
        let m = if system { -1 } else { 0 };
        let margins = MARGINS {
            cxLeftWidth: m,
            cxRightWidth: m,
            cyTopHeight: m,
            cyBottomHeight: m,
        };
        let extended = DwmExtendFrameIntoClientArea(h, &margins).is_ok();
        let kind = if system {
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        let backdrop = DwmSetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const _ as *const _,
            4,
        )
        .is_ok();
        system && backdrop && extended
    }
}
