//! Safe atomic file writes shared across config, caches, and icon storage.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Preserve the original bytes (including invalid UTF-8) without replacing a prior backup.
pub fn backup_unreadable_config(path: &Path) -> io::Result<PathBuf> {
    let mut source = File::open(path)?;
    for number in 0..1000 {
        let suffix = if number == 0 {
            "bad".into()
        } else {
            format!("bad.{number}")
        };
        let backup = path.with_added_extension(suffix);
        let mut dest = match File::create_new(&backup) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = io::copy(&mut source, &mut dest).and_then(|_| dest.sync_all()) {
            drop(dest);
            let _ = std::fs::remove_file(&backup);
            return Err(e);
        }
        return Ok(backup);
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
