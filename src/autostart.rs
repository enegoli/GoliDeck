//! "Run at Windows startup" via HKCU\...\Run.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, w};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE: &str = "GoliDeck";

fn read(name: &str) -> Option<String> {
    crate::util::registry_string(HKEY_CURRENT_USER, RUN_KEY, name)
}

fn command() -> String {
    format!("\"{}\"", crate::paths::exe_path().display())
}

pub fn is_enabled() -> bool {
    read(VALUE).map(|v| v.eq_ignore_ascii_case(&command())).unwrap_or(false)
}

/// True if RocketDock is registered to start with Windows.
pub fn rocketdock_registered() -> bool {
    read("RocketDock").is_some()
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let r = RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), None, KEY_SET_VALUE, &mut key);
        if r.is_err() {
            return Err(format!(
                "{} ({})",
                crate::i18n::tr("Failed to open registry key", "レジストリを開けませんでした"),
                r.0
            ));
        }
        let res = if enabled {
            let data: Vec<u8> = crate::util::wide(&command()).iter().flat_map(|c| c.to_le_bytes()).collect();
            RegSetValueExW(key, w!("GoliDeck"), None, REG_SZ, Some(&data))
        } else {
            let r = RegDeleteValueW(key, w!("GoliDeck"));
            if r.0 == 2 { windows::Win32::Foundation::ERROR_SUCCESS } else { r }
        };
        let _ = RegCloseKey(key);
        if res.is_err() {
            Err(format!(
                "{} ({})",
                crate::i18n::tr("Failed to write to registry", "レジストリに書き込めませんでした"),
                res.0
            ))
        } else {
            Ok(())
        }
    }
}
