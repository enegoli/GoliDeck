//! What the user keeps on the dock: timers, the to-do list and the memo.

use std::path::PathBuf;
use std::time::Instant;

use golideck_core::notes::Notes;
use golideck_core::timers::{Countdown, Pomodoro, Stopwatch};

use crate::config::Widget;

pub struct Desk {
    start: Instant,
    pub timer: Countdown,
    pub stopwatch: Stopwatch,
    pub pomodoro: Pomodoro,
    pub notes: Notes,
    /// None = the notes are not saved: in tests, and when the file could not be read.
    file: Option<PathBuf>,
    pub notes_error: Option<String>,
}

impl Default for Desk {
    fn default() -> Self {
        Desk {
            start: Instant::now(),
            timer: Countdown::minutes(Widget::DEFAULT_MINUTES),
            stopwatch: Stopwatch::default(),
            pomodoro: Pomodoro::default(),
            notes: Notes::default(),
            file: None,
            notes_error: None,
        }
    }
}

/// Something that ran out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rang {
    Timer,
    /// A part of the pomodoro. The next one has begun.
    Pomodoro,
}

impl Desk {
    pub fn load(file: PathBuf) -> Desk {
        let mut desk = Desk::default();
        match Notes::load(&file) {
            Ok(notes) => (desk.notes, desk.file) = (notes, Some(file)),
            Err(e) => {
                crate::util::log(&format!("notes: {e}"));
                desk.notes_error = Some(e);
            }
        }
        desk
    }

    /// Milliseconds on a clock that only goes forward.
    pub fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// True once for everything that ran out since the last call.
    pub fn rang(&mut self) -> Vec<Rang> {
        let now = self.now();
        let mut rang = Vec::new();
        if self.timer.finished(now) {
            rang.push(Rang::Timer);
        }
        if self.pomodoro.finished(now) {
            rang.push(Rang::Pomodoro);
        }
        rang
    }

    /// Changes the notes and saves them. After a failure the change stays on the screen.
    pub fn edit(&mut self, change: impl FnOnce(&mut Notes)) -> Result<(), String> {
        let before = self.notes.clone();
        change(&mut self.notes);
        if self.notes == before {
            return Ok(());
        }
        if let Some(e) = &self.notes_error {
            // The file is there but broken: it is not replaced with an emptier one.
            return Err(e.clone());
        }
        match &self.file {
            Some(file) => self.notes.save(file).inspect_err(|e| crate::util::log(&format!("notes: {e}"))),
            None => Ok(()),
        }
    }

    #[cfg(test)]
    pub fn pass(&mut self, time: std::time::Duration) {
        self.start -= time;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timers_ring_once_and_work_goes_on() {
        let mut desk = Desk::default();
        assert!(desk.rang().is_empty());
        let now = desk.now();
        desk.timer.toggle(now);
        desk.pomodoro.clock.toggle(now);
        desk.pass(Duration::from_secs(5 * 60 + 1));
        assert_eq!(desk.rang(), [Rang::Timer]);
        assert_eq!(desk.rang(), []);
        desk.pass(Duration::from_secs(20 * 60));
        assert_eq!(desk.rang(), [Rang::Pomodoro]);
        assert!(desk.pomodoro.clock.counting(), "the break has begun");
    }

    #[test]
    fn a_broken_file_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("golideck-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.toml");
        let mut desk = Desk::load(file.clone());
        assert!(!file.exists(), "nothing is written without a note");
        desk.edit(|n| n.set_memo("a")).unwrap();
        desk.edit(|n| n.set_memo("a")).unwrap();
        assert_eq!(Desk::load(file.clone()).notes.memo, "a");
        std::fs::write(&file, "memo = [").unwrap();
        let mut desk = Desk::load(file.clone());
        assert!(desk.edit(|n| n.set_memo("b")).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "memo = [");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
