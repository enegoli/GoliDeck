//! Application configuration re-exported from `golideck-core`, plus helpers bound
//! to the runtime [`crate::paths::config_path`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use golideck_core::config::*;
use golideck_core::fs_util::{backup_before_import, backup_unreadable_config};

// For the UI only. A previous load (successful or not) cannot tell us whether
// it is safe to overwrite the file now.
static SAVE_BLOCKED: AtomicBool = AtomicBool::new(false);

pub fn save_blocked() -> bool {
    SAVE_BLOCKED.load(Ordering::Acquire)
}

/// Loads `config.toml` from the active data directory, returning `Ok(None)` if absent.
pub fn load_config() -> Result<Option<Config>, String> {
    load_config_at(&crate::paths::config_path())
}

fn load_config_at(path: &Path) -> Result<Option<Config>, String> {
    let result = Config::load_from(path);
    SAVE_BLOCKED.store(result.is_err(), Ordering::Release);
    result
}

pub fn preserve_failed_config() -> io::Result<PathBuf> {
    backup_unreadable_config(&crate::paths::config_path())
}

/// Atomically writes `cfg` to `config.toml` in the active data directory.
pub fn save_config(cfg: &Config) -> io::Result<()> {
    save_config_at(&crate::paths::config_path(), cfg)
}

fn save_config_at(path: &Path, cfg: &Config) -> io::Result<()> {
    // Also catches damage before the next settings poll. Never replace pending
    // edits with the reloaded config; only check that it is readable or absent.
    load_config_at(path).map_err(|_| io::Error::other("cannot read config.toml; saving paused"))?;
    cfg.save_to(path)
}

/// Explicit replacement only (CLI or confirmed in the settings window).
pub fn save_imported_config(cfg: &Config) -> io::Result<Option<PathBuf>> {
    let backup = save_imported_at(&crate::paths::config_path(), cfg)?;
    SAVE_BLOCKED.store(false, Ordering::Release);
    Ok(backup)
}

fn save_imported_at(path: &Path, cfg: &Config) -> io::Result<Option<PathBuf>> {
    let backup = backup_before_import(path)?;
    cfg.save_to(path)?;
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;

    use windows::Win32::Storage::FileSystem::FILE_SHARE_DELETE;

    use super::*;

    fn test_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir.join("config.toml")
    }

    #[test]
    fn pending_edits_survive_a_failed_reload_until_repair_or_removal() {
        let path = test_path("save-retry");
        let mut edited = Config::default();
        edited.icons.size = 51;
        fs::write(&path, b"invalid = [").unwrap();
        assert!(load_config_at(&path).is_err());
        assert!(save_blocked());
        backup_unreadable_config(&path).unwrap();
        assert!(save_config_at(&path, &edited).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid = [");

        Config::default().save_to(&path).unwrap();
        save_config_at(&path, &edited).unwrap();
        assert!(!save_blocked());
        assert_eq!(Config::load_from(&path).unwrap().unwrap().icons.size, 51);

        // No intervening reload: a hand edit can race the periodic check.
        fs::write(&path, b"\xff").unwrap();
        assert!(save_config_at(&path, &edited).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"\xff");
        fs::remove_file(&path).unwrap();
        save_config_at(&path, &edited).unwrap();
        assert!(!save_blocked());
        assert_eq!(Config::load_from(&path).unwrap().unwrap().icons.size, 51);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn import_preserves_existing_bytes_and_aborts_if_unreadable() {
        let path = test_path("import-backup");
        let cfg = Config::default();
        assert_eq!(save_imported_at(&path, &cfg).unwrap(), None);
        let original = fs::read(&path).unwrap();
        let first = save_imported_at(&path, &cfg).unwrap().unwrap();
        assert_eq!(first, path.with_added_extension("bak"));
        fs::write(&path, b"\xff").unwrap();
        let second = save_imported_at(&path, &cfg).unwrap().unwrap();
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
        assert!(save_imported_at(&path, &cfg).is_err());
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), b"locked");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
