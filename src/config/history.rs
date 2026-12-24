//! Only GoliDeck's own marked snapshots rotate. Numbered .bak/.bad files
//! and user-owned files are never rotation targets.
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    parse_header(&line)
        .map(Some)
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "unrecognized history file"))
}

fn parse_header(line: &str) -> Option<(u64, usize)> {
    line.strip_prefix(HEADER)
        .and_then(|s| s.strip_suffix('\n'))
        .and_then(|s| s.split_once(' '))
        .and_then(|(day, len)| Some((day.parse().ok()?, len.parse().ok()?)))
}

fn snapshot(path: &Path, text: &str, day: u64, daily: bool) -> io::Result<()> {
    let old = header(path)?;
    if daily && old.is_some_and(|(saved, _)| saved == day) && read_snapshot(path)?.is_some() {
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
    if let Some(staged) = read_snapshot(&pending)? {
        if staged.text() == text {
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

struct Snapshot {
    raw: String,
    offset: usize,
    items: usize,
    size: u32,
}

impl Snapshot {
    fn text(&self) -> &str {
        &self.raw[self.offset..]
    }
}

// A damaged managed snapshot can be regenerated. An I/O error must not be
// mistaken for damage, or a transient read failure could rotate a good copy.
fn read_snapshot(path: &Path) -> io::Result<Option<Snapshot>> {
    if header(path)?.is_none() {
        return Ok(None);
    }
    let Ok(raw) = String::from_utf8(fs::read(path)?) else {
        return Ok(None);
    };
    let Some(offset) = raw.find('\n').map(|n| n + 1) else {
        return Ok(None);
    };
    let text = &raw[offset..];
    if parse_header(&raw[..offset]).is_none_or(|(_, len)| len != text.len()) {
        return Ok(None);
    }
    Ok(Config::from_toml(text).ok().map(|cfg| Snapshot {
        raw,
        offset,
        items: cfg.items.len(),
        size: cfg.icons.size,
    }))
}

pub(super) fn current(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn publish(path: &Path, text: &str, expected: Option<&[u8]>) -> io::Result<()> {
    write_atomic_checked(path, text.as_bytes(), || {
        #[cfg(all(test, feature = "live-os-tests"))]
        super::interruption::checkpoint("save");
        if current(path)?.as_deref() != expected {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    })
}

/// Never hold the process lock while waiting for a user's decision.
pub struct Recovery {
    source: PathBuf,
    snapshot: Snapshot,
    original: Option<Arc<[u8]>>,
}

impl Recovery {
    pub fn source(&self) -> &Path {
        &self.source
    }
}

pub struct HistoryEntry {
    pub source: PathBuf,
    pub modified: Option<SystemTime>,
    pub bytes: u64,
    /// Top-level item count and icon size, absent for unreadable snapshots.
    pub summary: Option<(usize, u32)>,
    pub candidate: Option<Recovery>,
}

impl ConfigFile {
    pub fn backup(&self) -> io::Result<PathBuf> {
        let _lock = writer_lock(&self.path)?;
        backup_before_import(&self.path)?.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn recovery_original(&self) -> io::Result<Option<Arc<[u8]>>> {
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
        Ok(original.map(Arc::from))
    }

    fn sources(&self) -> impl Iterator<Item = PathBuf> {
        let recent = ["pending", "previous"].map(|name| self.path.with_added_extension(name));
        let mut daily: Vec<_> = (0..DAYS)
            .map(|n| self.path.with_added_extension(format!("daily.{n}")))
            .map(|p| (header(&p).ok().flatten().map(|h| h.0), p))
            .collect();
        daily.sort_by_key(|(day, _)| std::cmp::Reverse(*day));
        recent.into_iter().chain(daily.into_iter().map(|(_, p)| p))
    }

    pub fn recovery(&self) -> io::Result<Option<Recovery>> {
        let original = self.recovery_original()?;
        // Frozen snapshots may predate many edits. Keep them available in
        // the browser and for startup rescue, not as the immediate predecessor.
        if original.is_some()
            && matches!(self.origin, Origin::Loaded(_))
            && self.path.with_added_extension("no-history").try_exists()?
        {
            return Ok(None);
        }
        for source in self.sources() {
            if let Ok(Some(snapshot)) = read_snapshot(&source)
                && original.as_deref() != Some(snapshot.text().as_bytes())
            {
                return Ok(Some(Recovery {
                    source,
                    snapshot,
                    original,
                }));
            }
        }
        Ok(None)
    }

    /// Only the settings window requests a list. Hold exactly what was
    /// previewed, including the original, until the dialog closes.
    pub fn history(&self) -> io::Result<Vec<HistoryEntry>> {
        let original = self.recovery_original()?;
        let mut rows = Vec::new();
        for source in self.sources() {
            let metadata = match source.symlink_metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let snapshot = read_snapshot(&source).ok().flatten();
            rows.push(HistoryEntry {
                modified: metadata.modified().ok(),
                bytes: metadata.len(),
                summary: snapshot.as_ref().map(|s| (s.items, s.size)),
                candidate: snapshot
                    .filter(|s| original.as_deref() != Some(s.text().as_bytes()))
                    .map(|snapshot| Recovery {
                        source: source.clone(),
                        snapshot,
                        original: original.clone(),
                    }),
                source,
            });
        }
        Ok(rows)
    }

    pub fn restore(&mut self, recovery: Recovery) -> io::Result<Config> {
        let _lock = writer_lock(&self.path)?;
        let expected = recovery.original.as_deref();
        let text = recovery.snapshot.text();
        if current(&self.path)?.as_deref() != expected
            || header(&recovery.source)?.is_none()
            || fs::read(&recovery.source)? != recovery.snapshot.raw.as_bytes()
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let cfg = Config::from_toml(text).map_err(io::Error::other)?;
        let backup = backup_before_import(&self.path)?;
        write_atomic_checked(&self.path, text.as_bytes(), || {
            #[cfg(all(test, feature = "live-os-tests"))]
            super::interruption::checkpoint("restore");
            if backup.as_ref().map(fs::read).transpose()?.as_deref() != expected
                || fs::read(&recovery.source)? != recovery.snapshot.raw.as_bytes()
                || current(&self.path)?.as_deref() != expected
            {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            Ok(())
        })?;
        self.origin = Origin::Loaded(text.to_owned());
        // Only rotate after publication: the selected source may itself be
        // .pending or .previous. The pre-restore bytes are already safe in
        // .bak, so a rotation failure cannot undo or invalidate this commit.
        if let Some(old) = expected.and_then(|bytes| std::str::from_utf8(bytes).ok())
            && Config::from_toml(old).is_ok()
        {
            let rotated = record(&self.path, old)
                .and_then(|staged| if staged { finish(&self.path) } else { Ok(()) });
            if rotated.is_err() {
                #[cfg(not(test))]
                crate::util::log(
                    "post-restore history rotation failed; previous settings kept in .bak",
                );
            }
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{file_at, test_path};
    use super::*;

    #[test]
    fn daily_restore_supersedes_an_unrelated_pending_generation() {
        let path = test_path("restore-generation");
        let mut file = file_at(&path);
        let old = "items = []\n# selected";
        let current = "items = []\n# current";
        record_day(&path, old, 1).unwrap();
        finish(&path).unwrap();
        record_day(&path, "items = []\n# interrupted", 2).unwrap();
        fs::write(&path, current).unwrap();
        file.load(false).unwrap();
        let selected = file.history().unwrap().pop().unwrap().candidate.unwrap();
        file.restore(selected).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let mut restarted = file_at(&path);
        restarted.load(false).unwrap();
        let next = restarted.recovery().unwrap().unwrap();
        assert_eq!(next.snapshot.text(), current);
        assert_eq!(
            fs::read_to_string(path.with_added_extension("bak")).unwrap(),
            current
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn selected_daily_restores_exact_bytes_and_protects_current_settings() {
        let path = test_path("select-daily");
        let mut file = file_at(&path);
        let old = "# 日本語\nitems = []\nfuture = 1\n[icons]\nsize = 55\n";
        let now = "items = []";
        record_day(&path, old, 1).unwrap();
        finish(&path).unwrap();
        record_day(&path, now, 2).unwrap();
        finish(&path).unwrap();
        fs::write(&path, now).unwrap();
        fs::write(path.with_added_extension("pending"), "invalid").unwrap();
        file.load(false).unwrap();
        let mut rows = file.history().unwrap();
        assert_eq!(rows.len(), 4);
        assert!(rows[0].summary.is_none());
        assert!(rows[..3].iter().all(|row| row.candidate.is_none()));
        let row = rows.pop().unwrap();
        assert_eq!(row.summary, Some((0, 55)));
        assert_eq!(row.source, path.with_added_extension("daily.1"));
        assert_eq!(file.restore(row.candidate.unwrap()).unwrap().icons.size, 55);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        assert_eq!(
            fs::read_to_string(path.with_added_extension("pending")).unwrap(),
            "invalid"
        );
        assert_eq!(
            fs::read_to_string(path.with_added_extension("bak")).unwrap(),
            now
        );
        assert_eq!(file_at(&path).load(false).unwrap().unwrap().icons.size, 55);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn damaged_daily_is_repaired_without_rotating_good_daily_twice() {
        let path = test_path("daily-repair");
        let daily = path.with_added_extension("daily.1");
        fs::write(&daily, format!("{HEADER}4 25\nitems = [")).unwrap();
        record_day(&path, "items = []", 4).unwrap();
        finish(&path).unwrap();
        record_day(&path, "# later\nitems = []", 4).unwrap();
        assert_eq!(read_snapshot(&daily).unwrap().unwrap().text(), "items = []");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn restore_rejects_changed_snapshot_header_even_with_identical_payload() {
        let path = test_path("replaced-candidate");
        let mut file = file_at(&path);
        record_day(&path, "items = []", 4).unwrap();
        let candidate = file.recovery().unwrap().unwrap();
        fs::write(candidate.source(), format!("{HEADER}5 10\nitems = []")).unwrap();
        assert!(file.restore(candidate).is_err());
        assert!(!path.exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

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

        // Simulate two snapshots left from before opting out. A user can
        // still select a daily copy, but pending isn't the previous file.
        let current = fs::read(&path).unwrap();
        let pending = path.with_added_extension("pending");
        snapshot(&pending, "# staged\nitems = []", 1, false).unwrap();
        let staged = fs::read(&pending).unwrap();
        let daily = path.with_added_extension("daily.1");
        snapshot(&daily, "# daily\nitems = []", 1, true).unwrap();
        let selected = file.history().unwrap().pop().unwrap().candidate.unwrap();
        file.restore(selected).unwrap();
        assert_eq!(
            fs::read(path.with_added_extension("bak.1")).unwrap(),
            current
        );
        assert_eq!(fs::read(&pending).unwrap(), staged);
        assert!(file.recovery().unwrap().is_none());
        assert!(file.history().unwrap()[0].candidate.is_some());

        // When the main file is damaged or missing, still offer rescue.
        fs::write(&path, "items = [").unwrap();
        assert!(file.load(false).is_err());
        assert_eq!(file.recovery().unwrap().unwrap().source(), pending);
        fs::remove_file(&path).unwrap();
        assert!(file.load(false).unwrap().is_none());
        assert_eq!(file.recovery().unwrap().unwrap().source(), pending);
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
        let mut names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["daily.0", "daily.1", "daily.2", "previous"].map(|n| format!("config.toml.{n}"))
        );
        fs::write(
            path.with_added_extension("previous"),
            b"# GoliDeck history v1 4 99\nitems = []",
        )
        .unwrap();
        let mut file = file_at(&path);
        let recovery = file.recovery().unwrap().unwrap();
        assert_eq!(recovery.snapshot.text(), "items = []\n# 4");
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
