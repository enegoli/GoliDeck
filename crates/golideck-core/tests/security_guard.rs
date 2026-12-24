//! Recurrence-prevention static policy guard & PE Import Address Table (IAT) auditor.
//!
//! Runs inside `golideck-core` (zero Win32 deps, `#![forbid(unsafe_code)]`) so the guard
//! itself never links any AV-sensitive Windows APIs.

use std::fs;
use std::path::{Path, PathBuf};

use golideck_core::pe_inspect::{
    all_function_names, format_allowlist, inspect_file, parse_allowlist, unapproved_imports,
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root two levels above crates/golideck-core")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Strips `//` line comments and nested `/* ... */` block comments while preserving
/// regular string literals so banned API strings in code are still detected.
fn strip_rust_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut block_depth = 0usize;
    let mut in_string = false;

    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if in_string {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                // In a raw Windows path the character after '\' can be multibyte.
                let next = src[i + 1..].chars().next().unwrap();
                out.push('\\');
                out.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
            if bytes[i] == b'"' {
                in_string = false;
            }
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[test]
fn unicode_paths_keep_the_following_code_visible() {
    let line = r#"let path = r"C:\絵\日本語.lnk"; inspect(path);"#;
    assert_eq!(strip_rust_comments(line), line);
}

/// Extracts `#[cfg(test)]` blocks (not gated by `live-os-tests`) from a Rust source file.
fn extract_default_test_blocks(code: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = code[search_from..].find("#[cfg(") {
        let start = search_from + rel;
        let Some(end_attr) = code[start..].find(")]") else {
            break;
        };
        let attr = &code[start..start + end_attr + 2];
        search_from = start + end_attr + 2;

        // Only inspect cfg attributes that enable tests without the `live-os-tests` gate.
        let is_test_cfg = attr.contains("test") && !attr.contains("live-os-tests");
        if !is_test_cfg {
            continue;
        }
        let Some(brace_rel) = code[search_from..].find('{') else {
            continue;
        };
        let brace_start = search_from + brace_rel;
        let mut depth = 0usize;
        let mut end = brace_start;
        for (offset, ch) in code[brace_start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = brace_start + offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if end > brace_start {
            blocks.push(code[brace_start..end].to_string());
            search_from = end;
        }
    }
    blocks
}

#[test]
fn core_crate_forbids_unsafe_and_win32_deps() {
    let root = workspace_root();
    let core_toml = fs::read_to_string(root.join("crates/golideck-core/Cargo.toml"))
        .expect("read golideck-core Cargo.toml");
    let lower = core_toml.to_ascii_lowercase();
    for forbidden_dep in ["windows", "winapi", "eframe", "rfd"] {
        assert!(
            !lower.contains(forbidden_dep),
            "golideck-core must stay OS/UI dependency free, found {forbidden_dep:?} in Cargo.toml"
        );
    }

    let core_lib = fs::read_to_string(root.join("crates/golideck-core/src/lib.rs"))
        .expect("read golideck-core lib.rs");
    assert!(
        core_lib.contains("#![forbid(unsafe_code)]"),
        "golideck-core/src/lib.rs must contain #![forbid(unsafe_code)]"
    );

    let mut files = Vec::new();
    collect_rs_files(&root.join("crates/golideck-core/src"), &mut files);
    assert!(!files.is_empty());
    for file in files {
        let src = fs::read_to_string(&file).expect("read core source");
        let code = strip_rust_comments(&src);
        assert!(
            !code.contains("unsafe ") && !code.contains("unsafe{"),
            "unsafe syntax forbidden in golideck-core: {}",
            file.display()
        );
    }
}

#[test]
fn workspace_forbids_high_av_risk_and_dangerous_apis() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_rs_files(&root.join("src"), &mut files);
    collect_rs_files(&root.join("crates/golideck-core/src"), &mut files);
    assert!(!files.is_empty());

    let banned = [
        "SetWindowsHookEx",
        "WH_KEYBOARD_LL",
        "WH_MOUSE_LL",
        "UnhookWindowsHookEx",
        "IShellDispatch2",
        "IShellFolderViewDual",
        "ShellWindows",
        "SetWindowCompositionAttribute",
        "GetProcAddress",
        "Box::from_raw",
        "CreateRemoteThread",
        "WriteProcessMemory",
        "VirtualAllocEx",
        "NtCreateThreadEx",
        "QueueUserAPC",
        "OpenProcessToken",
        "DuplicateTokenEx",
        "CreateProcessWithToken",
    ];

    let mut violations = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file).expect("read workspace source");
        let code = strip_rust_comments(&src);
        for token in banned {
            if code.contains(token) {
                violations.push(format!("{}: forbidden API/token `{token}`", file.display()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Forbidden high-risk API(s) detected:\n{}",
        violations.join("\n")
    );
}

#[test]
fn default_tests_forbid_live_os_probing() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_rs_files(&root.join("src"), &mut files);

    let forbidden_in_default_tests = [
        "CreateToolhelp32Snapshot",
        "OpenProcess",
        "running(",
        "RegSetValueEx",
        "RegOpenKeyEx",
        "ShellExecute",
        "WinHttpOpen",
        "SHCreateItemFromParsingName",
        "CoCreateInstance",
        "Command::new",
    ];

    let mut violations = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file).expect("read src file");
        let code = strip_rust_comments(&src);
        for block in extract_default_test_blocks(&code) {
            for token in forbidden_in_default_tests {
                if block.contains(token) {
                    violations.push(format!(
                        "{}: default #[cfg(test)] block references live OS API `{token}` (gate behind feature = \"live-os-tests\" + #[ignore])",
                        file.display()
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Live OS probing found in default test modules:\n{}",
        violations.join("\n")
    );
}

#[cfg(windows)]
#[test]
fn core_test_binary_iat_has_no_high_risk_win32_apis() {
    let exe = std::env::current_exe().expect("current_exe");
    let imports = inspect_file(&exe).expect("inspect core test binary IAT");
    assert!(
        !imports.is_empty(),
        "PE IAT parser returned empty import map for {}",
        exe.display()
    );

    // High-risk Win32 / UI / Shell / Network / Registry DLLs must never be linked into golideck-core tests.
    for forbidden_dll in [
        "user32.dll",
        "shell32.dll",
        "winhttp.dll",
        "dwmapi.dll",
        "gdi32.dll",
        "ole32.dll",
        "advapi32.dll",
    ] {
        assert!(
            !imports.contains_key(forbidden_dll),
            "golideck-core test binary unexpectedly imports {forbidden_dll}: {:?}",
            imports.get(forbidden_dll)
        );
    }

    let funcs = all_function_names(&imports);
    for forbidden_fn in [
        "SetWindowsHookExW",
        "SetWindowsHookExA",
        "UnhookWindowsHookEx",
        "CreateToolhelp32Snapshot",
        "OpenProcess",
        "ShellExecuteW",
        "ShellExecuteExW",
        "WinHttpOpen",
        "RegSetValueExW",
        "CreateRemoteThread",
        "WriteProcessMemory",
        "VirtualAllocEx",
    ] {
        assert!(
            !funcs.contains(forbidden_fn),
            "golideck-core test binary must not import {forbidden_fn}"
        );
    }
}

#[cfg(windows)]
#[test]
fn release_binary_iat_matches_allowlist() {
    let root = workspace_root();
    let explicit = std::env::var_os("GOLIDECK_AUDIT_EXE").map(PathBuf::from);
    let exe_path = match explicit {
        Some(p) => p,
        None => {
            let target_dir = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("target"));
            let candidate = target_dir.join("release").join("GoliDeck.exe");
            if !candidate.exists() {
                eprintln!(
                    "skipping release IAT audit ({} not built; run scripts/security-harness.ps1 or set GOLIDECK_AUDIT_EXE)",
                    candidate.display()
                );
                return;
            }
            candidate
        }
    };

    assert!(
        exe_path.is_file(),
        "audit target binary does not exist: {}",
        exe_path.display()
    );

    let actual = inspect_file(&exe_path).expect("inspect GoliDeck.exe PE IAT");
    assert!(
        !actual.is_empty(),
        "parsed zero imports from {}",
        exe_path.display()
    );

    if std::env::var_os("GOLIDECK_PRINT_IMPORTS").is_some() {
        println!("{}", format_allowlist(&actual));
    }

    // Hard denylist: never allowed even if someone edits allowed-imports.txt.
    let funcs = all_function_names(&actual);
    for hard_banned in [
        "SetWindowsHookExW",
        "SetWindowsHookExA",
        "UnhookWindowsHookEx",
        "CreateRemoteThread",
        "WriteProcessMemory",
        "VirtualAllocEx",
        "NtCreateThreadEx",
        "QueueUserAPC",
        "OpenProcessToken",
        "DuplicateTokenEx",
        "CreateProcessWithTokenW",
    ] {
        assert!(
            !funcs.contains(hard_banned),
            "HARD DENYLIST VIOLATION: {} imports forbidden API `{hard_banned}`",
            exe_path.display()
        );
    }

    // Without it, Windows loads DLLs such as bcrypt.dll from the folder of the exe.
    assert!(
        funcs.contains("SetDefaultDllDirectories"),
        "{} no longer restricts the DLL search to System32",
        exe_path.display()
    );

    let allowlist_path = root.join("security/allowed-imports.txt");
    let allowlist_text = fs::read_to_string(&allowlist_path).unwrap_or_else(|e| {
        panic!(
            "failed to read {}: {e}",
            allowlist_path.display()
        )
    });
    let allowed = parse_allowlist(&allowlist_text).expect("parse security/allowed-imports.txt");

    let extra = unapproved_imports(&actual, &allowed);
    if !extra.is_empty() {
        let formatted: Vec<String> = extra
            .iter()
            .map(|(dll, func)| format!("  - {dll}!{func}"))
            .collect();
        panic!(
            "Unapproved PE import(s) found in {} (not present in security/allowed-imports.txt):\n{}\n\
             Review these imports carefully; if intentional and safe, update security/allowed-imports.txt.",
            exe_path.display(),
            formatted.join("\n")
        );
    }
}
