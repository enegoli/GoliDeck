//! Read InternetShortcut INI data without asking a protocol handler to open it.

use std::path::Path;

use golideck_core::security::url::parse_http_url;

use super::{Details, Reason};

pub(super) const LIMIT: u64 = 64 * 1024;

fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let (words, rest) = bytes[2..].as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let decode = if bytes[0] == 0xff {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        String::from_utf16(&words.iter().copied().map(decode).collect::<Vec<_>>()).ok()
    } else {
        Some(
            std::str::from_utf8(bytes)
                .ok()?
                .trim_start_matches('\u{feff}')
                .to_owned(),
        )
    }
}

fn steam_game(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["steam://rungameid/", "steam://run/"].iter().any(|prefix| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
    })
}

pub(super) fn parse(bytes: &[u8], base: &Path) -> Result<Details, Reason> {
    // Never guess an ANSI codepage or substitute replacement characters in a target.
    let text = decode(bytes).ok_or(Reason::Special)?;
    if text.contains('\0') {
        return Err(Reason::Invalid);
    }
    let mut active = false;
    let mut url = None;
    let mut icon = None;
    let mut index = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            active = line.eq_ignore_ascii_case("[InternetShortcut]");
        } else if active && !line.is_empty() && !line.starts_with(';') {
            let (key, value) = line.split_once('=').ok_or(Reason::Invalid)?;
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "url" if url.is_none() => url = Some(value),
                "iconfile" if icon.is_none() => icon = Some(value.trim_matches('"')),
                "iconindex" if index.is_none() => {
                    index = Some(value.parse::<i32>().map_err(|_| Reason::Special)?)
                }
                "hotkey" if value == "0" => {}
                "idlist" if value.is_empty() => {}
                "modified" | "baseurl" => {}
                _ => return Err(Reason::Special),
            }
        }
    }
    let target = url.filter(|s| !s.is_empty()).ok_or(Reason::Invalid)?;
    if target.contains(['"', '\\']) || (parse_http_url(target).is_none() && !steam_game(target)) {
        return Err(Reason::UnsupportedUrl);
    }
    let mut details = Details {
        target: target.to_owned(),
        ..Default::default()
    };
    if let Some(icon) = icon.filter(|s| !s.is_empty()) {
        let expanded = crate::util::expand_env(icon);
        let path = Path::new(&expanded);
        if expanded.contains(['?', '"', '\0'])
            || (!path.is_absolute() && (path.has_root() || expanded.contains(':')))
        {
            return Err(Reason::Special);
        }
        let path = if path.is_absolute() {
            icon.to_owned()
        } else {
            base.join(path).display().to_string()
        };
        details.icon = format!("{path}?{}", index.unwrap_or(0));
    }
    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_ini_keeps_url_and_icon_index() {
        let text = "\u{feff}[INTERNETSHORTCUT]\r\nUrl=https://example.org/猫?a=b#c\r\nIconFile=絵.dll\nIconIndex=-20";
        for bytes in [
            text.as_bytes().to_vec(),
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            let link = parse(&bytes, Path::new(r"C:\My Folder")).unwrap();
            assert_eq!(link.target, "https://example.org/猫?a=b#c");
            assert_eq!(link.icon, r"C:\My Folder\絵.dll?-20");
        }
    }

    #[test]
    fn only_known_internet_launch_semantics_are_converted() {
        for url in [
            "steam://rungameid/123",
            "steam://run/42",
            "https://example.org",
        ] {
            let ini = format!("[InternetShortcut]\nURL={url}");
            assert_eq!(parse(ini.as_bytes(), Path::new(".")).unwrap().target, url);
        }
        for url in [
            "",
            "file:///C:/bad",
            "javascript:test",
            "steam://run/1//args",
            "https://a b",
            "https://example.com\nURL=https://other",
            "https://example.org\nWorkingDirectory=x",
            "https://example.org\0",
            "https://example.org\nIDList=42",
        ] {
            let ini = format!("[InternetShortcut]\nURL={url}");
            assert!(parse(ini.as_bytes(), Path::new(".")).is_err());
        }
    }
}
