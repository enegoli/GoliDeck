//! Tier 3 security regression test suite for `golideck-core`.
//!
//! Runs with zero Win32 calls and zero live-OS probing; all file tests use isolated temp directories.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use golideck_core::config::Config;
use golideck_core::fs_util::{backup_unreadable_config, write_atomic};
use golideck_core::html::{base_href, icon_links};
use golideck_core::paths::DataPaths;
use golideck_core::security::cida::parse_cida;
use golideck_core::security::cmd::{
    image_bytes, is_batch_script_path, is_safe_argument_program, is_safe_drop_target_path, quote_arg,
};
use golideck_core::security::log::sanitize_log_message;
use golideck_core::security::path::{is_safe_single_name, safe_relative};
use golideck_core::security::url::{
    is_blocked_ip, is_expected_host, join_url, split_url, validate_header_value,
    validate_public_http_url,
};
use golideck_core::vector::render_svg;

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "golideck-sec-reg-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn regression_path_traversal_and_skin_lookup() {
    let root = make_temp_dir("skin");
    let data = root.join("data");
    let bundled = root.join("bundled");
    let good_skin = data.join("skins").join("clean-theme");
    let escaped_skin = root.join("escaped");
    fs::create_dir_all(&good_skin).unwrap();
    fs::create_dir_all(&escaped_skin).unwrap();
    fs::write(good_skin.join("background.ini"), "[Background]\n").unwrap();
    fs::write(escaped_skin.join("background.ini"), "[Background]\n").unwrap();

    let paths = DataPaths::new(data.clone(), bundled);
    assert_eq!(paths.find_skin_dir("clean-theme"), Some(good_skin));

    for malicious in [
        "..",
        "../escaped",
        "..\\..\\escaped",
        "skins/clean-theme",
        "C:\\Windows",
        "CON",
        "NUL.txt",
        "clean-theme.",
        "clean\0theme",
        "clean\ntheme",
    ] {
        assert!(!is_safe_single_name(malicious), "must reject: {malicious:?}");
        assert_eq!(
            paths.find_skin_dir(malicious),
            None,
            "find_skin_dir must reject: {malicious:?}"
        );
    }

    let base = Path::new("C:\\GoliDeck\\skins\\good");
    assert!(safe_relative(base, "..\\..\\secret.png").is_none());
    assert!(safe_relative(base, "sub/../../secret.png").is_none());
    assert!(safe_relative(base, "C:\\Windows\\system.ini").is_none());
    assert!(safe_relative(base, "sub\\CON.png").is_none());
    assert_eq!(
        safe_relative(base, "assets\\bg.png"),
        Some(base.join("assets").join("bg.png"))
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn regression_ssrf_and_crlf_and_host_pinning() {
    // Public URLs pass static check.
    assert!(validate_public_http_url("https://example.com/favicon.ico").is_ok());
    assert!(validate_public_http_url("https://api.iconify.design/lucide.json").is_ok());

    // Loopback, private, link-local, metadata, alternate numeric IP encodings, control chars fail.
    for blocked in [
        "http://127.0.0.1/",
        "http://127.0.0.1:8080/admin",
        "http://127.1/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://169.254.169.254/latest/meta-data/",
        "http://10.20.30.40/",
        "http://172.16.0.1/",
        "http://192.168.100.1/",
        "http://localhost/",
        "http://sub.localhost/",
        "http://device.local/",
        "https://example.com/path\r\nX-Evil: 1",
        "https://example.com/path\n",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
    ] {
        assert!(
            validate_public_http_url(blocked).is_err(),
            "SSRF/URL check must reject: {blocked:?}"
        );
    }

    assert!(split_url("https://example.com/\r\nInjected: 1").is_none());
    assert!(validate_header_value("image/png\r\nCookie: a=b").is_err());
    assert!(validate_header_value("image/png\0").is_err());

    // Resolved DNS IP checks.
    assert!(is_blocked_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
    assert!(is_blocked_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
    assert!(is_blocked_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
    assert!(is_blocked_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1))));
    assert!(is_blocked_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    assert!(!is_blocked_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));

    // Iconify host pinning.
    assert!(is_expected_host(
        "https://api.iconify.design/lucide/home.svg",
        "api.iconify.design",
        true
    ));
    assert!(!is_expected_host(
        "http://api.iconify.design/lucide/home.svg",
        "api.iconify.design",
        true
    ));
    assert!(!is_expected_host(
        "https://api.iconify.design.evil.com/lucide/home.svg",
        "api.iconify.design",
        true
    ));
}

#[test]
fn regression_translated_addresses() {
    for address in [
        "192.0.0.1",
        "64:ff9b::10.0.0.1",
        "64:ff9b:1::192.168.0.1",
        "2002:7f00:1::1",
        // Teredo carries an IPv4 address too. The others have no public host.
        "2001:0:7f00:1::1",
        "2001:db8::1",
        "3fff::1",
        "100::1",
        "5f00::1",
        "::",
        "::1",
        "fe80::1",
        "fec0::1",
        "fd00::1",
        "ff02::1",
    ] {
        assert!(is_blocked_ip(address.parse().unwrap()), "{address}");
    }
    for address in [
        "64:ff9b::8.8.8.8",
        "2002:808:808::1",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "2a00:1450:4001:81b::200e",
        "3ffe::1",
    ] {
        assert!(!is_blocked_ip(address.parse().unwrap()), "{address}");
    }
}

/// A page can combine one long base address with many links. The candidates kept in
/// memory must stay far below the size of the page limit multiplied by itself.
#[test]
fn hostile_pages_cannot_multiply_icon_addresses() {
    let base = format!("https://example.com/{}/", "a".repeat(200 * 1024));
    let head = format!(
        "<base href=\"{base}\">{}",
        "<link rel=icon href=i.png>".repeat(8 * 1024)
    );
    let base = base_href(&head).and_then(|b| join_url("https://example.com/", &b));
    let base = base.unwrap_or_else(|| "https://example.com/".into());
    let links = icon_links(&head, &base);
    let kept: usize = links.iter().map(|(_, url)| url.len()).sum();
    assert!(!links.is_empty() && links.len() <= 64, "{} links", links.len());
    assert!(kept <= 512 * 1024, "{kept} bytes");

    let long = "a".repeat(64 * 1024);
    assert!(join_url("https://example.com/", &long).is_none());
    assert!(join_url("https://example.com/", &format!("https://example.com/{long}")).is_none());
    // Long but ordinary addresses still work.
    let usual = format!("https://example.com/?q={}", "a".repeat(4000));
    assert_eq!(join_url("https://example.com/", &usual).as_deref(), Some(usual.as_str()));
}

#[test]
fn regression_batch_drop_injection_and_arg_quoting() {
    for dangerous in [
        "run.bat.",
        "run.bat::$DATA",
        "\"run.bat\"",
        "RUN.BAT",
        "run.cmd",
        r"C:\tools\run.CMD. :stream.exe",
        r"C:\Scripts\build.bat",
        r"C:\Scripts\BUILD.BAT",
        r"C:\Scripts\deploy.cmd",
        r"C:\Scripts\DEPLOY.CMD",
    ] {
        assert!(is_batch_script_path(dangerous));
        assert!(!is_safe_drop_target_path(dangerous));
    }

    assert!(is_safe_drop_target_path(r"C:\Program Files\App\app.exe"));
    assert!(is_safe_argument_program(r"C:\Program Files\App\app.exe"));
    for path in ["cmd.exe", r"C:\Windows\System32\CMD.EXE", "tool.lnk", "cmd.exe. ", "tool.bat:foo.exe"] {
        assert!(!is_safe_argument_program(path), "{path}");
    }
    assert!(!is_safe_drop_target_path(""));
    assert!(!is_safe_drop_target_path("C:\\app.exe\0.txt"));

    // NUL bytes are stripped; CR/spaces/quotes are safely quoted.
    assert!(!quote_arg("foo\0bar").contains('\0'));
    assert_eq!(quote_arg("line1\rline2"), "\"line1\rline2\"");
    assert_eq!(quote_arg(r#"a"b c"#), r#""a\"b c""#);
    assert_eq!(image_bytes(u32::MAX, 2), None);
}

#[test]
fn huge_finite_coordinates_do_not_panic() {
    let mut parts = Vec::new();
    for i in 0..20 {
        match i {
            0 | 12 => parts.push("M-3e38 -3e38L3e38 3e38Z".into()),
            6 => parts.push("M3e38 -3e38L-3e38 3e38Z".into()),
            _ => {}
        }
        let x = (i * 37) % 250;
        parts.push(format!("M{x} 0V256H{}V0Z", x + 2));
    }
    let svg = format!(r#"<svg viewBox="0 0 256 256"><path d="{}"/></svg>"#, parts.join(" "));
    for px in [32, 64, 128, 256] {
        assert!(render_svg(&svg, px, None).is_some());
    }
}

#[test]
#[ignore = "extended SVG regression; run in release mode"]
fn shuffled_svg_coordinates() {
    let mut seed = 42u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as usize
    };
    for i in 0..3000 {
        let mut parts = Vec::new();
        for _ in 0..20 {
            let x = next() % 250;
            parts.push(format!("M{x} 0V256H{}V0Z", x + 2));
        }
        for j in 0..=i % 12 {
            let diagonal = if j % 2 == 0 { "M-3e38 -3e38L3e38 3e38Z" } else { "M3e38 -3e38L-3e38 3e38Z" };
            parts.insert(next() % (parts.len() + 1), diagonal.into());
        }
        let svg = format!(r#"<svg viewBox="0 0 256 256"><path d="{}"/></svg>"#, parts.join(" "));
        assert!(render_svg(&svg, 256, None).is_some());
    }
}

#[test]
fn regression_svg_multibyte_color_and_dos_caps() {
    // Non-ASCII hex color used to panic on UTF-8 char boundary slicing.
    let multibyte = r##"<svg viewBox="0 0 24 24"><rect width="24" height="24" fill="#ああ" stroke="#日本語"/></svg>"##;
    let rendered = render_svg(multibyte, 32, Some([255, 255, 255]));
    assert!(rendered.is_some());

    // Deeply nested groups must terminate cleanly without stack overflow.
    let mut deep = String::from(r##"<svg viewBox="0 0 24 24">"##);
    for _ in 0..300 {
        deep.push_str(r##"<g transform="translate(0,0)">"##);
    }
    deep.push_str(r##"<circle cx="12" cy="12" r="5" fill="#fff"/>"##);
    for _ in 0..300 {
        deep.push_str("</g>");
    }
    deep.push_str("</svg>");
    let _ = render_svg(&deep, 32, Some([255, 255, 255]));

    // Massive path vertex count & NaN/Infinity transforms must be bounded and never panic.
    let mut giant_path = String::from(r##"<svg viewBox="0 0 24 24"><path fill="#fff" d="M0 0"##);
    for i in 0..50_000 {
        giant_path.push_str(&format!(" L{} {}", i % 24, (i * 7) % 24));
    }
    giant_path.push_str(r##" Z"/></svg>"##);
    let _ = render_svg(&giant_path, 32, Some([255, 255, 255]));

    let huge_transform = r##"<svg viewBox="0 0 24 24"><g transform="scale(1e308,1e308)"><rect width="24" height="24" fill="#fff"/></g></svg>"##;
    let _ = render_svg(huge_transform, 32, Some([255, 255, 255]));
}

#[test]
fn regression_cida_malformed_buffers() {
    assert!(parse_cida(&[]).is_none());
    assert!(parse_cida(&[0u8; 4]).is_none());

    // Parent offset points out of bounds.
    let mut bad_parent = Vec::new();
    bad_parent.extend_from_slice(&0u32.to_le_bytes());
    bad_parent.extend_from_slice(&999u32.to_le_bytes());
    assert!(parse_cida(&bad_parent).is_none());

    // Circular / truncated ITEMIDLIST with cb = 1.
    let mut bad_cb = Vec::new();
    bad_cb.extend_from_slice(&1u32.to_le_bytes());
    bad_cb.extend_from_slice(&12u32.to_le_bytes());
    bad_cb.extend_from_slice(&14u32.to_le_bytes());
    bad_cb.extend_from_slice(&0u16.to_le_bytes());
    bad_cb.extend_from_slice(&1u16.to_le_bytes());
    bad_cb.extend_from_slice(&0u16.to_le_bytes());
    assert!(parse_cida(&bad_cb).is_none());
}

#[test]
fn failed_config_load_preserves_previous_backups_and_original_bytes() {
    let dir = make_temp_dir("recovery");
    let path = dir.join("config.toml");
    assert!(backup_unreadable_config(&path).is_err());
    fs::write(&path, b"invalid = [").unwrap();
    assert!(Config::load_from(&path).is_err());
    let first = backup_unreadable_config(&path).unwrap();
    assert_eq!(first, dir.join("config.toml.bad"));
    fs::write(&path, b"\xff").unwrap();
    let second = backup_unreadable_config(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"\xff");
    Config::default().save_to(&path).unwrap();
    assert_eq!(fs::read(first).unwrap(), b"invalid = [");
    assert_eq!(fs::read(second).unwrap(), b"\xff");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn regression_atomic_write_and_log_sanitization() {
    let dir = make_temp_dir("atomic");
    let target = dir.join("config.toml");

    write_atomic(&target, b"version = 1\n").expect("initial atomic write");
    assert_eq!(fs::read(&target).unwrap(), b"version = 1\n");

    write_atomic(&target, b"version = 2\n").expect("overwrite atomic write");
    assert_eq!(fs::read(&target).unwrap(), b"version = 2\n");

    // No leftover temp files in directory.
    let entries: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(entries.len(), 1, "temp files must be cleaned up");

    let sanitized = sanitize_log_message("line1\r\nFAKE [INFO] injected\t\x1b[31m\0end");
    assert!(!sanitized.contains('\r'));
    assert!(!sanitized.contains('\n'));
    assert!(!sanitized.contains('\0'));
    assert!(!sanitized.contains('\x1b'));

    let _ = fs::remove_dir_all(&dir);
}

/// Some viewers break lines at U+2028/2029 and reorder text at directional overrides.
#[test]
fn log_lines_cannot_be_split_or_reordered_by_unicode() {
    let hostile = "a\u{2028}b\u{2029}c\u{202E}d\u{2066}e\u{2069}f\u{200E}g\u{061C}h";
    assert_eq!(sanitize_log_message(hostile), "a?b?c?d?e?f?g?h");
    assert_eq!(sanitize_log_message("設定 – ok 👍"), "設定 – ok 👍");
}
