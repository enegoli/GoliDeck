//! Keyboard commands of an open stack, and keeping them apart from an IME that is
//! converting text in the search field.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_END, VK_ESCAPE, VK_F, VK_F5, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_PROCESSKEY,
    VK_RETURN, VK_RIGHT, VK_UP,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Escape,
    Back,
    Search,
    Refresh,
}

/// The state of the keyboard when a key goes down.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    pub vk: u16,
    pub ctrl: bool,
    pub alt: bool,
    /// Repeated because the key is held down.
    pub repeat: bool,
    /// The search field has the focus: it needs the keys that move its caret.
    pub typing: bool,
}

pub(super) fn command(press: Press) -> Option<Key> {
    let Press { vk, ctrl, alt, repeat, typing } = press;
    let is = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| vk == key.0;
    if alt {
        return (is(VK_LEFT) && !ctrl).then_some(Key::Back);
    }
    // Holding Enter or Esc must not go on in the folder or popup that appears next.
    let key = match () {
        _ if is(VK_F) && ctrl => Key::Search,
        _ if is(VK_F5) => Key::Refresh,
        _ if is(VK_RETURN) && !repeat => Key::Enter,
        _ if is(VK_ESCAPE) && !repeat => Key::Escape,
        _ if is(VK_UP) => Key::Up,
        _ if is(VK_DOWN) => Key::Down,
        _ if is(VK_PRIOR) => Key::PageUp,
        _ if is(VK_NEXT) => Key::PageDown,
        _ if is(VK_LEFT) && !typing => Key::Left,
        _ if is(VK_RIGHT) && !typing => Key::Right,
        _ if is(VK_HOME) && !typing => Key::Home,
        _ if is(VK_END) && !typing => Key::End,
        _ => return None,
    };
    Some(key)
}

/// While an IME converts text, Enter confirms it and Esc cancels it. Usually these keys
/// arrive as `VK_PROCESSKEY`, but some IMEs end the conversion first and then let the
/// same key press through.
#[derive(Default)]
pub(super) struct ImeGuard {
    composing: bool,
    /// The key press that ended the conversion is still going on.
    confirming: bool,
}

impl ImeGuard {
    pub fn started(&mut self) {
        self.composing = true;
    }

    /// `key_held`: Enter or Esc is down at this moment.
    pub fn ended(&mut self, key_held: bool) {
        self.confirming = self.composing && key_held;
        self.composing = false;
    }

    pub fn key_up(&mut self) {
        self.confirming = false;
    }

    /// Whether a key press belongs to the IME and not to the stack.
    pub fn takes(&self, vk: u16) -> bool {
        self.composing
            || vk == VK_PROCESSKEY.0
            || (self.confirming && (vk == VK_RETURN.0 || vk == VK_ESCAPE.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(vk: u16) -> Press {
        Press { vk, ..Default::default() }
    }

    #[test]
    fn keys_map_to_commands_with_and_without_the_search_field() {
        for (vk, key) in [
            (VK_UP, Key::Up),
            (VK_DOWN, Key::Down),
            (VK_PRIOR, Key::PageUp),
            (VK_NEXT, Key::PageDown),
            (VK_RETURN, Key::Enter),
            (VK_ESCAPE, Key::Escape),
            (VK_F5, Key::Refresh),
        ] {
            assert_eq!(command(press(vk.0)), Some(key));
            assert_eq!(command(Press { typing: true, ..press(vk.0) }), Some(key));
            assert_eq!(command(Press { alt: true, ..press(vk.0) }), None, "Alt+{key:?}");
        }
        for vk in [VK_LEFT, VK_RIGHT, VK_HOME, VK_END] {
            assert!(command(press(vk.0)).is_some());
            assert_eq!(command(Press { typing: true, ..press(vk.0) }), None);
        }
        for typing in [false, true] {
            let left = Press { alt: true, typing, ..press(VK_LEFT.0) };
            assert_eq!(command(left), Some(Key::Back));
            assert_eq!(command(Press { typing, ..press(VK_F.0) }), None);
            let ctrl = Press { ctrl: true, typing, ..press(VK_F.0) };
            assert_eq!(command(ctrl), Some(Key::Search));
            // AltGr is Ctrl+Alt.
            assert_eq!(command(Press { alt: true, ..ctrl }), None);
        }
        for vk in [VK_RETURN, VK_ESCAPE] {
            assert_eq!(command(Press { repeat: true, ..press(vk.0) }), None);
        }
    }

    #[test]
    fn confirming_a_conversion_never_opens_or_closes_anything() {
        for vk in [VK_RETURN.0, VK_ESCAPE.0] {
            let mut ime = ImeGuard::default();
            assert!(!ime.takes(vk));
            ime.started();
            assert!(ime.takes(vk) && ime.takes(VK_PROCESSKEY.0) && ime.takes(VK_DOWN.0));
            // Confirmed by this very key: it stays with the IME until it is released.
            ime.ended(true);
            assert!(ime.takes(vk) && !ime.takes(VK_DOWN.0));
            ime.key_up();
            assert!(!ime.takes(vk));
            // Confirmed by typing on: the next Enter is meant for the stack.
            ime.started();
            ime.ended(false);
            assert!(!ime.takes(vk));
        }
        // Not converting (direct input): Enter works at once, even if it is held.
        let mut ime = ImeGuard::default();
        ime.ended(true);
        assert!(!ime.takes(VK_RETURN.0) && ime.takes(VK_PROCESSKEY.0));
    }
}
