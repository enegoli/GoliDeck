//! Finds what is behind an item's target, for its icon: the program a command runs,
//! the icon a `.lnk` shortcut sets, the handler of a URL protocol, a Store app.

use std::path::Path;

use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_DEFAULTICON, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
    ILFree, IShellItem, IShellLinkW, SHCreateItemFromIDList, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_PARENTRELATIVEPARSING, SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

pub use golideck_core::resolve_parse::{
    apps_folder_id, apps_folder_target, is_apps_folder, is_apps_folder_root,
    make_apps_folder_target, url_scheme,
};
use golideck_core::resolve_parse::parse_default_icon_spec;

use crate::util::{expand_env, from_wide, take_co_string};

/// Application user model id of the Windows Settings app.
const SETTINGS_APP: &str =
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

fn item_display_name(item: &IShellItem, sigdn: SIGDN) -> Option<String> {
    unsafe { item.GetDisplayName(sigdn).ok().and_then(take_co_string) }
}

/// If `pidl` points to a child of the Applications folder (Start menu / Store / MSIX app),
/// returns its canonical `shell:AppsFolder\<id>` target.
///
/// On Windows, `SIGDN_DESKTOPABSOLUTEPARSING` for an Applications folder child often
/// returns the bare AppUserModelID (e.g. `Claude_pzs8sxrjxfjjc!Claude` or `Chrome`)
/// without the `::{4234D49B-...}` prefix, so checking the parent shell item is required.
pub fn pidl_apps_folder_target(pidl: *const ITEMIDLIST) -> Option<String> {
    if pidl.is_null() {
        return None;
    }
    unsafe {
        let item: IShellItem = SHCreateItemFromIDList(pidl).ok()?;
        let parent = item.GetParent().ok()?;
        let parent_name = item_display_name(&parent, SIGDN_DESKTOPABSOLUTEPARSING)?;
        if !is_apps_folder_root(&parent_name) {
            return None;
        }
        let id = item_display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING)
            .or_else(|| item_display_name(&item, SIGDN_PARENTRELATIVEPARSING))?;
        make_apps_folder_target(&id)
    }
}

fn assoc(flags: windows::Win32::UI::Shell::ASSOCF, what: ASSOCSTR, key: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        AssocQueryStringW(
            flags,
            what,
            &HSTRING::from(key),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
        .ok()
        .ok()?;
        let s = from_wide(&buf);
        (!s.trim().is_empty()).then_some(s)
    }
}

/// Converts a "DefaultIcon" value ("path,index" or "path") into an icon spec ("path?index").
fn default_icon_spec(value: &str) -> Option<String> {
    let v = expand_env(value.trim().trim_matches('"'));
    parse_default_icon_spec(&v)
}

/// Icon spec of the program that handles a URL protocol (`https`, `mailto`, `ms-settings` ...).
pub fn protocol_icon(scheme: &str) -> Option<String> {
    if scheme == "ms-settings" {
        return Some(format!("shell:shell:AppsFolder\\{SETTINGS_APP}"));
    }
    if let Some(spec) =
        assoc(ASSOCF_IS_PROTOCOL, ASSOCSTR_DEFAULTICON, scheme).and_then(|v| default_icon_spec(&v))
    {
        let path = spec.split('?').next().unwrap_or("");
        if Path::new(path).exists() {
            return Some(spec);
        }
    }
    let exe = assoc(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, scheme)?;
    Path::new(&exe).exists().then(|| format!("shell:{exe}"))
}

/// The default web browser's executable.
pub fn default_browser() -> Option<String> {
    let exe = assoc(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, "https")?;
    Path::new(&exe).exists().then_some(exe)
}

fn reg_default(root: HKEY, sub: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        RegGetValueW(
            root,
            &HSTRING::from(sub),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let s = from_wide(&buf);
        (!s.is_empty()).then(|| expand_env(s.trim_matches('"')))
    }
}

/// A display-only hint, without the search path or per-user overrides.
pub fn machine_app_path(exe: &str) -> Option<String> {
    if exe.contains(['\\', '/', ':', '\0']) || !exe.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    reg_default(HKEY_LOCAL_MACHINE, &format!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}"
    ))
}

/// Finds a program by name as "Run" does: the search path, then the "App Paths" registry.
pub fn find_program(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['\\', '/']) {
        return None;
    }
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut file_part = PWSTR::null();
        let n = SearchPathW(
            PCWSTR::null(),
            &HSTRING::from(name),
            &HSTRING::from(".exe"),
            Some(&mut buf),
            Some(&mut file_part),
        );
        if n > 0 && (n as usize) < buf.len() {
            return Some(from_wide(&buf));
        }
    }
    let exe = if Path::new(name).extension().is_some() {
        name.to_string()
    } else {
        format!("{name}.exe")
    };
    let sub = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}");
    reg_default(HKEY_CURRENT_USER, &sub)
        .or_else(|| reg_default(HKEY_LOCAL_MACHINE, &sub))
        .filter(|p| Path::new(p).exists())
}

/// Icon spec for a command as typed into "Run" (`cmd`, `services.msc`, `ms-settings:` ...).
pub fn command_icon(command: &str) -> Option<String> {
    let line = expand_env(command.trim());
    if line.is_empty() {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("shell:") {
        return Some(format!("shell:{line}"));
    }
    if line.starts_with("::") {
        return Some(format!("shell:{line}"));
    }
    if Path::new(&line).exists() {
        return Some(format!("shell:{line}"));
    }
    let (file, _) = crate::util::split_command(&line);
    if Path::new(&file).exists() {
        return Some(format!("shell:{file}"));
    }
    if !(file.len() >= 2 && file.as_bytes()[1] == b':')
        && let Some(scheme) = url_scheme(&file) {
            return protocol_icon(&scheme);
        }
    find_program(&file).map(|p| format!("shell:{p}"))
}

/// Load the shortcut itself, without invoking Resolve or testing its destination.
pub(crate) fn load_link(lnk: &Path) -> Option<IShellLinkW> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).ok()?;
        Some(link)
    }
}

/// Read all launch fields from the same link. Never use the icon path as a program.
pub fn shortcut_command(lnk: &str) -> Option<(String, String, String)> {
    let link = load_link(Path::new(lnk))?;
    let mut buf = vec![0u16; 32768];
    unsafe {
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let path = expand_env(&from_wide(&buf));
        if !Path::new(&path).is_absolute() || !Path::new(&path).is_file() {
            return None;
        }
        buf.fill(0);
        link.GetArguments(&mut buf).ok()?;
        let args = from_wide(&buf);
        buf.fill(0);
        link.GetWorkingDirectory(&mut buf).ok()?;
        Some((path, args, expand_env(&from_wide(&buf))))
    }
}

/// Icon location set in a `.lnk` shortcut, else its target: (path, icon index).
pub fn shortcut_icon(lnk: &str) -> Option<(String, Option<i32>)> {
    let link = load_link(Path::new(lnk))?;
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut index = 0i32;
        if link.GetIconLocation(&mut buf, &mut index).is_ok() {
            let p = expand_env(&from_wide(&buf));
            if !p.is_empty() && (crate::shortcuts::remote_path(&p) || Path::new(&p).exists()) {
                return Some((p, Some(index)));
            }
        }
        let mut buf = vec![0u16; 1024];
        if link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).is_ok() {
            let p = expand_env(&from_wide(&buf));
            if !p.is_empty() && (crate::shortcuts::remote_path(&p) || Path::new(&p).exists()) {
                return Some((p, None));
            }
        }
        if let Ok(pidl) = link.GetIDList() {
            let target = pidl_apps_folder_target(pidl);
            ILFree(Some(pidl));
            if let Some(t) = target {
                return Some((t, None));
            }
        }
        None
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{SHCreateItemFromParsingName, SHGetIDListFromObject};

    #[test]
    #[ignore = "reads temporary Windows Shell links without executing them"]
    fn checks_link_destination_before_building_a_drop_command() {
        let dir = crate::shortcuts::link_test_temp_dir()
            .join(format!("golideck-link-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            for name in ["sample.exe", "sample.bat", "sample.cmd", "powershell.exe"] {
                let target = dir.join(name);
                let path = dir.join(format!("{name}.lnk"));
                std::fs::write(&target, []).unwrap();
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
                link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).unwrap();
                link.SetArguments(&HSTRING::from("--open")).unwrap();
                let file: IPersistFile = link.cast().unwrap();
                file.Save(&HSTRING::from(path.as_os_str()), true).unwrap();
                let item = crate::config::Item::shortcut("Sample", path.to_string_lossy());
                let command = crate::dock::launch::command_for(&item, &["doc.txt".into()]);
                if name == "sample.exe" {
                    let (program, args, cwd) = command.unwrap();
                    assert_eq!(Path::new(&program), target);
                    assert_eq!(args, "--open doc.txt");
                    assert_eq!(Path::new(&cwd), dir);
                } else {
                    assert!(command.is_none());
                }
            }
            CoUninitialize();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "queries live Windows Shell COM / AppsFolder"]
    fn pidl_resolves_apps_folder_child() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let target = format!("shell:AppsFolder\\{SETTINGS_APP}");
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&target), None)
                .expect("Windows Settings app in AppsFolder");
            let pidl = SHGetIDListFromObject(&item).expect("pidl for AppsFolder child");
            let resolved = pidl_apps_folder_target(pidl);
            ILFree(Some(pidl));
            assert_eq!(resolved.as_deref(), Some(target.as_str()));

            let explorer = crate::util::explorer_exe();
            let file_item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&explorer), None)
                .expect("explorer.exe shell item");
            let file_pidl = SHGetIDListFromObject(&file_item).expect("pidl for explorer.exe");
            let file_resolved = pidl_apps_folder_target(file_pidl);
            ILFree(Some(file_pidl));
            assert_eq!(file_resolved, None);
            CoUninitialize();
        }
    }

    #[test]
    #[ignore = "queries live Windows PATH / App Paths registry"]
    fn finds_programs() {
        let cmd = find_program("cmd").expect("cmd.exe");
        assert!(cmd.to_lowercase().ends_with("cmd.exe"));
        assert!(command_icon("services.msc").is_some());
        assert!(command_icon("cmd /k dir").is_some());
    }
}
