//! Command-line splitting, argument quoting, safe drop-target checks, and small string utilities.

use std::path::Path;

/// Largest image side accepted from files and the shell; bigger ones are scaled down
/// or rejected, so a huge picture cannot exhaust memory or overflow size arithmetic.
pub const MAX_IMAGE_SIDE: u32 = 4096;

/// Byte size of a 32-bit RGBA/BGRA image if both dimensions are within `MAX_IMAGE_SIDE`.
pub fn image_bytes(w: u32, h: u32) -> Option<usize> {
    if w == 0 || h == 0 || w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
        return None;
    }
    (w as usize).checked_mul(h as usize)?.checked_mul(4)
}

/// Lower-case file name of a path (`"C:\\x\\Foo.EXE"` -> `"foo.exe"`).
pub fn file_name_lower(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Last component of a path (`"C:\\x\\Foo"` -> `Some("Foo")`); `None` for empty paths and drive roots.
pub fn file_name_of(p: &str) -> Option<String> {
    let p = p.trim().trim_end_matches(['\\', '/']);
    let n = p.rsplit(['\\', '/']).next()?;
    if n.is_empty() || n.ends_with(':') {
        None
    } else {
        Some(n.to_string())
    }
}

/// Splits a command line into `(program, args)`:
/// `"C:\Program Files\x.exe" -a` -> (`C:\Program Files\x.exe`, `-a`), `cmd /k dir` -> (`cmd`, `/k dir`).
pub fn split_command(s: &str) -> (String, String) {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return (rest[..end].to_string(), rest[end + 1..].trim().to_string());
        }
        return (rest.to_string(), String::new());
    }
    match s.find(char::is_whitespace) {
        Some(i) => (s[..i].to_string(), s[i..].trim().to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// Simple non-cryptographic hash (FNV-1a), used for cache file names.
pub fn hash64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Makes a string safe to use as a file name.
pub fn safe_file_name(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let out = out.trim_matches('.').to_string();
    if out.is_empty() {
        format!("x{:x}", hash64(s))
    } else {
        out
    }
}

/// Quotes a command-line argument so that `CommandLineToArgvW` (and the Windows C runtime)
/// parses it back as exactly one argument. Strips NUL bytes defensively.
pub fn quote_arg(s: &str) -> String {
    let cleaned: std::borrow::Cow<'_, str> = if s.contains('\0') {
        std::borrow::Cow::Owned(s.replace('\0', ""))
    } else {
        std::borrow::Cow::Borrowed(s)
    };
    let s = cleaned.as_ref();
    if !s.is_empty()
        && !s.contains([' ', '\t', '\n', '\r', '"'])
        && !s.chars().any(|c| c.is_control())
    {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut slashes = 0usize;
    for c in s.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        // Backslashes are literal unless they precede a double quote.
        let n = if c == '"' { slashes * 2 + 1 } else { slashes };
        out.extend(std::iter::repeat_n('\\', n));
        out.push(c);
        slashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Returns true if an executable extension is safe to receive dropped file paths as arguments.
///
/// `.bat` and `.cmd` are deliberately excluded because `cmd.exe` interprets shell
/// metacharacters (`&`, `|`, `%`, `^`, `!`) even inside double quotes (BatBadBut).
pub fn is_safe_drop_target_path(target: &str) -> bool {
    let ext = Path::new(target.trim())
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("exe" | "com" | "lnk"))
}

/// Returns true if `ext` is a batch/script extension that would invoke `cmd.exe` parsing.
pub fn is_batch_script_path(target: &str) -> bool {
    let ext = Path::new(target.trim())
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("bat" | "cmd"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_names() {
        assert_eq!(split_command("cmd /k dir"), ("cmd".into(), "/k dir".into()));
        assert_eq!(
            split_command("\"C:\\a b\\x.exe\" -q"),
            ("C:\\a b\\x.exe".into(), "-q".into())
        );
        assert_eq!(
            split_command("ms-settings:"),
            ("ms-settings:".into(), String::new())
        );
        assert_eq!(file_name_of("C:\\x\\Foo\\"), Some("Foo".into()));
        assert_eq!(file_name_of("D:\\"), None);
        assert_eq!(safe_file_name("www.example.com"), "www.example.com");
        assert_eq!(safe_file_name("a/b:c"), "a_b_c");
    }

    #[test]
    fn quote_arg_handles_special_chars_and_nuls() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("a\rb"), "\"a\rb\"");
        assert_eq!(quote_arg(r"C:\dir with space\"), r#""C:\dir with space\\""#);
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_arg("abc\0def"), "abcdef");
    }

    #[test]
    fn drop_target_blocks_batch_scripts() {
        assert!(is_safe_drop_target_path(r"C:\Program Files\App\app.exe"));
        assert!(is_safe_drop_target_path(r"C:\Links\editor.lnk"));
        assert!(!is_safe_drop_target_path(r"C:\Scripts\run.bat"));
        assert!(!is_safe_drop_target_path(r"C:\Scripts\run.CMD"));
        assert!(is_batch_script_path(r"C:\Scripts\run.bat"));
        assert!(is_batch_script_path(r"C:\Scripts\run.CMD"));
    }

    #[test]
    fn image_bytes_bounds() {
        assert_eq!(image_bytes(0, 10), None);
        assert_eq!(image_bytes(4097, 10), None);
        assert_eq!(image_bytes(64, 64), Some(64 * 64 * 4));
        assert_eq!(image_bytes(4096, 4096), Some(4096 * 4096 * 4));
    }
}
