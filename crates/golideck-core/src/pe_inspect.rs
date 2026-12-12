//! Pure-Rust, `unsafe`-free PE32 / PE32+ Import Address Table (IAT) & Delay-Import inspector.
//!
//! Used by the recurrence-prevention harness to mechanically audit every DLL and function
//! imported by `golideck-core` test binaries and the compiled `GoliDeck.exe` without relying
//! on any external tools (`dumpbin`, `objdump`, etc.).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Map of `lowercase_dll_name -> sorted set of imported function names`.
pub type ImportMap = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, Copy)]
struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_size: u32,
    raw_offset: u32,
}

impl Section {
    fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        let span = self.virtual_size.max(self.raw_size);
        let end = self.virtual_address.checked_add(span)?;
        if rva >= self.virtual_address && rva < end {
            let delta = rva - self.virtual_address;
            if delta < self.raw_size {
                return self.raw_offset.checked_add(delta).map(|v| v as usize);
            }
        }
        None
    }
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64(data: &[u8], off: usize) -> Option<u64> {
    let bytes: [u8; 8] = data.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn read_cstr(data: &[u8], off: usize) -> Option<String> {
    let slice = data.get(off..)?;
    let max = slice.len().min(512);
    let end = slice[..max].iter().position(|&b| b == 0)?;
    let s = std::str::from_utf8(&slice[..end]).ok()?;
    Some(s.to_string())
}

fn rva_to_offset(sections: &[Section], rva: u32) -> Option<usize> {
    if rva == 0 {
        return None;
    }
    sections.iter().find_map(|s| s.rva_to_offset(rva))
}

fn read_thunk_table(
    data: &[u8],
    sections: &[Section],
    thunk_rva: u32,
    is_pe64: bool,
    out: &mut BTreeSet<String>,
) {
    let Some(mut off) = rva_to_offset(sections, thunk_rva) else {
        return;
    };
    let step = if is_pe64 { 8 } else { 4 };
    // Guard against corrupted or looping tables.
    for _ in 0..65_536 {
        let entry = if is_pe64 {
            match read_u64(data, off) {
                Some(v) => v,
                None => break,
            }
        } else {
            match read_u32(data, off) {
                Some(v) => v as u64,
                None => break,
            }
        };
        if entry == 0 {
            break;
        }
        let is_ordinal = if is_pe64 {
            (entry & (1u64 << 63)) != 0
        } else {
            (entry & (1u64 << 31)) != 0
        };
        if is_ordinal {
            let ord = entry & 0xFFFF;
            out.insert(format!("ordinal#{ord}"));
        } else {
            let name_rva = (entry & 0x7FFF_FFFF) as u32;
            if let Some(hint_name_off) = rva_to_offset(sections, name_rva) {
                // IMAGE_IMPORT_BY_NAME: 2-byte Hint followed by NUL-terminated ASCII Name.
                if let Some(name) = read_cstr(data, hint_name_off + 2)
                    && !name.is_empty() {
                        out.insert(name);
                    }
            }
        }
        off += step;
    }
}

/// Inspects a PE32/PE32+ byte buffer and returns all standard and delay-loaded imports.
pub fn inspect_bytes(data: &[u8]) -> Result<ImportMap, String> {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return Err("not a valid DOS/PE image (missing MZ header)".into());
    }
    let pe_off = read_u32(data, 0x3C).ok_or("missing e_lfanew")? as usize;
    if data.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return Err("missing PE signature".into());
    }
    let coff_off = pe_off + 4;
    let num_sections = read_u16(data, coff_off + 2).ok_or("truncated COFF header")? as usize;
    let opt_size = read_u16(data, coff_off + 16).ok_or("truncated COFF header")? as usize;
    let opt_off = coff_off + 20;
    let magic = read_u16(data, opt_off).ok_or("truncated optional header")?;
    let (is_pe64, dd_off) = match magic {
        0x10B => (false, opt_off + 96),
        0x20B => (true, opt_off + 112),
        other => return Err(format!("unsupported PE optional header magic: 0x{other:X}")),
    };
    let num_rva_and_sizes = read_u32(data, dd_off - 4).unwrap_or(0) as usize;

    let sec_table_off = opt_off
        .checked_add(opt_size)
        .ok_or("section table offset overflow")?;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let off = sec_table_off + i * 40;
        if off + 40 > data.len() {
            return Err("truncated section header table".into());
        }
        sections.push(Section {
            virtual_size: read_u32(data, off + 8).unwrap_or(0),
            virtual_address: read_u32(data, off + 12).unwrap_or(0),
            raw_size: read_u32(data, off + 16).unwrap_or(0),
            raw_offset: read_u32(data, off + 20).unwrap_or(0),
        });
    }

    let mut imports: ImportMap = BTreeMap::new();

    // DataDirectory[1]: Standard Import Table.
    if num_rva_and_sizes > 1 {
        let import_rva = read_u32(data, dd_off + 8).unwrap_or(0);
        if let Some(mut desc_off) = rva_to_offset(&sections, import_rva) {
            for _ in 0..4096 {
                let Some(orig_first_thunk) = read_u32(data, desc_off) else {
                    break;
                };
                let Some(name_rva) = read_u32(data, desc_off + 12) else {
                    break;
                };
                let Some(first_thunk) = read_u32(data, desc_off + 16) else {
                    break;
                };
                if orig_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
                    break;
                }
                if let Some(name_off) = rva_to_offset(&sections, name_rva)
                    && let Some(dll) = read_cstr(data, name_off) {
                        let key = dll.to_ascii_lowercase();
                        let entry = imports.entry(key).or_default();
                        let thunk_rva = if orig_first_thunk != 0 {
                            orig_first_thunk
                        } else {
                            first_thunk
                        };
                        read_thunk_table(data, &sections, thunk_rva, is_pe64, entry);
                    }
                desc_off += 20;
            }
        }
    }

    // DataDirectory[13]: Delay-Load Import Table.
    if num_rva_and_sizes > 13 {
        let delay_rva = read_u32(data, dd_off + 13 * 8).unwrap_or(0);
        if let Some(mut desc_off) = rva_to_offset(&sections, delay_rva) {
            for _ in 0..4096 {
                let Some(attrs) = read_u32(data, desc_off) else {
                    break;
                };
                let Some(dll_name_rva) = read_u32(data, desc_off + 4) else {
                    break;
                };
                let Some(iat_rva) = read_u32(data, desc_off + 12) else {
                    break;
                };
                let Some(int_rva) = read_u32(data, desc_off + 16) else {
                    break;
                };
                if attrs == 0 && dll_name_rva == 0 && iat_rva == 0 && int_rva == 0 {
                    break;
                }
                // bit 0 = 1 means RVA-based descriptor (standard on modern MSVC/PE32+).
                if (attrs & 1) != 0
                    && let Some(name_off) = rva_to_offset(&sections, dll_name_rva)
                        && let Some(dll) = read_cstr(data, name_off) {
                            let key = dll.to_ascii_lowercase();
                            let entry = imports.entry(key).or_default();
                            let thunk_rva = if int_rva != 0 { int_rva } else { iat_rva };
                            read_thunk_table(data, &sections, thunk_rva, is_pe64, entry);
                        }
                desc_off += 32;
            }
        }
    }

    Ok(imports)
}

/// Inspects a PE file on disk.
pub fn inspect_file(path: &Path) -> Result<ImportMap, String> {
    let bytes = fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    inspect_bytes(&bytes)
}

/// Serializes an `ImportMap` into deterministic `dll!function` lines for `allowed-imports.txt`.
pub fn format_allowlist(imports: &ImportMap) -> String {
    let mut out = String::new();
    for (dll, funcs) in imports {
        for f in funcs {
            out.push_str(dll);
            out.push('!');
            out.push_str(f);
            out.push('\n');
        }
    }
    out
}

/// Parses an allowlist file (`dll!function`, ignoring blank lines and `#` comments).
pub fn parse_allowlist(text: &str) -> Result<ImportMap, String> {
    let mut map: ImportMap = BTreeMap::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((dll, func)) = line.split_once('!') else {
            return Err(format!(
                "invalid allowlist entry at line {}: {line:?} (expected dll!function)",
                idx + 1
            ));
        };
        let dll = dll.trim().to_ascii_lowercase();
        let func = func.trim().to_string();
        if dll.is_empty() || func.is_empty() {
            return Err(format!("empty dll or function at line {}", idx + 1));
        }
        map.entry(dll).or_default().insert(func);
    }
    Ok(map)
}

/// Returns all `(dll, function)` imports present in `actual` that are not approved in `allowed`.
pub fn unapproved_imports(actual: &ImportMap, allowed: &ImportMap) -> Vec<(String, String)> {
    let mut extra = Vec::new();
    for (dll, funcs) in actual {
        let approved = allowed.get(dll);
        for f in funcs {
            if !approved.is_some_and(|set| set.contains(f)) {
                extra.push((dll.clone(), f.clone()));
            }
        }
    }
    extra
}

/// Flattens all imported function names across every DLL.
pub fn all_function_names(imports: &ImportMap) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for funcs in imports.values() {
        for f in funcs {
            out.insert(f.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_roundtrip_and_diff() {
        let mut allowed = ImportMap::new();
        allowed
            .entry("kernel32.dll".into())
            .or_default()
            .insert("CloseHandle".into());
        let text = format!("# comment\n\n{}", format_allowlist(&allowed));
        let parsed = parse_allowlist(&text).expect("parse allowlist");
        assert_eq!(parsed, allowed);

        let mut actual = allowed.clone();
        actual
            .entry("user32.dll".into())
            .or_default()
            .insert("ExampleDisallowedApi".into());
        assert_eq!(
            unapproved_imports(&actual, &allowed),
            vec![("user32.dll".into(), "ExampleDisallowedApi".into())]
        );
    }

    #[test]
    fn rejects_non_pe_bytes() {
        assert!(inspect_bytes(b"not a pe").is_err());
        assert!(inspect_bytes(&[0u8; 128]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn parses_current_test_executable() {
        let exe = std::env::current_exe().expect("current_exe");
        let imports = inspect_file(&exe).expect("inspect current test exe");
        assert!(
            imports.contains_key("kernel32.dll"),
            "expected kernel32.dll in Windows PE imports: {imports:?}"
        );
    }
}
