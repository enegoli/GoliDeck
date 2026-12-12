//! Pure data model, deduplication, and sorting for the running-application list.

use std::collections::HashSet;

use crate::security::cmd::file_name_lower;

/// A running program entry shown in the fullscreen exclusion picker.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunningApp {
    /// Friendly name: the file description of the exe, else the window title, else the exe name.
    pub name: String,
    /// Title of a visible window of the process ("" for background processes).
    pub title: String,
    /// Lower-case file name, e.g. "game.exe".
    pub exe: String,
    /// Full path of the executable ("" when Windows does not let us read it).
    pub path: String,
    /// True if the process has a visible top-level window.
    pub windowed: bool,
}

impl RunningApp {
    /// The entry to store in the exclusion list: the full path when known (so two
    /// programs with the same file name are not confused), else the file name.
    pub fn rule(&self) -> String {
        if self.path.is_empty() {
            self.exe.clone()
        } else {
            self.path.clone()
        }
    }
}

/// Raw process metadata supplied by a platform backend (or a pure test fixture).
#[derive(Debug, Clone, Default)]
pub struct RawProcessSample {
    pub path: String,
    pub exe_hint: String,
    pub description: String,
    pub title: String,
    pub windowed: bool,
}

/// Builds a deduplicated, sorted list of [`RunningApp`]s: windowed apps first
/// (sorted case-insensitively by friendly name), followed by background apps.
pub fn build_running_list(
    windowed_samples: impl IntoIterator<Item = RawProcessSample>,
    background_samples: impl IntoIterator<Item = RawProcessSample>,
) -> Vec<RunningApp> {
    let mut out: Vec<RunningApp> = Vec::new();
    let mut seen = HashSet::new();

    let mut push = |sample: RawProcessSample, out: &mut Vec<RunningApp>| {
        let exe = if sample.path.is_empty() {
            sample.exe_hint.to_lowercase()
        } else {
            file_name_lower(&sample.path)
        };
        if exe.is_empty() {
            return;
        }
        let key = if sample.path.is_empty() {
            exe.clone()
        } else {
            sample.path.to_lowercase()
        };
        if !seen.insert(key) {
            return;
        }
        let name = [
            sample.description.as_str(),
            sample.title.as_str(),
            exe.as_str(),
        ]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string();
        out.push(RunningApp {
            name,
            title: sample.title,
            exe,
            path: sample.path,
            windowed: sample.windowed,
        });
    };

    for s in windowed_samples {
        push(s, &mut out);
    }
    let windowed_count = out.len();
    for s in background_samples {
        push(s, &mut out);
    }

    let by_name =
        |a: &RunningApp, b: &RunningApp| a.name.to_lowercase().cmp(&b.name.to_lowercase());
    out[..windowed_count].sort_by(by_name);
    out[windowed_count..].sort_by(by_name);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_prefers_path() {
        let a = RunningApp {
            exe: "a.exe".into(),
            path: r"C:\x\a.exe".into(),
            ..Default::default()
        };
        assert_eq!(a.rule(), r"C:\x\a.exe");
        let b = RunningApp {
            exe: "b.exe".into(),
            ..Default::default()
        };
        assert_eq!(b.rule(), "b.exe");
    }

    #[test]
    fn deduplicates_and_sorts_windowed_before_background() {
        let win = vec![
            RawProcessSample {
                path: r"C:\Apps\zeta.exe".into(),
                description: "Zeta".into(),
                title: "Zeta Window".into(),
                windowed: true,
                ..Default::default()
            },
            RawProcessSample {
                path: r"C:\Apps\alpha.exe".into(),
                title: "Alpha Title".into(),
                windowed: true,
                ..Default::default()
            },
        ];
        let bg = vec![
            // Duplicate of windowed entry (different case) should be dropped.
            RawProcessSample {
                path: r"c:\apps\ZETA.EXE".into(),
                exe_hint: "zeta.exe".into(),
                windowed: false,
                ..Default::default()
            },
            RawProcessSample {
                exe_hint: "Daemon.EXE".into(),
                windowed: false,
                ..Default::default()
            },
        ];
        let list = build_running_list(win, bg);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "Alpha Title");
        assert!(list[0].windowed);
        assert_eq!(list[1].name, "Zeta");
        assert!(list[1].windowed);
        assert_eq!(list[2].name, "daemon.exe");
        assert!(!list[2].windowed);
    }
}
