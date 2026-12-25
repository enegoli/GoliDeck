//! The to-do list and the memo of the widgets: a small file next to the configuration.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct Todo {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct Notes {
    pub memo: String,
    pub todos: Vec<Todo>,
}

pub const MAX_TODOS: usize = 200;
pub const MAX_TODO_CHARS: usize = 300;
pub const MAX_MEMO_CHARS: usize = 20_000;
const MAX_FILE: u64 = 4 << 20;

fn one_line(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_TODO_CHARS).collect();
    text.trim().to_string()
}

impl Notes {
    /// The new task goes to the end. False if it is empty or the list is full.
    pub fn add(&mut self, text: &str) -> bool {
        let text = one_line(text);
        if text.is_empty() || self.todos.len() >= MAX_TODOS {
            return false;
        }
        self.todos.push(Todo { text, done: false });
        true
    }

    pub fn left(&self) -> usize {
        self.todos.iter().filter(|t| !t.done).count()
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.todos.len() {
            self.todos.remove(index);
        }
    }

    pub fn remove_done(&mut self) {
        self.todos.retain(|t| !t.done);
    }

    pub fn set_memo(&mut self, text: &str) {
        self.memo = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .take(MAX_MEMO_CHARS)
            .collect();
    }

    /// Empty notes if there is no file yet. An error means that the file exists but could
    /// not be read: it must not be replaced then.
    pub fn load(path: &Path) -> Result<Notes, String> {
        match std::fs::metadata(path) {
            Ok(m) if m.len() > MAX_FILE => return Err("the file is too large".into()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Notes::default()),
            Err(e) => return Err(e.to_string()),
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut notes: Notes = toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        notes.todos.truncate(MAX_TODOS);
        for todo in &mut notes.todos {
            todo.text = one_line(&todo.text);
        }
        notes.todos.retain(|t| !t.text.is_empty());
        let memo = std::mem::take(&mut notes.memo).replace("\r\n", "\n");
        notes.set_memo(&memo);
        Ok(notes)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::fs_util::write_atomic(path, text.as_bytes()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn notes_survive_restart() {
        let dir = folder("restart");
        let path = dir.join("notes.toml");
        assert_eq!(Notes::load(&path), Ok(Notes::default()));
        let mut notes = Notes::default();
        assert!(notes.add("  牛乳を買う\r\n [x] = \"1\" "));
        assert!(notes.add("Call Dana"));
        assert!(!notes.add(" \t "));
        notes.todos[1].done = true;
        notes.set_memo("一行目\n\"\"\"\\二行目\u{7}\n");
        assert_eq!(notes.memo, "一行目\n\"\"\"\\二行目\n");
        notes.save(&path).unwrap();
        assert_eq!(Notes::load(&path).as_ref(), Ok(&notes));
        assert_eq!(notes.left(), 1);
        notes.remove_done();
        assert_eq!(notes.todos.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_an_error_and_not_an_empty_list() {
        let dir = folder("broken");
        let path = dir.join("notes.toml");
        std::fs::write(&path, "todos = 5").unwrap();
        assert!(Notes::load(&path).is_err());
        std::fs::write(&path, [0xFF, 0xFE, 0x00]).unwrap();
        assert!(Notes::load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lists_have_limits() {
        let mut notes = Notes::default();
        for i in 0..MAX_TODOS {
            assert!(notes.add(&format!("{i}")));
        }
        assert!(!notes.add("one more"));
        notes.set_memo(&"あ".repeat(MAX_MEMO_CHARS + 5));
        assert_eq!(notes.memo.chars().count(), MAX_MEMO_CHARS);
        notes.todos[0].text.clear();
        assert!(one_line(&"x".repeat(999)).len() == MAX_TODO_CHARS);
    }
}
