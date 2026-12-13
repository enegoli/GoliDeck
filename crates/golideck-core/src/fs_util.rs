//! Safe atomic file writes shared across config, caches, and icon storage.

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Preserve the original bytes (including invalid UTF-8) without replacing a prior backup.
pub fn backup_unreadable_config(path: &Path) -> io::Result<PathBuf> {
    backup_config(path, File::open(path)?, "bad")
}

/// Only a missing source is a first import. Errors creating the backup must propagate.
pub fn backup_before_import(path: &Path) -> io::Result<Option<PathBuf>> {
    match File::open(path) {
        Ok(source) => backup_config(path, source, "bak").map(Some),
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

fn backup_config(path: &Path, mut source: File, extension: &str) -> io::Result<PathBuf> {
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
        let mut dest = match File::create_new(&backup) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                previous = Some(backup);
                continue;
            }
            Err(e) => return Err(e),
        };
        if let Err(e) = io::copy(&mut source, &mut dest).and_then(|_| dest.sync_all()) {
            drop(dest);
            let _ = std::fs::remove_file(&backup);
            return Err(e);
        }
        return Ok(backup);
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
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));

    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
