//! Windows UI language detection and runtime language application.

pub use golideck_core::i18n::{Lang, LanguageMode, is_ja, set_current, tr};

/// Detects the Windows user UI language (`LANG_JAPANESE` -> `Lang::Ja`, others -> `Lang::En`).
pub fn detect_system_lang() -> Lang {
    // PRIMARYLANGID is the low 10 bits; LANG_JAPANESE = 0x11.
    let lang_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if (lang_id & 0x03FF) == 0x11 {
        Lang::Ja
    } else {
        Lang::En
    }
}

pub fn resolve(mode: LanguageMode) -> Lang {
    match mode {
        LanguageMode::Auto => detect_system_lang(),
        LanguageMode::En => Lang::En,
        LanguageMode::Ja => Lang::Ja,
    }
}

pub fn apply(mode: LanguageMode) -> Lang {
    let lang = resolve(mode);
    set_current(lang);
    lang
}
