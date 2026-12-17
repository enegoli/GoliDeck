//! Immutable, data-relative copies. A previous config, another window or Undo
//! can still reference any published file, even after a failed config save.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use golideck_core::security::path::{is_safe_single_name, safe_relative};
use windows::Win32::Foundation::{ERROR_HANDLE_EOF, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CopyFileW, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, FindClose, FindFirstStreamW,
    FindNextStreamW, FindStreamInfoStandard, GetFileInformationByHandle, GetVolumeInformationW,
    QueryDosDeviceW, WIN32_FIND_STREAM_DATA,
};
use windows::Win32::System::SystemServices::FILE_NAMED_STREAMS;
use windows::core::HSTRING;

use super::{Reason, lnk};

const MAX_BYTES: u64 = 16 << 20;

pub(super) fn copy_shortcut(path: &Path) -> Result<String, Reason> {
    copy_shortcut_in(path, &crate::paths::data_dir())
}

fn copy_shortcut_in(path: &Path, data: &Path) -> Result<String, Reason> {
    let ext = extension(path);
    if !matches!(ext.as_str(), "lnk" | "url") {
        return Err(Reason::Invalid);
    }
    store(path, data, "shortcuts", &ext)
}

pub(super) fn preserve_icon(spec: &str, target: &str) -> String {
    if spec.trim().is_empty() {
        return String::new();
    }
    preserve_icon_in(spec, target, &crate::paths::data_dir())
}

fn preserve_icon_in(spec: &str, target: &str, data: &Path) -> String {
    let spec = spec.trim();
    if spec.is_empty() || spec.contains('\0') {
        return String::new();
    }
    let name = match spec.rsplit_once('?') {
        Some((name, index)) if index.trim().parse::<i32>().is_ok() => name,
        Some(_) => return String::new(),
        None => spec,
    };
    let expanded = crate::util::expand_env(name.trim().trim_matches('"'));
    let path = Path::new(&expanded);
    let ext = extension(path);
    if matches!(ext.as_str(), "exe" | "dll" | "icl" | "mun" | "cpl") {
        // Keep the resource index (including negative resource IDs). Never
        // load a module, extract its icon or copy a program into the profile.
        return match checked_parents(path).and_then(|_dirs| open_checked(path, false)) {
            Ok(_) => spec.to_owned(),
            Err(e) if e.kind() == ErrorKind::NotFound => spec.to_owned(),
            Err(_) => String::new(),
        };
    }
    if !crate::images::IMAGE_EXTS.contains(&ext.as_str()) && ext != "svg" {
        return String::new();
    }
    let relative = path.strip_prefix(data).unwrap_or(path);
    if relative.starts_with("icons")
        && let Some(name) = relative.to_str().filter(|s| !s.contains('%'))
        && let Some(local) = safe_relative(data, name)
        && checked_parents(&local)
            .and_then(|_dirs| open_checked(&local, false))
            .is_ok()
    {
        return name.to_owned();
    }
    if expanded.eq_ignore_ascii_case(&crate::util::expand_env(target.trim().trim_matches('"'))) {
        return String::new();
    }
    // WIC decodes standalone images directly; ?0 would request a PE resource.
    store(path, data, "icons", &ext).unwrap_or_default()
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "unsupported shortcut or icon file")
}

// Reject paths before a filesystem probe. A drive letter alone is not proof
// of locality: even GetDriveType can try to reconnect a mapped network drive.
pub(super) fn checked_parents(path: &Path) -> io::Result<Vec<File>> {
    let raw = path.to_str().ok_or_else(invalid)?;
    if !matches!(
        raw.as_bytes(),
        [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\' | b'/', ..]
    ) || !raw[3..].split(['\\', '/']).all(|name| {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ');
        is_safe_single_name(name)
            && (stem.is_empty() || is_safe_single_name(stem))
            && !matches!(
                stem.to_ascii_uppercase().as_str(),
                "CONIN$" | "CONOUT$" | "COM¹" | "COM²" | "COM³" | "LPT¹" | "LPT²" | "LPT³"
            )
    }) {
        return Err(invalid());
    }
    if !local_drive(&raw[..2]) {
        return Err(invalid());
    }
    // Walk from the drive root, not from the leaf: a junction in an ancestor
    // must never be traversed. Retain handles without delete sharing.
    let dirs: Vec<_> = path.ancestors().skip(1).collect();
    dirs.into_iter()
        .rev()
        .skip(1)
        .map(|dir| open_checked(dir, true))
        .collect()
}

pub(super) fn local_drive(drive: &str) -> bool {
    let mut device = [0u16; 1024];
    let n = unsafe { QueryDosDeviceW(&HSTRING::from(drive), Some(&mut device)) };
    n != 0
        && crate::util::from_wide(&device)
            .strip_prefix(r"\Device\HarddiskVolume")
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

fn open_checked(path: &Path, directory: bool) -> io::Result<File> {
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL;
    let mut share = FILE_SHARE_READ;
    if directory {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
        share |= FILE_SHARE_WRITE;
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(share.0)
        .custom_flags(flags.0)
        .open(path)?;
    let meta = file.metadata()?;
    let reject = FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if meta.file_attributes() & reject.0 != 0 || meta.is_dir() != directory {
        return Err(invalid());
    }
    Ok(file)
}

// Called only after checking the drive and rejecting volume mount points.
fn supports_streams(path: &Path) -> io::Result<bool> {
    let root = path.ancestors().last().ok_or_else(invalid)?;
    let mut flags = 0;
    unsafe {
        GetVolumeInformationW(
            &HSTRING::from(root.as_os_str()),
            None,
            None,
            None,
            Some(&mut flags),
            None,
        )?;
    }
    Ok(flags & FILE_NAMED_STREAMS != 0)
}

#[derive(PartialEq)]
struct Contents {
    bytes: Vec<u8>,
    streams: BTreeMap<String, Vec<u8>>,
    encrypted: bool,
}

fn read_bounded(file: &File, remaining: &mut u64) -> io::Result<Vec<u8>> {
    if file.metadata()?.len() > *remaining {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(*remaining + 1).read_to_end(&mut bytes)?;
    *remaining = remaining
        .checked_sub(bytes.len() as u64)
        .ok_or_else(invalid)?;
    Ok(bytes)
}

fn contents(path: &Path, file: &File, streams_supported: bool) -> io::Result<Contents> {
    let mut limit = match extension(path).as_str() {
        "lnk" => 1 << 20,
        "url" => super::internet::LIMIT,
        "svg" => 2 << 20,
        _ => MAX_BYTES,
    };
    let mut result = Contents {
        bytes: read_bounded(file, &mut limit)?,
        streams: BTreeMap::new(),
        encrypted: file.metadata()?.file_attributes() & FILE_ATTRIBUTE_ENCRYPTED.0 != 0,
    };
    if !streams_supported {
        return Ok(result);
    }
    // Do not collapse files with different Zone.Identifier (or any other
    // named stream), even when the shortcut bytes themselves are identical.
    let mut remaining = MAX_BYTES - result.bytes.len() as u64;
    let mut entry = WIN32_FIND_STREAM_DATA::default();
    let handle = unsafe {
        FindFirstStreamW(
            &HSTRING::from(path.as_os_str()),
            FindStreamInfoStandard,
            (&raw mut entry).cast(),
            None,
        )?
    };
    let status = (|| -> io::Result<()> {
        loop {
            let name = crate::util::from_wide(&entry.cStreamName);
            if name != "::$DATA" {
                if result.streams.len() >= 32
                    || !name.starts_with(':')
                    || !name.ends_with(":$DATA")
                    || name.contains(['\\', '/', '\u{fffd}'])
                {
                    return Err(invalid());
                }
                let mut stream = path.as_os_str().to_owned();
                stream.push(&name);
                let data = read_bounded(&open_checked(Path::new(&stream), false)?, &mut remaining)?;
                result.streams.insert(name, data);
            }
            if let Err(e) = unsafe { FindNextStreamW(handle, (&raw mut entry).cast()) } {
                let e = io::Error::from(e);
                if e.raw_os_error() == Some(ERROR_HANDLE_EOF.0 as i32) {
                    return Ok(());
                }
                return Err(e);
            }
        }
    })();
    unsafe { FindClose(handle)? };
    status?;
    Ok(result)
}

fn store(path: &Path, data: &Path, folder: &str, ext: &str) -> Result<String, Reason> {
    let failed = |_: io::Error| Reason::CopyFailed;
    let _source_dirs = checked_parents(path).map_err(failed)?;
    let source = open_checked(path, false).map_err(failed)?;
    let streams = supports_streams(path).map_err(failed)?;
    let original = contents(path, &source, streams).map_err(failed)?;
    if ext == "lnk" {
        // Check the exact bytes held open for CopyFileW and deduplication.
        lnk::check_relocation(&original.bytes)?;
    }
    publish(path, data, folder, ext, original).map_err(failed)
}

fn publish(
    path: &Path,
    data: &Path,
    folder: &str,
    ext: &str,
    original: Contents,
) -> io::Result<String> {
    let dir = data.join(folder);
    let _data_dirs = checked_parents(&dir)?;
    let streams = supports_streams(&dir)?;
    if !streams && !original.streams.is_empty() {
        return Err(invalid());
    }
    if let Err(e) = fs::create_dir(&dir)
        && e.kind() != ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let _dir = open_checked(&dir, true)?;
    // FNV-1a is just a stable filename hint, not a test for equality.
    let hash = original
        .bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        });
    for slot in 0..64 {
        let rel = format!("{folder}\\import-{hash:016x}-{slot}.{ext}");
        let dest = data.join(&rel);
        let mut created = false;
        let candidate = match open_checked(&dest, false) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // Native, no-replace copy preserves alternate streams. Another
                // importer can win this slot; check its result just like ours.
                let copied = unsafe {
                    CopyFileW(
                        &HSTRING::from(path.as_os_str()),
                        &HSTRING::from(dest.as_os_str()),
                        true,
                    )
                }
                .map_err(io::Error::from);
                match copied {
                    Ok(()) => created = true,
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(e),
                }
                open_checked(&dest, false)?
            }
            Err(e) => return Err(e),
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(candidate.as_raw_handle()), &mut info)? };
        if info.nNumberOfLinks == 1 && contents(&dest, &candidate, streams)? == original {
            return Ok(rel);
        }
        if created {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "copy verification failed",
            ));
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::UI::Shell::{SLDF_HAS_RELPATH, SLDF_UNICODE};

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn relative_only_links_cannot_be_rebased_by_a_managed_copy() {
        let dir = fixture("relative-link");
        let source = dir.join("relative.lnk");
        let mut link = lnk::tests::header();
        let flags = SLDF_HAS_RELPATH.0 | SLDF_UNICODE.0;
        link[20..24].copy_from_slice(&flags.to_le_bytes());
        link[60..64].copy_from_slice(&1u32.to_le_bytes());
        let relative = r".\app.exe";
        link.extend_from_slice(&(relative.len() as u16).to_le_bytes());
        link.extend(relative.encode_utf16().flat_map(u16::to_le_bytes));
        link.extend_from_slice(&0u32.to_le_bytes());
        fs::write(&source, &link).unwrap();
        let copied = copy_shortcut_in(&source, &dir);
        let created = dir.join("shortcuts").exists();
        assert_eq!(fs::read(&source).unwrap(), link);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(copied, Err(Reason::Relative));
        assert!(!created);
    }

    fn sample_link(show: u32) -> Vec<u8> {
        let mut link = lnk::tests::header();
        link[60..64].copy_from_slice(&show.to_le_bytes());
        link.extend_from_slice(&0u32.to_le_bytes());
        link
    }

    #[test]
    fn shortcut_copies_survive_source_changes_and_never_replace_collisions() {
        let dir = fixture("links");
        let source = dir.join("日本語 %TEMP%.LNK");
        fs::write(&source, sample_link(1)).unwrap();
        let rel = copy_shortcut_in(&source, &dir).unwrap();
        assert!(rel.starts_with("shortcuts\\") && rel.ends_with(".lnk"));
        assert!(!rel.contains('%'));
        let item = crate::config::Item::shortcut("test", &rel);
        assert_eq!(crate::images::ImageLoader::default_specs(&item)[0], rel);
        assert_eq!(copy_shortcut_in(&source, &dir).unwrap(), rel);
        assert_eq!(fs::read(&source).unwrap(), sample_link(1));
        let first = dir.join(&rel);
        fs::write(&first, b"other").unwrap();
        let second = copy_shortcut_in(&source, &dir).unwrap();
        assert_ne!(rel, second);
        assert_eq!(copy_shortcut_in(&source, &dir).unwrap(), second);
        fs::write(&source, sample_link(3)).unwrap();
        let third = copy_shortcut_in(&source, &dir).unwrap();
        assert_eq!(fs::read(first).unwrap(), b"other");
        assert_eq!(fs::read(dir.join(second)).unwrap(), sample_link(1));
        assert_eq!(fs::read(dir.join(third)).unwrap(), sample_link(3));
        assert_eq!(fs::read(source).unwrap(), sample_link(3));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn internet_shortcuts_are_independent_of_existing_hard_links_and_size_limited() {
        let dir = fixture("url-copy");
        let source = dir.join("example.URL");
        let ini = b"[InternetShortcut]\r\nURL=https://example.invalid/\r\n";
        fs::write(&source, ini).unwrap();
        let first = dir.join(copy_shortcut_in(&source, &dir).unwrap());
        assert_eq!(first.extension().unwrap(), "url");
        let alias = dir.join("alias.url");
        fs::hard_link(&first, &alias).unwrap();
        let second = dir.join(copy_shortcut_in(&source, &dir).unwrap());
        assert_ne!(first, second);
        fs::write(&alias, b"changed").unwrap();
        assert_eq!(fs::read(&second).unwrap(), ini);
        assert_eq!(fs::read(&source).unwrap(), ini);
        fs::write(&source, vec![b'x'; 64 * 1024 + 1]).unwrap();
        assert!(copy_shortcut_in(&source, &dir).is_err());
        assert_eq!(fs::read_dir(dir.join("shortcuts")).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn matching_shortcut_bytes_do_not_discard_zone_or_other_streams() {
        let dir = fixture("link-streams");
        let source = dir.join("example.lnk");
        fs::write(&source, sample_link(1)).unwrap();
        let plain = dir.join(copy_shortcut_in(&source, &dir).unwrap());
        let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        let stream = |path: &Path, name: &str| format!("{}:{name}", path.display());
        fs::write(stream(&source, "Zone.Identifier"), zone).unwrap();
        fs::write(stream(&source, "extra"), b"meta").unwrap();
        let marked = dir.join(copy_shortcut_in(&source, &dir).unwrap());
        assert_ne!(plain, marked);
        assert_eq!(dir.join(copy_shortcut_in(&source, &dir).unwrap()), marked);
        assert!(fs::read(stream(&plain, "Zone.Identifier")).is_err());
        for path in [&source, &marked] {
            assert_eq!(fs::read(stream(path, "Zone.Identifier")).unwrap(), zone);
            assert_eq!(fs::read(stream(path, "extra")).unwrap(), b"meta");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn external_icons_are_portable_but_target_and_resource_files_are_not_copied() {
        let dir = fixture("link-icons");
        let icon = dir.join("custom.ico");
        let other = dir.join("renamed.ICO");
        fs::write(&icon, b"picture").unwrap();
        fs::write(&other, b"picture").unwrap();
        let path = icon.to_str().unwrap();
        let dll = dir.join("art.dll");
        fs::write(&dll, b"not executable").unwrap();
        let resource = format!("{}?-123", dll.display());
        assert_eq!(preserve_icon_in(&resource, "", &dir), resource);
        let exe = dir.join("example.exe");
        fs::write(&exe, b"not executable").unwrap();
        let spec = format!("{}?4", exe.display());
        assert_eq!(preserve_icon_in(&spec, exe.to_str().unwrap(), &dir), spec);
        preserve_icon_in(path, path, &dir);
        assert!(!dir.join("icons").exists());
        let rel = preserve_icon_in(&format!("{path}?0"), "", &dir);
        assert!(rel.starts_with("icons\\") && rel.ends_with(".ico"));
        assert_eq!(preserve_icon_in(other.to_str().unwrap(), "", &dir), rel);
        assert_eq!(preserve_icon_in(&rel, "", &dir), rel);
        let existing = dir.join("icons").join("chosen.ico");
        fs::write(&existing, b"existing").unwrap();
        assert_eq!(
            preserve_icon_in(existing.to_str().unwrap(), "", &dir),
            "icons\\chosen.ico"
        );
        assert_eq!(fs::read(&icon).unwrap(), b"picture");
        fs::remove_file(icon).unwrap();
        assert_eq!(fs::read(dir.join(rel)).unwrap(), b"picture");
        assert_eq!(fs::read_dir(dir.join("icons")).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unsafe_paths_and_blocked_storage_leave_originals_intact() {
        let dir = fixture("link-rejection");
        for path in [
            r"\\server\share\a.lnk",
            r"\\?\C:\a.lnk",
            r"\\.\C:\a.lnk",
            r"C:relative.lnk",
            r"C:\..\a.lnk",
            r"C:\a:stream.lnk",
            r"C:\NUL.lnk",
        ] {
            assert!(copy_shortcut_in(Path::new(path), &dir).is_err());
        }
        for spec in [
            r"\\server\share\pic.ico",
            r"\\server\share\a.dll?0",
            r"..\pic.ico",
        ] {
            assert!(preserve_icon_in(spec, "", &dir).is_empty());
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let file = dir.join("shortcuts");
        fs::write(&file, b"occupied").unwrap();
        let source = dir.join("sample.lnk");
        fs::write(&source, sample_link(1)).unwrap();
        assert!(copy_shortcut_in(&source, &dir).is_err());
        assert_eq!(fs::read(&source).unwrap(), sample_link(1));
        assert_eq!(fs::read(&file).unwrap(), b"occupied");
        fs::remove_dir_all(dir).unwrap();
    }
}
