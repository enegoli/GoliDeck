//! HTTP(S) URL parsing, SSRF / private-network blocking, and header sanitization.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Parsed HTTP(S) URL components.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Validates that an HTTP header value contains no CR/LF/NUL or other ASCII control characters.
pub fn validate_header_value(value: &str) -> Result<(), &'static str> {
    if value
        .bytes()
        .any(|b| b < 0x20 || b == 0x7f)
    {
        return Err("header contains control characters");
    }
    Ok(())
}

/// Parses an http(s) URL into `(secure, host, port, path)` while rejecting control
/// characters and embedded whitespace that could cause request/header splitting.
pub fn split_url(url: &str) -> Option<(bool, String, u16, String)> {
    let parsed = parse_http_url(url)?;
    Some((parsed.secure, parsed.host, parsed.port, parsed.path))
}

/// Strict parser returning `ParsedUrl`.
pub fn parse_http_url(url: &str) -> Option<ParsedUrl> {
    if url.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let url = url.trim_matches(' ');
    if url.is_empty() || url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    let (secure, rest) = if lower.starts_with("https://") {
        (true, &url[8..])
    } else if lower.starts_with("http://") {
        (false, &url[7..])
    } else {
        return None;
    };
    let rest = rest.split('#').next().unwrap_or("");
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    // Credentials in the URL are stripped (and never sent).
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']')?;
        let after = &authority[end + 1..];
        let port = if after.is_empty() {
            None
        } else {
            let p = after.strip_prefix(':')?.parse::<u16>().ok()?;
            if p == 0 {
                return None;
            }
            Some(p)
        };
        (authority[..=end].to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => {
                let port = p.parse::<u16>().ok()?;
                if port == 0 {
                    return None;
                }
                (h.to_string(), Some(port))
            }
            None => (authority.to_string(), None),
        }
    };
    let bare_host = host.trim_matches(['[', ']']);
    if bare_host.is_empty() || bare_host.contains(['\\', ' ', '\t']) {
        return None;
    }
    let path = if path.starts_with('?') {
        format!("/{path}")
    } else {
        path.to_string()
    };
    Some(ParsedUrl {
        secure,
        host,
        port: port.unwrap_or(if secure { 443 } else { 80 }),
        path,
    })
}

/// Returns true if an IP address is loopback, private, link-local, CGNAT, multicast,
/// or unspecified — i.e., disallowed as an SSRF target for outbound icon/web fetches.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_documentation()
        // 0.0.0.0/8 ("this network")
        || a == 0
        // 100.64.0.0/10 (Carrier-Grade NAT / Tailscale / internal mesh)
        || (a == 100 && (64..=127).contains(&b))
        // 192.0.0.0/24, 198.18.0.0/15 (benchmarking), 240.0.0.0/4 (reserved)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_blocked_ipv4(v4);
    }
    if let Some(v4) = ip.to_ipv4() {
        return is_blocked_ipv4(v4);
    }
    let [seg0, b, c, d, e, f, _, _] = ip.segments();
    let bytes = ip.octets();
    // Local-use NAT64 has no single fixed placement of the translated address.
    if [seg0, b, c] == [0x64, 0xff9b, 1] {
        return true;
    }
    if [seg0, b, c, d, e, f] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_blocked_ipv4(Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]));
    }
    if seg0 == 0x2002 {
        return is_blocked_ipv4(Ipv4Addr::new(bytes[2], bytes[3], bytes[4], bytes[5]));
    }
    // Public addresses are all in 2000::/3. This leaves out loopback, link-local,
    // unique local, multicast, discard-only and everything not assigned yet.
    (seg0 & 0xe000) != 0x2000
        // 2001::/23 protocol assignments (Teredo, benchmarking, ORCHID)
        || (seg0 == 0x2001 && b < 0x200)
        // 2001:db8::/32 and 3fff::/20 documentation
        || (seg0 == 0x2001 && b == 0xdb8)
        || (seg0 == 0x3fff && b < 0x1000)
}

/// Checks whether a URL host is safe for external web/favicon fetches (blocks localhost,
/// `.local`/`.internal`/`.localhost`, single-label intranet hostnames, and non-public IP literals,
/// including octal/hex/decimal integer IP encodings like `0x7f000001` or `2130706433`).
pub fn is_safe_public_host(host: &str) -> bool {
    let bare = host.trim().trim_matches(['[', ']']).trim_end_matches('.');
    if bare.is_empty() {
        return false;
    }
    let lower = bare.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home.arpa")
    {
        return false;
    }
    // Standard IPv4 / IPv6 literal.
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return !is_blocked_ip(ip);
    }
    // Reject shorthand/numeric IPv4 notations (e.g. "2130706433", "0x7f000001", "127.1", "0177.0.0.1")
    // that OS resolvers (WinHTTP / getaddrinfo) accept as loopback/private IPs.
    if looks_like_numeric_ipv4(bare) {
        return false;
    }
    // Single-label hostnames (e.g. "intranet", "metadata", "fileserver") resolve on local LAN/NetBIOS.
    if !bare.contains('.') {
        return false;
    }
    // Validate DNS label characters.
    bare.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn looks_like_numeric_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    parts.iter().all(|p| {
        if let Some(hex) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
        }
    })
}

/// Validates an outbound HTTP(S) URL against SSRF and request-splitting rules.
pub fn validate_public_http_url(url: &str) -> Result<ParsedUrl, &'static str> {
    let parsed = parse_http_url(url).ok_or("not a valid http(s) URL")?;
    if !is_safe_public_host(&parsed.host) {
        return Err("host is not a public internet host");
    }
    Ok(parsed)
}

/// Verifies that a URL (e.g., `final_url` after redirects) stays on `expected_host`
/// (case-insensitive) and optionally enforces HTTPS.
pub fn is_expected_host(url: &str, expected_host: &str, require_https: bool) -> bool {
    let Some(parsed) = parse_http_url(url) else {
        return false;
    };
    if require_https && !parsed.secure {
        return false;
    }
    parsed
        .host
        .trim_matches(['[', ']'])
        .eq_ignore_ascii_case(expected_host)
}

/// Longest address taken from a page. Without a limit, a page that combines one huge
/// `<base>` with many links would make each of them just as huge.
const MAX_LINK_LEN: usize = 8 * 1024;

/// Resolves a link found on a page against the page's URL.
pub fn join_url(base: &str, href: &str) -> Option<String> {
    resolve_link(base, href).filter(|url| url.len() <= MAX_LINK_LEN)
}

fn resolve_link(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.len() > MAX_LINK_LEN
        || href.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || href.to_ascii_lowercase().starts_with("data:")
        || href.to_ascii_lowercase().starts_with("javascript:")
    {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(href.to_string());
    }
    let (secure, host, port, path) = split_url(base)?;
    let scheme = if secure { "https" } else { "http" };
    let default_port = if secure { 443 } else { 80 };
    let origin = if port == default_port {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    };
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    if href.starts_with('?') {
        let p = path.split('?').next().unwrap_or("/");
        return Some(format!("{origin}{p}{href}"));
    }
    let p = path.split('?').next().unwrap_or("/");
    let dir = &p[..p.rfind('/').map(|i| i + 1).unwrap_or(1)];
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in href.split('/') {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    Some(format!("{origin}/{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_parsing_and_joining() {
        assert_eq!(
            split_url("https://example.com"),
            Some((true, "example.com".into(), 443, "/".into()))
        );
        assert_eq!(
            split_url("http://a.b:8080/x?y#z"),
            Some((false, "a.b".into(), 8080, "/x?y".into()))
        );
        assert_eq!(
            split_url("https://u:p@h.com/"),
            Some((true, "h.com".into(), 443, "/".into()))
        );
        assert!(split_url("ftp://x.com").is_none());
        assert!(split_url("https://example.com/a\r\nX-Injected: 1").is_none());
        assert_eq!(
            join_url("https://a.com/b/c.html", "/f.ico").as_deref(),
            Some("https://a.com/f.ico")
        );
        assert_eq!(
            join_url("https://a.com/b/c.html", "f.png").as_deref(),
            Some("https://a.com/b/f.png")
        );
        assert_eq!(
            join_url("https://a.com/b/c/", "../f.png").as_deref(),
            Some("https://a.com/b/f.png")
        );
        assert_eq!(
            join_url("https://a.com/", "//cdn.x/f.png").as_deref(),
            Some("https://cdn.x/f.png")
        );
        assert_eq!(join_url("https://a.com/", "data:image/png;base64,xx"), None);
        assert_eq!(join_url("https://a.com/", "JAVASCRIPT:alert(1)"), None);
    }

    #[test]
    fn ssrf_blocks_private_and_loopback() {
        assert!(validate_public_http_url("https://example.com/icon.png").is_ok());
        assert!(validate_public_http_url("https://api.iconify.design/collections").is_ok());
        for blocked in [
            "http://localhost/admin",
            "http://sub.localhost/a",
            "http://127.0.0.1/secret",
            "http://127.1/secret",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://0177.0.0.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/",
            "http://172.16.5.4/",
            "http://192.168.1.1/",
            "http://100.64.0.1/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://intranet/api",
            "http://printer.local/",
            "http://0.0.0.0/",
        ] {
            assert!(
                validate_public_http_url(blocked).is_err(),
                "expected blocked: {blocked}"
            );
        }
    }

    #[test]
    fn header_validation_blocks_crlf() {
        assert!(validate_header_value("image/*,*/*;q=0.5").is_ok());
        assert!(validate_header_value("text/html\r\nEvil: yes").is_err());
        assert!(validate_header_value("text/html\n").is_err());
        assert!(validate_header_value("text/html\0").is_err());
    }

    #[test]
    fn expected_host_enforces_host_and_https() {
        assert!(is_expected_host(
            "https://api.iconify.design/mdi.json",
            "api.iconify.design",
            true
        ));
        assert!(!is_expected_host(
            "http://api.iconify.design/mdi.json",
            "api.iconify.design",
            true
        ));
        assert!(!is_expected_host(
            "https://evil.example/mdi.json",
            "api.iconify.design",
            true
        ));
    }
}
