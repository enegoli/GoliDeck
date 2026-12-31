//! Whether something is in the Recycle Bin.
//!
//! Windows only tells the number of items, and looks at each of them on every drive for
//! that. With many deleted files, or a drive that has to wake up, this takes half a second
//! and more. So a worker thread asks, and the dock keeps moving meanwhile.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::PCWSTR;

use super::state::Dock;
use crate::config::ItemKind;
use crate::util;

/// After an answer that took long, the next question waits this many times as long.
const REST: u32 = 4;

struct Answer {
    full: bool,
    took: Duration,
}

#[derive(Default)]
pub(crate) struct Watcher {
    asked: Option<Receiver<Answer>>,
    rest_until: Option<Instant>,
}

impl Watcher {
    /// Starts to ask, unless the last question is still open or it is too early.
    fn ask(&mut self, now: Instant, query: impl FnOnce() -> bool + Send + 'static) {
        if self.asked.is_some() || self.rest_until.is_some_and(|t| now < t) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new().name("recycle-bin".into()).spawn(move || {
            let start = Instant::now();
            let full = query();
            let _ = tx.send(Answer { full, took: start.elapsed() });
        });
        match thread {
            Ok(_) => self.asked = Some(rx),
            Err(e) => util::log(&format!("recycle bin: {e}")),
        }
    }

    /// The answer, once. Never waits for it.
    fn answer(&mut self, now: Instant) -> Option<bool> {
        match self.asked.as_ref()?.try_recv() {
            Ok(answer) => {
                self.asked = None;
                self.rest_until = Some(now + answer.took * REST);
                Some(answer.full)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.asked = None;
                None
            }
        }
    }
}

/// Can take long: not for the thread of the dock on the screen.
pub(super) fn query_full() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() && info.i64NumItems > 0 }
}

impl Dock {
    /// The answer comes with one of the next polls, see `finish_recycle`.
    pub(super) fn ask_recycle(&mut self) {
        if self.offscreen || !self.shows_kind(ItemKind::RecycleBin) {
            return;
        }
        self.recycle.ask(Instant::now(), || {
            let _com = util::ComGuard::new(COINIT_APARTMENTTHREADED);
            query_full()
        });
    }

    /// Changes the icon if the Recycle Bin was filled or emptied.
    pub(super) fn finish_recycle(&mut self) {
        let Some(full) = self.recycle.answer(Instant::now()) else { return };
        if full == self.recycle_full {
            return;
        }
        self.recycle_full = full;
        for (item, slot) in self.cfg.items.iter().zip(&mut self.icons) {
            if item.kind == ItemKind::RecycleBin {
                *slot = None;
            }
        }
        self.reload_icons();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn wait_for(watcher: &mut Watcher, now: Instant) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(full) = watcher.answer(now) {
                return full;
            }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_slow_recycle_bin_never_holds_up_the_dock() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let (go, gate) = mpsc::channel::<()>();
        // Answers only when it is told to: a dock that waited for it would hang here.
        watcher.ask(now, move || {
            count.fetch_add(1, Ordering::SeqCst);
            gate.recv().is_ok()
        });
        for _ in 0..100 {
            assert_eq!(watcher.answer(now), None);
            let count = Arc::clone(&asked);
            watcher.ask(now, move || {
                count.fetch_add(1, Ordering::SeqCst);
                false
            });
        }
        go.send(()).unwrap();
        assert!(wait_for(&mut watcher, now));
        assert_eq!(asked.load(Ordering::SeqCst), 1, "one question at a time");
        assert_eq!(watcher.answer(now), None, "an answer counts once");
    }

    #[test]
    fn a_long_answer_is_followed_by_a_longer_rest() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        let took = Duration::from_millis(20);
        watcher.ask(now, move || {
            std::thread::sleep(took);
            false
        });
        assert!(!wait_for(&mut watcher, now));
        watcher.ask(now + took * REST - Duration::from_millis(1), || true);
        assert!(watcher.asked.is_none(), "too early");
        watcher.ask(now + Duration::from_secs(60), || true);
        assert!(wait_for(&mut watcher, now));
    }

    #[test]
    fn a_question_that_got_lost_is_asked_again() {
        let mut watcher = Watcher { asked: Some(mpsc::channel().1), rest_until: None };
        let now = Instant::now();
        assert_eq!(watcher.answer(now), None);
        watcher.ask(now, || true);
        assert!(wait_for(&mut watcher, now));
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod dock_tests {
    use std::path::Path;

    use windows::Win32::Foundation::HWND;

    use super::*;
    use crate::config::{Config, Item, tests::file_at};
    use crate::dock::state::IconRes;

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn the_icon_follows_the_answer() {
        let _com = util::ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let bin = Item { kind: ItemKind::RecycleBin, ..Default::default() };
        let settings = Item { kind: ItemKind::Settings, ..Default::default() };
        let cfg = Config { items: vec![settings, bin], ..Default::default() };
        let mut dock = Dock::new(HWND::default(), cfg, file_at(Path::new("")), true).unwrap();
        let key = |icon: &Option<IconRes>| icon.as_ref().unwrap().key.clone();
        for full in [!dock.recycle_full, dock.recycle_full] {
            let before: Vec<String> = dock.icons.iter().map(key).collect();
            let answer = |dock: &mut Dock| {
                let (tx, rx) = mpsc::channel();
                tx.send(Answer { full, took: Duration::ZERO }).unwrap();
                dock.recycle.asked = Some(rx);
                dock.needs_redraw = false;
                dock.finish_recycle();
            };
            answer(&mut dock);
            assert_eq!(dock.recycle_full, full);
            assert!(dock.needs_redraw);
            assert_eq!(key(&dock.icons[0]), before[0], "other icons stay");
            assert_ne!(key(&dock.icons[1]), before[1]);
            assert_eq!(dock.icons[1].as_ref().unwrap().alt_small.is_some(), full);
            // The same answer again changes nothing.
            answer(&mut dock);
            assert!(!dock.needs_redraw);
        }
    }
}
