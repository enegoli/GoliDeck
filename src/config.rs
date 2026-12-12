//! Application configuration re-exported from `golideck-core`, plus helpers bound
//! to the runtime [`crate::paths::config_path`].

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub use golideck_core::config::*;
use golideck_core::fs_util::backup_unreadable_config;

// Both the dock and the settings process can save automatically after a failed load.
static SAVE_BLOCKED: AtomicBool = AtomicBool::new(false);

/// Loads `config.toml` from the active data directory, returning `Ok(None)` if absent.
pub fn load_config() -> Result<Option<Config>, String> {
    let result = Config::load_from(&crate::paths::config_path());
    SAVE_BLOCKED.store(result.is_err(), Ordering::Release);
    result
}

pub fn preserve_failed_config() -> io::Result<PathBuf> {
    let backup = backup_unreadable_config(&crate::paths::config_path())?;
    SAVE_BLOCKED.store(false, Ordering::Release);
    Ok(backup)
}

/// Atomically writes `cfg` to `config.toml` in the active data directory.
pub fn save_config(cfg: &Config) -> io::Result<()> {
    if SAVE_BLOCKED.load(Ordering::Acquire) {
        return Err(io::Error::other(
            "cannot overwrite an unbacked-up configuration",
        ));
    }
    cfg.save_to(&crate::paths::config_path())
}
