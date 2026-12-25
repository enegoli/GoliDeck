//! Launching items and file operations, done on worker threads so the dock never blocks.

use std::path::Path;

use golideck_core::security::cmd::{is_safe_argument_program, is_safe_drop_target_path};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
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
use crate::i18n::tr;
use crate::util::{ComGuard, expand_env, explorer_exe, quote_arg, wide, wide_multi};

fn shell_apartment() -> Option<ComGuard> {
    ComGuard::new(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
}

type LaunchCommand = (String, String, String);

#[derive(Debug, PartialEq)]
enum Refusal {
    InvalidLaunch,
    UnsupportedDrop,
    FolderUnavailable,
}

impl Refusal {
    /// Called only on a worker, never inside the dock's OLE drop callback.
    fn report(self) {
        let (reason, message) = match self {
            Self::InvalidLaunch => {
                crate::util::log("launch refused: invalid or unsupported target or shortcut destination");
                return;
            }
            Self::UnsupportedDrop => (
                "unsupported or unresolved shortcut destination",
                tr(
                    "Cannot drop here. Use a shortcut directly to a supported .exe or .com file.",
                    "ドロップできません。対応する .exe または .com を直接指すショートカットが必要です。",
                ),
            ),
            Self::FolderUnavailable => (
                "destination folder unavailable",
                tr(
                    "Cannot access the destination folder. Check that it still exists.",
                    "ドロップ先のフォルダにアクセスできません。フォルダがあるか確認してください。",
                ),
            ),
        };
        crate::util::log(&format!("drop refused: {reason}"));
        rfd::MessageDialog::new()
            .set_title("GoliDeck")
            .set_level(rfd::MessageLevel::Warning)
            .set_description(message)
            .show();
    }
}

/// Accept a quoted path or a bare app name, but validate the exact file we will launch.
pub fn browser_program(value: &str) -> Option<String> {
    let expanded = expand_env(value.trim());
    let raw = expanded.trim();
    let path = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(raw);
    let program = if !path.is_empty() && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        format!("{path}.exe")
    } else {
        path.to_owned()
    };
    is_safe_drop_target_path(&program).then_some(program)
}

/// Execute the checked program itself: asking the shell to reopen the link could
/// select a different target. Keep its preset arguments and working directory.
fn argument_command(
    file: String,
    args: String,
    mut dir: String,
    resolve: impl FnOnce(&str) -> Option<LaunchCommand>,
) -> Option<LaunchCommand> {
    if !is_safe_drop_target_path(&file) {
        return None;
    }
    if is_safe_argument_program(&file) {
        return Some((file, args, dir));
    }
    let (program, mut preset, link_dir) = resolve(&file)?;
    if !is_safe_argument_program(&program) {
        return None;
    }
    if dir.is_empty() {
        dir = link_dir;
    }
    if !preset.is_empty() {
        preset.push(' ');
    }
    preset.push_str(&args);
    Some((program, preset, dir))
}

fn launch_args(item: &Item, extra_files: &[String]) -> String {
    let mut args = if item.literal_args { item.args.clone() } else { expand_env(&item.args) };
    for f in extra_files {
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(&quote_arg(f));
    }
    args
}

/// What will actually be executed for an item: (file, parameters, working dir).
pub fn command_for(item: &Item, extra_files: &[String]) -> Option<(String, String, String)> {
    if !extra_files.is_empty() && !accepts_files(item) {
        return None;
    }
    let mut args = launch_args(item, extra_files);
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
            if item.browser.trim().is_empty() {
                Some((url.to_string(), String::new(), String::new()))
            } else {
                let (browser, args, mut dir) = argument_command(
                    browser_program(&item.browser)?, quote_arg(url), String::new(), crate::resolve::shortcut_command,
                )?;
                if dir.is_empty() && let Some(parent) = Path::new(&browser).parent() {
                    dir = parent.to_string_lossy().into_owned();
                }
                Some((browser, args, dir))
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
            let mut target = crate::util::item_target(item);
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
            let mut dir = expand_env(item.workdir.trim());
            if !extra_files.is_empty() {
                (target, args, dir) =
                    argument_command(target, args, dir, crate::resolve::shortcut_command)?;
            }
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
    let raw = crate::util::item_target(item);
    let target = raw.trim().trim_matches('"');
    let id = crate::resolve::apps_folder_id(target)?;
    Some((id.to_string(), launch_args(item, extra_files)))
}

/// Explorer can open a parsing name but cannot forward app arguments.
fn try_app_activation(
    id: &str,
    args: &str,
    activate: impl FnOnce(&str, &str) -> windows::core::Result<()>,
) -> windows::core::Result<bool> {
    match activate(id, args) {
        Ok(()) => Ok(true),
        Err(_) if args.is_empty() => Ok(false),
        Err(e) => Err(e),
    }
}

fn prepare_launch(item: &Item, extra_files: &[String]) -> Result<LaunchCommand, Refusal> {
    command_for(item, extra_files).ok_or(if extra_files.is_empty() {
        Refusal::InvalidLaunch
    } else {
        Refusal::UnsupportedDrop
    })
}

/// Launches an item (optionally passing dropped files to it) or presses its keys.
pub fn launch(item: &Item, extra_files: Vec<String>) {
    let item = item.clone();
    let show = match item.run {
        RunMode::Normal => SW_SHOWNORMAL.0,
        RunMode::Minimized => SW_SHOWMINNOACTIVE.0,
        RunMode::Maximized => SW_SHOWMAXIMIZED.0,
    };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    if item.kind == ItemKind::Keys {
        std::thread::spawn(move || {
            let _ = super::send_keys::press(&item.target);
        });
        return;
    }
    std::thread::spawn(move || {
        let _com = shell_apartment();
        let (file, params, dir) = match prepare_launch(&item, &extra_files) {
            Ok(command) => command,
            Err(reason) => {
                reason.report();
                return;
            }
        };
        let verb = runs_elevated(&item, &file).then_some("runas");
        if let Some((aumid, app_args)) = apps_folder_launch_id(&item, &extra_files) {
            match try_app_activation(&aumid, &app_args, activate_app) {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => {
                    crate::util::log(&format!("app activation failed: HRESULT {:#x}", e.code().0));
                    return;
                }
            }
        }
        if let Err(e) = shell_execute_verb(verb, &file, &params, &dir, show) {
            // ERROR_CANCELLED: the user declined the elevation prompt.
            if e.code().0 as u32 != 0x800704C7 {
                crate::util::log(&format!("launch failed: HRESULT {:#x}", e.code().0));
            }
        }
    });
}

/// Where the weather comes from. The only website that a widget opens.
pub(super) const WEATHER_SITE: &str = "https://open-meteo.com/";

/// Opens a tool of Windows for a widget. Blocks: worker threads only.
pub(super) fn open_tool(target: &str) -> Result<(), String> {
    let known = target.starts_with("ms-settings:") || target == WEATHER_SITE;
    if !known && !Path::new(target).is_file() {
        return Err(tr("Not available on this version of Windows.", "この Windows では使用できません。").into());
    }
    let _com = shell_apartment();
    shell_execute(target, "", "", SW_SHOWNORMAL.0).map_err(|e| {
        crate::util::log(&format!("tool not opened: HRESULT {:#x}", e.code().0));
        tr("Windows could not open it.", "開けませんでした。").into()
    })
}

/// Opens a path with its default handler (only existing filesystem paths or folders).
pub fn open_path(path: &str) {
    let path = path.trim().to_string();
    if path.is_empty() || path.contains('\0') {
        return;
    }
    std::thread::spawn(move || {
        let _com = shell_apartment();
        let _ = shell_execute(&path, "", "", SW_SHOWNORMAL.0);
    });
}

fn check_drop_folder(folder: &str) -> Result<(), Refusal> {
    if folder.is_empty() || folder.contains('\0') || !Path::new(folder).is_dir() {
        return Err(Refusal::FolderUnavailable);
    }
    Ok(())
}

fn file_op(func: u32, files: Vec<String>, to: Option<String>) {
    let files: Vec<String> = files
        .into_iter()
        .filter(|f| !f.is_empty() && !f.contains('\0'))
        .collect();
    if files.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _com = shell_apartment();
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
        if let Some(folder) = &to && let Err(reason) = check_drop_folder(folder) {
            reason.report();
            return;
        }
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
    let t = crate::util::item_target(item);
    !t.is_empty() && !t.starts_with("::") && Path::new(&t).exists()
}

/// Opens Explorer with the item's target selected using the standard Shell API
/// `SHOpenFolderAndSelectItems` (avoids spawning `explorer.exe /select,...` command strings).
pub fn reveal_in_explorer(item: &Item) {
    let t = crate::util::item_target(item);
    if t.is_empty() || t.contains('\0') || !Path::new(&t).exists() {
        return;
    }
    std::thread::spawn(move || {
        let _com = shell_apartment();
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

/// A possible folder, not proof of one. Never probe a path or follow a link
/// here: this runs on the UI thread during drag-over.
pub(super) fn folder_candidate(item: &Item) -> Option<String> {
    if !item.is_folder_stack() && (item.kind != ItemKind::Shortcut || accepts_files(item)) {
        return None;
    }
    let t = crate::util::item_target(item);
    if t.is_empty()
        || t.contains('\0')
        || t.starts_with("::")
        || t.to_ascii_lowercase().starts_with("shell:")
    {
        None
    } else {
        Some(t)
    }
}

/// True if dropping files onto this item should open them with it.
/// Reject scripts and command hosts before accepting a drop.
pub fn accepts_files(item: &Item) -> bool {
    if item.kind != ItemKind::Shortcut {
        return false;
    }
    let t = crate::util::item_target(item);
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("shell:") || lower.starts_with("::") {
        return false;
    }
    is_safe_drop_target_path(&t)
}

#[cfg(all(test, feature = "live-os-tests"))]
mod apartment_tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    #[ignore = "initializes COM on a private Windows thread"]
    fn failed_apartment_switch_does_not_release_the_callers_com() {
        std::thread::spawn(|| unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            assert!(shell_apartment().is_none());
            // A failed STA request must leave the caller's MTA active.
            assert!(CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err());
            CoUninitialize();
            // Both successful initializations must be balanced, even S_FALSE.
            let outer = ComGuard::new(COINIT_MULTITHREADED).unwrap();
            let inner = ComGuard::new(COINIT_MULTITHREADED).unwrap();
            drop(inner);
            assert!(shell_apartment().is_none());
            drop(outer);
            assert!(shell_apartment().is_some());
        }).join().unwrap();
    }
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
    fn only_argumentless_apps_can_fall_back_after_activation_failure() {
        let fail = |_: &str, _: &str| Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        assert!(try_app_activation("Test!App", "--flag", fail).is_err());
        assert!(!try_app_activation("Test!App", "", fail).unwrap());
        assert!(try_app_activation("Test!App", "--flag", |_, args| {
            assert_eq!(args, "--flag");
            Ok(())
        }).unwrap());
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
    fn missing_stack_folder_is_not_a_drop_target() {
        let stack = Item::stack("Missing", "");
        assert_eq!(folder_candidate(&stack), None);
        for target in [file!(), concat!(file!(), "\\missing")] {
            let stack = Item::stack("Unavailable", target);
            let folder = folder_candidate(&stack).expect("defer verification until drop");
            assert_eq!(check_drop_folder(&folder), Err(Refusal::FolderUnavailable));
        }
        assert_eq!(check_drop_folder(".\0ignored"), Err(Refusal::FolderUnavailable));
        assert_eq!(check_drop_folder("."), Ok(()));
    }

    #[test]
    fn rejected_drops_warn_but_ordinary_clicks_do_not() {
        let item = Item::shortcut("Script", "app.bat");
        assert_eq!(prepare_launch(&item, &["doc.txt".into()]), Err(Refusal::UnsupportedDrop));
        assert_eq!(prepare_launch(&item, &[]).unwrap().0, "app.bat");
        assert_eq!(prepare_launch(&Item::shortcut("Empty", ""), &[]), Err(Refusal::InvalidLaunch));
    }

    #[test]
    fn arguments_only_reach_checked_executables() {
        let command = |dest: Option<&str>| {
            argument_command("app.lnk".into(), "doc.txt".into(), String::new(), |_| {
                Some((dest?.into(), "--open".into(), r"C:\Work".into()))
            })
        };
        assert!(command(None).is_none());
        for path in [
            "app.bat", "app.CMD", "cmd.exe", "powershell.exe", "other.lnk", "",
            r"shell:AppsFolder\Example!App", r"C:\Folder",
        ] {
            assert!(command(Some(path)).is_none());
        }
        assert_eq!(
            command(Some("editor.exe")),
            Some(("editor.exe".into(), "--open doc.txt".into(), r"C:\Work".into()))
        );
        let mut web = Item::web("Page", "https://example.org/");
        for browser in ["cmd.exe", "browser.bat", "browser.cmd", "powershell", "\"PowerShell.exe\""] {
            web.browser = browser.into();
            assert!(command_for(&web, &[]).is_none());
        }
        for (input, expected) in [
            ("browser.exe", "browser.exe"),
            ("firefox", "firefox.exe"),
            (r#""C:\Program Files\Browser\browser.exe""#, r"C:\Program Files\Browser\browser.exe"),
        ] {
            web.browser = input.into();
            assert_eq!(command_for(&web, &[]).unwrap().0, expected);
        }
        let shell = Item::shortcut("PowerShell", "powershell.exe");
        assert!(!accepts_files(&shell));
        assert!(command_for(&shell, &["doc.txt".into()]).is_none());
        assert!(command_for(&shell, &[]).is_some());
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
