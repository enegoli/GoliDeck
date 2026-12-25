//! What a click on a widget does. Decks are changed right here; everything else is a
//! [`Job`] for a worker thread, whose result comes back as a message.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, PostMessageW,
};

use super::running::{Arrange, Refused, Window};
use super::state::{Action, Dock};
use super::{DOCK_HWND, WM_APP_WIDGET_DONE, launch, send_keys};
use crate::config::{Item, Widget, WidgetAction};
use crate::i18n::tr;
use crate::live::{radio, theme};
use crate::widget_os::{self, Outcome, Sound, Tool, Track};

/// How long a failure can be read.
pub(super) const REASON_FOR: Duration = Duration::from_millis(2600);

/// One of the few things a widget can ask of Windows. There is no way from here to a command
/// or a key combination of the configuration.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Job {
    Volume(i32),
    Mute(Sound),
    Media(Track),
    Arrange(Arrange, Window),
    /// A shortcut of Windows itself.
    Keys(&'static str),
    Open(Tool),
    /// Changes to the other one of light and dark.
    Dark,
    /// Turns a radio on or off, whatever it is not.
    Radio(radio::Kind),
    /// The website that the weather comes from, as its license asks for.
    WeatherSource,
}

/// Finished jobs: which one, for which item, and what came of it.
static DONE: Mutex<Vec<(u64, u64, Outcome)>> = Mutex::new(Vec::new());
static COUNT: AtomicU64 = AtomicU64::new(0);

fn refusal(reason: Refused) -> String {
    match reason {
        Refused::Gone => tr("The window is no longer there.", "対象のウィンドウがなくなりました。"),
        Refused::Unsupported => tr("This window does not support it.", "このウィンドウは対応していません。"),
        Refused::Busy => tr(
            "The window is waiting for an open dialog.",
            "ダイアログが開いているため操作できません。",
        ),
        Refused::Blocked => tr(
            "Windows did not allow it. The window may run as administrator.",
            "操作できませんでした。管理者として実行中のウィンドウの可能性があります。",
        ),
    }
    .into()
}

impl Job {
    /// None if the dock does it by itself: decks, panels, and keeping the screen on.
    fn plan(widget: &Widget, action: WidgetAction, window: impl FnOnce() -> Option<Window>) -> Option<Result<Job, String>> {
        use WidgetAction as A;
        let arrange = |how| {
            window().map(|w| Job::Arrange(how, w)).ok_or_else(|| {
                tr("There is no window to act on.", "操作するウィンドウがありません。").to_string()
            })
        };
        let step = widget.volume_step() as i32;
        Some(match action {
            A::DeckPrevious | A::DeckNext | A::DeckGo | A::DeckList | A::KeepAwake => return None,
            A::VolumeUp => Ok(Job::Volume(step)),
            A::VolumeDown => Ok(Job::Volume(-step)),
            A::VolumeMute => Ok(Job::Mute(Sound::Playback)),
            A::MicMute => Ok(Job::Mute(Sound::Microphone)),
            A::MediaPlay => Ok(Job::Media(Track::PlayPause)),
            A::MediaPrevious => Ok(Job::Media(Track::Previous)),
            A::MediaNext => Ok(Job::Media(Track::Next)),
            A::MediaStop => Ok(Job::Media(Track::Stop)),
            A::WindowMinimize => arrange(Arrange::Minimize),
            A::WindowMaximize => arrange(Arrange::Maximize),
            A::WindowTopmost => arrange(Arrange::Topmost),
            A::WindowLeft => arrange(Arrange::Left),
            A::WindowRight => arrange(Arrange::Right),
            A::ShowDesktop => Ok(Job::Keys("Win+D")),
            A::TaskView => Ok(Job::Keys("Win+Tab")),
            A::Snip => Ok(Job::Keys("Win+Shift+S")),
            A::TaskManager => Ok(Job::Open(Tool::TaskManager)),
            A::Clipboard => Ok(Job::Keys("Win+V")),
            A::Emoji => Ok(Job::Keys("Win+Period")),
            A::Search => Ok(Job::Keys("Win+S")),
            A::Notifications => Ok(Job::Keys("Win+N")),
            A::DarkMode => Ok(Job::Dark),
            A::Wifi => Ok(Job::Radio(radio::Kind::Wifi)),
            A::Bluetooth => Ok(Job::Radio(radio::Kind::Bluetooth)),
            // All others open a panel.
            _ => {
                debug_assert!(action.panel().is_some(), "{action:?} does nothing");
                return None;
            }
        })
    }

    /// Blocks: worker threads only.
    fn run(self) -> Outcome {
        match self {
            Job::Volume(points) => widget_os::change_volume(points as f32),
            Job::Mute(sound) => widget_os::toggle_mute(sound),
            Job::Media(track) => widget_os::control_media(track),
            Job::Arrange(how, window) => match window.arrange(how).map_err(refusal)? {
                // Only this one cannot be seen by itself.
                Some(true) => Ok(Some(tr("Always on top: on", "最前面に固定しました").into())),
                Some(false) => Ok(Some(tr("Always on top: off", "最前面の固定を解除しました").into())),
                None => Ok(None),
            },
            Job::Keys(chord) => send_keys::press(chord).map(|_| None),
            Job::Open(tool) => launch::open_tool(&widget_os::tool_target(tool)).map(|_| None),
            Job::Dark => theme::flip(),
            Job::Radio(kind) => radio::flip(kind),
            Job::WeatherSource => launch::open_tool(launch::WEATHER_SITE).map(|_| None),
        }
    }
}

/// The window that was used before the dock. Not the dock itself, its settings or the desktop.
fn window_before(last_foreground: isize) -> Option<Window> {
    let now = unsafe { GetForegroundWindow() };
    let ours = now.is_invalid() || send_keys::is_ours(now);
    Window::target(if ours { last_foreground } else { now.0 as isize })
}

impl Dock {
    /// The mouse button went down on an item: the window is chosen now, before anything can
    /// take the focus. The click only goes ahead if it is still the same one.
    pub(super) fn note_window(&mut self, idx: usize) {
        self.window_before = self.cfg.items.get(idx).filter(|i| needs_window(i)).map(|_| window_before(self.last_foreground));
    }

    /// The one place that runs a widget: a finished click, or a chosen entry of a group.
    /// `idx`: the item, or the group it is in.
    pub(super) fn run_widget(&mut self, idx: usize, item: &Item) -> Option<Action> {
        let window = self.window_before.take();
        let Some(action) = item.widget.action() else {
            self.widget_failed(idx, tr("This widget is not available.", "このウィジェットは使用できません。"));
            return None;
        };
        if let Some(panel) = action.panel() {
            self.toggle_panel(idx, &item.widget, panel);
            return None;
        }
        self.close_panel();
        self.start_effect(idx);
        let last = self.last_foreground;
        let job = Job::plan(&item.widget, action, || window.unwrap_or_else(|| window_before(last)));
        match (job, action) {
            (Some(Ok(Job::Media(track))), _) if self.tiles.hub.live.media.is_some() => self.control_media(track),
            (Some(Ok(job)), _) => self.start_widget_job(idx, job),
            (Some(Err(reason)), _) => self.widget_failed(idx, &reason),
            (None, WidgetAction::DeckPrevious) => self.step_deck(false),
            (None, WidgetAction::DeckNext) => self.step_deck(true),
            (None, WidgetAction::DeckList) => return Some(Action::DeckMenu(self.menu_anchor(idx))),
            (None, WidgetAction::KeepAwake) => {
                let text = if self.toggle_awake() {
                    tr("The screen stays on", "画面をつけたままにします")
                } else {
                    tr("The screen turns off as usual", "画面は通常どおり消えます")
                };
                self.show_notice(text.into(), Some(idx), super::decks::NAME_FOR);
            }
            (None, _) => {
                if self.cfg.deck_index(&item.widget.deck).is_some() {
                    self.go_to_deck(&item.widget.deck);
                } else {
                    self.widget_failed(idx, tr("The deck no longer exists.", "移動先のデッキがありません。"));
                }
            }
        }
        None
    }

    pub(super) fn start_widget_job(&mut self, idx: usize, job: Job) {
        // A dock without a window only draws, or is being tested: it never touches Windows.
        if self.offscreen {
            #[cfg(test)]
            self.jobs.push(job);
            return;
        }
        if matches!(job, Job::Keys(_)) {
            // A popup of the dock would get them.
            self.return_focus();
        }
        if matches!(job, Job::Open(_)) {
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
        }
        let item = self.ids.get(idx).copied().unwrap_or(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        std::thread::spawn(move || {
            let outcome = job.run();
            if let Ok(mut done) = DONE.lock() {
                done.push((number, item, outcome));
            }
            let hwnd = HWND(DOCK_HWND.load(Ordering::SeqCst) as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_WIDGET_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn on_widgets_done(&mut self) {
        let done = DONE.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
        for (number, item, outcome) in done {
            self.on_widget_done(number, item, outcome);
        }
    }

    /// Shows what came of it, over its item if that one is still there.
    fn on_widget_done(&mut self, number: u64, item: u64, outcome: Outcome) {
        // The answer to an earlier click can take longer. It is old by now.
        if number < self.widget_shown {
            return;
        }
        self.widget_shown = number;
        let idx = self.ids.iter().position(|id| *id == item);
        let idx = idx.filter(|i| self.view.items.contains(i));
        match outcome {
            Ok(None) => return,
            Ok(Some(text)) => self.show_notice(text, idx, super::decks::NAME_FOR),
            Err(reason) => {
                // The panel has shown the wished mode already.
                self.tiles.system_dark = super::glass::system_dark();
                self.refresh_panel();
                self.show_notice(reason, idx, REASON_FOR);
            }
        }
        self.frame();
    }

    pub(super) fn widget_failed(&mut self, idx: usize, reason: &str) {
        self.show_notice(reason.into(), Some(idx), REASON_FOR);
        self.frame();
    }
}

fn needs_window(item: &Item) -> bool {
    item.kind == crate::config::ItemKind::Widget
        && item.widget.action().is_some_and(WidgetAction::needs_window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(action: WidgetAction, step: u32) -> Option<Result<Job, String>> {
        Job::plan(&Widget { step, ..action.into() }, action, || Some(Window::sample(5, "a.exe", true, false)))
    }

    #[test]
    fn every_widget_has_one_fixed_operation() {
        let mut jobs: Vec<Job> = Vec::new();
        for action in WidgetAction::ALL {
            match plan(action, 0) {
                Some(job) => {
                    let job = job.unwrap();
                    assert!(!jobs.contains(&job), "{job:?} twice");
                    jobs.push(job);
                }
                None => assert!(
                    action.category() == crate::config::WidgetCategory::Deck
                        || action.panel().is_some()
                        || action == WidgetAction::KeepAwake,
                    "{action:?} does nothing"
                ),
            }
        }
        let on_the_dock = |a: &WidgetAction| a.panel().is_some() || *a == WidgetAction::KeepAwake;
        assert_eq!(jobs.len(), WidgetAction::ALL.iter().filter(|a| !on_the_dock(a)).count() - 4);
        // Volume and brightness are changed on the dock, never by sending the user away.
        assert_eq!(jobs.iter().filter(|j| matches!(j, Job::Open(_))).count(), 1);
        // The only keys that are ever pressed belong to Windows and do nothing else.
        let keys: Vec<&str> = jobs.iter().filter_map(|j| if let Job::Keys(k) = j { Some(*k) } else { None }).collect();
        assert_eq!(keys, ["Win+D", "Win+Tab", "Win+Shift+S", "Win+V", "Win+Period", "Win+S", "Win+N"]);
        assert!(keys.iter().all(|k| send_keys::check(k).is_ok() && !send_keys::is_reserved(k)));
    }

    #[test]
    fn steps_go_both_ways_and_have_limits() {
        assert_eq!(plan(WidgetAction::VolumeUp, 0), Some(Ok(Job::Volume(5))));
        assert_eq!(plan(WidgetAction::VolumeDown, 12), Some(Ok(Job::Volume(-12))));
        assert_eq!(plan(WidgetAction::VolumeUp, 5000), Some(Ok(Job::Volume(20))));
    }

    #[test]
    fn no_window_means_no_operation() {
        for action in WidgetAction::ALL {
            let job = Job::plan(&action.into(), action, || None);
            assert_eq!(action.needs_window(), matches!(job, Some(Err(_))), "{action:?}");
        }
        // This process and handles that are not windows are no targets.
        assert!(Window::target(0).is_none() && Window::target(12345).is_none());
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod offscreen_tests {
    use std::path::Path;

    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::dock::lparam_point;
    use crate::config::{Config, ItemKind, MAIN_DECK, SharedPlace, tests::file_at};
    use crate::util::ComGuard;

    fn dock(items: Vec<Item>) -> Dock {
        let mut cfg = Config { items, ..Default::default() };
        cfg.behavior.auto_hide = false;
        cfg.effects.add_remove = false;
        let mut dock = Dock::new(HWND::default(), cfg.sanitized(), file_at(Path::new("")), true).unwrap();
        dock.window_visible = true;
        dock.reveal = 1.0;
        dock.reveal_state = true;
        dock.last_foreground = 0;
        dock.render();
        dock
    }

    fn at(dock: &Dock, slot: usize) -> LPARAM {
        let g = &dock.geom;
        let along = dock.layout.slots[slot].center();
        let r = dock.local_rectf(along, along, g.edge_offset + g.bg_thick * 0.5, g.edge_offset + g.bg_thick * 0.5);
        LPARAM(((r.top as i16 as u16 as isize) << 16) | r.left as i16 as u16 as isize)
    }

    fn press(dock: &mut Dock, place: LPARAM) {
        let (x, y) = lparam_point(place);
        dock.on_lbutton_down(x, y);
    }

    fn click(dock: &mut Dock, slot: usize) -> Option<Action> {
        let place = at(dock, slot);
        press(dock, place);
        dock.on_lbutton_up(place)
    }

    fn widget(action: WidgetAction) -> Item {
        Item::widget(action.into())
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_click_runs_a_widget_once_and_nothing_else_does() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let actions = [
            WidgetAction::VolumeUp, WidgetAction::MicMute, WidgetAction::MediaNext, WidgetAction::Snip,
            WidgetAction::TaskManager, WidgetAction::Notifications,
        ];
        let mut dock = dock(actions.map(widget).to_vec());
        // Loading, drawing, hovering and the menu.
        dock.hovering = true;
        dock.mouse_along = dock.layout.slots[0].center();
        dock.render();
        let place = at(&dock, 0);
        assert!(dock.menu_request(place).is_some());
        // Editing, taking it back, and a new configuration from outside.
        let mut cfg = dock.cfg.clone();
        cfg.items.push(widget(WidgetAction::VolumeMute));
        cfg.items.swap(0, 1);
        dock.apply_config(cfg.clone());
        cfg.items.swap(0, 1);
        dock.apply_config(cfg);
        dock.render();
        // Pressed, but released somewhere else.
        let (a, b) = (at(&dock, 0), at(&dock, 3));
        press(&mut dock, a);
        dock.on_lbutton_up(b);
        assert_eq!(dock.jobs, []);
        for (i, action) in actions.into_iter().enumerate() {
            assert!(click(&mut dock, i).is_none());
            assert_eq!(dock.jobs.len(), 1, "{action:?}");
            let job = dock.jobs.pop().unwrap();
            assert_eq!(Job::plan(&action.into(), action, || None), Some(Ok(job)));
        }
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_widget_that_cannot_work_says_why() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut items = vec![widget(WidgetAction::WindowMinimize), widget(WidgetAction::DeckGo), Item::widget(Widget::default())];
        items[1].widget.deck = "gone".into();
        items[2].widget.action = "shutdown".into();
        items[2].target = "cmd.exe".into();
        items.push(Item { kind: ItemKind::Quit, ..Default::default() });
        let mut dock = dock(items);
        // Neither the desktop nor the dock itself is a window to work on.
        dock.window_before = None;
        let mut reasons = Vec::new();
        for slot in 0..3 {
            let place = at(&dock, slot);
            press(&mut dock, place);
            dock.window_before = dock.window_before.take().map(|_| None);
            assert!(dock.on_lbutton_up(place).is_none());
            let notice = dock.notice.take().unwrap();
            assert_eq!(notice.item, Some(slot));
            reasons.push(notice.text);
        }
        reasons.dedup();
        assert_eq!((reasons.len(), dock.jobs.len()), (3, 0));
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_deck_change_never_hands_a_click_on() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut next = widget(WidgetAction::DeckNext);
        next.shared = SharedPlace::Start;
        let mut dock = dock(vec![next, widget(WidgetAction::VolumeUp)]);
        let mut cfg = dock.cfg.clone();
        let b = cfg.add_deck("B", None);
        cfg.insert_into_deck(&b, 0, vec![widget(WidgetAction::VolumeMute)]);
        dock.apply_config(cfg);
        dock.render();
        // Held down on one deck, released on the other one at the same place.
        let place = at(&dock, 1);
        press(&mut dock, place);
        dock.go_to_deck(&b);
        dock.finish_transition();
        dock.render();
        assert!(dock.on_lbutton_up(place).is_none());
        assert_eq!(dock.jobs, []);
        // The shared widget changes the deck once for every click, also while it moves.
        click(&mut dock, 0);
        assert!(dock.deck == MAIN_DECK && dock.transition.is_some());
        dock.render();
        // What moves takes no clicks.
        press(&mut dock, place);
        dock.on_lbutton_up(place);
        assert_eq!(dock.jobs, []);
        click(&mut dock, 0);
        assert_eq!(dock.deck, b);
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn late_results_find_their_item_or_nobody() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let mut dock = dock(vec![widget(WidgetAction::VolumeUp), widget(WidgetAction::MicMute)]);
        let id = dock.ids[1];
        dock.on_widget_done(5, id, Ok(Some("5%".into())));
        assert_eq!(dock.notice.as_ref().map(|n| (n.text.as_str(), n.item)), Some(("5%", Some(1))));
        // An older one that took longer.
        dock.on_widget_done(4, id, Err("old".into()));
        assert_eq!(dock.notice.as_ref().unwrap().text, "5%");
        // Its item has gone in the meantime.
        dock.on_widget_done(6, 987_654, Err("reason".into()));
        assert_eq!(dock.notice.as_ref().map(|n| n.item), Some(None));
    }
}
