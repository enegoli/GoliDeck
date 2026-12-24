//! Small helpers shared by the dock and the settings window.

use std::io::Write;
use std::marker::PhantomData;
use std::rc::Rc;

use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

use crate::config::Item;
pub use golideck_core::security::cmd::{
    file_name_lower, image_bytes, quote_arg, safe_file_name, split_command,
};

/// Windows build number (0 if unknown). Shared by both backdrop implementations.
pub fn windows_build() -> u32 {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    registry_string(HKEY_LOCAL_MACHINE, key, "CurrentBuildNumber")
        .and_then(|build| build.trim().parse().ok())
        .unwrap_or(0)
}

/// A text value of the registry (up to 2047 characters). "" = the default value of the key.
pub fn registry_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut size = (buf.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    result.is_ok().then(|| from_wide(&buf))
}

/// Balance each successful COM initialization (including S_FALSE) on its
/// originating thread. Never release an apartment owned by another caller.
pub(crate) struct ComGuard(PhantomData<Rc<()>>);

impl ComGuard {
    pub(crate) fn new(mode: COINIT) -> Option<Self> {
        if unsafe { CoInitializeEx(None, mode) }.is_err() {
            return None;
        }
        Some(Self(PhantomData))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Null-terminated UTF-16 buffer.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Double-null-terminated list of paths (for SHFileOperation).
pub fn wide_multi(items: &[String]) -> Vec<u16> {
    let mut v = Vec::new();
    for s in items {
        v.extend(s.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v
}

pub fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Paths from Explorer or a file picker are already concrete filesystem names.
pub fn item_target(item: &Item) -> String {
    if item.literal_target {
        item.target.clone()
    } else {
        expand_env(item.target.trim())
    }
}

/// Expands `%VAR%` style environment variables.
pub fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    unsafe {
        let src = HSTRING::from(s);
        let needed = ExpandEnvironmentStringsW(&src, None);
        if needed == 0 {
            return s.to_string();
        }
        let mut buf = vec![0u16; needed as usize + 1];
        let n = ExpandEnvironmentStringsW(&src, Some(&mut buf));
        if n == 0 {
            return s.to_string();
        }
        from_wide(&buf)
    }
}

/// Appends a single sanitized line to the log file in the data directory. Failures are ignored.
pub fn log(msg: &str) {
    let path = crate::paths::data_dir().join("golideck.log");
    // Keep the log from growing without bound.
    if let Ok(meta) = std::fs::metadata(&path)
        && meta.len() > 512 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    let clean = golideck_core::security::log::sanitize_log_message(msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{now}] {clean}");
    }
}

/// Reads a string from a COM task allocation and frees it.
pub fn take_co_string(p: windows::core::PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe {
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// `%SystemRoot%\explorer.exe` (a full path, so no other explorer.exe can be picked up).
pub fn explorer_exe() -> String {
    let p = expand_env("%SystemRoot%\\explorer.exe");
    if p.contains('%') {
        "explorer.exe".into()
    } else {
        p
    }
}

/// Gives freed heap memory back to the system. Loading many icons leaves large
/// free blocks behind (shell images are decoded at 256 px); without this they
/// would stay committed for the lifetime of the process.
pub fn compact_heap() {
    unsafe {
        if let Ok(heap) = windows::Win32::System::Memory::GetProcessHeap() {
            windows::Win32::System::Memory::HeapCompact(
                heap,
                windows::Win32::System::Memory::HEAP_FLAGS(0),
            );
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "calls live Win32 CommandLineToArgvW; run with --features live-os-tests -- --ignored"]
    fn quoting_round_trips() {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        for s in [
            "plain",
            "with space",
            r"C:\dir with space\",
            r#"a"b"#,
            r#"tail\\"#,
            "",
            r"\\server\share x\f.txt",
        ] {
            let line = format!("prog.exe {}", quote_arg(s));
            let wide = wide(&line);
            let mut n = 0;
            let argv = unsafe {
                windows::Win32::UI::Shell::CommandLineToArgvW(
                    windows::core::PCWSTR(wide.as_ptr()),
                    &mut n,
                )
            };
            assert!(!argv.is_null(), "{line}");
            assert_eq!(n, 2, "{line}");
            let arg = unsafe { (*argv.add(1)).to_string().unwrap() };
            unsafe {
                let _ = LocalFree(Some(HLOCAL(argv as *mut _)));
            }
            assert_eq!(arg, s, "{line}");
        }
    }
}
