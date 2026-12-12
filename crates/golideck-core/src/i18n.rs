//! Process-wide UI language selection (English / Japanese).
//!
//! `LanguageMode` is serialized into `config.toml` (`"auto"`, `"en"`, `"ja"`).
//! OS-specific `Auto` resolution lives in the main binary crate (`src/i18n.rs`)
//! so `golideck-core` stays completely free of Win32 dependencies.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// Resolved display language.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

impl Lang {
    #[inline]
    fn to_u8(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Ja => 1,
        }
    }

    #[inline]
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Lang::Ja,
            _ => Lang::En,
        }
    }
}

/// User language preference stored in `config.toml`.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum LanguageMode {
    /// Follow the Windows display language (Japanese on Japanese Windows, English otherwise).
    #[default]
    Auto,
    En,
    Ja,
}

impl LanguageMode {
    pub const ALL: [LanguageMode; 3] = [LanguageMode::Auto, LanguageMode::En, LanguageMode::Ja];

    pub fn label(self) -> &'static str {
        match self {
            LanguageMode::Auto => tr("Match Windows", "Windows に合わせる"),
            LanguageMode::En => "English",
            LanguageMode::Ja => "日本語",
        }
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn current() -> Lang {
    Lang::from_u8(CURRENT_LANG.load(Ordering::Relaxed))
}

#[inline]
pub fn set_current(lang: Lang) {
    CURRENT_LANG.store(lang.to_u8(), Ordering::Relaxed);
}

#[inline]
pub fn is_ja() -> bool {
    current() == Lang::Ja
}

/// Returns `en` when English is active, or `ja` when Japanese is active.
#[inline]
pub fn tr<'a>(en: &'a str, ja: &'a str) -> &'a str {
    match current() {
        Lang::En => en,
        Lang::Ja => ja,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_mode_roundtrip_and_tr() {
        let prev = current();
        set_current(Lang::En);
        assert_eq!(tr("Top", "上"), "Top");
        assert_eq!(LanguageMode::Auto.label(), "Match Windows");
        assert_eq!(LanguageMode::En.label(), "English");
        assert_eq!(LanguageMode::Ja.label(), "日本語");

        set_current(Lang::Ja);
        assert_eq!(tr("Top", "上"), "上");
        assert_eq!(LanguageMode::Auto.label(), "Windows に合わせる");
        set_current(prev);
    }
}
