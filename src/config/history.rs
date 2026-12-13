//! Only GoliDeck's own marked snapshots rotate. Numbered .bak/.bad files
//! and user-owned files are never rotation targets.
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use golideck_core::fs_util::write_atomic_checked;

use super::{Config, ConfigFile, Origin, backup_before_import, writer_lock};

const HEADER: &str = "# GoliDeck history v1 ";
const DAYS: u64 = 3;

fn header(path: &Path) -> io::Result<Option<(u64, usize)>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(m) if !m.is_file() => return Err(io::ErrorKind::AlreadyExists.into()),
        Ok(_) => {}
    }
    let mut line = String::new();
    BufReader::new(File::open(path)?)
        .take(96)
        .read_line(&mut line)?;
    let parsed = line
        .strip_prefix(HEADER)
        .and_then(|s| s.strip_suffix('\n'))
        .and_then(|s| s.split_once(' '))
        .and_then(|(day, len)| Some((day.parse().ok()?, len.parse().ok()?)));
    parsed
        .map(Some)
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "unrecognized history file"))
}

fn snapshot(path: &Path, text: &str, day: u64, daily: bool) -> io::Result<()> {
    let old = header(path)?;
    if daily && old.is_some_and(|(saved, _)| saved == day) {
        return Ok(());
    }
    let bytes = format!("{HEADER}{day} {}\n{text}", text.len());
    write_atomic_checked(path, bytes.as_bytes(), || {
        if header(path)? != old {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    })
}

fn record_day(path: &Path, text: &str, day: u64) -> io::Result<()> {
    let previous = path.with_added_extension("previous");
    let pending = path.with_added_extension("pending");
    header(&previous)?;
    snapshot(
        &path.with_added_extension(format!("daily.{}", day % DAYS)),
        text,
        day,
        true,
    )?;
    // A crash or a failed config rename can leave a complete staged copy.
    // Reuse it on retry; if the main file advanced, finish the prior rotation.
    if let Some(staged) = read_snapshot(&pending) {
        if staged == text {
            return Ok(());
        }
        finish(path)?;
    }
    snapshot(&pending, text, day, false)
}

pub(super) fn finish(path: &Path) -> io::Result<()> {
    let previous = path.with_added_extension("previous");
    header(&previous)?;
    fs::rename(path.with_added_extension("pending"), previous)
}

pub(super) fn record(path: &Path, text: &str) -> io::Result<bool> {
    if path.with_added_extension("no-history").try_exists()? {
        return Ok(false);
    }
    let day = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400;
    record_day(path, text, day)?;
    Ok(true)
}

fn read_snapshot(path: &Path) -> Option<String> {
    let (_, len) = header(path).ok()??;
    // Never allocate from the size declared in the header.
    let bytes = fs::read_to_string(path).ok()?;
    let (_, text) = bytes.split_once('\n')?;
    (text.len() == len && Config::from_toml(text).is_ok()).then(|| text.to_owned())
}

fn current(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn publish(path: &Path, text: &str, expected: Option<&[u8]>) -> io::Result<()> {
    write_atomic_checked(path, text.as_bytes(), || {
        if current(path)?.as_deref() != expected {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    })
}

/// Never hold the process lock while waiting for a user's decision.
pub struct Recovery {
    source: PathBuf,
    text: String,
    original: Option<Vec<u8>>,
}

impl Recovery {
    pub fn source(&self) -> &Path {
        &self.source
    }
}

impl ConfigFile {
    pub fn backup(&self) -> io::Result<PathBuf> {
        let _lock = writer_lock(&self.path)?;
        backup_before_import(&self.path)?.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn recovery(&self) -> io::Result<Option<Recovery>> {
        let original = current(&self.path)?;
        // Do not propose a replacement for a file repaired during startup.
        match (&self.origin, &original) {
            (Origin::Loaded(old), Some(bytes)) if old.as_bytes() == bytes => {}
            (Origin::Missing | Origin::Loaded(_), None) => {}
            (Origin::Unreadable, Some(bytes))
                if std::str::from_utf8(bytes)
                    .ok()
                    .and_then(|t| Config::from_toml(t).ok())
                    .is_none() => {}
            _ => return Err(io::ErrorKind::WouldBlock.into()),
        }
        let recent = ["pending", "previous"].map(|name| self.path.with_added_extension(name));
        let mut daily: Vec<_> = (0..DAYS)
            .map(|n| self.path.with_added_extension(format!("daily.{n}")))
            .filter_map(|p| Some((header(&p).ok()??.0, p)))
            .collect();
        daily.sort_by_key(|(day, _)| std::cmp::Reverse(*day));
        for source in recent.into_iter().chain(daily.into_iter().map(|(_, p)| p)) {
            if let Some(text) = read_snapshot(&source)
                && original.as_deref() != Some(text.as_bytes())
            {
                return Ok(Some(Recovery {
                    source,
                    text,
                    original,
                }));
            }
        }
        Ok(None)
    }

    pub fn restore(&mut self, recovery: Recovery) -> io::Result<Config> {
        let _lock = writer_lock(&self.path)?;
        if current(&self.path)? != recovery.original
            || read_snapshot(&recovery.source).as_ref() != Some(&recovery.text)
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let cfg = Config::from_toml(&recovery.text).map_err(io::Error::other)?;
        backup_before_import(&self.path)?;
        publish(&self.path, &recovery.text, recovery.original.as_deref())?;
        self.origin = Origin::Loaded(recovery.text);
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{file_at, test_path};
    use super::*;

    #[test]
    fn disabling_history_skips_rotation_but_allows_explicit_backups() {
        let path = test_path("history-opt-out");
        Config::default().save_to(&path).unwrap();
        let mut file = file_at(&path);
        let original = file.load(false).unwrap().unwrap();
        fs::write(path.with_added_extension("no-history"), []).unwrap();
        let backup = file.backup().unwrap();
        let mut edit = original.clone();
        edit.items.clear();
        assert_eq!(file.save(&original, &edit).unwrap(), edit);
        assert_eq!(Config::load_from(&backup).unwrap(), Some(original));
        assert!(file.recovery().unwrap().is_none());
        assert!(!path.with_added_extension("previous").exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn daily_rotation_skips_duplicates_and_recovers_after_restart() {
        let path = test_path("daily");
        for day in 1..=4 {
            record_day(&path, &format!("items = []\n# {day}"), day).unwrap();
            finish(&path).unwrap();
        }
        record_day(&path, "items = []\n# same day", 4).unwrap();
        finish(&path).unwrap();
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 4);
        fs::write(
            path.with_added_extension("previous"),
            b"# GoliDeck history v1 4 99\nitems = []",
        )
        .unwrap();
        let mut file = file_at(&path);
        let recovery = file.recovery().unwrap().unwrap();
        assert_eq!(recovery.text, "items = []\n# 4");
        assert!(file.restore(recovery).unwrap().items.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "items = []\n# 4");
        assert!(!path.with_added_extension("bak").exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn interrupted_rotation_recovers_pending_and_keeps_manual_backup() {
        let path = test_path("staged");
        fs::write(&path, b"items = []").unwrap();
        let mut file = file_at(&path);
        let initial = file.load(false).unwrap().unwrap();
        let manual = file.backup().unwrap();
        record_day(&path, "items = []", 1).unwrap();
        fs::write(&path, b"invalid = [").unwrap();
        assert!(file.load(false).is_err());
        let candidate = file.recovery().unwrap().unwrap();
        assert_eq!(candidate.source(), path.with_added_extension("pending"));
        assert_eq!(file.restore(candidate).unwrap(), initial);
        assert_eq!(fs::read(manual).unwrap(), b"items = []");
        assert_eq!(
            fs::read(path.with_added_extension("bak.1")).unwrap(),
            b"invalid = ["
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn restore_rechecks_both_files_and_preserves_invalid_bytes() {
        let path = test_path("restore");
        let mut file = file_at(&path);
        record_day(&path, "items = []", 1).unwrap();
        fs::write(&path, b"\xff").unwrap();
        assert!(file.load(false).is_err());
        let stale = file.recovery().unwrap().unwrap();
        fs::write(&path, b"# repaired\nitems = []").unwrap();
        assert!(file.restore(stale).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"# repaired\nitems = []");
        fs::write(&path, b"\xff").unwrap();
        let stale = file.recovery().unwrap().unwrap();
        record_day(&path, "# updated\nitems = []", 1).unwrap();
        assert!(file.restore(stale).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"\xff");
        let recovery = file.recovery().unwrap().unwrap();
        file.restore(recovery).unwrap();
        assert_eq!(fs::read(path.with_added_extension("bak")).unwrap(), b"\xff");
        assert_eq!(fs::read(&path).unwrap(), b"# updated\nitems = []");
        assert!(!file.blocked());
        assert!(
            file_at(&path)
                .load(false)
                .unwrap()
                .unwrap()
                .items
                .is_empty()
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
