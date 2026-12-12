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

#[cfg(test)]
mod tests {
    use super::*;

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
