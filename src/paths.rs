//! Where GoliDeck keeps its files.
//!
//! Normal mode:   %APPDATA%\GoliDeck\config.toml (+ icons\, skins\)
//! Portable mode: if a file named `portable` exists next to the exe,
//!                everything is stored next to the exe instead.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use golideck_core::paths::DataPaths;

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("GoliDeck.exe"))
}

pub fn exe_dir() -> PathBuf {
    exe_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn is_portable() -> bool {
    exe_dir().join("portable").exists()
}

pub fn data_paths() -> &'static DataPaths {
    static PATHS: OnceLock<DataPaths> = OnceLock::new();
    PATHS.get_or_init(|| {
        let exe = exe_dir();
        let data = if is_portable() {
            exe.clone()
        } else {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| exe.clone())
                .join("GoliDeck")
        };
        let _ = std::fs::create_dir_all(&data);
        DataPaths::new(data, exe)
    })
}

pub fn data_dir() -> PathBuf {
    data_paths().data_dir.clone()
}

pub fn config_path() -> PathBuf {
    data_paths().config_path()
}

pub fn icons_dir() -> PathBuf {
    data_paths().icons_dir()
}

/// Downloaded site icons and icon library icons (can be deleted at any time).
pub fn cache_dir() -> PathBuf {
    data_paths().cache_dir()
}

/// Folders searched for skins, in priority order.
pub fn skin_dirs() -> Vec<PathBuf> {
    data_paths().skin_dirs()
}

/// Lists available skin names (folder names that contain a background ini).
pub fn list_skins() -> Vec<String> {
    data_paths().list_skins()
}

pub fn find_skin_dir(name: &str) -> Option<PathBuf> {
    data_paths().find_skin_dir(name)
}

/// Resolves a path from the config: expands environment variables and makes
/// relative paths relative to the data directory.
pub fn resolve(p: &str) -> PathBuf {
    let expanded = crate::util::expand_env(p.trim());
    data_paths().resolve_expanded(&expanded)
}
