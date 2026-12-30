//! Icon library: icons of widely used icon sets, picked by name instead of preparing
//! image files. Icons come from the Iconify API (api.iconify.design), which serves the
//! sets below under their own licenses; they are downloaded when browsed and kept in
//! `cache\iconlib` as SVG, so the dock never needs the network to draw them.
//!
//! An item uses one with the icon spec `lib:<set>:<name>` (e.g. `lib:lucide:house`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::i18n::{Lang, current, fold};

const API_HOST: &str = "api.iconify.design";
const API: &str = "https://api.iconify.design";
const TIMEOUT_MS: i32 = 10_000;
/// Category lists are fetched again after this long.
const INDEX_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

pub struct Collection {
    pub prefix: &'static str,
    pub name: &'static str,
    pub license: &'static str,
    /// Product and service logos (trademarks of their owners).
    pub brands: bool,
}

impl Collection {
    pub fn display_name(&self) -> &'static str {
        if self.brands {
            crate::i18n::tr("Simple Icons (Brands)", "Simple Icons（ブランド）")
        } else {
            self.name
        }
    }
}

pub const COLLECTIONS: [Collection; 5] = [
    Collection { prefix: "lucide", name: "Lucide", license: "ISC", brands: false },
    Collection { prefix: "material-symbols", name: "Material Symbols", license: "Apache 2.0", brands: false },
    Collection { prefix: "tabler", name: "Tabler Icons", license: "MIT", brands: false },
    Collection { prefix: "fluent", name: "Fluent UI System Icons", license: "MIT", brands: false },
    Collection { prefix: "simple-icons", name: "Simple Icons", license: "CC0 1.0", brands: true },
];

pub fn collection_info(prefix: &str) -> Option<&'static Collection> {
    COLLECTIONS.iter().find(|c| c.prefix == prefix)
}

/// "lucide:house" -> ("lucide", "house"); only names that are safe as file names.
pub fn id_parts(id: &str) -> Option<(&str, &str)> {
    let (p, n) = id.trim().split_once(':')?;
    let ok = |s: &str| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    (ok(p) && ok(n)).then_some((p, n))
}

fn cache_dir() -> PathBuf {
    crate::paths::cache_dir().join("iconlib")
}

fn svg_path(prefix: &str, name: &str) -> PathBuf {
    cache_dir().join(prefix).join(format!("{name}.svg"))
}

/// SVG text of a cached icon.
pub fn load_svg(id: &str) -> Option<String> {
    let (p, n) = id_parts(id)?;
    std::fs::read_to_string(svg_path(p, n)).ok()
}

pub fn is_cached(id: &str) -> bool {
    id_parts(id).map(|(p, n)| svg_path(p, n).is_file()).unwrap_or(false)
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get_json(url: &str, limit: usize) -> Result<crate::json::Json, String> {
    let r = crate::net::get_on_host(url, API_HOST, true, "application/json", limit, TIMEOUT_MS)?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    crate::json::parse(&String::from_utf8_lossy(&r.body)).ok_or_else(|| "invalid response".to_string())
}

/// Downloads the icons that are not cached yet. Returns how many were stored.
pub fn fetch_svgs(ids: &[String]) -> Result<usize, String> {
    let mut by_prefix: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for id in ids {
        if let Some((p, n)) = id_parts(id)
            && !svg_path(p, n).is_file() {
                by_prefix.entry(p).or_default().push(n);
            }
    }
    let mut stored = 0;
    for (prefix, names) in by_prefix {
        let _ = std::fs::create_dir_all(cache_dir().join(prefix));
        for chunk in names.chunks(48) {
            let url = format!("{API}/{prefix}.json?icons={}", chunk.join(","));
            let j = get_json(&url, 4 << 20)?;
            let dh = j.get("height").and_then(|v| v.as_f64()).unwrap_or(16.0);
            let dw = j.get("width").and_then(|v| v.as_f64()).unwrap_or(dh);
            let icons = j.get("icons").and_then(|v| v.as_object());
            let aliases = j.get("aliases").and_then(|v| v.as_object());
            for name in chunk {
                // An alias points to another icon of the set.
                let mut key = name.to_string();
                for _ in 0..4 {
                    if icons.is_some_and(|m| m.contains_key(&key)) {
                        break;
                    }
                    match aliases.and_then(|a| a.get(&key)).and_then(|a| a.get("parent")).and_then(|p| p.as_str()) {
                        Some(p) => key = p.to_string(),
                        None => break,
                    }
                }
                let Some(icon) = icons.and_then(|m| m.get(&key)) else { continue };
                let Some(body) = icon.get("body").and_then(|b| b.as_str()) else { continue };
                let num = |k: &str, d: f64| icon.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
                let ih = num("height", dh);
                let iw = icon.get("width").and_then(|v| v.as_f64()).unwrap_or_else(|| if icon.get("height").is_some() { ih } else { dw });
                let (l, t, w, h) = (num("left", 0.0), num("top", 0.0), iw, ih);
                let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{l} {t} {w} {h}">{body}</svg>"#);
                if golideck_core::fs_util::write_atomic(&svg_path(prefix, name), svg.as_bytes()).is_ok() {
                    stored += 1;
                }
            }
        }
    }
    Ok(stored)
}

/// Japanese words people may type, and the English names icons use. Those of the other
/// languages are in their catalogs.
const JA_WORDS: [(&str, &str); 56] = [
    ("ホーム", "home"), ("家", "home"), ("設定", "settings"), ("歯車", "settings"), ("フォルダ", "folder"),
    ("検索", "search"), ("ブラウザ", "browser"), ("ネット", "globe"), ("地球", "globe"), ("メール", "mail"),
    ("ゲーム", "game"), ("音楽", "music"), ("動画", "video"), ("映画", "film"), ("写真", "image"), ("画像", "image"),
    ("カメラ", "camera"), ("ファイル", "file"), ("ダウンロード", "download"), ("アップロード", "upload"),
    ("ごみ箱", "trash"), ("ゴミ箱", "trash"), ("電源", "power"), ("チャット", "chat"), ("カレンダー", "calendar"),
    ("時計", "clock"), ("地図", "map"), ("ユーザー", "user"), ("人", "user"), ("鍵", "key"), ("ロック", "lock"),
    ("星", "star"), ("お気に入り", "star"), ("ハート", "heart"), ("雲", "cloud"), ("天気", "weather"),
    ("ターミナル", "terminal"), ("コード", "code"), ("編集", "edit"), ("メモ", "note"), ("本", "book"),
    ("買い物", "shopping"), ("お金", "wallet"), ("電話", "phone"), ("パソコン", "computer"), ("モニター", "monitor"),
    ("スマホ", "smartphone"), ("共有", "share"), ("印刷", "printer"), ("音量", "volume"), ("マイク", "mic"),
    ("通知", "bell"), ("会社", "building"), ("ツール", "tool"), ("グラフ", "chart"), ("アプリ", "app"),
];

/// Translates known words of a query, Japanese or in `lang`, into the English icon names.
pub fn translate_query(q: &str, lang: Lang) -> String {
    let mut out = q.trim().to_string();
    for (ja, en) in JA_WORDS {
        if out.contains(ja) {
            out = out.replace(ja, &format!(" {en} "));
        }
    }
    if let Some(catalog) = lang.catalog() {
        // Only Chinese and Korean write words without spaces around them.
        let edge = if lang.is_wide() { "" } else { " " };
        let mut words: Vec<_> = catalog.icons.iter().collect();
        // "Wallpaper" before the "paper" in it.
        words.sort_by_key(|(word, _)| (Reverse(word.len()), *word));
        out = format!(" {} ", fold(&out));
        for (word, en) in words {
            out = out.replace(&format!("{edge}{}{edge}", fold(word)), &format!(" {en} "));
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Searches icons by keyword in the given sets. Returns ids ("set:name").
pub fn search(query: &str, prefixes: &[&str], limit: usize) -> Result<Vec<String>, String> {
    let q = translate_query(query, current());
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let url = format!("{API}/search?query={}&limit={}&prefixes={}", url_encode(&q), limit.clamp(32, 999), prefixes.join(","));
    let j = get_json(&url, 1 << 20)?;
    Ok(j.get("icons").map(|v| v.strings()).unwrap_or_default().into_iter().filter(|id| id_parts(id).is_some()).collect())
}

/// Icon ids that a view can hold on to without copying thousands of them.
pub type Ids = Arc<[String]>;

/// The icons of a set by category (the last entry holds icons without a category).
#[derive(Debug, Clone, Default)]
pub struct Index {
    pub categories: Vec<(String, Ids)>,
    /// Every icon once, sorted.
    pub all: Ids,
}

impl Index {
    fn new(categories: Vec<(String, Vec<String>)>) -> Self {
        let all: BTreeSet<&String> = categories.iter().flat_map(|(_, ids)| ids).collect();
        let all = all.into_iter().cloned().collect();
        Index { categories: categories.into_iter().map(|(name, ids)| (name, ids.into())).collect(), all }
    }
}

/// Category index of an icon set (cached for a week).
pub fn index(prefix: &str) -> Result<Index, String> {
    if collection_info(prefix).is_none() {
        return Err("unknown icon set".into());
    }
    let file = cache_dir().join(format!("{prefix}.index.json"));
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|age| age < INDEX_MAX_AGE)
        .unwrap_or(false);
    let text = match fresh.then(|| std::fs::read_to_string(&file).ok()).flatten() {
        Some(t) => t,
        None => {
            let r = crate::net::get_on_host(
                &format!("{API}/collection?prefix={prefix}"),
                API_HOST,
                true,
                "application/json",
                8 << 20,
                TIMEOUT_MS,
            )?;
            if r.status != 200 {
                return Err(format!("HTTP {}", r.status));
            }
            let t = String::from_utf8_lossy(&r.body).into_owned();
            let _ = golideck_core::fs_util::write_atomic(&file, t.as_bytes());
            t
        }
    };
    let j = crate::json::parse(&text).ok_or("invalid response")?;
    let mut categories = Vec::new();
    if let Some(cats) = j.get("categories").and_then(|c| c.as_object()) {
        for (name, list) in cats {
            categories.push((name.clone(), list.strings()));
        }
    }
    let unc = j.get("uncategorized").map(|v| v.strings()).unwrap_or_default();
    if !unc.is_empty() {
        categories.push((crate::i18n::tr("Other", "その他").to_string(), unc));
    }
    for (_, names) in &mut categories {
        *names = names.iter().map(|n| format!("{prefix}:{n}")).filter(|id| id_parts(id).is_some()).collect();
    }
    Ok(Index::new(categories))
}

/// Favorites and recently used icons of the icon picker (`iconlib.toml`).
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
}

fn prefs_path() -> PathBuf {
    crate::paths::data_dir().join("iconlib.toml")
}

impl Prefs {
    pub fn load() -> Prefs {
        std::fs::read_to_string(prefs_path()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(t) = toml::to_string_pretty(self) {
            let _ = golideck_core::fs_util::write_atomic(&prefs_path(), t.as_bytes());
        }
    }
    pub fn use_icon(&mut self, id: &str) {
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.to_string());
        self.recent.truncate(40);
    }
    pub fn is_favorite(&self, id: &str) -> bool {
        self.favorites.iter().any(|f| f == id)
    }
    pub fn toggle_favorite(&mut self, id: &str) {
        if self.is_favorite(id) {
            self.favorites.retain(|f| f != id);
        } else {
            self.favorites.push(id.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_lists_every_icon_once() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let index = Index::new(vec![
            ("B".into(), names(&["x:b", "x:a"])),
            ("A".into(), names(&["x:c", "x:b"])),
        ]);
        assert_eq!(index.all[..], names(&["x:a", "x:b", "x:c"]));
        assert_eq!(index.categories[0].1[..], names(&["x:b", "x:a"]));
    }

    #[test]
    fn ids() {
        assert_eq!(id_parts("lucide:house"), Some(("lucide", "house")));
        assert_eq!(id_parts("simple-icons:github"), Some(("simple-icons", "github")));
        assert!(id_parts("lucide:../x").is_none());
        assert!(id_parts("x").is_none());
        assert_eq!(url_encode("a b/c"), "a%20b%2Fc");
        assert_eq!(translate_query("設定", Lang::En), "settings");
        assert_eq!(translate_query("blue 音楽", Lang::Ja), "blue music");
        assert_eq!(translate_query("设置", Lang::ZhCn), "settings");
        assert_eq!(translate_query("파란 음악", Lang::Ko), "파란 music");
        assert_eq!(translate_query("ÇÖP KUTUSU", Lang::Tr), "trash");
        // Words of a language with spaces are not found inside of others.
        assert_eq!(translate_query("seven", Lang::Tr), "seven");
    }
}
