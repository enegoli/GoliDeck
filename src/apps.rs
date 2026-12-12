//! Running programs, so that the settings window can offer "pick from running apps"
//! (for the fullscreen exclusion list) instead of making the user type exe names.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

pub use golideck_core::apps_filter::RunningApp;
use golideck_core::apps_filter::{RawProcessSample, build_running_list};

struct WinCtx {
    own_pid: u32,
    found: Vec<(u32, String)>,
}

unsafe extern "system" fn enum_proc(h: HWND, lp: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lp.0 as *mut WinCtx) };
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return BOOL(1);
        }
        if GetWindow(h, GW_OWNER).map(|o| !o.is_invalid()).unwrap_or(false) {
            return BOOL(1);
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(h, &mut buf);
        if n <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        ctx.found.push((pid, String::from_utf16_lossy(&buf[..n as usize])));
    }
    BOOL(1)
}

/// Lists running programs: those with a window first (sorted by name), then, if
/// `background` is set, all other processes. One entry per executable.
pub fn running(background: bool) -> Vec<RunningApp> {
    let mut ctx = WinCtx { own_pid: std::process::id(), found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut WinCtx as isize));
    }
    let to_sample = |pid: u32, title: String, exe_hint: String, windowed: bool| {
        let path = crate::dock::fullscreen::process_path(pid);
        let description = if path.is_empty() { String::new() } else { file_description(&path) };
        RawProcessSample { path, exe_hint, description, title, windowed }
    };
    let windowed_samples: Vec<RawProcessSample> = ctx
        .found
        .into_iter()
        .map(|(pid, title)| to_sample(pid, title, String::new(), true))
        .collect();
    let background_samples: Vec<RawProcessSample> = if background {
        processes()
            .into_iter()
            .filter(|(pid, _)| *pid != ctx.own_pid && *pid > 4)
            .map(|(pid, exe)| to_sample(pid, String::new(), exe, false))
            .collect()
    } else {
        Vec::new()
    };
    build_running_list(windowed_samples, background_samples)
}

/// (pid, exe file name) of all processes.
fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The "FileDescription" of an executable's version resource ("" if it has none).
pub fn file_description(path: &str) -> String {
    let wide = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 || size > 4 << 20 {
            return String::new();
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, data.as_mut_ptr() as *mut _).is_err() {
            return String::new();
        }
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let sub = HSTRING::from("\\VarFileInfo\\Translation");
        if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(sub.as_ptr()), &mut ptr, &mut len).as_bool()
            && !ptr.is_null()
        {
            let count = (len as usize / 4).min(8);
            let pairs = std::slice::from_raw_parts(ptr as *const u16, count * 2);
            langs.extend(pairs.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])));
        }
        // Common fallbacks: US English / Japanese with Unicode code page.
        langs.extend([(0x0409, 0x04B0), (0x0411, 0x04B0), (0x0409, 0x04E4)]);
        for (lang, cp) in langs {
            let sub = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"));
            let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(sub.as_ptr()), &mut ptr, &mut len).as_bool()
                && !ptr.is_null()
                && len > 0
            {
                let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                let text = String::from_utf16_lossy(&s[..end]).trim().to_string();
                if !text.is_empty() {
                    return text;
                }
            }
        }
    }
    String::new()
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "enumerates live OS processes via CreateToolhelp32Snapshot/OpenProcess"]
    fn lists_something() {
        let all = running(true);
        assert!(!all.is_empty());
        assert!(all.iter().all(|a| !a.exe.is_empty()));
    }
}
