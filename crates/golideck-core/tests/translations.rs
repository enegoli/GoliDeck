//! Compares the catalogs in `locales` with the texts in the source. A new or changed text
//! fails here until every catalog has it; the message lists what to add.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use golideck_core::i18n::{Catalog, Lang};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && path.file_stem().is_some_and(|s| s != "tests") {
            out.push(path);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Word(String),
    Sign(char),
}

/// Just enough of Rust to tell string literals from comments and characters.
fn tokens(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && at(i + 1) == '/') {
                i += 1;
            }
            i += 2;
        } else if c == 'r' && (at(i + 1) == '"' || at(i + 1) == '#' && matches!(at(i + 2), '"' | '#')) {
            let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
            let start = i + 2 + hashes;
            let end = (start..chars.len())
                .find(|&k| chars[k] == '"' && (1..=hashes).all(|h| at(k + h) == '#'))
                .expect("end of a raw string");
            out.push(Token::Text(chars[start..end].iter().collect()));
            i = end + 1 + hashes;
        } else if c == '"' {
            let mut text = String::new();
            i += 1;
            while at(i) != '"' {
                if at(i) != '\\' {
                    text.push(at(i));
                    i += 1;
                    continue;
                }
                i += 2;
                match at(i - 1) {
                    'n' => text.push('\n'),
                    't' => text.push('\t'),
                    'r' => text.push('\r'),
                    '0' => text.push('\0'),
                    'u' => {
                        let end = (i..).find(|&k| at(k) == '}').unwrap();
                        let code: String = chars[i + 1..end].iter().collect();
                        text.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                        i = end + 1;
                    }
                    'x' => i += 2,
                    '\n' | '\r' => {
                        while at(i).is_whitespace() {
                            i += 1;
                        }
                    }
                    other => text.push(other),
                }
            }
            i += 1;
            out.push(Token::Text(text));
        } else if c == '\'' {
            // A character, or a lifetime.
            if at(i + 1) == '\\' {
                i = (i + 3..).find(|&k| at(k) == '\'').unwrap() + 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
            }
        } else if c.is_alphanumeric() || c == '_' {
            let start = i;
            while at(i).is_alphanumeric() || at(i) == '_' {
                i += 1;
            }
            out.push(Token::Word(chars[start..i].iter().collect()));
        } else {
            if !c.is_whitespace() {
                out.push(Token::Sign(c));
            }
            i += 1;
        }
    }
    out
}

fn is_japanese(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{3000}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}'))
}

/// The source up to its test modules, which are the last thing in a file.
fn without_tests(source: &str) -> &str {
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        if !line.starts_with(' ') && line.contains("mod ") && line.trim_end().ends_with("tests {") {
            return &source[..at];
        }
        at += line.len();
    }
    source
}

/// The texts of the interface: the two arguments of `tr` and `trf!`, and an English and a
/// Japanese literal next to each other in a table.
fn pairs(source: &str) -> Vec<(String, String)> {
    let tokens = tokens(without_tests(source));
    let word = |i: Option<usize>, name: &str| i.is_some_and(|i| tokens[i] == Token::Word(name.into()));
    let mut found = Vec::new();
    for (i, window) in tokens.windows(3).enumerate() {
        let [Token::Text(en), Token::Sign(','), Token::Text(ja)] = window else { continue };
        let call = word(i.checked_sub(2), "tr") || word(i.checked_sub(3), "trf");
        if call || is_japanese(ja) && !is_japanese(en) {
            found.push((en.clone(), ja.clone()));
        }
    }
    found
}

/// Every text with its Japanese version and the file that has it first.
fn texts() -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    rust_files(&root().join("crates/golideck-core/src"), &mut files);
    let mut known = BTreeSet::new();
    let mut texts = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        let name = file.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        for (en, ja) in pairs(&source) {
            if known.insert(en.clone()) {
                texts.push((en, ja, name.clone()));
            }
        }
    }
    texts
}

fn catalogs() -> Vec<(&'static str, Catalog)> {
    let mut found = Vec::new();
    for lang in Lang::ALL.into_iter().filter(|lang| lang.catalog().is_some()) {
        let file = root().join(format!("crates/golideck-core/locales/{}.toml", lang.code()));
        let catalog = toml::from_str(&fs::read_to_string(file).unwrap());
        found.push((lang.code(), catalog.unwrap_or_else(|e| panic!("{}.toml: {e}", lang.code()))));
    }
    found
}

/// The `{names}` in a text.
fn places(text: &str) -> BTreeSet<&str> {
    text.split('{').skip(1).filter_map(|part| part.split_once('}')).map(|(name, _)| name).collect()
}

/// Names such as "CPU" can stay as they are. The order of values can not.
fn needs_translation(en: &str, ja: &str) -> bool {
    en != ja || en.contains('{')
}

#[test]
fn catalogs_have_every_text_and_no_other() {
    let texts = texts();
    assert!(texts.len() > 1000, "only {} texts found: is the scan broken?", texts.len());
    let known: BTreeSet<&str> = texts.iter().map(|(en, ..)| en.as_str()).collect();
    let mut problems = String::new();
    for (code, catalog) in catalogs() {
        let lacks = |(en, ja, _): &&(String, String, String)| needs_translation(en, ja) && !catalog.text.contains_key(en);
        let missing: Vec<_> = texts.iter().filter(lacks).collect();
        if !missing.is_empty() {
            problems += &format!("\n{code}.toml lacks {} texts. Translate and add to [text]:\n", missing.len());
            for (en, ja, file) in missing {
                problems += &format!("# {file}: {}\n{en:?} = \"\"\n", ja.replace('\n', "\\n"));
            }
        }
        let unused: BTreeSet<_> = catalog.text.keys().filter(|en| !known.contains(en.as_str())).collect();
        if !unused.is_empty() {
            problems += &format!("\n{code}.toml has texts that are not in the source (changed or removed):\n");
            unused.iter().for_each(|en| problems += &format!("{en:?}\n"));
        }
    }
    assert!(problems.is_empty(), "{problems}");
}

#[test]
fn translations_keep_the_values_and_the_line_breaks() {
    let mut problems = BTreeMap::new();
    for (code, catalog) in catalogs() {
        for (en, text) in &catalog.text {
            let breaks = |text: &str| text.matches('\n').count();
            let what = if text.trim().is_empty() {
                "is empty"
            } else if places(en) != places(text) {
                "has other {names}"
            } else if breaks(en) != breaks(text) {
                "has other line breaks"
            } else if text.chars().any(|c| matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')) {
                "is Japanese"
            } else {
                continue;
            };
            problems.insert(format!("{code}: {en:?}"), format!("{text:?} {what}"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn every_catalog_belongs_to_a_language() {
    let mut files: Vec<String> = Vec::new();
    for entry in fs::read_dir(root().join("crates/golideck-core/locales")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "toml") {
            files.push(path.file_stem().unwrap().to_string_lossy().into());
        }
    }
    files.sort();
    let mut codes: Vec<_> = catalogs().into_iter().map(|(code, _)| code).collect();
    codes.sort_unstable();
    assert_eq!(files, codes);
}

#[test]
fn the_scan_reads_calls_and_tables() {
    let source = r##"
        // tr("comment", "コメント")
        let a = tr("One\nline", "1\u{884C}");
        let b = trf!("{n} \
            items", "{n} 件", n = '"');
        const TABLE: [(&str, &str, &str); 1] = [("City", "都市", "city")];
        let same = tr("CPU", "CPU");
        let latin = tr("Memory", "RAM");
        let raw = r#"C:\"#;
    "##;
    let expected =
        [("One\nline", "1行"), ("{n} items", "{n} 件"), ("City", "都市"), ("CPU", "CPU"), ("Memory", "RAM")];
    assert_eq!(pairs(source), expected.map(|(en, ja)| (en.to_string(), ja.to_string())));
}
