//! Items that press a key combination, as if it was typed on the keyboard.
//!
//! The keys reach whatever would get them from the keyboard: Windows itself, programs that
//! registered the combination (PowerToys, say), or else the window with the focus.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use golideck_core::hotkey::{ChordError, ChordKey, is_extended, key_name, parse_chord};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC, MapVirtualKeyW,
    SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
};

use super::state::Dock;
use crate::i18n::tr;

/// Keys whose character depends on the keyboard layout.
const LAYOUT_KEYS: [u16; 13] =
    [0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE2];
/// Keys that would change the combination while someone still holds them down: the
/// modifiers (left and right), and Enter, which opens an entry of a group.
const HELD: [i32; 9] = [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C, 0x0D];
/// How long to wait for these keys to be released.
const HANDS_OFF: Duration = Duration::from_secs(2);
/// How long the window that gets the keys may take to come to the front.
const FOCUS: Duration = Duration::from_millis(500);
/// Time the keys stay down. Some programs look at the keyboard only once per frame.
const HOLD: Duration = Duration::from_millis(30);

/// One combination at a time: two of them must not mix.
static PRESSING: Mutex<()> = Mutex::new(());

/// The character a key types without Shift.
fn layout_char(vk: u16) -> Option<char> {
    // The top bit marks a dead key.
    let c = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF;
    char::from_u32(c).filter(|c| !c.is_control())
}

fn resolve_with(
    chord: &str,
    layout_char: impl Fn(u16) -> Option<char>,
) -> Result<Vec<u16>, ChordError> {
    let same = |a: char, b: char| a == b || a.to_uppercase().eq(b.to_uppercase());
    let mut keys = Vec::new();
    for key in parse_chord(chord)? {
        let vk = match key {
            ChordKey::Vk(vk) => vk,
            ChordKey::Char(c) => LAYOUT_KEYS
                .into_iter()
                .find(|&vk| layout_char(vk).is_some_and(|k| same(k, c)))
                .ok_or_else(|| ChordError::Unknown(c.into()))?,
        };
        if !keys.contains(&vk) {
            keys.push(vk);
        }
    }
    Ok(keys)
}

/// Checks a combination for the settings window: the keys as they will be pressed, or
/// what is wrong.
pub fn check(chord: &str) -> Result<String, String> {
    match resolve_with(chord, layout_char) {
        Ok(keys) => {
            let name = |&vk: &u16| match layout_char(vk) {
                Some(c) if LAYOUT_KEYS.contains(&vk) => c.to_string(),
                _ => key_name(vk),
            };
            Ok(keys.iter().map(name).collect::<Vec<_>>().join(" + "))
        }
        Err(ChordError::Missing) => Err(tr("Enter a key.", "キーを入力してください。").into()),
        Err(ChordError::TooMany) => Err(tr("Up to 8 keys.", "同時に押せるのは 8 キーまでです。").into()),
        Err(ChordError::Unknown(key)) => Err(if crate::i18n::is_ja() {
            format!("「{key}」というキーはありません。")
        } else {
            format!("Unknown key: {key}")
        }),
    }
}

/// Windows keeps Ctrl+Alt+Delete for the real keyboard.
pub fn is_reserved(chord: &str) -> bool {
    let Ok(keys) = resolve_with(chord, layout_char) else {
        return false;
    };
    let has = |any: &[u16]| keys.iter().any(|k| any.contains(k));
    has(&[0xA2, 0xA3, 0x11]) && has(&[0xA4, 0xA5, 0x12]) && has(&[0x2E, 0x6E])
}

fn event(vk: u16, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Presses `keys` in order and releases them in reverse. `send` returns how many of the
/// events it took. Every key that went down is released again, or it would stay down for
/// all programs.
fn press_with(keys: &[u16], mut send: impl FnMut(&[(u16, bool)]) -> usize, wait: impl Fn(Duration)) -> bool {
    let down: Vec<(u16, bool)> = keys.iter().map(|&vk| (vk, false)).collect();
    let pressed = send(&down).min(down.len());
    wait(HOLD);
    let up: Vec<(u16, bool)> = keys[..pressed].iter().rev().map(|&vk| (vk, true)).collect();
    let mut rest = &up[..];
    for _ in 0..40 {
        rest = &rest[send(rest).min(rest.len())..];
        if rest.is_empty() {
            break;
        }
        wait(Duration::from_millis(50));
    }
    pressed == keys.len() && rest.is_empty()
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

pub(super) fn is_ours(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// Presses the combination, or tells why not. Blocks for a moment: worker threads only.
pub(super) fn press(chord: &str) -> Result<(), String> {
    let Ok(keys) = resolve_with(chord, layout_char) else {
        crate::util::log("key combination refused: unknown or missing key");
        return Err(check(chord).err().unwrap_or_default());
    };
    let _one = PRESSING.lock().unwrap_or_else(|e| e.into_inner());
    let held = |vk: &i32| unsafe { GetAsyncKeyState(*vk) } < 0;
    if !wait_until(HANDS_OFF, || !HELD.iter().any(held)) {
        crate::util::log("key combination not sent: another key is held down");
        return Err(tr("Another key is held down.", "ほかのキーが押されたままです。").into());
    }
    wait_until(FOCUS, || !is_ours(unsafe { GetForegroundWindow() }));
    let send = |events: &[(u16, bool)]| {
        let inputs: Vec<INPUT> = events.iter().map(|&(vk, up)| event(vk, up)).collect();
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize }
    };
    if !press_with(&keys, send, std::thread::sleep) {
        crate::util::log("key combination blocked by Windows");
        return Err(tr("Windows did not accept the keys.", "Windows がキー入力を受け付けませんでした。").into());
    }
    Ok(())
}

impl Dock {
    /// A popup or menu of the dock takes the focus. Gives it back to the window that had
    /// it before, which is the one the keys are meant for.
    pub(super) fn return_focus(&self) {
        let last = HWND(self.last_foreground as *mut _);
        unsafe {
            let now = GetForegroundWindow();
            if (now.is_invalid() || is_ours(now)) && IsWindow(Some(last)).as_bool() {
                let _ = SetForegroundWindow(last);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Runs `press_with` against a keyboard that takes at most `limits[n]` events in call
    /// `n` (all of them later on), and returns the events it took.
    fn typed(keys: &[u16], limits: &[usize]) -> (bool, Vec<(u16, bool)>) {
        let log = RefCell::new(Vec::new());
        let mut calls = limits.iter();
        let ok = press_with(
            keys,
            |events| {
                let n = calls.next().map_or(events.len(), |&n| n.min(events.len()));
                log.borrow_mut().extend_from_slice(&events[..n]);
                n
            },
            |_| {},
        );
        (ok, log.into_inner())
    }

    #[test]
    fn every_pressed_key_is_released_again() {
        let (win, shift, c) = (0x5B, 0xA0, 0x43);
        let (ok, events) = typed(&[win, shift, c], &[]);
        assert!(ok);
        assert_eq!(
            events,
            [(win, false), (shift, false), (c, false), (c, true), (shift, true), (win, true)]
        );
        // Windows takes only two keys, then refuses twice to release them.
        let (ok, events) = typed(&[win, shift, c], &[2, 0, 1, 0]);
        assert!(!ok);
        assert_eq!(events, [(win, false), (shift, false), (shift, true), (win, true)]);
        assert_eq!(typed(&[win], &[0]), (false, vec![]));
    }

    #[test]
    fn signs_follow_the_keyboard_layout() {
        // 0xC0 types ` on a US keyboard and @ on a Japanese one.
        let us = |vk| match vk {
            0xC0 => Some('`'),
            0xBF => Some('/'),
            _ => None,
        };
        let ja = |vk| match vk {
            0xC0 => Some('@'),
            0xBF => Some('/'),
            _ => None,
        };
        assert_eq!(resolve_with("Win+Shift+`", us), Ok(vec![0x5B, 0xA0, 0xC0]));
        assert_eq!(resolve_with("Win+Shift+@", ja), Ok(vec![0x5B, 0xA0, 0xC0]));
        assert_eq!(resolve_with("Win+Shift+`", ja), Err(ChordError::Unknown("`".into())));
        // The same key by code and by character is one key.
        assert_eq!(resolve_with("Win+/+0xBF", us), Ok(vec![0x5B, 0xBF]));
    }

    #[test]
    fn only_ctrl_alt_delete_is_reserved() {
        for s in ["Ctrl+Alt+Delete", "RCtrl+LAlt+Shift+Del"] {
            assert!(is_reserved(s), "{s}");
        }
        for s in ["Ctrl+Shift+Esc", "Ctrl+Delete", "Win+Shift+C", ""] {
            assert!(!is_reserved(s), "{s}");
        }
    }

    #[test]
    fn navigation_keys_are_not_those_of_the_keypad() {
        let flags = |vk, up| unsafe { event(vk, up).Anonymous.ki.dwFlags };
        assert_eq!(flags(0x25, false), KEYEVENTF_EXTENDEDKEY);
        assert_eq!(flags(0x5B, true), KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        assert_eq!(flags(0x64, false), KEYBD_EVENT_FLAGS(0));
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_F20,
    };
    use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY};

    /// Presses keys that nothing uses, and gets them as a program such as PowerToys does.
    #[test]
    #[ignore = "presses Ctrl+Alt+Shift+F18+F19+F20 on the keyboard of the desktop"]
    fn another_program_gets_six_keys_at_once_and_none_stays_down() {
        const KEYS: [i32; 6] = [0xA2, 0xA4, 0xA0, 0x81, 0x82, 0x83];
        let down = |vk: &i32| unsafe { GetAsyncKeyState(*vk) } < 0;
        unsafe {
            RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, VK_F20.0 as u32).unwrap();
        }
        let typist = std::thread::spawn(|| press("Ctrl+Alt+Shift+F18+F19+F20"));
        let (mut most, mut hotkeys) = (0, 0);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) && !(typist.is_finished() && hotkeys > 0) {
            most = most.max(KEYS.iter().filter(|vk| down(vk)).count());
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                hotkeys += (msg.message == WM_HOTKEY) as u32;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        typist.join().unwrap().unwrap();
        unsafe { UnregisterHotKey(None, 1).unwrap() };
        assert_eq!((most, hotkeys), (6, 1));
        assert_eq!(KEYS.iter().filter(|vk| down(vk)).count(), 0);
    }
}
