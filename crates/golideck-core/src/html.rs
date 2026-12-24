//! Pure HTML head/link/title/charset parsing for web-page items (zero network or Win32 I/O).

use crate::security::url::{join_url, split_url};

/// Lower-case host of a URL (`"https://Www.Example.com:8080/x"` -> `Some("www.example.com")`).
pub fn host_of(url: &str) -> Option<String> {
    let (_, host, _, _) = split_url(url)?;
    Some(host.trim_matches(['[', ']']).to_ascii_lowercase())
}

/// Windows code page for a charset name.
pub fn code_page(charset: &str) -> Option<u32> {
    Some(
        match charset
            .trim()
            .trim_matches(['"', '\''])
            .to_ascii_lowercase()
            .as_str()
        {
            "utf-8" | "utf8" => 65001,
            "shift_jis" | "shift-jis" | "sjis" | "x-sjis" | "windows-31j" | "cp932" => 932,
            "euc-jp" => 20932,
            "iso-2022-jp" => 50220,
            "windows-1252" | "iso-8859-1" | "latin1" | "us-ascii" => 1252,
            "gb2312" | "gbk" | "gb18030" => 936,
            "big5" => 950,
            "euc-kr" | "ks_c_5601-1987" => 949,
            _ => return None,
        },
    )
}

pub fn charset_in(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let i = lower.find("charset=")?;
    let rest = &s[i + 8..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '"' | '\'')))
        .unwrap_or(rest.len());
    Some(rest[..end].trim_matches(['"', '\'']).to_string())
}

pub fn head_part(html: &str) -> &str {
    let lower_end = html.len().min(512 * 1024);
    let mut end = lower_end;
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let part = &html[..end];
    match find_ci(part, "</head") {
        Some(i) => &part[..i],
        None => part,
    }
}

pub fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

pub fn html_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';').filter(|&e| e > 1);
        let decoded = end.and_then(|e| {
            let ent = &rest[1..e];
            let c = match ent {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" | "#39" => '\'',
                "nbsp" => ' ',
                "copy" => '©',
                "reg" => '®',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                "laquo" => '«',
                "raquo" => '»',
                "middot" => '·',
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    char::from_u32(u32::from_str_radix(&ent[2..], 16).ok()?)?
                }
                _ if ent.starts_with('#') => char::from_u32(ent[1..].parse().ok()?)?,
                _ => return None,
            };
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn page_title(head: &str) -> Option<String> {
    let i = find_ci(head, "<title")?;
    let after = &head[i..];
    let start = after.find('>')? + 1;
    let end = find_ci(&after[start..], "</title")?;
    let raw = html_unescape(&after[start..start + end]);
    let t: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(120).collect();
    (!t.is_empty()).then_some(t)
}

/// Attributes of every `<tag ...>` in the text (lenient: quoted or bare values).
pub fn tags_named(html: &str, tag: &str) -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut pos = 0;
    let open = format!("<{tag}");
    while let Some(i) = find_ci(&html[pos..], &open) {
        let start = pos + i + open.len();
        let Some(end) = html[start..].find('>') else {
            break;
        };
        let body = &html[start..start + end];
        pos = start + end;
        if !body.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        out.push(parse_attrs(body));
    }
    out
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ks = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let key = s[ks..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                val = s[vs..i.min(b.len())].to_string();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = s[vs..i].to_string();
            }
        }
        if !key.is_empty() {
            attrs.push((key, html_unescape(&val)));
        }
    }
    attrs
}

fn attr<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == k)
        .map(|(_, v)| v.as_str())
}

pub fn base_href(head: &str) -> Option<String> {
    tags_named(head, "base")
        .iter()
        .find_map(|a| attr(a, "href").map(str::to_string))
}

/// Largest size in a `sizes` attribute (`"16x16 32x32"` -> `32`, `"any"` -> `512`).
pub fn sizes_value(s: &str) -> i32 {
    s.split_whitespace()
        .map(|t| {
            if t.eq_ignore_ascii_case("any") {
                512
            } else {
                t.split(['x', 'X'])
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0)
            }
        })
        .max()
        .unwrap_or(0)
}

/// Icons considered per page or manifest; real ones list a dozen at most.
pub const MAX_ICON_LINKS: usize = 64;

/// Icon links of a page with a score (bigger is better), at most `MAX_ICON_LINKS`.
pub fn icon_links(head: &str, base: &str) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    for a in tags_named(head, "link") {
        if out.len() == MAX_ICON_LINKS {
            break;
        }
        let rel = attr(&a, "rel").unwrap_or("").to_ascii_lowercase();
        let touch = rel
            .split_whitespace()
            .any(|r| r == "apple-touch-icon" || r == "apple-touch-icon-precomposed");
        if !touch && !rel.split_whitespace().any(|r| r == "icon") {
            continue;
        }
        let Some(href) = attr(&a, "href").and_then(|h| join_url(base, h)) else {
            continue;
        };
        let ty = attr(&a, "type").unwrap_or("").to_ascii_lowercase();
        let size = attr(&a, "sizes").map(sizes_value).unwrap_or(0);
        let svg = ty.contains("svg")
            || href
                .to_ascii_lowercase()
                .split('?')
                .next()
                .unwrap_or("")
                .ends_with(".svg");
        let score = if touch {
            if size > 0 { size } else { 180 }
        } else if svg {
            300
        } else if size > 0 {
            size
        } else {
            32
        };
        out.push((score, href));
    }
    out
}

pub fn manifest_link(head: &str, base: &str) -> Option<String> {
    tags_named(head, "link").iter().find_map(|a| {
        let rel = attr(a, "rel")?.to_ascii_lowercase();
        if rel.split_whitespace().any(|r| r == "manifest") {
            join_url(base, attr(a, "href")?)
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8">
        <title>
          Example &amp; Co. &#8211; Home
        </title>
        <link rel="stylesheet" href="/s.css">
        <link rel="icon" href="/favicon-32.png" sizes="32x32">
        <link rel=apple-touch-icon href="touch.png">
        <link rel="icon" type="image/svg+xml" href="https://cdn.example.com/i.svg">
        </head><body><link rel="icon" href="/late.png"></body></html>"#;

    #[test]
    fn unescape_bounds_entity_lookahead_in_bytes() {
        assert_eq!(html_unescape("&#000000065;&#0000000065;"), "A&#0000000065;");
        assert_eq!(html_unescape("&あいうえ&amp;"), "&あいうえ&");
        let bare = "&".repeat(64 * 1024);
        assert_eq!(html_unescape(&bare), bare);
    }

    #[test]
    fn parses_pages() {
        let head = head_part(PAGE);
        assert_eq!(page_title(head).as_deref(), Some("Example & Co. – Home"));
        let mut links = icon_links(head, "https://example.com/a/b.html");
        links.sort_by_key(|a| std::cmp::Reverse(a.0));
        assert_eq!(links[0], (300, "https://cdn.example.com/i.svg".to_string()));
        assert_eq!(links[1], (180, "https://example.com/a/touch.png".to_string()));
        assert_eq!(links[2], (32, "https://example.com/favicon-32.png".to_string()));
        assert_eq!(links.len(), 3);
        assert_eq!(sizes_value("16x16 48x48"), 48);
        assert_eq!(
            host_of("https://Www.Example.com:8080/x").as_deref(),
            Some("www.example.com")
        );
        assert_eq!(
            charset_in("text/html; charset=Shift_JIS").as_deref(),
            Some("Shift_JIS")
        );
        assert_eq!(code_page("shift_jis"), Some(932));
    }
}
