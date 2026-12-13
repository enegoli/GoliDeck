//! XML tag tokenizer, SVG attribute/color/transform/number parsers, and gradient extractor.

use std::collections::HashMap;

use super::{Cap, Matrix, Paint, Style};

/// Upper bound on tokenized XML tags to guard against SVG DoS payloads.
pub(crate) const MAX_XML_TOKENS: usize = 20_000;

#[derive(PartialEq, Debug)]
pub(crate) enum TagKind {
    Open,
    Close,
    Empty,
}

#[derive(Debug)]
pub(crate) struct Tag {
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) kind: TagKind,
}

impl Tag {
    pub(crate) fn get(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.bytes().take(10).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16)
                .ok()
                .and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Splits XML into tags (text, comments and declarations are dropped).
pub(crate) fn tokenize(src: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() && tags.len() < MAX_XML_TOKENS {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map(|e| e + 3).unwrap_or(rest.len());
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            i += rest.find("]]>").map(|e| e + 3).unwrap_or(rest.len());
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            i += rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
            continue;
        }
        // Find the end of the tag, skipping quoted attribute values.
        let mut j = 1;
        let mut quote = 0u8;
        let rb = rest.as_bytes();
        while j < rb.len() {
            let c = rb[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &rest[1..j.min(rest.len())];
        i += j + 1;
        let (kind, inner) = if let Some(n) = inner.strip_prefix('/') {
            (TagKind::Close, n)
        } else if let Some(n) = inner.strip_suffix('/') {
            (TagKind::Empty, n)
        } else {
            (TagKind::Open, inner)
        };
        let inner = inner.trim();
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_string();
        // Namespaced names ("svg:path") count by their local part.
        let name = name.rsplit(':').next().unwrap_or("").to_string();
        let mut attrs = Vec::new();
        let mut s = inner[name_end..].trim_start();
        while !s.is_empty() {
            let Some(eq) = s.find('=') else { break };
            let key = s[..eq].trim().to_string();
            let after = s[eq + 1..].trim_start();
            let Some(q) = after.chars().next() else {
                break;
            };
            if q != '"' && q != '\'' {
                break;
            }
            let Some(end) = after[1..].find(q) else { break };
            attrs.push((
                key.rsplit(':').next().unwrap_or("").to_string(),
                unescape(&after[1..1 + end]),
            ));
            s = after[1 + end + 1..].trim_start();
        }
        tags.push(Tag { name, attrs, kind });
    }
    tags
}

fn named_color(n: &str) -> Option<[u8; 3]> {
    Some(match n {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        "gray" | "grey" => [128, 128, 128],
        "silver" => [192, 192, 192],
        "navy" => [0, 0, 128],
        "teal" => [0, 128, 128],
        "maroon" => [128, 0, 0],
        "olive" => [128, 128, 0],
        "aqua" | "cyan" => [0, 255, 255],
        "fuchsia" | "magenta" => [255, 0, 255],
        "darkgray" | "darkgrey" => [169, 169, 169],
        "lightgray" | "lightgrey" => [211, 211, 211],
        "gold" => [255, 215, 0],
        "pink" => [255, 192, 203],
        "brown" => [165, 42, 42],
        _ => return None,
    })
}

pub(crate) fn parse_color_value(v: &str) -> Option<[u8; 3]> {
    let v = v.trim();
    if let Some(h) = v.strip_prefix('#') {
        let h = h.trim();
        if !h.is_ascii() {
            return None;
        }
        let hex = |s: &str| u8::from_str_radix(s, 16).ok();
        return match h.len() {
            3 | 4 => {
                let d: Vec<u8> = h
                    .chars()
                    .take(3)
                    .filter_map(|c| hex(&c.to_string()))
                    .collect();
                (d.len() == 3).then(|| [d[0] * 17, d[1] * 17, d[2] * 17])
            }
            6 | 8 => Some([hex(&h[0..2])?, hex(&h[2..4])?, hex(&h[4..6])?]),
            _ => None,
        };
    }
    let lower = v.to_ascii_lowercase();
    if let Some(args) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
    {
        let parts: Vec<&str> = args
            .trim_end_matches(')')
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() >= 3 {
            let ch = |s: &str| -> Option<u8> {
                if let Some(p) = s.strip_suffix('%') {
                    p.parse::<f32>()
                        .ok()
                        .map(|x| (x * 2.55).round().clamp(0.0, 255.0) as u8)
                } else {
                    s.parse::<f32>()
                        .ok()
                        .map(|x| x.round().clamp(0.0, 255.0) as u8)
                }
            };
            return Some([ch(parts[0])?, ch(parts[1])?, ch(parts[2])?]);
        }
        return None;
    }
    named_color(&lower)
}

fn parse_paint(v: &str, gradients: &HashMap<String, [u8; 3]>) -> Option<Paint> {
    let v = v.trim();
    let lower = v.to_ascii_lowercase();
    if lower == "none" || lower == "transparent" {
        return Some(Paint::None);
    }
    if lower == "currentcolor" {
        return Some(Paint::Current);
    }
    if lower.starts_with("url(") {
        let id = v[4..]
            .split(')')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['"', '\''])
            .trim_start_matches('#');
        if let Some(c) = gradients.get(id) {
            return Some(Paint::Color(*c));
        }
        let after = v.split(')').nth(1).unwrap_or("").trim();
        return Some(
            parse_color_value(after)
                .map(Paint::Color)
                .unwrap_or(Paint::None),
        );
    }
    parse_color_value(v).map(Paint::Color)
}

/// Leading number of a length (`"24px"` -> `24`).
pub(crate) fn parse_len(v: &str) -> Option<f32> {
    let v = v.trim();
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(v.len());
    v[..end].parse::<f32>().ok().filter(|x| x.is_finite())
}

fn parse_opacity(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite())
            .map(|x| (x / 100.0).clamp(0.0, 1.0));
    }
    v.parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
        .map(|x| x.clamp(0.0, 1.0))
}

/// Number scanner for path data and lists (`"1.5.5-2e3"` = `1.5`, `.5`, `-2e3`).
pub(crate) struct Nums<'a> {
    pub(crate) s: &'a [u8],
    pub(crate) i: usize,
}

impl<'a> Nums<'a> {
    pub(crate) fn new(s: &'a str) -> Self {
        Nums {
            s: s.as_bytes(),
            i: 0,
        }
    }
    fn skip_sep(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',')
        {
            self.i += 1;
        }
    }
    pub(crate) fn peek(&mut self) -> Option<u8> {
        self.skip_sep();
        self.s.get(self.i).copied()
    }
    pub(crate) fn at_number(&mut self) -> bool {
        matches!(
            self.peek(),
            Some(c) if c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.'
        )
    }
    pub(crate) fn number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.i;
        let s = self.s;
        let mut j = self.i;
        if j < s.len() && (s[j] == b'-' || s[j] == b'+') {
            j += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while j < s.len() {
            match s[j] {
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                _ => break,
            }
            j += 1;
        }
        if !digits {
            return None;
        }
        if j < s.len() && (s[j] == b'e' || s[j] == b'E') {
            let mut k = j + 1;
            if k < s.len() && (s[k] == b'-' || s[k] == b'+') {
                k += 1;
            }
            if k < s.len() && s[k].is_ascii_digit() {
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                j = k;
            }
        }
        self.i = j;
        std::str::from_utf8(&s[start..j])
            .ok()?
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite())
    }
    /// Arc flags may be written without separators (`"a1 1 0 011 1"`).
    pub(crate) fn flag(&mut self) -> Option<bool> {
        match self.peek()? {
            b'0' => {
                self.i += 1;
                Some(false)
            }
            b'1' => {
                self.i += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

fn parse_transform(v: &str) -> Matrix {
    let mut m = Matrix::IDENTITY;
    let mut rest = v.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let args: Vec<f32> = {
            let mut n = Nums::new(&rest[open + 1..open + close]);
            let mut v = Vec::new();
            while let Some(x) = n.number() {
                v.push(x);
            }
            v
        };
        let a = |i: usize| args.get(i).copied().unwrap_or(0.0);
        let t = match name.as_str() {
            "matrix" if args.len() >= 6 => Matrix {
                a: a(0),
                b: a(1),
                c: a(2),
                d: a(3),
                e: a(4),
                f: a(5),
            },
            "translate" => Matrix {
                e: a(0),
                f: a(1),
                ..Matrix::IDENTITY
            },
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Matrix {
                    a: sx,
                    d: sy,
                    ..Matrix::IDENTITY
                }
            }
            "rotate" => {
                let (s, c) = a(0).to_radians().sin_cos();
                let r = Matrix {
                    a: c,
                    b: s,
                    c: -s,
                    d: c,
                    e: 0.0,
                    f: 0.0,
                };
                if args.len() >= 3 {
                    let to = Matrix {
                        e: a(1),
                        f: a(2),
                        ..Matrix::IDENTITY
                    };
                    let back = Matrix {
                        e: -a(1),
                        f: -a(2),
                        ..Matrix::IDENTITY
                    };
                    to.then(&r).then(&back)
                } else {
                    r
                }
            }
            "skewx" => Matrix {
                c: a(0).to_radians().tan(),
                ..Matrix::IDENTITY
            },
            "skewy" => Matrix {
                b: a(0).to_radians().tan(),
                ..Matrix::IDENTITY
            },
            _ => Matrix::IDENTITY,
        };
        m = m.then(&t);
        rest = &rest[open + close + 1..];
    }
    m
}

impl Style {
    fn set(&mut self, key: &str, v: &str, gradients: &HashMap<String, [u8; 3]>) {
        match key {
            "fill" => {
                if let Some(p) = parse_paint(v, gradients) {
                    self.fill = p;
                }
            }
            "stroke" => {
                if let Some(p) = parse_paint(v, gradients) {
                    self.stroke = p;
                }
            }
            "fill-opacity" => self.fill_opacity = parse_opacity(v).unwrap_or(self.fill_opacity),
            "stroke-opacity" => {
                self.stroke_opacity = parse_opacity(v).unwrap_or(self.stroke_opacity)
            }
            "stroke-width" => {
                if let Some(w) = parse_len(v) {
                    self.stroke_width = w.max(0.0);
                }
            }
            "stroke-linecap" => {
                self.cap = match v.trim() {
                    "round" => Cap::Round,
                    "square" => Cap::Square,
                    _ => Cap::Butt,
                }
            }
            "fill-rule" => self.even_odd = v.trim() == "evenodd",
            "display" if v.trim() == "none" => self.hidden = true,
            "visibility" if matches!(v.trim(), "hidden" | "collapse") => self.hidden = true,
            _ => {}
        }
    }

    /// Style of a child element: inherits everything but opacity, which multiplies.
    pub(crate) fn child(&self, tag: &Tag, gradients: &HashMap<String, [u8; 3]>) -> Style {
        let mut s = self.clone();
        for (k, v) in &tag.attrs {
            match k.as_str() {
                "opacity" => s.opacity *= parse_opacity(v).unwrap_or(1.0),
                "transform" => s.xf = s.xf.then(&parse_transform(v)),
                "style" => {}
                _ => s.set(k, v, gradients),
            }
        }
        if let Some(css) = tag.get("style") {
            for decl in css.split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    let (k, v) = (k.trim(), v.trim().trim_end_matches("!important").trim());
                    if k == "opacity" {
                        s.opacity *= parse_opacity(v).unwrap_or(1.0);
                    } else {
                        s.set(k, v, gradients);
                    }
                }
            }
        }
        s
    }
}

/// Average colors of the gradients, by id.
pub(crate) fn gradient_colors(tags: &[Tag]) -> HashMap<String, [u8; 3]> {
    let mut map = HashMap::new();
    let mut cur: Option<(String, Vec<[u8; 3]>)> = None;
    for t in tags {
        let grad = matches!(t.name.as_str(), "linearGradient" | "radialGradient");
        if grad && t.kind != TagKind::Close {
            let id = t.get("id").unwrap_or("").to_string();
            if t.kind == TagKind::Empty {
                continue;
            }
            cur = Some((id, Vec::new()));
        } else if grad && t.kind == TagKind::Close {
            if let Some((id, stops)) = cur.take()
                && !stops.is_empty() && !id.is_empty() {
                    let n = stops.len() as u32;
                    let avg =
                        |k: usize| (stops.iter().map(|s| s[k] as u32).sum::<u32>() / n) as u8;
                    map.insert(id, [avg(0), avg(1), avg(2)]);
                }
        } else if t.name == "stop"
            && let Some((_, stops)) = &mut cur {
                let mut color = t.get("stop-color").and_then(parse_color_value);
                if let Some(css) = t.get("style") {
                    for decl in css.split(';') {
                        if let Some((k, v)) = decl.split_once(':')
                            && k.trim() == "stop-color" {
                                color = parse_color_value(v).or(color);
                            }
                    }
                }
                stops.push(color.unwrap_or([0, 0, 0]));
            }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_bounds_entity_lookahead_in_bytes() {
        assert_eq!(unescape("&#0000065;&#00000065;"), "A&#00000065;");
        assert_eq!(unescape("&1あいう&amp;"), "&1あいう&");
        let bare = "&".repeat(64 * 1024);
        assert_eq!(unescape(&bare), bare);
    }
}
