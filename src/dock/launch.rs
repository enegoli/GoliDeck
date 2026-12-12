//! Launching items and file operations, done on worker threads so the dock never blocks.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    AO_NONE, ApplicationActivationManager, FO_COPY, FO_DELETE, FO_MOVE, FOF_ALLOWUNDO,
    FOF_NOCONFIRMMKDIR, IApplicationActivationManager, ILCreateFromPathW, ILFree,
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHFILEOPSTRUCTW, SHFileOperationW,
    SHOpenFolderAndSelectItems, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL,
};
use windows::core::PCWSTR;

use crate::config::{Item, ItemKind, RunMode};
use crate::util::{expand_env, explorer_exe, quote_arg, wide, wide_multi};

struct ComGuard;
impl ComGuard {
    fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        ComGuard
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// What will actually be executed for an item: (file, parameters, working dir).
pub fn command_for(item: &Item, extra_files: &[String]) -> Option<(String, String, String)> {
    let mut args = expand_env(&item.args);
    for f in extra_files {
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(&quote_arg(f));
    }
    match item.kind {
        ItemKind::RecycleBin => Some((
            explorer_exe(),
            format!("shell:{}", crate::images::RECYCLE_BIN),
            String::new(),
        )),
        ItemKind::Web => {
            let url = item.target.trim();
            if !crate::config::is_web_url(url) {
                return None;
            }
            let browser = expand_env(item.browser.trim());
            if browser.is_empty() {
                Some((url.to_string(), String::new(), String::new()))
            } else {
                let dir = Path::new(&browser)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                Some((browser, quote_arg(url), dir))
            }
        }
        ItemKind::Command => {
            // As typed into "Run": the command may carry its parameters ("cmd /k dir").
            let line = expand_env(item.target.trim());
            if line.is_empty() {
                return None;
            }
            let line_lower = line.to_ascii_lowercase();
            if line_lower.starts_with("shell:") || line.starts_with("::") {
                let t = if line.starts_with("::") {
                    format!("shell:{line}")
                } else {
                    line
                };
                return Some((explorer_exe(), quote_arg(&t), String::new()));
            }
            let (file, mut params) = if Path::new(&line).exists() {
                (line.clone(), String::new())
            } else {
                crate::util::split_command(&line)
            };
            if !args.is_empty() {
                if !params.is_empty() {
                    params.push(' ');
                }
                params.push_str(&args);
            }
            let lower = file.to_ascii_lowercase();
            if lower.starts_with("shell:") || file.starts_with("::") {
                let t = if file.starts_with("::") {
                    format!("shell:{file}")
                } else {
                    file
                };
                return Some((explorer_exe(), quote_arg(&t), String::new()));
            }
            let mut dir = expand_env(item.workdir.trim());
            if dir.is_empty() {
                dir = std::env::var("USERPROFILE").unwrap_or_default();
            }
            Some((file, params, dir))
        }
        ItemKind::Shortcut => {
            let mut target = expand_env(item.target.trim());
            if target.is_empty() {
                return None;
            }
            // A relative path is relative to the data folder (as icon paths are),
            // never to whatever the current directory happens to be. URLs and
            // drive paths contain a colon; bare program names are left to the shell.
            if !target.contains(':') && !target.starts_with("\\\\") && target.contains(['\\', '/'])
            {
                target = crate::paths::resolve(&target).to_string_lossy().to_string();
            }
            if target.starts_with("::") {
                // Shell namespace objects (This PC, Control Panel, ...).
                return Some((explorer_exe(), quote_arg(&format!("shell:{target}")), String::new()));
            }
            if target.to_ascii_lowercase().starts_with("shell:") {
                return Some((explorer_exe(), quote_arg(&target), String::new()));
            }
            // Guard against cmd.exe metacharacter injection if extra files were somehow supplied to a batch file.
            if !extra_files.is_empty() && golideck_core::security::cmd::is_batch_script_path(&target)
            {
                return None;
            }
            let mut dir = expand_env(item.workdir.trim());
            if dir.is_empty() {
                let p = Path::new(&target);
                if p.is_file()
                    && let Some(parent) = p.parent() {
                        dir = parent.to_string_lossy().to_string();
                    }
            }
            if dir.is_empty() {
                // Programs started by name begin in the user's folder, not in ours.
                dir = std::env::var("USERPROFILE").unwrap_or_default();
            }
            Some((target, args, dir))
        }
        _ => None,
    }
}

fn shell_execute(file: &str, params: &str, dir: &str, show: i32) -> windows::core::Result<()> {
    shell_execute_verb(None, file, params, dir, show)
}

fn shell_execute_verb(
    verb: Option<&str>,
    file: &str,
    params: &str,
    dir: &str,
    show: i32,
) -> windows::core::Result<()> {
    let file_w = wide(file);
    let params_w = wide(params);
    let dir_w = wide(dir);
    let verb_w = verb.map(wide);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        hwnd: HWND::default(),
        lpVerb: verb_w
            .as_ref()
            .map(|v| PCWSTR(v.as_ptr()))
            .unwrap_or(PCWSTR::null()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: if params.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params_w.as_ptr())
        },
        lpDirectory: if dir.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(dir_w.as_ptr())
        },
        nShow: show,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut sei) }
}

/// True if the item is started with administrator rights (shell locations cannot be).
fn runs_elevated(item: &Item, file: &str) -> bool {
    item.admin
        && matches!(item.kind, ItemKind::Command | ItemKind::Shortcut)
        && !file.eq_ignore_ascii_case(&explorer_exe())
}

/// Activates a Start menu / Store / MSIX app by its AppUserModelID through
/// `IApplicationActivationManager` (runs out-of-process under Explorer/RuntimeBroker).
fn activate_app(aumid: &str, args: &str) -> windows::core::Result<()> {
    unsafe {
        let mgr: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let aumid_w = wide(aumid);
        let args_w = wide(args);
        let args_p = if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args_w.as_ptr())
        };
        let _pid = mgr.ActivateApplication(PCWSTR(aumid_w.as_ptr()), args_p, AO_NONE)?;
        Ok(())
    }
}

/// If `item` targets an Applications folder item (`shell:AppsFolder\<id>`), returns
/// `(aumid, arguments)` for `IApplicationActivationManager`.
fn apps_folder_launch_id(item: &Item, extra_files: &[String]) -> Option<(String, String)> {
    if !matches!(item.kind, ItemKind::Shortcut | ItemKind::Command) {
        return None;
    }
    let raw = expand_env(item.target.trim());
    let target = raw.trim().trim_matches('"');
    let id = crate::resolve::apps_folder_id(target)?;
    let mut args = expand_env(&item.args);
    for f in extra_files {
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(&quote_arg(f));
    }
    Some((id.to_string(), args))
}

/// Launches an item (optionally passing dropped files to it).
pub fn launch(item: &Item, extra_files: Vec<String>) {
    let Some((file, params, dir)) = command_for(item, &extra_files) else {
        return;
    };
    let apps_launch = apps_folder_launch_id(item, &extra_files);
    let show = match item.run {
        RunMode::Normal => SW_SHOWNORMAL.0,
        RunMode::Minimized => SW_SHOWMINNOACTIVE.0,
        RunMode::Maximized => SW_SHOWMAXIMIZED.0,
    };
    let verb = runs_elevated(item, &file).then_some("runas");
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::thread::spawn(move || {
        let _com = ComGuard::new();
        if let Some((aumid, app_args)) = apps_launch
            && activate_app(&aumid, &app_args).is_ok() {
                return;
            }
        if let Err(e) = shell_execute_verb(verb, &file, &params, &dir, show) {
            // ERROR_CANCELLED: the user declined the elevation prompt.
            if e.code().0 as u32 != 0x800704C7 {
                crate::util::log(&format!("launch failed: {file} {params}: {e}"));
            }
        }
    });
}

/// Opens a path with its default handler (only existing filesystem paths or folders).
pub fn open_path(path: &str) {
    let path = path.trim().to_string();
    if path.is_empty() || path.contains('\0') {
        return;
    }
    std::thread::spawn(move || {
        let _com = ComGuard::new();
        let _ = shell_execute(&path, "", "", SW_SHOWNORMAL.0);
    });
}

fn file_op(func: u32, files: Vec<String>, to: Option<String>) {
    let files: Vec<String> = files
        .into_iter()
        .filter(|f| !f.is_empty() && !f.contains('\0'))
        .collect();
    if files.is_empty() {
        return;
    }
    if let Some(ref t) = to
        && (t.is_empty() || t.contains('\0')) {
            return;
        }
    std::thread::spawn(move || {
        let _com = ComGuard::new();
        let from = wide_multi(&files);
        let to_w = to.as_ref().map(|t| wide_multi(std::slice::from_ref(t)));
        let mut op = SHFILEOPSTRUCTW {
            hwnd: HWND::default(),
            wFunc: func,
            pFrom: PCWSTR(from.as_ptr()),
            pTo: to_w
                .as_ref()
                .map(|v| PCWSTR(v.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMMKDIR.0) as u16,
            ..Default::default()
        };
        let r = unsafe { SHFileOperationW(&mut op) };
        if r != 0 {
            crate::util::log(&format!("file operation {func} failed: {r:#x}"));
        }
    });
}

pub fn copy_into(files: Vec<String>, folder: String) {
    file_op(FO_COPY, files, Some(folder));
}

pub fn move_into(files: Vec<String>, folder: String) {
    file_op(FO_MOVE, files, Some(folder));
}

/// True if the item's target is a file/folder that can be shown in Explorer.
pub fn locatable(item: &Item) -> bool {
    if !matches!(item.kind, ItemKind::Shortcut | ItemKind::Command) {
        return false;
    }
    let t = expand_env(item.target.trim());
    !t.is_empty() && !t.starts_with("::") && Path::new(&t).exists()
}

/// Opens Explorer with the item's target selected using the standard Shell API
/// `SHOpenFolderAndSelectItems` (avoids spawning `explorer.exe /select,...` command strings).
pub fn reveal_in_explorer(item: &Item) {
    let t = expand_env(item.target.trim());
    if t.is_empty() || t.contains('\0') || !Path::new(&t).exists() {
        return;
    }
    std::thread::spawn(move || {
        let _com = ComGuard::new();
        let w = wide(&t);
        unsafe {
            let pidl = ILCreateFromPathW(PCWSTR(w.as_ptr()));
            if !pidl.is_null() {
                let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
                ILFree(Some(pidl));
            }
        }
    });
}

pub fn recycle(files: Vec<String>) {
    file_op(FO_DELETE, files, None);
}

/// Target folder of an item if it points to a directory.
pub fn folder_target(item: &Item) -> Option<String> {
    if item.kind != ItemKind::Shortcut {
        return None;
    }
    let t = expand_env(item.target.trim());
    if !t.is_empty() && Path::new(&t).is_dir() {
        Some(t)
    } else {
        None
    }
}

/// True if dropping files onto this item should open them with it.
/// Batch scripts (`.bat` / `.cmd`) are rejected to prevent `cmd.exe` metacharacter injection.
pub fn accepts_files(item: &Item) -> bool {
    if item.kind != ItemKind::Shortcut {
        return false;
    }
    let t = expand_env(item.target.trim());
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("shell:") || lower.starts_with("::") {
        return false;
    }
    golideck_core::security::cmd::is_safe_drop_target_path(&t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_apps_folder_targets_with_spaces() {
        let target = r"shell:AppsFolder\{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Battle.net\Battle.net Launcher.exe";
        let shortcut = Item::shortcut("Battle.net", target);
        let (file, params, _) = command_for(&shortcut, &[]).expect("shortcut command");
        assert_eq!(file, explorer_exe());
        assert_eq!(params, format!("\"{target}\""));

        let cmd = Item::command("Battle.net", target);
        let (file, params, _) = command_for(&cmd, &[]).expect("command target");
        assert_eq!(file, explorer_exe());
        assert_eq!(params, format!("\"{target}\""));
    }

    #[test]
    fn extracts_apps_folder_aumid_for_activation() {
        let mut item = Item::shortcut("Claude", "shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude");
        item.args = "--flag".into();
        assert_eq!(
            apps_folder_launch_id(&item, &[]),
            Some(("Claude_pzs8sxrjxfjjc!Claude".into(), "--flag".into()))
        );
        let plain = Item::shortcut("Notepad", r"C:\Windows\notepad.exe");
        assert_eq!(apps_folder_launch_id(&plain, &[]), None);
    }

    #[test]
    fn accepts_files_rejects_shell_and_batch_scripts() {
        let app = Item::shortcut("OBS", r"shell:AppsFolder\{6D809377-6AF0-444B-8957-A3773F02200E}\obs64.exe");
        assert!(!accepts_files(&app));
        let bat = Item::shortcut("Run", r"C:\Scripts\tool.bat");
        assert!(!accepts_files(&bat));
        let cmd = Item::shortcut("Run2", r"C:\Scripts\tool.cmd");
        assert!(!accepts_files(&cmd));
        assert!(command_for(&bat, &[r"C:\a&calc&.txt".into()]).is_none());
        let exe = Item::shortcut("OBS", r"C:\Program Files\obs-studio\bin\64bit\obs64.exe");
        assert!(accepts_files(&exe));
    }
}
