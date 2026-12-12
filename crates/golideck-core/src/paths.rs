//! Injectable data directory layout so config/skin/cache code can be tested against
//! temporary directories without touching real `%APPDATA%`.

use std::path::{Path, PathBuf};

use crate::security::path::is_safe_single_name;

/// Directory roots used by GoliDeck.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    pub data_dir: PathBuf,
    pub exe_dir: PathBuf,
}

impl DataPaths {
    pub fn new(data_dir: impl Into<PathBuf>, exe_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            exe_dir: exe_dir.into(),
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.toml")
    }

    pub fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }

    pub fn log_path(&self) -> PathBuf {
        self.data_dir.join("golideck.log")
    }

    /// Folders searched for skins, in priority order.
    pub fn skin_dirs(&self) -> Vec<PathBuf> {
        let mut v = vec![self.data_dir.join("skins")];
        let exe_skins = self.exe_dir.join("skins");
        if !v.contains(&exe_skins) {
            v.push(exe_skins);
        }
        v
    }

    /// Lists available skin names (folder names that contain a `background.ini`).
    pub fn list_skins(&self) -> Vec<String> {
        let mut names = Vec::new();
        for dir in self.skin_dirs() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if is_safe_single_name(&name)
                    && p.is_dir()
                    && p.join("background.ini").exists()
                    && !names.contains(&name)
                {
                    names.push(name);
                }
            }
        }
        names.sort_by_key(|s| s.to_lowercase());
        names
    }

    /// Safely resolves a skin directory by name, rejecting traversal or separator paths.
    pub fn find_skin_dir(&self, name: &str) -> Option<PathBuf> {
        if !is_safe_single_name(name) {
            return None;
        }
        self.skin_dirs()
            .into_iter()
            .map(|d| d.join(name))
            .find(|p| p.join("background.ini").exists())
    }

    /// Resolves a config path against `data_dir` when it is not absolute or UNC.
    pub fn resolve_expanded(&self, expanded: &str) -> PathBuf {
        let trimmed = expanded.trim();
        let path = Path::new(trimmed);
        if path.is_absolute() || trimmed.starts_with("\\\\") {
            path.to_path_buf()
        } else {
            self.data_dir.join(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_skin_dir_blocks_traversal() {
        let root = std::env::temp_dir().join(format!(
            "golideck-core-skins-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        let exe = root.join("exe");
        let valid_skin = data.join("skins").join("clean");
        let outside = root.join("outside");
        std::fs::create_dir_all(&valid_skin).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(valid_skin.join("background.ini"), "[Info]\n").unwrap();
        std::fs::write(outside.join("background.ini"), "[Info]\n").unwrap();

        let paths = DataPaths::new(&data, &exe);
        assert_eq!(paths.find_skin_dir("clean"), Some(valid_skin));
        assert_eq!(paths.find_skin_dir("../../outside"), None);
        assert_eq!(paths.find_skin_dir("..\\..\\outside"), None);
        assert_eq!(paths.find_skin_dir(".."), None);
        assert_eq!(paths.find_skin_dir("clean/sub"), None);
        assert_eq!(paths.find_skin_dir("C:\\Windows"), None);
        assert_eq!(paths.find_skin_dir(""), None);

        let _ = std::fs::remove_dir_all(&root);
    }
}
