//! Pure parser for hotkey strings such as `"Ctrl+Alt+R"`.
//!
//! Modifier bits match Win32 `MOD_*` constants (`RegisterHotKey`).

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Parses a hotkey specification into `(modifier_bits, virtual_key_code)`.
/// Requires at least one modifier key.
pub fn parse(s: &str) -> Option<(u32, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in s.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" => mods |= MOD_WIN,
            k => key = Some(vk_of(k)?),
        }
    }
    let key = key?;
    if mods == MOD_NOREPEAT {
        return None;
    }
    Some((mods, key))
}

fn vk_of(k: &str) -> Option<u32> {
    if k.len() == 1 {
        let c = k.chars().next()?.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    Some(match k {
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "pause" => 0x13,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Key combinations that an item presses
// ---------------------------------------------------------------------------

/// Keys one item can hold down together: the four modifiers and four more.
pub const MAX_CHORD_KEYS: usize = 8;

pub const VK_WIN: u16 = 0x5B;
pub const VK_CTRL: u16 = 0xA2;
pub const VK_ALT: u16 = 0xA4;
pub const VK_SHIFT: u16 = 0xA0;

/// Names of keys. The first name of a key is the one shown. The modifiers are the left
/// ones, as programs that watch the keyboard tell the left and the right key apart.
const KEY_NAMES: &[(&str, u16)] = &[
    ("Win", VK_WIN),
    ("Windows", VK_WIN),
    ("LWin", VK_WIN),
    ("RWin", 0x5C),
    ("Ctrl", VK_CTRL),
    ("Control", VK_CTRL),
    ("LCtrl", VK_CTRL),
    ("RCtrl", 0xA3),
    ("Alt", VK_ALT),
    ("LAlt", VK_ALT),
    ("RAlt", 0xA5),
    ("Shift", VK_SHIFT),
    ("LShift", VK_SHIFT),
    ("RShift", 0xA1),
    ("Enter", 0x0D),
    ("Return", 0x0D),
    ("Tab", 0x09),
    ("Esc", 0x1B),
    ("Escape", 0x1B),
    ("Space", 0x20),
    ("Backspace", 0x08),
    ("Delete", 0x2E),
    ("Del", 0x2E),
    ("Insert", 0x2D),
    ("Ins", 0x2D),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PgUp", 0x21),
    ("PageDown", 0x22),
    ("PgDn", 0x22),
    ("Up", 0x26),
    ("Down", 0x28),
    ("Left", 0x25),
    ("Right", 0x27),
    ("PrintScreen", 0x2C),
    ("PrtSc", 0x2C),
    ("Pause", 0x13),
    ("CapsLock", 0x14),
    ("NumLock", 0x90),
    ("ScrollLock", 0x91),
    ("ContextMenu", 0x5D),
    ("Apps", 0x5D),
    ("Plus", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Num0", 0x60),
    ("Num1", 0x61),
    ("Num2", 0x62),
    ("Num3", 0x63),
    ("Num4", 0x64),
    ("Num5", 0x65),
    ("Num6", 0x66),
    ("Num7", 0x67),
    ("Num8", 0x68),
    ("Num9", 0x69),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDecimal", 0x6E),
    ("NumDivide", 0x6F),
    ("MediaPlayPause", 0xB3),
    ("MediaStop", 0xB2),
    ("MediaNext", 0xB0),
    ("MediaPrevious", 0xB1),
    ("VolumeUp", 0xAF),
    ("VolumeDown", 0xAE),
    ("VolumeMute", 0xAD),
    ("BrowserBack", 0xA6),
    ("BrowserForward", 0xA7),
];

/// One key of a combination.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChordKey {
    /// Virtual key code.
    Vk(u16),
    /// The key that types this character. Which one it is depends on the keyboard layout.
    Char(char),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ChordError {
    /// Nothing entered, or nothing after a `+`.
    Missing,
    Unknown(String),
    TooMany,
}

/// The code of a key written as a name, a letter, a digit or `0xC0`.
fn chord_vk(name: &str) -> Option<u16> {
    if let Some(&(_, vk)) = KEY_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(vk);
    }
    let lower = name.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix("0x") {
        // Codes below 8 are mouse buttons; 0xFF is not a key.
        return u16::from_str_radix(hex, 16).ok().filter(|vk| (0x08..0xFF).contains(vk));
    }
    vk_of(&lower).map(|vk| vk as u16)
}

fn chord_parts(s: &str) -> Vec<String> {
    // A Japanese input method types full-width letters and signs.
    let narrow = |c: char| match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        c => c,
    };
    let s: String = s.chars().map(narrow).collect();
    s.split('+').map(|p| p.trim().to_string()).collect()
}

/// Parses keys to press together, such as `Win+Shift+C`. Modifiers come first in the
/// result, whatever the order in the text. A key that is named twice counts once.
pub fn parse_chord(s: &str) -> Result<Vec<ChordKey>, ChordError> {
    let mut keys = Vec::new();
    for part in chord_parts(s) {
        let mut chars = part.chars();
        let key = match (chord_vk(&part), chars.next(), chars.next()) {
            (Some(vk), ..) => ChordKey::Vk(vk),
            (None, None, _) => return Err(ChordError::Missing),
            (None, Some(c), None) if !c.is_control() => ChordKey::Char(c),
            _ => return Err(ChordError::Unknown(part)),
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.len() > MAX_CHORD_KEYS {
        return Err(ChordError::TooMany);
    }
    keys.sort_by_key(|k| !matches!(k, ChordKey::Vk(vk) if is_modifier(*vk)));
    Ok(keys)
}

/// The name shown for a key.
pub fn key_name(vk: u16) -> String {
    if let Some((name, _)) = KEY_NAMES.iter().find(|(_, v)| *v == vk) {
        return (*name).into();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).into(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("0x{vk:02X}"),
    }
}

/// The combination as it is shown: known names, modifiers first. Anything else stays as is.
pub fn tidy_chord(s: &str) -> String {
    let Ok(keys) = parse_chord(s) else {
        return s.trim().into();
    };
    let name = |k: &ChordKey| match k {
        ChordKey::Vk(vk) => key_name(*vk),
        ChordKey::Char(c) => c.to_uppercase().collect(),
    };
    keys.iter().map(name).collect::<Vec<_>>().join("+")
}

/// Names of the keys that a text field cannot take from the keyboard, or not easily.
pub fn special_key_names() -> impl Iterator<Item = String> {
    let mut last = 0;
    let named = KEY_NAMES.iter().filter(move |(_, vk)| {
        let first = *vk != last;
        last = *vk;
        first && !matches!(*vk, VK_WIN | VK_CTRL | VK_ALT | VK_SHIFT)
    });
    (0x70..=0x87).map(key_name).chain(named.map(|(name, _)| (*name).into()))
}

pub fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Keys whose scan code has the E0 prefix. Without it, Windows takes the arrows and the
/// keys above them for those of the numeric keypad.
pub fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5..=0xB7)
}

/// Whether the text names the key `vk`.
pub fn chord_has(s: &str, vk: u16) -> bool {
    chord_parts(s).iter().any(|p| chord_vk(p) == Some(vk))
}

/// The text with the modifier `vk` added in front or taken out.
pub fn with_modifier(s: &str, vk: u16, on: bool) -> String {
    let mut parts = chord_parts(s);
    parts.retain(|p| !p.is_empty() && chord_vk(p) != Some(vk));
    if on {
        let order = [VK_WIN, VK_CTRL, VK_ALT, VK_SHIFT];
        let rank = |k: Option<u16>| order.iter().position(|o| Some(*o) == k);
        let at = parts.iter().take_while(|p| rank(chord_vk(p)).is_some_and(|r| Some(r) < rank(Some(vk)))).count();
        parts.insert(at, key_name(vk));
    }
    parts.join("+")
}

/// The text with one more key at the end.
pub fn with_key(s: &str, name: &str) -> String {
    let mut parts = chord_parts(s);
    parts.retain(|p| !p.is_empty() && !p.eq_ignore_ascii_case(name));
    parts.push(name.into());
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(s: &str) -> Vec<u16> {
        let key = |k: &ChordKey| match k {
            ChordKey::Vk(vk) => *vk,
            ChordKey::Char(c) => panic!("{c} has no fixed code"),
        };
        parse_chord(s).unwrap().iter().map(key).collect()
    }

    #[test]
    fn chords_press_modifiers_first_and_hold_up_to_eight_keys() {
        assert_eq!(codes("Win+Shift+C"), [VK_WIN, VK_SHIFT, 0x43]);
        assert_eq!(codes(" c + shift + WIN "), [VK_SHIFT, VK_WIN, 0x43]);
        assert_eq!(codes("Win+Ctrl+Alt+Shift+F24"), [VK_WIN, VK_CTRL, VK_ALT, VK_SHIFT, 0x87]);
        assert_eq!(codes("Ｗｉｎ＋Ｓｈｉｆｔ＋ｃ"), codes("Win+Shift+C"));
        // Single keys and modifiers alone are fine: Win opens the Start menu.
        assert_eq!(codes("Win"), [VK_WIN]);
        assert_eq!(codes("PrtSc"), [0x2C]);
        assert_eq!(codes("RCtrl+RAlt+Right"), [0xA3, 0xA5, 0x27]);
        assert_eq!(codes("Ctrl+LCtrl+A+a"), [VK_CTRL, 0x41]);
        assert_eq!(codes("Win+Ctrl+Alt+Shift+A+B+C+D").len(), MAX_CHORD_KEYS);
        assert_eq!(parse_chord("Win+Ctrl+Alt+Shift+A+B+C+D+E"), Err(ChordError::TooMany));
    }

    #[test]
    fn chords_reject_what_is_not_a_key() {
        for s in ["", "  ", "Win+", "+C", "Ctrl++C"] {
            assert_eq!(parse_chord(s), Err(ChordError::Missing), "{s:?}");
        }
        for s in ["Ctrl+Foo", "F25", "0x01", "0xFF", "0x1FF", "0x", r"C:\Windows\notepad.exe"] {
            assert!(matches!(parse_chord(s), Err(ChordError::Unknown(_))), "{s:?}");
        }
        // Left to the keyboard layout.
        assert_eq!(parse_chord("Win+/").unwrap()[1], ChordKey::Char('/'));
        assert_eq!(codes("Win+Shift+0xC0"), [VK_WIN, VK_SHIFT, 0xC0]);
    }

    #[test]
    fn shown_key_names_can_be_entered_again() {
        for vk in 0x08..0xFFu16 {
            assert_eq!(codes(&key_name(vk)), [vk], "{}", key_name(vk));
        }
        let special: Vec<String> = special_key_names().collect();
        assert!(special.contains(&"F13".to_string()) && special.contains(&"MediaPlayPause".to_string()));
        assert!(special.iter().all(|n| parse_chord(n).is_ok()));
        assert_eq!(tidy_chord(" c+shift + windows"), "Shift+Win+C");
        assert_eq!(tidy_chord("Win+/+ä"), "Win+/+Ä");
        assert_eq!(tidy_chord(" Win+Foo "), "Win+Foo");
        assert!(!special.contains(&"Win".to_string()) && !special.contains(&"PgUp".to_string()));
    }

    #[test]
    fn switching_modifiers_keeps_the_other_keys() {
        assert_eq!(with_modifier("C", VK_SHIFT, true), "Shift+C");
        assert_eq!(with_modifier("Shift+C", VK_WIN, true), "Win+Shift+C");
        assert_eq!(with_modifier("Win+Shift+C", VK_CTRL, true), "Win+Ctrl+Shift+C");
        assert_eq!(with_modifier("Win+control+C", VK_CTRL, false), "Win+C");
        assert_eq!(with_modifier("", VK_WIN, true), "Win");
        assert!(chord_has("windows + C", VK_WIN) && !chord_has("RWin+C", VK_WIN));
        assert_eq!(with_key("Win+Shift+", "F13"), "Win+Shift+F13");
        assert_eq!(with_key("Win+F13", "F13"), "Win+F13");
    }

    #[test]
    fn a_toggle_hotkey_still_needs_a_modifier_and_a_known_key() {
        assert!(parse("F13").is_none());
        assert!(parse("Ctrl+Up").is_none());
        assert!(parse("Ctrl+Alt+Shift+Win+F24").is_some());
    }

    #[test]
    fn parses() {
        let (m, k) = parse("Ctrl+Alt+R").unwrap();
        assert_eq!(k, 'R' as u32);
        assert!(m & MOD_CONTROL != 0 && m & MOD_ALT != 0);
        assert_eq!(parse("Win+F12").unwrap().1, 0x7B);
        assert!(parse("R").is_none());
        assert!(parse("").is_none());
    }
}
