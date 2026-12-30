//! Windows UI language detection and runtime language application.

pub use golideck_core::i18n::{Lang, LanguageMode, current, fold, is_text, set_current, tr, with_note};
pub use golideck_core::trf;

/// The display language of Windows, English if GoliDeck does not have it.
pub fn detect_system_lang() -> Lang {
    Lang::from_windows(unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() })
}

pub fn resolve(mode: LanguageMode) -> Lang {
    match mode {
        LanguageMode::Auto => detect_system_lang(),
        LanguageMode::Always(lang) => lang,
    }
}

pub fn apply(mode: LanguageMode) -> Lang {
    let lang = resolve(mode);
    set_current(lang);
    lang
}

/// The language of the tests that draw pictures: `GOLIDECK_LANGUAGE`, a code such as `ko`.
#[cfg(all(test, feature = "live-os-tests"))]
pub fn use_picture_language() {
    if let Some(lang) = std::env::var("GOLIDECK_LANGUAGE").ok().and_then(|code| Lang::from_code(&code)) {
        set_current(lang);
    }
}
