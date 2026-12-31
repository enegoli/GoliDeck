//! Languages of the user interface.
//!
//! The source has every text in English with its Japanese version next to it:
//! `tr("Add", "追加")`, or `trf!("{n} items", "{n} 件", n = count)` with values in it. All
//! other languages are catalogs, one file per language in `locales`, that translate the
//! English text. What a catalog lacks is shown in English.
//!
//! To add a language: a variant of [`Lang`], its line in [`LANGUAGES`], the Windows
//! languages that choose it in [`Lang::from_windows`] and the catalog. The code that shows
//! a text never asks which language it is. `locales/README.md` has the steps.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A display language, in the order of [`LANGUAGES`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Lang {
    #[default]
    En,
    Ja,
    ZhCn,
    Ko,
    Tr,
}

/// What differs between the languages apart from the texts.
struct Language {
    lang: Lang,
    /// In `config.toml`, and the name of the catalog. Never change one of these.
    code: &'static str,
    /// As its speakers write it.
    name: &'static str,
    /// Tells Windows how to draw the characters that Chinese, Japanese and Korean share.
    locale: &'static str,
    /// The font of the Windows interface in this language.
    font: &'static str,
    /// Empty for the two languages of the source.
    catalog: &'static str,
}

const LANGUAGES: [Language; 5] = [
    // Names of files and windows can be Japanese in the English interface, too.
    Language { lang: Lang::En, code: "en", name: "English", locale: "ja-jp", font: "Segoe UI", catalog: "" },
    Language { lang: Lang::Ja, code: "ja", name: "日本語", locale: "ja-jp", font: "Yu Gothic UI", catalog: "" },
    Language {
        lang: Lang::ZhCn,
        code: "zh-CN",
        name: "简体中文",
        locale: "zh-cn",
        font: "Microsoft YaHei UI",
        catalog: include_str!("../locales/zh-CN.toml"),
    },
    Language {
        lang: Lang::Ko,
        code: "ko",
        name: "한국어",
        locale: "ko-kr",
        font: "Malgun Gothic",
        catalog: include_str!("../locales/ko.toml"),
    },
    Language {
        lang: Lang::Tr,
        code: "tr",
        name: "Türkçe",
        locale: "tr-tr",
        font: "Segoe UI",
        catalog: include_str!("../locales/tr.toml"),
    },
];

/// The translations of one language, by the English text.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Catalog {
    pub text: HashMap<String, String>,
    /// More words that find a row in the search of the settings, by its English label.
    pub search: HashMap<String, String>,
    /// Words of this language, and the English name that icons have for them.
    pub icons: HashMap<String, String>,
}

static CATALOGS: [OnceLock<Catalog>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];

impl Lang {
    pub const ALL: [Lang; LANGUAGES.len()] = {
        let mut all = [Lang::En; LANGUAGES.len()];
        let mut i = 0;
        while i < all.len() {
            assert!(LANGUAGES[i].lang as usize == i, "the languages are in the order of `Lang`");
            all[i] = LANGUAGES[i].lang;
            i += 1;
        }
        all
    };

    fn info(self) -> &'static Language {
        &LANGUAGES[self as usize]
    }

    pub fn code(self) -> &'static str {
        self.info().code
    }

    pub fn name(self) -> &'static str {
        self.info().name
    }

    pub fn locale(self) -> &'static str {
        self.info().locale
    }

    pub fn font(self) -> &'static str {
        self.info().font
    }

    /// The font for what the user wrote, such as names of files and notes. The English
    /// interface expects Japanese there.
    pub fn text_font(self) -> &'static str {
        match self {
            Lang::En => Lang::Ja.font(),
            lang => lang.font(),
        }
    }

    /// Whether the language is written with characters that Latin fonts do not have.
    pub fn is_wide(self) -> bool {
        self.font() != Lang::En.font()
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|lang| lang.code().eq_ignore_ascii_case(code))
    }

    /// The language for a display language of Windows (`LANGID`), English if there is none.
    pub fn from_windows(id: u16) -> Lang {
        let (primary, sub) = (id & 0x3FF, id >> 10);
        match (primary, sub) {
            (0x11, _) => Lang::Ja,
            (0x12, _) => Lang::Ko,
            (0x1F, _) => Lang::Tr,
            // Neutral, China and Singapore. The others write traditional characters.
            (0x04, 0 | 2 | 4) => Lang::ZhCn,
            _ => Lang::En,
        }
    }

    /// None for the languages of the source.
    pub fn catalog(self) -> Option<&'static Catalog> {
        let source = self.info().catalog;
        // The tests read every catalog. A broken one must not cost more than its language.
        (!source.is_empty()).then(|| CATALOGS[self as usize].get_or_init(|| toml::from_str(source).unwrap_or_default()))
    }

    /// The text in this language.
    pub fn text<'a>(self, en: &'a str, ja: &'a str) -> &'a str {
        match self {
            Lang::En => en,
            Lang::Ja => ja,
            lang => lang.catalog().and_then(|c| c.text.get(en)).map_or(en, String::as_str),
        }
    }
}

/// The language chosen in the settings: that of Windows, or always the same one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LanguageMode {
    #[default]
    Auto,
    Always(Lang),
}

impl LanguageMode {
    pub const ALL: [LanguageMode; LANGUAGES.len() + 1] = {
        let mut all = [LanguageMode::Auto; LANGUAGES.len() + 1];
        let mut i = 0;
        while i < LANGUAGES.len() {
            all[i + 1] = LanguageMode::Always(LANGUAGES[i].lang);
            i += 1;
        }
        all
    };

    pub fn label(self) -> &'static str {
        match self {
            LanguageMode::Auto => tr("Match Windows", "Windows に合わせる"),
            LanguageMode::Always(lang) => lang.name(),
        }
    }
}

impl Serialize for LanguageMode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            LanguageMode::Auto => "auto",
            LanguageMode::Always(lang) => lang.code(),
        })
    }
}

impl<'de> Deserialize<'de> for LanguageMode {
    /// A language that this version does not have follows Windows. It must not cost the
    /// rest of the settings.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let code = String::deserialize(d)?;
        Ok(Lang::from_code(&code).map_or(LanguageMode::Auto, LanguageMode::Always))
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn current() -> Lang {
    Lang::ALL[CURRENT_LANG.load(Ordering::Relaxed) as usize]
}

#[inline]
pub fn set_current(lang: Lang) {
    CURRENT_LANG.store(lang as u8, Ordering::Relaxed);
}

/// The text in the current language.
#[inline]
pub fn tr<'a>(en: &'a str, ja: &'a str) -> &'a str {
    current().text(en, ja)
}

/// `Title (note)`.
pub fn with_note(title: &str, note: impl Display) -> String {
    crate::trf!("{title} ({note})", "{title}（{note}）", title = title, note = note)
}

/// Whether `text` is this one in any language. Texts that became names of items keep the
/// language they were made in.
pub fn is_text(text: &str, en: &str, ja: &str) -> bool {
    Lang::ALL.into_iter().any(|lang| lang.text(en, ja) == text)
}

/// The text as searches compare it: without case, and without the marks that people leave
/// out when they type Turkish on another keyboard.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            // What is left of `İ`.
            '\u{307}' => None,
            'ı' => Some('i'),
            'ş' => Some('s'),
            'ğ' => Some('g'),
            'ç' => Some('c'),
            'ö' => Some('o'),
            'ü' => Some('u'),
            c => Some(c),
        })
        .collect()
}

/// Puts the values into the `{name}` places of a text.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = rest.find('}').and_then(|end| {
            let (_, value) = values.iter().find(|(name, _)| *name == &rest[1..end])?;
            Some((end, value))
        });
        match value {
            Some((end, value)) => {
                let _ = write!(out, "{value}");
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// [`tr`] for a text with values: `trf!("{n} items", "{n} 件", n = count)`. The compiler
/// checks the names in the English and the Japanese text, a test those in the catalogs.
#[macro_export]
macro_rules! trf {
    ($en:literal, $ja:literal, $($name:ident = $value:expr),+ $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::En => format!($en, $($name = $value),+),
            $crate::i18n::Lang::Ja => format!($ja, $($name = $value),+),
            lang => $crate::i18n::fill(
                lang.text($en, $ja),
                &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
            ),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Settings {
        language: LanguageMode,
    }

    #[test]
    fn languages_have_the_codes_of_the_configuration_file() {
        let codes = LanguageMode::ALL.map(|language| toml::to_string(&Settings { language }).unwrap());
        let expected = ["auto", "en", "ja", "zh-CN", "ko", "tr"].map(|code| format!("language = \"{code}\"\n"));
        assert_eq!(codes, expected);
        for (text, language) in codes.iter().zip(LanguageMode::ALL) {
            assert_eq!(toml::from_str::<Settings>(text).unwrap(), Settings { language });
        }
        for unknown in ["", "xx", "zh-TW"] {
            let read: Settings = toml::from_str(&format!("language = \"{unknown}\"")).unwrap();
            assert_eq!(read.language, LanguageMode::Auto, "{unknown}");
        }
    }

    #[test]
    fn windows_chooses_the_language() {
        for (id, lang) in [
            (0x0409, Lang::En),
            (0x0411, Lang::Ja),
            (0x0412, Lang::Ko),
            (0x041F, Lang::Tr),
            (0x0804, Lang::ZhCn),
            (0x1004, Lang::ZhCn),
            // Taiwan, Hong Kong and Macao.
            (0x0404, Lang::En),
            (0x0C04, Lang::En),
            (0x1404, Lang::En),
            (0x0407, Lang::En),
        ] {
            assert_eq!(Lang::from_windows(id), lang, "{id:#06x}");
        }
    }

    #[test]
    fn texts_come_from_the_source_or_the_catalog() {
        assert_eq!(Lang::En.text("Cancel", "キャンセル"), "Cancel");
        assert_eq!(Lang::Ja.text("Cancel", "キャンセル"), "キャンセル");
        assert_eq!(Lang::ZhCn.text("Cancel", "キャンセル"), "取消");
        assert_eq!(Lang::Ko.text("Cancel", "キャンセル"), "취소");
        assert_eq!(Lang::Tr.text("Cancel", "キャンセル"), "İptal");
        for lang in Lang::ALL {
            let missing = "Not in any catalog";
            assert_eq!(lang.text(missing, missing), missing, "{lang:?}");
        }
        assert!(is_text("취소", "Cancel", "キャンセル"));
        assert!(!is_text("취소", "Close", "閉じる"));
    }

    #[test]
    fn searches_ignore_case_and_turkish_marks() {
        assert_eq!(fold("İptal IŞIK Görünüm"), "iptal isik gorunum");
        assert_eq!(fold("設定 GoliDeck 설정"), "設定 golideck 설정");
    }

    #[test]
    fn values_take_their_places_in_any_order() {
        let values: [(&str, &dyn Display); 2] = [("shown", &3), ("total", &"{shown}")];
        assert_eq!(fill("{shown} of {total}", &values), "3 of {shown}");
        assert_eq!(fill("{total}개 중 {shown}개", &values), "{shown}개 중 3개");
        assert_eq!(fill("none", &values), "none");
        assert_eq!(fill("{other} {", &values), "{other} {");
    }
}
