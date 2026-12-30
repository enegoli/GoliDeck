//! Communication between the dock process and the settings window.

use std::cell::RefCell;
use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowW, GetClassNameW, GetWindowThreadProcessId,
    HWND_MESSAGE, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_COPYDATA, WNDCLASSEXW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::i18n::{Lang, current};

pub const DOCK_CLASS: PCWSTR = w!("GoliDeck.Dock");
/// The title of the settings window. The dock and the installer find the window by it, so
/// the installer has the same titles. Not in the catalogs, which the dock would have to
/// read for the languages that it does not show.
const fn title_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "GoliDeck Settings",
        Lang::Ja => "GoliDeck 設定",
        Lang::ZhCn => "GoliDeck 设置",
        Lang::Ko => "GoliDeck 설정",
        Lang::Tr => "GoliDeck Ayarları",
    }
}

pub fn settings_title() -> &'static str {
    title_in(current())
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

/// Registered message: show the deck whose id has the hash in `WPARAM`.
pub fn deck_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("GoliDeck.ShowDeck")) }
}

/// A number for a deck id that fits into a message (FNV-1a). An unknown one does nothing.
pub fn deck_hash(id: &str) -> usize {
    let hash = |h: u64, b: u8| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    id.bytes().fold(0xcbf2_9ce4_8422_2325, hash) as usize
}

/// Registered message: whether the hotkey with the id in `WPARAM` works.
pub fn hotkey_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("GoliDeck.HotkeyState")) }
}

pub const HOTKEY_WORKS: isize = 1;
pub const HOTKEY_REFUSED: isize = 2;

/// Whether Windows gave the running dock a hotkey. None if nobody can tell.
pub fn hotkey_works(id: i32) -> Option<bool> {
    let mut result = 0usize;
    let answered = unsafe {
        let dock = FindWindowW(DOCK_CLASS, PCWSTR::null()).ok()?;
        let wait = SMTO_ABORTIFHUNG;
        SendMessageTimeoutW(dock, hotkey_message(), WPARAM(id as usize), LPARAM(0), wait, 100, Some(&mut result))
    };
    match result as isize {
        HOTKEY_WORKS if answered.0 != 0 => Some(true),
        HOTKEY_REFUSED if answered.0 != 0 => Some(false),
        _ => None,
    }
}

/// Asks a running dock to show a deck.
pub fn show_deck(id: &str) -> bool {
    post_to_dock(deck_message(), deck_hash(id))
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

/// The settings window, in whatever language it is shown.
pub fn settings_window() -> Option<HWND> {
    Lang::ALL.into_iter().find_map(|lang| {
        let window = unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(title_in(lang))) };
        window.ok().filter(|h| !h.is_invalid())
    })
}

pub fn settings_window_open() -> bool {
    settings_window().is_some()
}

/// `COPYDATASTRUCT::dwData` of a live preview (UTF-8 TOML of the whole config).
pub const PREVIEW_MAGIC: usize = 0x474F_4C44; // "GOLD"
const CONFIRM_MAGIC: usize = 0x474F_4C43;
const CONFIRM_CLASS: PCWSTR = w!("GoliDeck.Preview");
pub const MAX_PREVIEW_BYTES: usize = 4 << 20;

thread_local! {
    static CONFIRM_WINDOW: Option<HWND> = create_confirm_window();
    static PENDING: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn is_peer(hwnd: HWND, class: PCWSTR) -> bool {
    let mut pid = 0;
    let mut name = [0u16; 64];
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let len = GetClassNameW(hwnd, &mut name);
        if pid == 0 || pid == std::process::id() || len <= 0
            || &name[..len as usize] != class.as_wide()
        {
            return false;
        }
    }
    let peer = crate::dock::fullscreen::process_path(pid);
    let Ok(peer) = Path::new(&peer).canonicalize() else { return false };
    let Ok(own) = crate::paths::exe_path().canonicalize() else { return false };
    peer.as_os_str().eq_ignore_ascii_case(own.as_os_str())
}

fn create_confirm_window() -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance.into(),
            lpszClassName: CONFIRM_CLASS,
            lpfnWndProc: Some(confirm_proc),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return None;
        }
        CreateWindowExW(
            Default::default(), CONFIRM_CLASS, PCWSTR::null(), Default::default(),
            0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None,
        ).ok()
    }
}

unsafe extern "system" fn confirm_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_COPYDATA || lp.0 == 0 {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
    if cds.dwData != CONFIRM_MAGIC || cds.lpData.is_null() || cds.cbData as usize > MAX_PREVIEW_BYTES {
        return LRESULT(0);
    }
    let bytes = unsafe { std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize) };
    let matches = PENDING.with_borrow(|pending| pending.as_deref().map(str::as_bytes) == Some(bytes));
    LRESULT(matches as isize)
}

fn send_data(hwnd: HWND, sender: HWND, magic: usize, bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > MAX_PREVIEW_BYTES {
        return false;
    }
    unsafe {
        let cds = COPYDATASTRUCT {
            dwData: magic,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr() as *mut _,
        };
        let mut result = 0usize;
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(sender.0 as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut result),
        );
        sent.0 != 0 && result == 1
    }
}

/// WPARAM is only a claimed sender. Round-trip the exact bytes to the settings
/// thread, which handles synchronous messages while waiting for the dock's reply.
pub fn confirm_preview(sender: HWND, dock: HWND, bytes: &[u8]) -> bool {
    is_peer(sender, CONFIRM_CLASS) && send_data(sender, dock, CONFIRM_MAGIC, bytes)
}

pub fn send_preview(cfg: &crate::config::Config) -> bool {
    let Ok(dock) = (unsafe { FindWindowW(DOCK_CLASS, PCWSTR::null()) }) else { return false };
    if !is_peer(dock, DOCK_CLASS) {
        return false;
    }
    let Some(sender) = CONFIRM_WINDOW.with(|window| *window) else { return false };
    let Ok(text) = toml::to_string(cfg) else { return false };
    with_pending_preview(text, |bytes| send_data(dock, sender, PREVIEW_MAGIC, bytes))
}

fn with_pending_preview(text: String, send: impl FnOnce(&[u8]) -> bool) -> bool {
    if text.is_empty() || text.len() > MAX_PREVIEW_BYTES {
        return false;
    }
    // A synchronous send can dispatch nested messages. Keep its bytes local and
    // restore any outer preview without borrowing PENDING across the callback.
    let previous = PENDING.replace(Some(text.clone()));
    let sent = send(text.as_bytes());
    PENDING.set(previous);
    sent
}

pub fn dock_running() -> bool {
    unsafe { FindWindowW(DOCK_CLASS, PCWSTR::null()).map(|h| !h.is_invalid()).unwrap_or(false) }
}

/// Starts this program again as a separate process.
fn start_self(what: &str, args: &[&str]) {
    if let Err(e) = std::process::Command::new(crate::paths::exe_path()).args(args).spawn() {
        crate::util::log(&format!("failed to start {what}: {e}"));
    }
}

/// Opens the settings window, at an item and with the items of a deck if given.
pub fn open_settings(item: Option<usize>, deck: Option<&str>) {
    let item = item.map(|i| i.to_string());
    let mut args = vec!["--settings"];
    if let Some(item) = &item {
        args.extend(["--item", item]);
    }
    if let Some(deck) = deck {
        args.extend(["--deck", deck]);
    }
    start_self("settings", &args);
}

pub fn open_settings_page(page: &str, deck: &str) {
    start_self("settings", &["--settings", "--page", page, "--deck", deck]);
}

/// Starts the settings window with a new item of the given kind (put at place `pos` of the
/// deck when saved).
pub fn open_settings_new(kind: crate::config::ItemKind, pos: usize, deck: &str) {
    let name = match kind {
        crate::config::ItemKind::Web => "web",
        crate::config::ItemKind::Command => "command",
        crate::config::ItemKind::Keys => "keys",
        crate::config::ItemKind::Group => "group",
        crate::config::ItemKind::Widget => "widget",
        _ => "shortcut",
    };
    let args = ["--settings", "--new", name, "--at", &pos.to_string(), "--deck", deck];
    start_self("settings", &args);
}

/// Starts the dock as a separate process.
pub fn start_dock() {
    start_self("dock", &[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_knows_every_language_and_its_window() {
        let script = include_str!("../installer/golideck.iss");
        let count = format!("SettingsTitles = {};", Lang::ALL.len());
        assert!(script.contains(&count), "{count}");
        let texts = |lang: &str| script.lines().filter(|line| line.starts_with(&format!("{lang}."))).count();
        for lang in Lang::ALL {
            let title = title_in(lang);
            assert!(script.contains(&format!("'{title}';")), "{title}");
            let name = &lang.code()[..2];
            assert!(script.contains(&format!("\nName: \"{name}\"; MessagesFile: ")), "{name}");
            assert_eq!(texts(name), texts("en"), "{name}");
        }
    }

    #[test]
    fn nested_preview_restores_the_outer_confirmation() {
        let pending = || PENDING.with_borrow(Clone::clone);
        assert!(with_pending_preview("outer".into(), |outer| {
            assert_eq!(pending().as_deref(), Some("outer"));
            assert!(!with_pending_preview("inner".into(), |inner| {
                assert_eq!(pending().as_deref(), Some("inner"));
                assert_eq!(inner, b"inner");
                false
            }));
            assert_eq!(outer, b"outer");
            assert_eq!(pending().as_deref(), Some("outer"));
            true
        }));
        assert_eq!(pending(), None);
    }

    #[cfg(feature = "live-os-tests")]
    #[test]
    #[ignore = "uses a message-only window; does not contact a running dock"]
    fn preview_requires_the_pending_bytes_and_another_process() {
        let window = CONFIRM_WINDOW.with(|window| window.unwrap());
        let check = |bytes: &[u8]| send_data(window, window, CONFIRM_MAGIC, bytes);
        assert!(!check(b"test"));
        PENDING.set(Some("test".into()));
        assert!(check(b"test"));
        assert!(!check(b"other"));
        assert!(!confirm_preview(window, window, b"test"));
        PENDING.set(None);
        assert!(!check(b"test"));
    }
}
