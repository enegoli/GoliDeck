//! Read a Shell Link without resolving, searching for or opening its destination.

use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::UI::Shell::{
    CLSID_ControlPanel, CLSID_MyComputer, CLSID_Printers, CLSID_RecycleBin, EXP_DARWIN_ID_SIG,
    EXP_PROPERTYSTORAGE_SIG, EXP_SPECIAL_FOLDER_SIG, EXP_SZ_ICON_SIG, EXP_SZ_LINK_SIG, ILFree,
    IShellLinkDataList, IShellLinkW, SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING,
    SLDF_FORCE_NO_LINKINFO, SLDF_FORCE_UNCNAME, SLDF_HAS_ARGS, SLDF_HAS_DARWINID,
    SLDF_HAS_ICONLOCATION, SLDF_HAS_ID_LIST, SLDF_HAS_LINK_INFO, SLDF_HAS_NAME, SLDF_HAS_RELPATH,
    SLDF_HAS_WORKINGDIR, SLDF_RUN_IN_SEPARATE, SLDF_RUN_WITH_SHIMLAYER, SLDF_RUNAS_USER,
    SLDF_UNICODE, SLDF_VALID, SLGP_RAWPATH, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL,
};
use windows::core::{GUID, Interface};

use super::{Details, Reason};
use crate::config::RunMode;
use crate::resolve;
use crate::util::{expand_env, take_co_string};

pub(super) const LIMIT: u64 = 1024 * 1024;

/// Only the target's RelativePath has a defined base in MS-SHLLINK. Never let
/// a drive-relative name, missing variable or device path inherit process state.
fn direct_path(raw: &str, relative_to: Option<&Path>) -> Result<String, Reason> {
    let value = expand_env(raw);
    let path = Path::new(&value);
    if value.is_empty() || value.trim() != value || value.contains(['%', '"', '?', '*', '\0']) {
        return Err(Reason::Special);
    }
    let full = if path.is_absolute() {
        path.to_owned()
    } else {
        if path.has_root() || value.contains(':') {
            return Err(Reason::Special);
        }
        relative_to
            .and_then(Path::parent)
            .ok_or(Reason::Special)?
            .join(path)
    };
    if !full.is_absolute() {
        return Err(Reason::Special);
    }
    let mut normalized = PathBuf::new();
    for part in full.components() {
        match part {
            Component::Prefix(p) if !matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..)) => {
                return Err(Reason::Special);
            }
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(Reason::Special);
                }
            }
            Component::CurDir => {}
            Component::Normal(name) => {
                let name = name.to_str().ok_or(Reason::Invalid)?;
                if name.contains(':') || name.ends_with(['.', ' ']) {
                    return Err(Reason::Special);
                }
                normalized.push(name);
            }
            _ => normalized.push(part),
        }
    }
    normalized
        .into_os_string()
        .into_string()
        .map_err(|_| Reason::Invalid)
}

fn shell_target(raw: &str) -> Option<String> {
    if raw.contains(['"', '%', '\0']) {
        return None;
    }
    if let Some(app) = resolve::apps_folder_target(raw) {
        return Some(app);
    }
    let id = GUID::try_from(raw.strip_prefix("::{")?.strip_suffix('}')?).ok()?;
    [
        CLSID_MyComputer,
        CLSID_ControlPanel,
        CLSID_Printers,
        CLSID_RecycleBin,
    ]
    .contains(&id)
    .then(|| format!("::{{{id:?}}}"))
}

fn check_flags(flags: u32) -> Result<(), Reason> {
    if flags & SLDF_HAS_DARWINID.0 as u32 != 0 {
        return Err(Reason::Installer);
    }
    let unsupported = SLDF_RUN_WITH_SHIMLAYER.0 | SLDF_RUN_IN_SEPARATE.0 | SLDF_FORCE_UNCNAME.0;
    if flags & (!SLDF_VALID.0 | unsupported) as u32 != 0 {
        return Err(Reason::Special);
    }
    Ok(())
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], Reason> {
    let (chunk, rest) = bytes.split_first_chunk().ok_or(Reason::Invalid)?;
    *bytes = rest;
    Ok(*chunk)
}

fn guid(bytes: &mut &[u8]) -> Result<GUID, Reason> {
    Ok(GUID::from_values(
        u32::from_le_bytes(take(bytes)?),
        u16::from_le_bytes(take(bytes)?),
        u16::from_le_bytes(take(bytes)?),
        take(bytes)?,
    ))
}

/// A length-prefixed block includes its own DWORD size. Zero terminates a list.
fn block<'a>(bytes: &mut &'a [u8]) -> Result<Option<&'a [u8]>, Reason> {
    let size = u32::from_le_bytes(take(bytes)?) as usize;
    if size == 0 {
        return Ok(None);
    }
    let len = size.checked_sub(4).ok_or(Reason::Invalid)?;
    Ok(Some(bytes.split_off(..len).ok_or(Reason::Invalid)?))
}

// MS-PROPSTORE: Reserved byte, VT_LPWSTR with padding, then a counted
// null-terminated UTF-16 value. An explicit desktop AppID is not by itself
// evidence that the app can be launched through AppsFolder.
fn app_id(mut value: &[u8]) -> Result<String, Reason> {
    if take::<5>(&mut value)? != [0, 31, 0, 0, 0] {
        return Err(Reason::Special);
    }
    let len = u32::from_le_bytes(take(&mut value)?) as usize;
    if !(2..=129).contains(&len) {
        return Err(Reason::Special);
    }
    let mut units = Vec::with_capacity(len);
    for _ in 0..len {
        units.push(u16::from_le_bytes(take(&mut value)?));
    }
    if units.pop() != Some(0) || units.contains(&0) || value.iter().any(|&b| b != 0) {
        return Err(Reason::Invalid);
    }
    String::from_utf16(&units).map_err(|_| Reason::Invalid)
}

// Keep only cached item/display metadata. An AppUserModel relaunch command
// or a private property must not be silently discarded.
fn check_properties(mut bytes: &[u8], fields: &mut Layout) -> Result<(), Reason> {
    while let Some(mut store) = block(&mut bytes)? {
        if &take::<4>(&mut store)? != b"1SPS" {
            return Err(Reason::Special);
        }
        let format = guid(&mut store)?;
        while let Some(mut property) = block(&mut store)? {
            let id = u32::from_le_bytes(take(&mut property)?);
            if (format.to_u128(), id) == (0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3, 5) {
                if fields.app_id.replace(app_id(property)?).is_some() {
                    return Err(Reason::Special);
                }
                continue;
            }
            if !matches!(
                (format.to_u128(), id),
                (0xb725f130_47ef_101a_a5f1_02608c9eebac, 2 | 4 | 10 | 12..=16) // item
                | (0x46588ae2_4cbc_4338_bbfc_139326986dce, 4) // Shell's link target cache
                | (0x28636aa6_953d_11d2_b5d6_00c04fd918d0, 5 | 11 | 24 | 25 | 30) // shell
                | (0x446d16b1_8dad_4870_a748_402ea43d788c, 100 | 104) // cache/volume
                | (0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25, 2 | 3 | 5 | 8) // link
            ) {
                return Err(Reason::Special);
            }
        }
        if !store.is_empty() {
            return Err(Reason::Invalid);
        }
    }
    if !bytes.is_empty() {
        return Err(Reason::Invalid);
    }
    Ok(())
}

#[derive(Default)]
struct Layout {
    has_id_list: bool,
    app_id: Option<String>,
    relative: Option<String>,
    args: Option<String>,
}

fn read_header(bytes: &mut &[u8]) -> Result<([u8; 76], u32), Reason> {
    let header = take::<76>(bytes)?;
    if header[..4] != 76u32.to_le_bytes() || guid(&mut &header[4..])? != ShellLink {
        return Err(Reason::Invalid);
    }
    let flags = u32::from_le_bytes(header[20..24].try_into().unwrap());
    Ok((header, flags))
}

fn link_info<'a>(bytes: &mut &'a [u8], flags: u32) -> Result<Option<&'a [u8]>, Reason> {
    if flags & SLDF_HAS_ID_LIST.0 as u32 != 0 {
        let size = u16::from_le_bytes(take(bytes)?) as usize;
        *bytes = bytes.get(size..).ok_or(Reason::Invalid)?;
    }
    if flags & SLDF_HAS_LINK_INFO.0 as u32 == 0 {
        return Ok(None);
    }
    block(bytes)?.map(Some).ok_or(Reason::Invalid)
}

/// A byte-for-byte copy rebases RelativePath. Even protected or otherwise
/// unsupported links must pass this check, without loading them into COM.
pub(super) fn check_relocation(mut bytes: &[u8]) -> Result<(), Reason> {
    let (_, flags) = read_header(&mut bytes)?;
    if flags & SLDF_HAS_RELPATH.0 as u32 == 0 {
        return Ok(());
    }
    let info = link_info(&mut bytes, flags)?.ok_or(Reason::Relative)?;
    if flags & SLDF_FORCE_NO_LINKINFO.0 as u32 != 0 || info.len() < 24 {
        return Err(Reason::Relative);
    }
    // LinkInfo offsets include the DWORD already consumed by block(). Accept
    // a relative fallback only with an independent absolute LocalBasePath.
    let kinds = u32::from_le_bytes(info[4..8].try_into().unwrap());
    let offset = u32::from_le_bytes(info[12..16].try_into().unwrap()) as usize;
    if kinds & 1 == 0
        || offset < 28
        || !matches!(
            info.get(offset - 4..),
            Some([b'A'..=b'Z' | b'a'..=b'z', b':', b'\\', ..])
        )
    {
        return Err(Reason::Relative);
    }
    Ok(())
}

/// IShellLinkDataList can look up a signature but cannot enumerate unknown
/// blocks. Walk the bounded MS-SHLLINK sections before handing the link to COM.
fn layout(mut bytes: &[u8]) -> Result<Layout, Reason> {
    let (header, flags) = read_header(&mut bytes)?;
    check_flags(flags)?;
    let show = u32::from_le_bytes(header[60..64].try_into().unwrap());
    if !matches!(show, 1 | 3 | 7) || header[64..66] != [0; 2] {
        return Err(Reason::Special);
    }
    let mut fields = Layout {
        has_id_list: flags & SLDF_HAS_ID_LIST.0 as u32 != 0,
        ..Layout::default()
    };
    link_info(&mut bytes, flags)?;
    let unicode = flags & SLDF_UNICODE.0 as u32 != 0;
    for field in [
        SLDF_HAS_NAME,
        SLDF_HAS_RELPATH,
        SLDF_HAS_WORKINGDIR,
        SLDF_HAS_ARGS,
        SLDF_HAS_ICONLOCATION,
    ] {
        if flags & field.0 as u32 == 0 {
            continue;
        }
        let chars = u16::from_le_bytes(take(&mut bytes)?) as usize;
        let len = if unicode { chars * 2 } else { chars };
        let data = bytes.split_off(..len).ok_or(Reason::Invalid)?;
        if unicode {
            let units: Vec<_> = data
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            let text = String::from_utf16(&units).map_err(|_| Reason::Invalid)?;
            if text.contains('\0') {
                return Err(Reason::Invalid);
            }
            if field == SLDF_HAS_RELPATH {
                fields.relative = Some(text);
            } else if field == SLDF_HAS_ARGS {
                fields.args = Some(text);
            }
        } else if data.contains(&0) {
            return Err(Reason::Invalid);
        }
    }
    const TRACKER: u32 = 0xa0000003;
    const KNOWN_FOLDER: u32 = 0xa000000b;
    while let Some(mut extra) = block(&mut bytes)? {
        match u32::from_le_bytes(take(&mut extra)?) {
            EXP_DARWIN_ID_SIG => return Err(Reason::Installer),
            EXP_SZ_LINK_SIG | EXP_SZ_ICON_SIG | TRACKER | KNOWN_FOLDER | EXP_SPECIAL_FOLDER_SIG => {
            }
            EXP_PROPERTYSTORAGE_SIG => check_properties(extra, &mut fields)?,
            _ => return Err(Reason::Special),
        }
    }
    if !bytes.is_empty() {
        return Err(Reason::Special);
    }
    Ok(fields)
}

fn text(read: impl FnOnce(&mut [u16]) -> windows::core::Result<()>) -> Result<String, Reason> {
    // MS-SHLLINK StringData lengths are unsigned 16-bit character counts.
    let mut buf = vec![0; u16::MAX as usize + 2];
    read(&mut buf).map_err(|_| Reason::Invalid)?;
    let len = buf.iter().position(|&c| c == 0).ok_or(Reason::Invalid)?;
    String::from_utf16(&buf[..len]).map_err(|_| Reason::Invalid)
}

fn destination(link: &IShellLinkW, path: &Path, fields: &Layout) -> Result<String, Reason> {
    let raw =
        text(|buf| unsafe { link.GetPath(buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) })?;
    if !raw.is_empty() {
        if let Some(target) = shell_target(&raw) {
            return Ok(target);
        }
        return direct_path(
            &raw,
            (fields.relative.as_ref() == Some(&raw)).then_some(path),
        );
    }
    if !fields.has_id_list {
        return direct_path(
            fields.relative.as_deref().ok_or(Reason::Invalid)?,
            Some(path),
        );
    }
    unsafe {
        let pidl = link.GetIDList().map_err(|_| Reason::Invalid)?;
        if pidl.is_null() {
            return Err(Reason::Invalid);
        }
        // A bare parsing name is an AUMID only under the Applications folder.
        let target = resolve::pidl_apps_folder_target(pidl).or_else(|| {
            SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING)
                .ok()
                .and_then(take_co_string)
        });
        ILFree(Some(pidl));
        target
            .as_deref()
            .and_then(shell_target)
            .ok_or(Reason::Special)
    }
}

pub(super) fn inspect(path: &Path, bytes: &[u8]) -> Result<Details, Reason> {
    let fields = layout(bytes)?;
    let link = resolve::load_link(path).ok_or(Reason::Invalid)?;
    unsafe {
        let list: IShellLinkDataList = link.cast().map_err(|_| Reason::Special)?;
        let flags = list.GetFlags().map_err(|_| Reason::Special)?;
        check_flags(flags)?;
        let run = match link.GetShowCmd().map_err(|_| Reason::Invalid)? {
            SW_SHOWNORMAL => RunMode::Normal,
            SW_SHOWMAXIMIZED => RunMode::Maximized,
            SW_SHOWMINNOACTIVE => RunMode::Minimized,
            _ => return Err(Reason::Special),
        };
        let target = destination(&link, path, &fields)?;
        if fields.app_id.is_some() && fields.app_id.as_deref() != resolve::apps_folder_id(&target) {
            return Err(Reason::Special);
        }
        // GetArguments can truncate; use the counted Unicode string verbatim.
        let args = match fields.args {
            Some(args) => args,
            None => text(|buf| link.GetArguments(buf))?,
        };
        let workdir = text(|buf| link.GetWorkingDirectory(buf))?;
        let mut index = 0;
        let icon = text(|buf| link.GetIconLocation(buf, &mut index))?;
        // WorkingDir and IconLocation do not specify a base directory.
        let absolute = |value: &str| {
            if value.is_empty() {
                Ok(String::new())
            } else {
                direct_path(value, None)
            }
        };
        let icon = absolute(&icon)?;
        Ok(Details {
            target,
            args,
            workdir: absolute(&workdir)?,
            icon: if icon.is_empty() || (index == 0 && icon.to_ascii_lowercase().ends_with(".ico"))
            {
                icon
            } else {
                format!("{icon}?{index}")
            },
            run,
            admin: flags & SLDF_RUNAS_USER.0 as u32 != 0,
            description: text(|buf| link.GetDescription(buf))?,
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn paths_do_not_depend_on_the_current_directory() {
        let link = Some(Path::new(r"C:\Dock\Links\sample.lnk"));
        assert_eq!(
            direct_path(r"..\Tools\日本語.exe", link).unwrap(),
            r"C:\Dock\Tools\日本語.exe"
        );
        assert_eq!(
            direct_path(r"Z:\offline\tool.exe", link).unwrap(),
            r"Z:\offline\tool.exe"
        );
        assert_eq!(
            direct_path(r"\\server\share\tool.exe", link).unwrap(),
            r"\\server\share\tool.exe"
        );
        for raw in [
            "",
            r"\rooted",
            "C:relative",
            r"\\?\C:\x",
            r"\\.\pipe\x",
            r"..\..\..\tool",
            r"%GOLIDECK_TEST_UNDEFINED_57C98%\tool",
            r"C:\folder\app.lnk.",
            "shell:other",
        ] {
            assert!(direct_path(raw, link).is_err(), "{raw}");
        }
        assert!(direct_path("tool.exe", Some(Path::new("relative.lnk"))).is_err());
        assert!(direct_path("icons.dll", None).is_err());
    }

    #[test]
    fn shell_targets_require_apps_folder_or_a_known_root() {
        let app = r"shell:AppsFolder\Example_0000000000000!App";
        assert_eq!(shell_target(app).as_deref(), Some(app));
        let pc = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
        assert_eq!(shell_target(pc).as_deref(), Some(pc));
        for raw in [
            "Example!App",
            "shell:startup",
            "::{11111111-1111-1111-1111-111111111111}",
            &format!(r"{pc}\child"),
        ] {
            assert!(shell_target(raw).is_none());
        }
    }

    pub(crate) fn header() -> Vec<u8> {
        let mut bytes = vec![0u8; 76];
        bytes[..4].copy_from_slice(&76u32.to_le_bytes());
        bytes[4..20].copy_from_slice(&[1, 20, 2, 0, 0, 0, 0, 0, 192, 0, 0, 0, 0, 0, 0, 70]);
        bytes[60..64].copy_from_slice(&1u32.to_le_bytes());
        bytes
    }

    #[test]
    fn counted_arguments_are_never_trimmed_expanded_or_truncated() {
        let mut bytes = header();
        let flags = SLDF_UNICODE.0 | SLDF_HAS_RELPATH.0 | SLDF_HAS_ARGS.0;
        bytes[20..24].copy_from_slice(&flags.to_le_bytes());
        let relative = r"..\app.exe";
        let args = format!(r#"   "%TEMP%"  --name="{}"  "#, "日本語".repeat(500));
        for value in [relative, &args] {
            bytes.extend_from_slice(&(value.encode_utf16().count() as u16).to_le_bytes());
            bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        }
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let parsed = layout(&bytes).unwrap();
        assert_eq!(parsed.relative.as_deref(), Some(relative));
        assert_eq!(parsed.args, Some(args));
        let n = bytes.len();
        bytes[n - 8..n - 6].fill(0);
        assert!(matches!(layout(&bytes), Err(Reason::Invalid)));
    }

    #[test]
    fn rejects_installer_special_and_unknown_link_data() {
        let mut bytes = header();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        assert!(layout(&bytes).is_ok());
        bytes[20..24].copy_from_slice(&SLDF_HAS_DARWINID.0.to_le_bytes());
        assert!(matches!(layout(&bytes), Err(Reason::Installer)));
        for flag in [SLDF_RUN_WITH_SHIMLAYER.0, SLDF_RUN_IN_SEPARATE.0, i32::MIN] {
            bytes[20..24].copy_from_slice(&flag.to_le_bytes());
            assert!(matches!(layout(&bytes), Err(Reason::Special)));
        }
        bytes[20..24].fill(0);
        bytes[76..80].copy_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&EXP_DARWIN_ID_SIG.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        assert!(matches!(layout(&bytes), Err(Reason::Installer)));
        for sig in [0xa0000002u32, 0xa0000008, 0xdeadbeef] {
            bytes[80..84].copy_from_slice(&sig.to_le_bytes());
            assert!(matches!(layout(&bytes), Err(Reason::Special)));
        }
        bytes[76..80].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(layout(&bytes).is_err());
        for n in 0..80 {
            assert!(layout(&bytes[..n]).is_err());
        }
        // The same property set can contain a known Shell cache key or a private key.
        let mut store = vec![40, 0, 0, 0, b'1', b'S', b'P', b'S'];
        store.extend_from_slice(&[
            0xe2, 0x8a, 0x58, 0x46, 0xbc, 0x4c, 0x38, 0x43, 0xbb, 0xfc, 0x13, 0x93, 0x26, 0x98,
            0x6d, 0xce,
        ]);
        store.extend_from_slice(&[12, 0, 0, 0, 4, 0, 0, 0]);
        store.resize(44, 0);
        let mut fields = Layout::default();
        assert!(check_properties(&store, &mut fields).is_ok());
        store[28] = 99;
        assert!(matches!(
            check_properties(&store, &mut fields),
            Err(Reason::Special)
        ));
    }

    #[test]
    fn app_user_model_id_must_be_a_complete_string() {
        let mut property = vec![0, 31, 0, 0, 0, 4, 0, 0, 0];
        property.extend("A!B\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(app_id(&property).unwrap(), "A!B");
        property.pop();
        assert_eq!(app_id(&property), Err(Reason::Invalid));
        property[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(app_id(&property).is_err());
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live {
    use super::*;
    use crate::shortcuts::{inspect, link_test_temp_dir};
    use crate::util::ComGuard;
    use std::fs;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, IPersistFile,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_ComputerFolder, KF_FLAG_DONT_VERIFY, SHGetKnownFolderIDList,
    };
    use windows::core::HSTRING;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[ignore = "reads synthetic Windows Shell links without launching anything"]
    fn reads_offline_link_without_modifying_it() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let dir = link_test_temp_dir().join(format!("golideck-link-{:?}", GUID::new().unwrap()));
        fs::create_dir(&dir).unwrap();
        let _cleanup = Scratch(dir.clone());
        let target = dir.join("offline.exe");
        let path = dir.join("sample.lnk");
        let icon = dir.join("icons.dll");
        let args = r#"  --example="a b"   %TEMP% "日本語"  "#;
        fs::write(&target, []).unwrap();
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from(args)).unwrap();
            link.SetDescription(&HSTRING::from("テスト")).unwrap();
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .unwrap();
            link.SetIconLocation(&HSTRING::from(icon.as_os_str()), -12)
                .unwrap();
            link.SetShowCmd(SW_SHOWMAXIMIZED).unwrap();
            let list: IShellLinkDataList = link.cast().unwrap();
            list.SetFlags(list.GetFlags().unwrap() | SLDF_RUNAS_USER.0 as u32)
                .unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(path.as_os_str()), true).unwrap();
        }
        fs::remove_file(&target).unwrap();
        let mut original = fs::read(&path).unwrap();
        super::check_relocation(&original).unwrap();
        let details = inspect(&path).unwrap();
        assert_eq!(Path::new(&details.target), target);
        assert_eq!(details.args, args);
        assert_eq!(details.description, "テスト");
        assert_eq!(Path::new(&details.workdir), dir);
        assert_eq!(details.icon, format!("{}?-12", icon.display()));
        assert_eq!(details.run, RunMode::Maximized);
        assert!(details.admin);
        assert_eq!(fs::read(&path).unwrap(), original);
        original[64] = b'A';
        fs::write(&path, &original).unwrap();
        assert!(matches!(inspect(&path), Err(Reason::Special)));
        assert_eq!(fs::read(&path).unwrap(), original);
        let pc = dir.join("computer.lnk");
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let pidl = SHGetKnownFolderIDList(
                &FOLDERID_ComputerFolder,
                KF_FLAG_DONT_VERIFY.0 as u32,
                None,
            )
            .unwrap();
            let set = link.SetIDList(pidl);
            ILFree(Some(pidl));
            set.unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(pc.as_os_str()), true).unwrap();
        }
        assert_eq!(
            inspect(&pc).unwrap().target,
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"
        );
    }
}
