//! Window discovery and the last check before acting on a transient HWND.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows::core::PCWSTR;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

use super::super::fullscreen::{SHELL_CLASSES, class_name, is_cloaked};
use super::{Operation, Window};
use crate::util::from_wide;

/// Out-of-context hooks run on the installing thread, including in modal loops.
/// Keep only one change per HWND, even when the dock is already borrowed.
#[derive(Default)]
pub(super) struct Changes {
    pub handles: HashMap<isize, bool>,
    pub recreate: HashSet<isize>,
    pub rescan: bool,
}

thread_local! {
    static CHANGES: RefCell<Changes> = RefCell::default();
}

pub(super) fn changes() -> Changes {
    CHANGES.take()
}

unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    // Destroyed HWNDs may already be invalid. The cache will ignore unknown ones.
    if event != EVENT_OBJECT_DESTROY && unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    CHANGES.with_borrow_mut(|pending| {
        if pending.handles.len() < 1024 {
            let handle = hwnd.0 as isize;
            *pending.handles.entry(handle).or_default() |= event == EVENT_OBJECT_DESTROY;
            if event == EVENT_OBJECT_CREATE {
                pending.recreate.insert(handle);
            }
        } else {
            pending.rescan = true;
        }
    });
}

pub(super) struct Hooks(Vec<HWINEVENTHOOK>);

impl Hooks {
    pub fn install() -> Self {
        let ranges = [
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        ];
        let hooks = ranges
            .into_iter()
            .map(|(first, last)| unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            })
            .filter(|hook| !hook.is_invalid())
            .collect::<Vec<_>>();
        if hooks.len() != ranges.len() {
            crate::util::log("window tracking: some Windows notifications are unavailable");
        }
        Self(hooks)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.0.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
        changes();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) struct Identity {
    pid: u32,
    thread: u32,
    created: u64,
    class: String,
}

fn candidate(h: HWND) -> Option<Identity> {
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(h, Some(&mut pid));
        if thread == 0
            || pid == 0
            || pid == std::process::id()
            || !IsWindowVisible(h).as_bool()
            || GetAncestor(h, GA_ROOT) != h
            || h == GetShellWindow()
        {
            return None;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 != 0
            || (ex & WS_EX_APPWINDOW.0 == 0
                && GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()))
            || is_cloaked(h)
        {
            return None;
        }
        let class = class_name(h);
        if class.is_empty()
            || SHELL_CLASSES.contains(&class.as_str())
            || matches!(
                class.as_str(),
                "Windows.UI.Core.CoreWindow" | "#32768" | "tooltips_class32"
            )
        {
            return None;
        }
        Some(Identity {
            pid,
            thread,
            created: 0,
            class,
        })
    }
}

fn caption(h: HWND) -> String {
    let mut buf = [0; 512];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    }
}

fn fallback_title(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Window")
        .to_string()
}

impl Window {
    pub(super) fn read(handle: isize) -> Option<Self> {
        let h = HWND(handle as _);
        let mut identity = candidate(h)?;
        let mut title = caption(h);
        unsafe {
            let process =
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, identity.pid).ok()?;
            let mut path = [0; 1024];
            let mut len = path.len() as u32;
            let mut id = [0; 256];
            let mut created = FILETIME::default();
            let times = GetProcessTimes(
                process,
                &mut created,
                &mut FILETIME::default(),
                &mut FILETIME::default(),
                &mut FILETIME::default(),
            );
            let image = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut len,
            );
            let app = GetApplicationUserModelId(
                process,
                &mut (id.len() as u32),
                Some(PWSTR(id.as_mut_ptr())),
            );
            let _ = CloseHandle(process);
            times.ok()?;
            image.ok()?;
            identity.created =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            let path = String::from_utf16_lossy(&path[..len as usize]);
            if title.is_empty() {
                title = fallback_title(&path);
            }
            let app_id = app
                .is_ok()
                .then(|| from_wide(&id))
                .filter(|s| !s.is_empty());
            Some(Self {
                hwnd: handle,
                identity,
                title,
                path,
                app_id,
                active: GetForegroundWindow() == h,
                minimized: IsIconic(h).as_bool(),
                monitor: MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize,
                generation: 0,
            })
        }
    }

    pub fn valid(&self) -> bool {
        Self::read(self.hwnd).is_some_and(|now| self.same_window(&now))
    }

    pub(super) fn perform(&self, op: Operation) -> bool {
        let Some(now) = Self::read(self.hwnd).filter(|w| self.same_window(w)) else {
            return false;
        };
        let h = HWND(self.hwnd as _);
        unsafe {
            match op {
                Operation::Close => {
                    IsWindowEnabled(h).as_bool()
                        && PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
                }
                Operation::Minimize if !now.minimized => ShowWindowAsync(h, SW_MINIMIZE).as_bool(),
                Operation::Activate => {
                    if now.minimized {
                        let _ = ShowWindowAsync(h, SW_RESTORE);
                    }
                    let _ = AllowSetForegroundWindow(now.identity.pid);
                    SetForegroundWindow(h).as_bool()
                }
                Operation::Minimize => true,
            }
        }
    }
}

/// What a widget does with the window that was used before the dock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::dock) enum Arrange {
    Minimize,
    /// Or back to its size.
    Maximize,
    /// Or no longer.
    Topmost,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::dock) enum Refused {
    /// Closed, or another window has its handle by now.
    Gone,
    /// It has no such button, or a fixed size.
    Unsupported,
    /// It is disabled by a dialog of its own.
    Busy,
    /// Windows or the program kept it from changing.
    Blocked,
}

/// How long a window may take to change.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(800);

fn settled(done: impl Fn() -> bool) -> Result<(), Refused> {
    let start = std::time::Instant::now();
    while !done() {
        if start.elapsed() > SETTLE {
            return Err(Refused::Blocked);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

/// The left or right half of the work area.
fn half(work: RECT, right: bool) -> RECT {
    let middle = work.left + (work.right - work.left) / 2;
    if right { RECT { left: middle, ..work } } else { RECT { right: middle, ..work } }
}

fn window_rect(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.ok().map(|_| r)
}

/// The frame of a window reaches further than what is seen of it. How far, on every side.
fn hidden_frame(h: HWND) -> RECT {
    let mut seen = RECT::default();
    let read = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut seen as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    match window_rect(h).filter(|_| read.is_ok()) {
        Some(all) => {
            let side = |n: i32| n.clamp(0, 64);
            RECT {
                left: side(seen.left - all.left),
                top: side(seen.top - all.top),
                right: side(all.right - seen.right),
                bottom: side(all.bottom - seen.bottom),
            }
        }
        None => RECT::default(),
    }
}

impl Window {
    /// The window as a target for widgets. The settings of GoliDeck run in a process of
    /// their own, so its program is left out as well.
    pub(in crate::dock) fn target(handle: isize) -> Option<Self> {
        let own = std::env::current_exe().ok()?;
        Self::read(handle).filter(|w| !own.as_os_str().eq_ignore_ascii_case(&w.path))
    }

    /// Checks that it is still the same window, and changes it. Some(true / false): whether
    /// it stays on top now. Waits for the window: worker threads only.
    pub(in crate::dock) fn arrange(&self, how: Arrange) -> Result<Option<bool>, Refused> {
        let now = Self::read(self.hwnd).filter(|w| self.same_window(w)).ok_or(Refused::Gone)?;
        let h = HWND(self.hwnd as _);
        let has = |style: WINDOW_STYLE| unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & style.0 != 0;
        let on_top = || unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
        let zoomed = || unsafe { IsZoomed(h) }.as_bool();
        let iconic = || unsafe { IsIconic(h) }.as_bool();
        let show = |cmd| unsafe {
            let _ = ShowWindowAsync(h, cmd);
        };
        let usable = |style| match (has(style), unsafe { IsWindowEnabled(h) }.as_bool()) {
            (true, true) => Ok(()),
            (true, false) => Err(Refused::Busy),
            (false, _) => Err(Refused::Unsupported),
        };
        match how {
            Arrange::Minimize if now.minimized => {}
            Arrange::Minimize => {
                if !has(WS_MINIMIZEBOX) {
                    return Err(Refused::Unsupported);
                }
                show(SW_MINIMIZE);
                settled(iconic)?;
            }
            Arrange::Maximize => {
                usable(WS_MAXIMIZEBOX)?;
                let before = zoomed();
                show(if before { SW_RESTORE } else { SW_MAXIMIZE });
                settled(|| zoomed() != before)?;
            }
            Arrange::Topmost => {
                let before = on_top();
                let after = if before { HWND_NOTOPMOST } else { HWND_TOPMOST };
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                unsafe { SetWindowPos(h, Some(after), 0, 0, 0, 0, flags) }.map_err(|_| Refused::Blocked)?;
                settled(|| on_top() != before)?;
                return Ok(Some(!before));
            }
            Arrange::Left | Arrange::Right => {
                usable(WS_THICKFRAME)?;
                let mut monitor = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let on = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
                if !unsafe { GetMonitorInfoW(on, &mut monitor) }.as_bool() {
                    return Err(Refused::Blocked);
                }
                if zoomed() || iconic() {
                    show(SW_RESTORE);
                    settled(|| !zoomed() && !iconic())?;
                }
                let (to, frame) = (half(monitor.rcWork, how == Arrange::Right), hidden_frame(h));
                let (x, y) = (to.left - frame.left, to.top - frame.top);
                let (w, height) = (to.right + frame.right - x, to.bottom + frame.bottom - y);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                unsafe { SetWindowPos(h, None, x, y, w, height, flags) }.map_err(|_| Refused::Blocked)?;
                // Its smallest size can be more than a half. The place counts.
                settled(|| window_rect(h).is_some_and(|r| (r.left - x).abs() <= 2 && (r.top - y).abs() <= 2))?;
            }
        }
        Ok(None)
    }
}

unsafe extern "system" fn collect(h: HWND, data: LPARAM) -> BOOL {
    let windows = unsafe { &mut *(data.0 as *mut Vec<Window>) };
    if let Some(window) = Window::read(h.0 as isize) {
        windows.push(window);
    }
    BOOL(1)
}

const APPEXECLINK: u32 = 0x8000_001B;
const REPARSE_HEADER: usize = 8;

/// App execution aliases store the package id and the real image path.
pub(super) fn parse_appexeclink(buffer: &[u8]) -> Option<(String, String)> {
    if buffer.len() < REPARSE_HEADER {
        return None;
    }
    let tag = u32::from_le_bytes(buffer[0..4].try_into().ok()?);
    let len = u16::from_le_bytes(buffer[4..6].try_into().ok()?) as usize;
    if tag != APPEXECLINK || buffer.len() < REPARSE_HEADER + len || len < 4 {
        return None;
    }
    let data = &buffer[REPARSE_HEADER..REPARSE_HEADER + len];
    let version = u32::from_le_bytes(data[0..4].try_into().ok()?);
    if version != 3 {
        return None;
    }
    let mut strings = Vec::new();
    let mut i = 4;
    while i + 1 < data.len() {
        let start = i;
        while i + 1 < data.len() {
            let unit = u16::from_le_bytes([data[i], data[i + 1]]);
            i += 2;
            if unit == 0 {
                break;
            }
        }
        if i < start + 2 {
            break;
        }
        let units = data[start..i - 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        if !units.is_empty() {
            strings.push(String::from_utf16_lossy(&units));
        }
    }
    let aumid = strings.get(1)?.trim();
    let exe = strings.get(2)?.trim();
    if aumid.is_empty() || exe.is_empty() {
        return None;
    }
    Some((aumid.to_string(), exe.to_string()))
}

fn read_appexeclink(path: &std::path::Path) -> Option<(String, String)> {
    use std::os::windows::ffi::OsStrExt;
    let wide = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .ok()?;
        let mut buffer = [0u8; 16 * 1024];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            HANDLE(handle.0),
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(buffer.as_mut_ptr().cast()),
            buffer.len() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
        ok.ok()?;
        parse_appexeclink(&buffer[..returned as usize])
    }
}

fn same_dir(path: &std::path::Path, dir: &std::path::Path) -> bool {
    path.parent().is_some_and(|parent| {
        parent
            .as_os_str()
            .eq_ignore_ascii_case(dir.as_os_str())
    })
}

/// Extra match keys for a packaged app or the inbox stub that launches it.
/// A file name alone is never enough: the alias or stub location must agree.
pub(super) fn packaged_keys(path: &str) -> Vec<(String, String)> {
    let path = std::path::Path::new(path);
    let Some(name) = path.file_name() else {
        return Vec::new();
    };
    let mut candidates = vec![path.to_path_buf()];
    if let (Some(root), Some(local)) = (
        std::env::var_os("SystemRoot"),
        std::env::var_os("LOCALAPPDATA"),
    ) {
        let root = std::path::PathBuf::from(root);
        let inbox = same_dir(path, &root)
            || same_dir(path, &root.join("System32"))
            || same_dir(path, &root.join("SysWOW64"));
        if inbox {
            candidates.push(
                std::path::PathBuf::from(local)
                    .join("Microsoft")
                    .join("WindowsApps")
                    .join(name),
            );
        }
    }
    let mut keys = Vec::new();
    for candidate in candidates {
        if let Some(found) = read_appexeclink(&candidate)
            && !keys.contains(&found)
        {
            keys.push(found);
        }
    }
    keys
}

pub(super) fn enumerate() -> Vec<Window> {
    let mut windows = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut windows) as isize),
        );
    }
    windows
}
