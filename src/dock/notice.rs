//! A short text over the dock: the name of the deck that was chosen, or what a widget did.
//! It takes no input and goes away by itself.

use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::TIMER_NOTICE;
use super::state::Dock;

pub(super) struct Notice {
    pub(super) text: String,
    /// The item it belongs to, or the whole dock.
    pub(super) item: Option<usize>,
    until: Instant,
}

impl Dock {
    pub(super) fn show_notice(&mut self, text: String, item: Option<usize>, time: Duration) {
        self.notice = Some(Notice { text, item, until: Instant::now() + time });
        self.needs_redraw = true;
        if !self.offscreen {
            unsafe { SetTimer(Some(self.hwnd), TIMER_NOTICE, time.as_millis() as u32 + 1, None) };
        }
    }

    pub(super) fn hide_notice(&mut self) {
        if self.notice.take().is_some() {
            self.needs_redraw = true;
        }
        if !self.offscreen {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_NOTICE);
            }
        }
    }

    pub(super) fn on_notice_timer(&mut self) {
        // A timer message can still be under way when a new text comes up.
        if self.notice.as_ref().is_none_or(|n| Instant::now() >= n.until) {
            self.hide_notice();
            self.frame();
        }
    }
}
