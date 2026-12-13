//! Safe atomic file writes shared across config, caches, and icon storage.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Preserve the original bytes (including invalid UTF-8) without replacing a prior backup.
pub fn backup_unreadable_config(path: &Path) -> io::Result<PathBuf> {
    backup_config(path, File::open(path)?, "bad", copy_new)
}

/// Only a missing source is a first import. Errors creating the backup must propagate.
pub fn backup_before_import(path: &Path) -> io::Result<Option<PathBuf>> {
    match File::open(path) {
        Ok(source) => backup_config(path, source, "bak", copy_new).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Compare in bounded chunks, even if a broken file is unusually large.
fn same_contents(source: &mut File, backup: &Path) -> io::Result<bool> {
    let metadata = backup.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() != source.metadata()?.len() {
        return Ok(false);
    }
    let mut previous = File::open(backup)?;
    let mut a = [0; 8192];
    let mut b = [0; 8192];
    loop {
        let n = source.read(&mut a)?;
        if n == 0 {
            return Ok(previous.read(&mut b)? == 0);
        }
        previous.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
    }
}

fn copy_new(source: &mut File, path: &Path) -> io::Result<()> {
    let mut dest = File::create_new(path)?;
    if let Err(e) = io::copy(source, &mut dest).and_then(|_| dest.sync_all()) {
        drop(dest);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Publish a fully flushed backup using the host's *no replacement* rename.
/// A plain std::fs::rename would overwrite a concurrently created backup.
/// The callback must return `AlreadyExists` on collision so the next
/// numbered slot can be tried with the source rewound to its beginning.
pub fn backup_staged(
    path: &Path,
    source: File,
    extension: &str,
    rename_new: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    backup_config(path, source, extension, |source, backup| {
        with_temp(
            backup,
            |file| {
                io::copy(source, file)?;
                file.sync_all()
            },
            |tmp| rename_new(tmp, backup),
        )
    })
}

fn backup_config(
    path: &Path,
    mut source: File,
    extension: &str,
    copy: impl Fn(&mut File, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let mut previous = None;
    for number in 0..1000 {
        let suffix = if number == 0 {
            extension.to_owned()
        } else {
            format!("{extension}.{number}")
        };
        let backup = path.with_added_extension(suffix);
        if backup.symlink_metadata().is_ok() {
            previous = Some(backup);
            continue;
        }
        if let Some(last) = previous.take() {
            if same_contents(&mut source, &last).unwrap_or(false) {
                return Ok(last);
            }
            source.rewind()?;
        }
        match copy(&mut source, &backup) {
            Ok(()) => return Ok(backup),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                source.rewind()?;
                previous = Some(backup);
            }
            Err(e) => return Err(e),
        }
    }
    if let Some(last) = previous
        && same_contents(&mut source, &last).unwrap_or(false)
    {
        return Ok(last);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many config backups",
    ))
}

/// Writes `bytes` to `path` atomically by writing to a unique sibling temporary file
/// and renaming it into place. Creates parent directories if needed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_temp(path, bytes, false, || Ok(()))
}

/// Flush critical data before publishing it. A late conflict or a failed
/// precondition leaves the destination in place, just like a failed rename.
pub fn write_atomic_checked(
    path: &Path,
    bytes: &[u8],
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    write_temp(path, bytes, true, check)
}

fn write_temp(
    path: &Path,
    bytes: &[u8],
    sync: bool,
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    with_temp(
        path,
        |file| {
            file.write_all(bytes)?;
            if sync {
                file.sync_all()?;
            }
            Ok(())
        },
        |tmp| {
            check()?;
            std::fs::rename(tmp, path)
        },
    )
}

fn with_temp(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    publish: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    for _ in 0..16 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));
        let mut file = match File::create_new(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = write(&mut file);
        drop(file);
        let result = written.and_then(|_| publish(&tmp));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return result;
    }
    Err(io::Error::other("no free temporary file name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_backup_handles_full_disk_and_concurrent_creation() {
        let dir = std::env::temp_dir().join(format!("golideck-staged-{}", std::process::id()));
        let path = dir.join("config.toml");
        let backup = path.with_added_extension("bak");
        write_atomic(&path, b"original").unwrap();
        let error = backup_staged(&path, File::open(&path).unwrap(), "bak", |tmp, dest| {
            assert!(!dest.exists());
            assert_eq!(std::fs::read(tmp)?, b"original");
            Err(io::ErrorKind::StorageFull.into())
        });
        assert_eq!(error.unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let saved = backup_staged(&path, File::open(&path).unwrap(), "bak", |tmp, dest| {
            if dest == backup {
                std::fs::write(dest, b"another writer")?;
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(tmp, dest)
        })
        .unwrap();
        assert_eq!(saved, path.with_added_extension("bak.1"));
        assert_eq!(std::fs::read(backup).unwrap(), b"another writer");
        assert_eq!(std::fs::read(saved).unwrap(), b"original");
        assert_eq!(std::fs::read(path).unwrap(), b"original");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_publish_keeps_external_edit_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("golideck-publish-{}", std::process::id()));
        let file = dir.join("config.toml");
        write_atomic(&file, b"before").unwrap();
        assert!(
            write_atomic_checked(&file, b"pending", || {
                std::fs::write(&file, b"external")?;
                Err(io::ErrorKind::WouldBlock.into())
            })
            .is_err()
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"external");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unchanged_damage_reuses_the_latest_backup_only() {
        let dir = std::env::temp_dir().join(format!("golideck-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let mut bytes = vec![0xff; 8193];
        write_atomic(&path, &bytes).unwrap();
        let first = backup_unreadable_config(&path).unwrap();
        assert_eq!(backup_unreadable_config(&path).unwrap(), first);
        assert!(!path.with_added_extension("bad.1").exists());

        bytes[8192] = 0;
        write_atomic(&path, &bytes).unwrap();
        let second = backup_unreadable_config(&path).unwrap();
        assert_eq!(second, path.with_added_extension("bad.1"));
        assert_eq!(std::fs::read(&second).unwrap(), bytes);
        assert_eq!(std::fs::read(first).unwrap(), vec![0xff; 8193]);
        assert_eq!(backup_unreadable_config(&path).unwrap(), second);
        assert!(!path.with_added_extension("bad.2").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn atomic_write_creates_and_overwrites() {
        let dir =
            std::env::temp_dir().join(format!("golideck-core-fs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("config.toml");

        write_atomic(&file, b"v1").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"v1");

        write_atomic(&file, b"version2").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"version2");

        // No leftover .tmp files in parent directory.
        let entries: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(entries.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
