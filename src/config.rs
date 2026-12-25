//! Application configuration re-exported from `golideck-core`, plus helpers bound
//! to the runtime [`crate::paths::config_path`].

mod history;
#[cfg(all(test, feature = "live-os-tests"))]
mod interruption;

use std::fs::{self, File};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::HSTRING;

pub use golideck_core::config::*;
use golideck_core::fs_util::backup_staged;
pub use history::HistoryEntry;

fn rename_backup(tmp: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(all(test, feature = "live-os-tests"))]
    interruption::checkpoint("backup");
    // Same directory, no MOVEFILE_REPLACE_EXISTING and no copy fallback.
    // Both UTF-16 strings live through the synchronous call.
    unsafe {
        MoveFileExW(
            &HSTRING::from(tmp.as_os_str()),
            &HSTRING::from(destination.as_os_str()),
            MOVE_FILE_FLAGS(0),
        )
        .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))
    }
}

fn backup_before_import(path: &Path) -> io::Result<Option<PathBuf>> {
    match File::open(path) {
        Ok(source) => backup_staged(path, source, "bak", rename_backup).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn backup_unreadable_config(path: &Path) -> io::Result<PathBuf> {
    backup_staged(path, File::open(path)?, "bad", rename_backup)
}

enum Origin {
    Missing,
    Unreadable,
    Loaded(String),
}

/// Each window owns its own snapshot. Receiving a preview never advances it.
pub struct ConfigFile {
    path: PathBuf,
    origin: Origin,
}

/// The exact file (including absence) when the replacement prompt opened.
pub struct Replacement(Option<Vec<u8>>);

#[derive(Debug)]
pub enum SaveError {
    Conflict,
    Io(io::Error),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

// Lock a stable sibling, not the file replaced by the atomic rename. Windows
// releases the exclusive handle even on process exit. Bound waits on the UI thread.
fn writer_lock(path: &Path) -> io::Result<File> {
    let lock = path.with_added_extension("lock");
    let start = Instant::now();
    loop {
        match File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&lock)
        {
            Err(e)
                if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32)
                    && start.elapsed() < Duration::from_millis(250) =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// Only apply the sections changed by this operation. In the dock `base` is
/// what the user saw, possibly a live preview, NOT what should be persisted.
fn merge(base: &Config, edit: &Config, disk: Config) -> Result<Config, SaveError> {
    fn section<T: Clone + PartialEq>(base: &T, edit: &T, disk: T) -> Result<T, SaveError> {
        if edit == base || edit == &disk {
            Ok(disk)
        } else if base == &disk {
            Ok(edit.clone())
        } else {
            Err(SaveError::Conflict)
        }
    }
    let merged = Config {
        position: section(&base.position, &edit.position, disk.position)?,
        icons: section(&base.icons, &edit.icons, disk.icons)?,
        style: section(&base.style, &edit.style, disk.style)?,
        glass: section(&base.glass, &edit.glass, disk.glass)?,
        effects: section(&base.effects, &edit.effects, disk.effects)?,
        behavior: section(&base.behavior, &edit.behavior, disk.behavior)?,
        running: section(&base.running, &edit.running, disk.running)?,
        decks: section(&base.decks, &edit.decks, disk.decks)?,
        widgets: section(&base.widgets, &edit.widgets, disk.widgets)?,
        settings: section(&base.settings, &edit.settings, disk.settings)?,
        icon_style: section(&base.icon_style, &edit.icon_style, disk.icon_style)?,
        items: section(&base.items, &edit.items, disk.items)?,
    };
    // One side put an item into a deck that the other one removed at the same time.
    let homeless =
        |it: &Item| it.shared == SharedPlace::No && merged.deck_index(it.deck_id()).is_none();
    if merged.items.iter().any(homeless) {
        return Err(SaveError::Conflict);
    }
    Ok(merged)
}

impl ConfigFile {
    pub fn new() -> Self {
        Self {
            path: crate::paths::config_path(),
            origin: Origin::Missing,
        }
    }

    pub fn blocked(&self) -> bool {
        matches!(self.origin, Origin::Unreadable)
    }

    /// A file next to the configuration.
    pub fn sibling(&self, name: &str) -> PathBuf {
        self.path.with_file_name(name)
    }

    fn read(&mut self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => {
                self.origin = Origin::Unreadable;
                Err(e)
            }
        }
    }

    fn parse(&mut self, text: &str) -> io::Result<Config> {
        Config::from_toml(text).map_err(|e| {
            self.origin = Origin::Unreadable;
            io::Error::new(io::ErrorKind::InvalidData, e)
        })
    }

    /// A poll compares the actual file, even on volumes with coarse timestamps.
    pub fn load(&mut self, only_changed: bool) -> io::Result<Option<Config>> {
        let Some(text) = self.read()? else {
            // A transient gap during an external replace isn't a first run.
            // Don't allow a preview to recreate a previously loaded file.
            if !matches!(self.origin, Origin::Loaded(_)) {
                self.origin = Origin::Missing;
            }
            return Ok(None);
        };
        if only_changed && matches!(&self.origin, Origin::Loaded(old) if *old == text) {
            return Ok(None);
        }
        let cfg = self.parse(&text)?;
        self.origin = Origin::Loaded(text);
        Ok(Some(cfg))
    }

    fn write(&mut self, cfg: &Config, expected: Option<&[u8]>, staged: bool) -> io::Result<()> {
        let text = toml::to_string_pretty(cfg).map_err(io::Error::other)?;
        history::publish(&self.path, &text, expected)?;
        #[cfg(all(test, feature = "live-os-tests"))]
        interruption::checkpoint("committed");
        self.origin = Origin::Loaded(text);
        if staged && history::finish(&self.path).is_err() {
            // The main file is committed. Report success and keep .pending
            // available to recovery rather than retrying the user's edit.
            crate::util::log("history rotation deferred; backup remains in .pending");
        }
        Ok(())
    }

    pub fn save(&mut self, base: &Config, edit: &Config) -> Result<Config, SaveError> {
        self.save_with_item_status(base, edit).map(|(cfg, _)| cfg)
    }

    /// The dock may offer Undo only for an item change this writer committed.
    pub fn save_with_item_status(
        &mut self,
        base: &Config,
        edit: &Config,
    ) -> Result<(Config, bool), SaveError> {
        self.save_checked(base, edit, false)
    }

    /// A draft or buffered path still refers to the list the editor displays.
    pub fn save_with_pinned_items(
        &mut self,
        base: &Config,
        edit: &Config,
    ) -> Result<Config, SaveError> {
        self.save_checked(base, edit, true).map(|(cfg, _)| cfg)
    }

    fn save_checked(
        &mut self,
        base: &Config,
        edit: &Config,
        pin_items: bool,
    ) -> Result<(Config, bool), SaveError> {
        let _lock = writer_lock(&self.path)?;
        let current = self.read()?;
        let (merged, wrote_items, staged) = match current.as_deref() {
            Some(text) => {
                let disk = self.parse(text)?;
                // A successful probe is NOT a reload. Defaults have no common
                // ancestor with a repaired file, even if some fields happen to match.
                if !matches!(self.origin, Origin::Loaded(_)) {
                    return Err(SaveError::Conflict);
                }
                let merged = merge(base, edit, disk.clone())?;
                // Registration may have finished before the next reload. Check
                // the effective policy under the writer lock, including previews.
                if (pin_items && merged.items != edit.items)
                    || ((pin_items || base.items != edit.items)
                        && (merged.settings.shortcut_mode != edit.settings.shortcut_mode
                            || merged.behavior.lock_items != edit.behavior.lock_items))
                {
                    return Err(SaveError::Conflict);
                }
                if merged == disk {
                    self.origin = Origin::Loaded(current.unwrap());
                    return Ok((merged, false));
                }
                // An older schema, comments or unknown fields may not survive
                // serialization. Preserve those original bytes outside rotation.
                if toml::to_string_pretty(&disk).map_err(io::Error::other)? != text {
                    backup_before_import(&self.path)?;
                }
                let staged = history::record(&self.path, text)?;
                let wrote_items = merged.items != disk.items;
                (merged, wrote_items, staged)
            }
            None if matches!(self.origin, Origin::Loaded(_)) => return Err(SaveError::Conflict),
            None => (edit.clone(), base.items != edit.items, false),
        };
        if let Err(e) = self.write(&merged, current.as_deref().map(str::as_bytes), staged) {
            return Err(if e.kind() == io::ErrorKind::WouldBlock {
                SaveError::Conflict
            } else {
                SaveError::Io(e)
            });
        }
        Ok((merged, wrote_items))
    }

    pub fn before_replacement(&self) -> io::Result<Replacement> {
        history::current(&self.path).map(Replacement)
    }

    #[cfg(test)]
    pub fn replace(&mut self, cfg: &Config) -> io::Result<Option<PathBuf>> {
        let original = self.before_replacement()?;
        self.replace_confirmed(cfg, &original)
    }

    /// Never hold the writer lock across a modal prompt or an import.
    pub fn replace_confirmed(
        &mut self,
        cfg: &Config,
        original: &Replacement,
    ) -> io::Result<Option<PathBuf>> {
        let _lock = writer_lock(&self.path)?;
        if history::current(&self.path)? != original.0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let backup = backup_before_import(&self.path)?;
        let expected = backup.as_ref().map(fs::read).transpose()?;
        if expected != original.0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // Keep malformed originals in .bak only. Never displace a usable
        // restore point with corrupt bytes or a redundant import.
        let staged = match expected
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok())
        {
            Some(text) if Config::from_toml(text).is_ok_and(|old| old != *cfg) => {
                history::record(&self.path, text)?
            }
            _ => false,
        };
        self.write(cfg, expected.as_deref(), staged)?;
        Ok(backup)
    }
}

pub fn load_config() -> Result<Option<Config>, String> {
    Config::load_from(&crate::paths::config_path())
}

pub fn preserve_failed_config() -> io::Result<PathBuf> {
    backup_unreadable_config(&crate::paths::config_path())
}

impl Replacement {
    pub fn shortcut_mode(&self) -> ShortcutMode {
        self.0
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| Config::from_toml(text).ok())
            .map(|cfg| cfg.settings.shortcut_mode)
            .unwrap_or_default()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::mpsc;
    use std::sync::{Arc, Barrier};

    use windows::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    use super::*;

    pub(super) fn test_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir.join("config.toml")
    }

    pub(crate) fn file_at(path: &Path) -> ConfigFile {
        ConfigFile {
            path: path.to_owned(),
            origin: Origin::Missing,
        }
    }

    /// The wait for the writer lock is short on purpose. While other programs keep the
    /// disk busy, the first of two writers can need longer: the second one tries again.
    fn save_when_free(file: &mut ConfigFile, base: &Config, edit: &Config) {
        for _ in 0..40 {
            match file.save(base, edit) {
                Err(SaveError::Io(e))
                    if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => {}
                result => {
                    result.unwrap();
                    return;
                }
            }
        }
        panic!("the writer lock was never released");
    }

    #[test]
    fn confirmed_overwrite_rejects_later_edits_or_deletion() {
        let path = test_path("stale-confirmation");
        let mut file = file_at(&path);
        let cfg = Config::default();
        let missing = file.before_replacement().unwrap();
        fs::write(&path, b"items = []").unwrap();
        assert!(file.replace_confirmed(&cfg, &missing).is_err());
        let proposal = file.before_replacement().unwrap();
        fs::write(&path, b"# new\nitems = []").unwrap();
        assert!(file.replace_confirmed(&cfg, &proposal).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"# new\nitems = []");
        fs::remove_file(&path).unwrap();
        assert!(file.replace_confirmed(&cfg, &proposal).is_err());
        assert!(!path.exists());
        assert!(!path.with_added_extension("bak").exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn readonly_save_and_restore_leave_original_and_retryable_history() {
        let path = test_path("readonly-recovery");
        let mut file = file_at(&path);
        let base = Config::default();
        file.replace(&base).unwrap();
        let mut edit = base.clone();
        edit.items.clear();
        file.save(&base, &edit).unwrap();
        let bytes = fs::read(&path).unwrap();
        let perms = path.metadata().unwrap().permissions();
        let mut readonly = perms.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let candidate = file.recovery().unwrap().unwrap();
        let previous = fs::read(candidate.source()).unwrap();
        assert!(file.save(&edit, &base).is_err());
        assert!(file.restore(candidate).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(
            fs::read(path.with_added_extension("previous")).unwrap(),
            previous
        );
        fs::set_permissions(&path, perms).unwrap();
        let candidate = file.recovery().unwrap().unwrap();
        assert_eq!(file.restore(candidate).unwrap(), base);
        assert_eq!(fs::read(path.with_added_extension("bak")).unwrap(), bytes);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn no_op_keeps_original_bytes_and_real_edits_preserve_history() {
        let path = test_path("history");
        let original = b"\xef\xbb\xbf# custom\nitems = []\nfuture = 1\n";
        fs::write(&path, original).unwrap();
        let mut file = file_at(&path);
        let base = file.load(false).unwrap().unwrap();
        file.save(&base, &base).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!path.with_added_extension("previous").exists());
        let mut edit = base.clone();
        edit.icons.size += 1;
        file.save(&base, &edit).unwrap();
        assert!(
            fs::read(path.with_added_extension("previous"))
                .unwrap()
                .ends_with(original)
        );
        let saved = fs::read(&path).unwrap();
        file.save(&edit, &base).unwrap();
        assert!(
            fs::read(path.with_added_extension("previous"))
                .unwrap()
                .ends_with(&saved)
        );
        assert_eq!(
            fs::read(path.with_added_extension("bak")).unwrap(),
            original
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn another_writers_deletion_does_not_create_an_undo() {
        let path = test_path("concurrent-delete");
        Config::default().save_to(&path).unwrap();
        let mut settings = file_at(&path);
        let mut dock = file_at(&path);
        let base = settings.load(false).unwrap().unwrap();
        dock.load(false).unwrap();
        let mut edit = base.clone();
        edit.items.remove(0);
        assert!(settings.save_with_item_status(&base, &edit).unwrap().1);
        let saved = fs::read(&path).unwrap();
        assert!(!dock.save_with_item_status(&base, &edit).unwrap().1);
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::remove_file(&path).unwrap();
        assert_eq!(dock.load(true).unwrap(), None);
        assert!(matches!(dock.save(&edit, &base), Err(SaveError::Conflict)));
        assert!(!path.exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn writer_timeout_keeps_history_and_allows_retry() {
        let path = test_path("writer-timeout");
        let mut file = file_at(&path);
        let initial = Config::default();
        file.replace(&initial).unwrap();
        let mut saved = initial.clone();
        saved.icons.size += 1;
        file.save(&initial, &saved).unwrap();
        let current = fs::read(&path).unwrap();
        let previous = path.with_added_extension("previous");
        let snapshot = fs::read(&previous).unwrap();

        // Bound the test even if a regression removes the writer's timeout.
        let guard = writer_lock(&path).unwrap();
        std::thread::scope(|scope| {
            let (send, receive) = mpsc::channel();
            let file = &mut file;
            let (base, edit) = (&saved, &initial);
            scope.spawn(move || {
                let start = Instant::now();
                let result = file.save(base, edit);
                let _ = send.send((result, start.elapsed()));
            });
            let outcome = receive.recv_timeout(Duration::from_secs(5));
            drop(guard);
            let (result, elapsed) = outcome.expect("writer did not time out");
            assert!(matches!(result, Err(SaveError::Io(e))
                if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32)));
            assert!(elapsed >= Duration::from_millis(250));
        });
        assert_eq!(fs::read(&path).unwrap(), current);
        assert_eq!(fs::read(&previous).unwrap(), snapshot);
        assert!(!path.with_added_extension("pending").exists());
        assert_eq!(file.save(&saved, &initial).unwrap(), initial);
        assert_eq!(file_at(&path).load(false).unwrap(), Some(initial));
        assert_eq!(
            file.restore(file.recovery().unwrap().unwrap()).unwrap(),
            saved
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_second_save_keeps_previous_history() {
        let path = test_path("history-retry");
        let mut file = file_at(&path);
        Config::default().save_to(&path).unwrap();
        let original = file.load(false).unwrap().unwrap();
        let mut first = original.clone();
        first.items.pop();
        file.save(&original, &first).unwrap();
        let previous = path.with_added_extension("previous");
        let snapshot = fs::read(&previous).unwrap();
        let locked = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .open(&path)
            .unwrap();
        assert!(file.save(&first, &original).is_err());
        drop(locked);
        assert_eq!(fs::read(previous).unwrap(), snapshot);
        assert_eq!(file_at(&path).load(false).unwrap().unwrap(), first);
        let recovery = file.recovery().unwrap().unwrap();
        assert_eq!(file.restore(recovery).unwrap(), original);
        assert_eq!(
            Config::load_from(&path.with_added_extension("bak")).unwrap(),
            Some(first)
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn history_failure_prevents_overwrite() {
        let path = test_path("blocked-history");
        let mut file = file_at(&path);
        Config::default().save_to(&path).unwrap();
        let base = file.load(false).unwrap().unwrap();
        let mut edit = base.clone();
        edit.items.clear();
        let previous = path.with_added_extension("previous");
        fs::write(&previous, b"unrelated file").unwrap();
        assert!(matches!(file.save(&base, &edit), Err(SaveError::Io(_))));
        assert_eq!(fs::read(previous).unwrap(), b"unrelated file");
        assert_eq!(file_at(&path).load(false).unwrap(), Some(base));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn pending_defaults_cannot_replace_a_repair_until_explicitly_resolved() {
        let path = test_path("save-retry");
        let mut file = file_at(&path);
        let base = Config::default();
        let mut edited = base.clone();
        edited.icons.size = 51;
        fs::write(&path, b"invalid = [").unwrap();
        assert!(file.load(false).is_err());
        assert!(file.blocked());
        backup_unreadable_config(&path).unwrap();
        assert!(file.save(&base, &edited).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid = [");

        let repaired = b"# repaired\nitems = []\n";
        fs::write(&path, repaired).unwrap();
        for _ in 0..2 {
            assert!(matches!(
                file.save(&base, &edited),
                Err(SaveError::Conflict)
            ));
            assert!(file.blocked());
            assert_eq!(fs::read(&path).unwrap(), repaired);
        }
        let restored = file.load(true).unwrap().unwrap();
        assert!(!file.blocked());
        assert!(restored.items.is_empty());
        let mut new_edit = restored.clone();
        new_edit.icons.size = 52;
        file.save(&restored, &new_edit).unwrap();
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), new_edit);

        // No intervening reload: a hand edit can race the periodic check.
        fs::write(&path, b"\xff").unwrap();
        assert!(file.save(&new_edit, &edited).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"\xff");
        fs::remove_file(&path).unwrap();
        file.save(&new_edit, &edited).unwrap();
        assert!(!file.blocked());
        assert_eq!(Config::load_from(&path).unwrap().unwrap().icons.size, 51);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_atomic_replace_preserves_bytes_and_allows_retry() {
        let path = test_path("replace-retry");
        let original = b"# keep until saved\nitems = []\n";
        fs::write(&path, original).unwrap();
        let mut file = file_at(&path);
        let base = file.load(false).unwrap().unwrap();
        let mut edited = base.clone();
        edited.icons.size = 61;

        // Deny rename only. A regression to in-place writing would succeed and fail this test.
        let reader = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .open(&path)
            .unwrap();
        assert!(matches!(file.save(&base, &edited), Err(SaveError::Io(_))));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(file.load(true).unwrap(), None);
        let dir = path.parent().unwrap();
        assert!(fs::read_dir(dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        }));
        drop(reader);

        assert_eq!(file.save(&base, &edited).unwrap(), edited);
        assert_eq!(file_at(&path).load(false).unwrap(), Some(edited));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disjoint_edits_commute_and_repeated_saves_are_idempotent() {
        // Partition every combination of the sections between two windows.
        let edits: [fn(&mut Config); 11] = [
            |c| c.position.edge_offset += 1,
            |c| c.icons.size += 1,
            |c| c.style.font_size += 1.0,
            |c| c.glass.corner_radius += 1,
            |c| c.effects.glow = !c.effects.glow,
            |c| c.behavior.auto_hide = !c.behavior.auto_hide,
            |c| c.running.indicator = !c.running.indicator,
            |c| c.settings.glass = !c.settings.glass,
            |c| c.icon_style.shadow = !c.icon_style.shadow,
            |c| c.items.swap(0, 1),
            |c| c.decks.show_name = !c.decks.show_name,
        ];
        let base = Config::default();
        let mut expected = base.clone();
        for edit in edits {
            edit(&mut expected);
        }
        for mask in 0..(1 << edits.len()) {
            let mut a = base.clone();
            let mut b = base.clone();
            for (i, edit) in edits.iter().enumerate() {
                edit(if mask & (1 << i) == 0 { &mut a } else { &mut b });
            }
            let combined = merge(&base, &a, b.clone()).unwrap();
            assert_eq!(combined, expected, "partition {mask}");
            assert_eq!(merge(&base, &b, a.clone()).unwrap(), expected);
            assert_eq!(merge(&base, &a, combined).unwrap(), expected);
        }
    }

    #[test]
    fn decks_of_two_windows_stay_complete() {
        let mut base = Config::default();
        let dev = base.add_deck("Dev", None);
        let base = base.sanitized();
        // Editing the items of one deck and the name of another one at the same time.
        let mut dock = base.clone();
        dock.insert_into_deck(&dev, 0, vec![Item::shortcut("x", "x.exe")]);
        let mut settings = base.clone();
        settings.rename_deck(MAIN_DECK, "Home");
        let both = merge(&base, &dock, settings.clone()).unwrap();
        assert_eq!(
            (both.deck_title(0), both.deck_items(&dev)),
            ("Home".into(), 1)
        );
        assert_eq!(both, merge(&base, &settings, dock.clone()).unwrap());
        // An item cannot go into a deck that is being removed.
        let mut removed = base.clone();
        assert!(removed.remove_deck(&dev));
        assert!(matches!(
            merge(&base, &dock, removed.clone()),
            Err(SaveError::Conflict)
        ));
        assert!(matches!(
            merge(&base, &removed, dock),
            Err(SaveError::Conflict)
        ));
    }

    #[test]
    fn draft_autosave_cannot_adopt_reordered_groups() {
        let path = test_path("pending-draft");
        let base = Config {
            items: vec![Item::group("one"), Item::group("two")],
            ..Config::default()
        };
        base.save_to(&path).unwrap();
        let mut file = file_at(&path);
        file.load(false).unwrap();
        let mut edit = base.clone();
        edit.icons.size = 75;
        let mut reordered = base.clone();
        reordered.items.swap(0, 1);
        reordered.save_to(&path).unwrap();
        assert!(matches!(
            file.save_with_pinned_items(&base, &edit),
            Err(SaveError::Conflict)
        ));
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), reordered);
        // Once the draft is closed the independent changes can merge again.
        assert_eq!(file.save(&base, &edit).unwrap().items, reordered.items);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn item_registration_rechecks_policy_and_lock_at_commit() {
        let path = test_path("registration-policy");
        let base = Config::default();
        let mut edit = base.clone();
        edit.items.push(Item::shortcut("selected", "app.exe"));
        for change_mode in [true, false] {
            base.save_to(&path).unwrap();
            let mut file = file_at(&path);
            file.load(false).unwrap();
            let mut other = base.clone();
            if change_mode {
                other.settings.shortcut_mode = ShortcutMode::Reference;
            } else {
                other.behavior.lock_items = !base.behavior.lock_items;
            }
            other.save_to(&path).unwrap();
            let bytes = fs::read(&path).unwrap();
            assert!(matches!(file.save(&base, &edit), Err(SaveError::Conflict)));
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn simultaneous_dock_and_settings_saves_keep_both_edits() {
        let path = test_path("concurrent-save");
        let base = Config::default();
        base.save_to(&path).unwrap();
        let mut dock = base.clone();
        dock.items.swap(0, 1);
        let mut settings = base.clone();
        settings.icons.size = 61;
        let ready = Arc::new(Barrier::new(2));
        std::thread::scope(|s| {
            for edit in [&dock, &settings] {
                let mut file = file_at(&path);
                let ready = ready.clone();
                s.spawn(move || {
                    let base = file.load(false).unwrap().unwrap();
                    ready.wait();
                    save_when_free(&mut file, &base, edit);
                });
            }
        });
        settings.items = dock.items;
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), settings);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn dock_does_not_commit_a_preview_and_settings_keep_a_fetched_title() {
        let path = test_path("preview");
        let mut base = Config::default();
        base.items.push(Item::web("", "https://example.org/"));
        base.save_to(&path).unwrap();
        let mut dock = file_at(&path);
        let mut settings = file_at(&path);
        let mut preview = dock.load(false).unwrap().unwrap();
        let saved = settings.load(false).unwrap().unwrap();
        preview.icons.size = 65;
        let mut titled = preview.clone();
        titled.items.last_mut().unwrap().title = "Example".into();
        let committed = dock.save(&preview, &titled).unwrap();
        assert_eq!(committed.icons, base.icons);
        // The slider was moved back before settings saved a different edit.
        let mut edited = saved.clone();
        edited.behavior.auto_hide = true;
        let merged = settings.save(&saved, &edited).unwrap();
        assert_eq!(merged.items, titled.items);
        assert_eq!(merged.icons, base.icons);
        assert!(merged.behavior.auto_hide);
        assert_eq!(dock.load(true).unwrap(), Some(merged));
        assert_eq!(dock.load(true).unwrap(), None);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn late_web_title_cannot_overwrite_a_manual_rename_from_settings() {
        let path = test_path("late-web-title");
        let url = "https://example.org/slow";
        let mut initial = Config::default();
        initial.items.push(Item::web(url, url));
        initial.save_to(&path).unwrap();

        let mut dock = file_at(&path);
        let mut settings = file_at(&path);
        let pending = dock.load(false).unwrap().unwrap();
        let base = settings.load(false).unwrap().unwrap();
        let mut renamed = base.clone();
        renamed.items.last_mut().unwrap().title = "My page".into();
        settings.save(&base, &renamed).unwrap();
        let saved = fs::read(&path).unwrap();

        // The fetch finished before the dock noticed the other window's save.
        let mut fetched = pending.clone();
        fetched.items.last_mut().unwrap().title = "Page title".into();
        assert!(matches!(
            dock.save(&pending, &fetched),
            Err(SaveError::Conflict)
        ));
        assert_eq!(fs::read(&path).unwrap(), saved);
        assert_eq!(dock.load(true).unwrap(), Some(renamed));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn running_edits_merge_with_other_sections_and_survive_restart() {
        let path = test_path("running-merge");
        let base = Config::default();
        base.save_to(&path).unwrap();
        let mut dock = base.clone();
        dock.items.swap(0, 1);
        let mut settings = base.clone();
        settings.running.indicator = true;
        settings.running.management = true;
        settings.running.click = WindowClick::List;
        settings.running.list = WindowList::Grid;
        let ready = Arc::new(Barrier::new(2));
        std::thread::scope(|s| {
            for edit in [&dock, &settings] {
                let mut file = file_at(&path);
                let ready = ready.clone();
                s.spawn(move || {
                    let base = file.load(false).unwrap().unwrap();
                    ready.wait();
                    save_when_free(&mut file, &base, edit);
                });
            }
        });
        let mut expected = settings.clone();
        expected.items = dock.items.clone();
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), expected);
        let mut reopened = file_at(&path);
        assert_eq!(reopened.load(false).unwrap(), Some(expected.clone()));
        let mut later = expected.clone();
        later.running.hover_ms = 640;
        reopened.save(&expected, &later).unwrap();
        assert_eq!(
            file_at(&path)
                .load(false)
                .unwrap()
                .unwrap()
                .running
                .hover_ms,
            640
        );
        assert_eq!(
            file_at(&path).load(false).unwrap().unwrap().items,
            dock.items
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn same_running_section_conflict_keeps_the_disk_copy() {
        let path = test_path("running-conflict");
        Config::default().save_to(&path).unwrap();
        let mut file = file_at(&path);
        let base = file.load(false).unwrap().unwrap();
        let mut edit = base.clone();
        edit.running.indicator = true;
        edit.running.shape = IndicatorShape::Ring;
        let other = {
            let mut cfg = base.clone();
            cfg.running.management = true;
            cfg.running.click = WindowClick::Cycle;
            cfg
        };
        other.save_to(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(matches!(file.save(&base, &edit), Err(SaveError::Conflict)));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), other);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn previewed_running_settings_are_not_persisted_by_an_unrelated_save() {
        let path = test_path("running-preview");
        let base = Config::default();
        base.save_to(&path).unwrap();
        let mut dock = file_at(&path);
        let mut settings = file_at(&path);
        let mut preview = dock.load(false).unwrap().unwrap();
        let saved = settings.load(false).unwrap().unwrap();
        preview.running.indicator = true;
        preview.running.list = WindowList::Strip;
        let mut titled = preview.clone();
        titled.items[0].title = "Kept".into();
        let committed = dock.save(&preview, &titled).unwrap();
        assert_eq!(committed.running, base.running);
        let mut edited = saved.clone();
        edited.running.management = true;
        edited.running.click = WindowClick::Toggle;
        let merged = settings.save(&saved, &edited).unwrap();
        assert_eq!(merged.items[0].title, "Kept");
        assert!(merged.running.management);
        assert_eq!(merged.running.click, WindowClick::Toggle);
        assert!(!merged.running.indicator);
        assert_eq!(merged.running.list, WindowList::Text);
        assert_eq!(dock.load(true).unwrap(), Some(merged));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn same_section_conflict_preserves_disk_and_requires_backup_for_replacement() {
        let path = test_path("save-conflict");
        Config::default().save_to(&path).unwrap();
        let mut file = file_at(&path);
        let base = file.load(false).unwrap().unwrap();
        let mut edit = base.clone();
        edit.items.swap(0, 1);
        let original = fs::metadata(&path).unwrap().modified().unwrap();
        let other = b"items = []\n";
        fs::write(&path, other).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(original)
            .unwrap();
        assert!(matches!(file.save(&base, &edit), Err(SaveError::Conflict)));
        assert_eq!(fs::read(&path).unwrap(), other);
        assert_eq!(
            fs::read(file.replace(&edit).unwrap().unwrap()).unwrap(),
            other
        );
        assert_eq!(Config::load_from(&path).unwrap().unwrap(), edit);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn import_restores_the_immediate_predecessor_after_restart() {
        let path = test_path("import-recovery");
        let mut file = file_at(&path);
        let first = Config::default();
        file.replace(&first).unwrap();
        let mut before_import = first.clone();
        before_import.icons.size += 1;
        file.save(&first, &before_import).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut imported = before_import.clone();
        imported.items.clear();
        let backup = file.replace(&imported).unwrap().unwrap();
        assert_eq!(fs::read(&backup).unwrap(), bytes);
        // Importing the same settings twice must not discard the restore point.
        file.replace(&imported).unwrap();
        let mut reopened = file_at(&path);
        assert_eq!(reopened.load(false).unwrap(), Some(imported));
        let previous = reopened.recovery().unwrap().unwrap();
        assert_eq!(
            reopened.restore(previous).unwrap().icons.size,
            before_import.icons.size
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&backup).unwrap(), bytes);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn import_keeps_history_on_failure_and_excludes_invalid_originals() {
        let path = test_path("import-history-failure");
        let mut file = file_at(&path);
        let first = Config::default();
        file.replace(&first).unwrap();
        let mut current = first.clone();
        current.items.clear();
        file.save(&first, &current).unwrap();
        let previous = path.with_added_extension("previous");
        let snapshot = fs::read(&previous).unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .open(&path)
            .unwrap();
        assert!(file.replace(&first).is_err());
        drop(lock);
        assert_eq!(Config::load_from(&path).unwrap(), Some(current));
        assert_eq!(fs::read(&previous).unwrap(), snapshot);
        fs::write(&path, b"invalid = [").unwrap();
        let backup = file.replace(&first).unwrap().unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"invalid = [");
        assert_eq!(fs::read(previous).unwrap(), snapshot);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn import_preserves_existing_bytes_and_aborts_if_unreadable() {
        let path = test_path("import-backup");
        let cfg = Config::default();
        let mut file = file_at(&path);
        assert_eq!(file.replace(&cfg).unwrap(), None);
        let original = fs::read(&path).unwrap();
        let first = file.replace(&cfg).unwrap().unwrap();
        assert_eq!(first, path.with_added_extension("bak"));
        fs::write(&path, b"\xff").unwrap();
        let second = file.replace(&cfg).unwrap().unwrap();
        assert_eq!(second, path.with_added_extension("bak.1"));
        assert_eq!(fs::read(first).unwrap(), original);
        assert_eq!(fs::read(second).unwrap(), b"\xff");
        assert_eq!(fs::read(&path).unwrap(), original);

        fs::write(&path, b"locked").unwrap();
        // Deny reading the source, but allow an unsafe rename to replace it.
        let lock = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_DELETE.0)
            .open(&path)
            .unwrap();
        assert!(file.replace(&cfg).is_err());
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), b"locked");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
