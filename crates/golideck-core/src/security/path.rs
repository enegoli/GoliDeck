//! Path validation helpers preventing directory traversal and reserved-device abuse.

use std::path::{Component, Path, PathBuf};

/// Windows legacy device names that cannot safely be used as directory or file stems.
const RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns true iff `name` is a single normal path component with no separators,
/// traversal (`..`), drive prefixes, control characters, or Windows reserved device names.
pub fn is_safe_single_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }
    // Trailing dots or spaces are stripped by Windows Win32 path normalization.
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("");
    if RESERVED_NAMES
        .iter()
        .any(|r| stem.eq_ignore_ascii_case(r))
    {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

/// Joins a relative path `rel` onto `base` only if every component is a normal
/// path segment (no `..`, no drive prefix, no root, no control characters).
pub fn safe_relative(base: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim();
    if rel.is_empty() || rel.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut out = base.to_path_buf();
    let mut count = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_str()?;
                if !is_safe_single_name(s) {
                    return None;
                }
                out.push(part);
                count += 1;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (count > 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_name_rejects_traversal_and_reserved() {
        assert!(is_safe_single_name("default"));
        assert!(is_safe_single_name("Glass-Dark_v2"));
        assert!(!is_safe_single_name(""));
        assert!(!is_safe_single_name("."));
        assert!(!is_safe_single_name(".."));
        assert!(!is_safe_single_name("../evil"));
        assert!(!is_safe_single_name("..\\evil"));
        assert!(!is_safe_single_name("a/b"));
        assert!(!is_safe_single_name("C:foo"));
        assert!(!is_safe_single_name("CON"));
        assert!(!is_safe_single_name("nul.txt"));
        assert!(!is_safe_single_name("bad."));
        assert!(!is_safe_single_name("bad\0name"));
    }

    #[test]
    fn safe_relative_rejects_escapes() {
        let base = Path::new("C:\\data\\skins\\theme");
        assert_eq!(
            safe_relative(base, "sub\\bg.png"),
            Some(base.join("sub").join("bg.png"))
        );
        assert_eq!(safe_relative(base, "..\\secret.ini"), None);
        assert_eq!(safe_relative(base, "a/../../secret.ini"), None);
        assert_eq!(safe_relative(base, "\\absolute\\file.png"), None);
        assert_eq!(safe_relative(base, "C:\\Windows\\win.ini"), None);
        assert_eq!(safe_relative(base, ""), None);
        assert_eq!(safe_relative(base, "."), None);
    }
}
