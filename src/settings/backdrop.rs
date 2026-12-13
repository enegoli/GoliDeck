//! The window's own material: on Windows 11 (22H2 and later) the desktop shows blurred
//! through the settings window via the documented DWM system acrylic backdrop, and the
//! title bar follows the light / dark theme. When Windows "Transparency effects" are off,
//! the window falls back cleanly to standard opaque theme painting.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::BOOL;

pub use crate::dock::glass::transparency_enabled;

/// Whether the system backdrop can be used at all (Windows 11 22H2 = build 22621).
pub fn supported() -> bool {
    crate::util::windows_build() >= 22621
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
