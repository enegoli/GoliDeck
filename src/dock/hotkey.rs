//! Parsing of hotkey strings such as "Ctrl+Alt+R" mapped onto Win32 `HOT_KEY_MODIFIERS`.

use windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS;

pub fn parse(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (mods, vk) = golideck_core::hotkey::parse(s)?;
    Some((HOT_KEY_MODIFIERS(mods), vk))
}
