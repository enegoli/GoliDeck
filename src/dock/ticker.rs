//! Keeps the dock animating while a modal loop owns the message loop.
//!
//! A context menu (`TrackPopupMenu`) or a file dialog runs its own message loop, so the
//! dock's frame pacing in `message_loop` stops; only the 50 ms poll timer would still
//! draw frames, and animations (the zoom shrinking back, the auto-hide slide, a launch
//! bounce) would stutter at 20 frames a second. While such a loop is active, a helper
//! thread posts `WM_APP_TICK` at the display's frame rate. A tick is only posted when
//! the previous one has been handled, so a busy UI thread is never flooded.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer, TIMER_ALL_ACCESS,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::PCWSTR;

pub const WM_APP_TICK: u32 = WM_APP + 4;

/// Number of nested modal loops.
static DEPTH: AtomicUsize = AtomicUsize::new(0);
/// Incremented for every thread started, so an older thread stops when a new one runs.
static GENERATION: AtomicUsize = AtomicUsize::new(0);
/// A tick was posted and not handled yet.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The dock wants frames (updated by the UI thread after every frame).
static WANTS_FRAMES: AtomicBool = AtomicBool::new(false);
static INTERVAL_US: AtomicIsize = AtomicIsize::new(16_667);

/// A modal loop starts (menu, dialog).
pub fn enter(hwnd: HWND, interval: Duration) {
    INTERVAL_US.store(interval.as_micros().clamp(2_000, 50_000) as isize, Ordering::SeqCst);
    if DEPTH.fetch_add(1, Ordering::SeqCst) > 0 {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let target = hwnd.0 as isize;
    PENDING.store(false, Ordering::SeqCst);
    let spawned = std::thread::Builder::new().name("golideck-ticker".into()).spawn(move || run(target, generation));
    if let Err(e) = spawned {
        crate::util::log(&format!("ticker thread: {e}"));
    }
}

/// The modal loop ended.
pub fn leave() {
    let mut d = DEPTH.load(Ordering::SeqCst);
    while d > 0 {
        match DEPTH.compare_exchange(d, d - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break,
            Err(now) => d = now,
        }
    }
}

/// Called by the UI thread when it handles a tick.
pub fn ack() {
    PENDING.store(false, Ordering::SeqCst);
}

/// Tells the ticker whether frames are needed (it then ticks at the frame rate,
/// otherwise only every 50 ms for cursor polling).
pub fn set_wants_frames(on: bool) {
    WANTS_FRAMES.store(on, Ordering::Relaxed);
}

fn run(target: isize, generation: usize) {
    let timer = unsafe {
        CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
            .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
            .ok()
    };
    let mut idle_ticks = 0u32;
    while DEPTH.load(Ordering::SeqCst) > 0 && GENERATION.load(Ordering::SeqCst) == generation {
        let interval = INTERVAL_US.load(Ordering::SeqCst).max(2_000) as u64;
        match &timer {
            Some(t) => unsafe {
                let due = -((interval * 10) as i64);
                if SetWaitableTimer(*t, &due, 0, None, None, false).is_ok() {
                    if WaitForSingleObject(*t, 100) != WAIT_OBJECT_0 {
                        continue;
                    }
                } else {
                    std::thread::sleep(Duration::from_micros(interval));
                }
            },
            None => std::thread::sleep(Duration::from_micros(interval)),
        }
        // Without animations, poll the cursor (auto-hide, hover) at 20 Hz only.
        idle_ticks += 1;
        let wants = WANTS_FRAMES.load(Ordering::Relaxed);
        if !wants && (idle_ticks as u64 * interval) < 50_000 {
            continue;
        }
        idle_ticks = 0;
        if !PENDING.swap(true, Ordering::SeqCst) {
            unsafe {
                if PostMessageW(Some(HWND(target as *mut _)), WM_APP_TICK, WPARAM(0), LPARAM(0)).is_err() {
                    PENDING.store(false, Ordering::SeqCst);
                }
            }
        }
    }
    if let Some(t) = timer {
        unsafe {
            let _ = CloseHandle(t);
        }
    }
}
