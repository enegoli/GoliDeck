//! Communication between the dock process and the settings window.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};
use windows::core::{PCWSTR, w};

pub const DOCK_CLASS: PCWSTR = w!("GoliDeck.Dock");
pub const SETTINGS_TITLE_EN: &str = "GoliDeck Settings";
pub const SETTINGS_TITLE_JA: &str = "GoliDeck 設定";

pub fn settings_title() -> &'static str {
    crate::i18n::tr(SETTINGS_TITLE_EN, SETTINGS_TITLE_JA)
}

/// Registered message: "config.toml changed, please reload".
pub fn reload_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("GoliDeck.ReloadConfig")) }
}

/// `WPARAM` of the reload message: also read the skin files again (they were edited).
pub const RELOAD_SKIN: usize = 1;

/// Registered message: the settings window opened (`WPARAM` 1) or closed (0).
pub fn settings_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("GoliDeck.SettingsWindow")) }
}

fn post_to_dock(msg: u32, wp: usize) -> bool {
    unsafe {
        match FindWindowW(DOCK_CLASS, PCWSTR::null()) {
            Ok(hwnd) if !hwnd.is_invalid() => PostMessageW(Some(hwnd), msg, WPARAM(wp), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}

/// Asks a running dock to reload its configuration. Returns false if no dock is running.
pub fn notify_dock_reload() -> bool {
    post_to_dock(reload_message(), 0)
}

/// Asks a running dock to reload its configuration and its skin files.
pub fn notify_dock_reload_skin() -> bool {
    post_to_dock(reload_message(), RELOAD_SKIN)
}

/// Tells the dock that the settings window is open, so it stays shown while it is edited.
pub fn notify_settings_open(open: bool) -> bool {
    post_to_dock(settings_message(), open as usize)
}

/// True if the settings window exists.
pub fn settings_window_open() -> bool {
    unsafe {
        for name in [SETTINGS_TITLE_EN, SETTINGS_TITLE_JA] {
            let title = windows::core::HSTRING::from(name);
            if FindWindowW(PCWSTR::null(), &title)
                .map(|h| !h.is_invalid())
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }
}

/// `COPYDATASTRUCT::dwData` of a live preview (UTF-8 TOML of the whole config).
pub const PREVIEW_MAGIC: usize = 0x474F_4C44; // "GOLD"

/// Sends a configuration to the running dock so it is shown at once, before it is saved.
/// `sender_hwnd` must be the settings window's native HWND so the dock can verify the
/// sender belongs to the same GoliDeck executable.
/// Returns false if there is no dock or it did not respond.
pub fn send_preview(cfg: &crate::config::Config, sender_hwnd: isize) -> bool {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA};
    if sender_hwnd == 0 {
        return false;
    }
    let Ok(text) = toml::to_string(cfg) else { return false };
    unsafe {
        let Ok(hwnd) = FindWindowW(DOCK_CLASS, PCWSTR::null()) else { return false };
        if hwnd.is_invalid() {
            return false;
        }
        let cds = COPYDATASTRUCT {
            dwData: PREVIEW_MAGIC,
            cbData: text.len() as u32,
            lpData: text.as_ptr() as *mut _,
        };
        let mut result = 0usize;
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(sender_hwnd as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut result),
        );
        sent.0 != 0 && result == 1
    }
}

pub fn dock_running() -> bool {
    unsafe { FindWindowW(DOCK_CLASS, PCWSTR::null()).map(|h| !h.is_invalid()).unwrap_or(false) }
}

/// Starts the settings window as a separate process.
pub fn open_settings(item: Option<usize>) {
    let mut cmd = std::process::Command::new(crate::paths::exe_path());
    cmd.arg("--settings");
    if let Some(i) = item {
        cmd.arg("--item").arg(i.to_string());
    }
    if let Err(e) = cmd.spawn() {
        crate::util::log(&format!("failed to start settings: {e}"));
    }
}

/// Starts the settings window with a new item of the given kind (inserted at `pos` when saved).
pub fn open_settings_new(kind: crate::config::ItemKind, pos: usize) {
    let name = match kind {
        crate::config::ItemKind::Web => "web",
        crate::config::ItemKind::Command => "command",
        crate::config::ItemKind::Group => "group",
        _ => "shortcut",
    };
    let mut cmd = std::process::Command::new(crate::paths::exe_path());
    cmd.args(["--settings", "--new", name, "--at", &pos.to_string()]);
    if let Err(e) = cmd.spawn() {
        crate::util::log(&format!("failed to start settings: {e}"));
    }
}

/// Starts the dock as a separate process.
pub fn start_dock() {
    if let Err(e) = std::process::Command::new(crate::paths::exe_path()).spawn() {
        crate::util::log(&format!("failed to start dock: {e}"));
    }
}
