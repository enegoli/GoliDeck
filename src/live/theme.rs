//! The light and the dark mode of Windows.

use std::sync::Mutex;

use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegSetValueExW, KEY_SET_VALUE, HKEY};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::w;

use crate::dock::glass::read_personalize_dword;
use crate::i18n::tr;
use crate::widget_os::Outcome;

/// Whether apps are dark, and whether the taskbar and the start menu are.
type Modes = (bool, bool);

/// What the last click here changed: from, to.
static LAST: Mutex<Option<(Modes, Modes)>> = Mutex::new(None);

fn next(now: Modes, last: Option<(Modes, Modes)>) -> Modes {
    match last {
        // Light apps with a dark taskbar are a choice, too: the second click brings it back.
        Some((from, to)) if to == now && from.0 != now.0 => from,
        _ => (!now.0, !now.0),
    }
}

/// Changes the switches of the personalization settings and tells all windows. The user
/// asked for it with a click; it can be undone with another one. Worker threads only.
pub fn flip() -> Outcome {
    let dark = |name| read_personalize_dword(name) == Some(0);
    let now = (dark(w!("AppsUseLightTheme")), dark(w!("SystemUsesLightTheme")));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let to = next(now, *last);
    set(to)?;
    *last = Some((now, to));
    Ok(None)
}

fn set((apps, system): Modes) -> Result<(), String> {
    let failed = |e: String| {
        crate::util::log(&format!("dark mode: {e}"));
        String::from(tr("The mode could not be changed.", "モードを切り替えられませんでした。"))
    };
    unsafe {
        let mut key = HKEY::default();
        let path = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let opened = RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_SET_VALUE, &mut key);
        if opened != ERROR_SUCCESS {
            return Err(failed(format!("{opened:?}")));
        }
        let written = [(w!("AppsUseLightTheme"), apps), (w!("SystemUsesLightTheme"), system)]
            .map(|(name, dark)| RegSetValueExW(key, name, None, REG_DWORD, Some(&u32::from(!dark).to_le_bytes())));
        let _ = RegCloseKey(key);
        if let Some(e) = written.into_iter().find(|e| *e != ERROR_SUCCESS) {
            return Err(failed(format!("{e:?}")));
        }
        let area = w!("ImmersiveColorSet");
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            500,
            None,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_click_brings_back_what_was_there() {
        for from in [(false, false), (false, true), (true, false), (true, true)] {
            let to = next(from, None);
            assert_eq!(to, (!from.0, !from.0));
            let back = next(to, Some((from, to)));
            assert_eq!(back, from);
            assert_eq!(next(back, Some((to, back))), to, "and so on");
        }
        // Changed in the settings of Windows since then: that counts.
        assert_eq!(next((false, false), Some(((false, true), (true, true)))), (true, true));
    }
}
