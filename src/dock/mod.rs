//! The dock: a single layered window drawn by a small software renderer (see `gfx`).

mod animation;
mod decks;
mod notice;
mod panel;
mod tiles;
mod widgets;
mod desktop;
mod diagnostics;
pub mod dragdrop;
mod frame_layout;
pub mod fullscreen;
pub mod gfx;
pub mod glass;
pub mod hotkey;
mod input;
pub mod launch;
pub mod layout;
mod menu;
pub mod motion;
mod recycle;
mod render;
mod running;
pub mod send_keys;
pub mod shapes;
pub mod skin;
mod stack;
mod state;
mod text;
pub mod ticker;
mod transition;
mod undo;
mod watch_web;
pub(crate) mod window_list;

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateMutexW, CreateWaitableTimerExW, INFINITE,
    SetWaitableTimer, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

pub(crate) use self::animation::ease;
pub(crate) use self::decks::{KeyUse, deck_keys, last_deck};
pub(crate) use self::tiles::{common_tile, tile_theme, tile_widget, tiles_blurred};
pub(crate) use self::transition::system_animations;
pub use self::diagnostics::{fs_check, render_test, stack_test};
pub(crate) use self::frame_layout::{FrameLayout, ScrollDir};
pub(crate) use self::gfx::Bmp;
pub use self::input::{item_from_dropped, item_from_path};
pub(crate) use self::state::{Action, Dock, DropAt, IconRes, SlotRef};

use crate::config::{Config, ConfigFile, Item, Layering, MAX_DECKS, SaveError};

pub(crate) const TIMER_POLL: usize = 1;
/// Polls for fullscreen windows and the shown desktop, in case an event was missed.
pub(crate) const TIMER_FULLSCREEN: usize = 2;
pub(crate) const TIMER_FS_DEBOUNCE: usize = 3;
pub(crate) const TIMER_RECYCLE: usize = 4;
pub(crate) const TIMER_RELAYOUT: usize = 5;
/// Checks that the settings window still exists while the dock is held open for it.
pub(crate) const TIMER_SETTINGS: usize = 6;
/// Debounces folder change notifications (skins, folder stacks).
pub(crate) const TIMER_WATCH: usize = 7;
pub(crate) const TIMER_WEB_RETRY: usize = 8;
/// Once after the last change of decks: writes down the shown one.
pub(crate) const TIMER_DECK: usize = 9;
/// Once: takes a notice away.
pub(crate) const TIMER_NOTICE: usize = 10;
/// The next moment at which a widget shows something else.
pub(crate) const TIMER_TILES: usize = 11;
pub(crate) const HOTKEY_TOGGLE: i32 = 1;
pub(crate) const HOTKEY_DECK_PREVIOUS: i32 = 2;
pub(crate) const HOTKEY_DECK_NEXT: i32 = 3;
/// The first deck of the list; the others follow.
pub(crate) const HOTKEY_DECKS: i32 = 10;
const HOTKEY_DECKS_END: i32 = HOTKEY_DECKS + MAX_DECKS as i32;
pub(crate) const WM_APP_FS_EVENT: u32 = WM_APP + 1;
/// A page title / site icon was fetched and queued in `WEB_DONE_QUEUE`.
pub(crate) const WM_APP_WEB_DONE: u32 = WM_APP + 5;
/// Window-list popup asked the dock to close it.
pub(crate) const WM_APP_WINDOWS_CLOSE: u32 = WM_APP + 6;
/// A widget is done; see `widgets`.
pub(crate) const WM_APP_WIDGET_DONE: u32 = WM_APP + 8;
// WM_APP + 9 is `live::WM_APP_LIVE`.
/// The panel of a widget asks to be closed.
pub(crate) const WM_APP_PANEL_CLOSE: u32 = WM_APP + 10;
/// At most this many folder stacks are watched for changes.
pub(crate) const MAX_FOLDER_WATCHES: usize = 48;
pub(crate) const WM_MOUSELEAVE: u32 = 0x02A3;

pub(crate) static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
pub(crate) static WEB_DONE_QUEUE: Mutex<Vec<crate::web::PageInfo>> = Mutex::new(Vec::new());

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
}

/// Runs `f` with the dock if it is not already borrowed (re-entrant calls are skipped).
pub(crate) fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    DOCK.with(|d| d.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub(crate) fn init_process() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);
    }
}

/// History may contain commands and URLs. Detection is automatic, activation
/// is not. Never hold a writer lock across the native confirmation dialog.
pub fn offer_restore(file: &mut ConfigFile) -> std::io::Result<Option<Config>> {
    let Some(candidate) = file.recovery()? else {
        return Err(std::io::ErrorKind::NotFound.into());
    };
    let question = crate::i18n::tr(
        "Restore config.toml from this local backup? Any current file will be kept as .bak. Only restore trusted settings: they can contain commands and web addresses.",
        "このローカル履歴から config.toml を復元しますか？ 現在のファイルがあれば .bak に退避します。コマンドや URL を含む場合があるので、信頼できる設定だけを復元してください。",
    );
    let answer = unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(format!("{question}\n\n{}", candidate.source().display())),
            w!("GoliDeck"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
        )
    };
    if answer != IDYES {
        return Ok(None);
    }
    file.restore(candidate).map(Some)
}

/// Loads the config; on first start imports RocketDock's settings if available.
pub fn load_or_create_config(file: &mut ConfigFile) -> Config {
    let mut loaded = file.load(false);
    if matches!(loaded, Ok(None))
        || matches!(&loaded, Err(e) if e.kind() == std::io::ErrorKind::InvalidData)
    {
        loaded = match offer_restore(file) {
            Ok(Some(c)) => Ok(Some(c)),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                unsafe {
                    MessageBoxW(
                        None,
                        &HSTRING::from(format!(
                            "{}: {e}",
                            crate::i18n::tr(
                                "Could not restore settings. Check the configuration folder",
                                "設定を復元できませんでした。設定フォルダを確認してください",
                            )
                        )),
                        w!("GoliDeck"),
                        MB_ICONWARNING,
                    );
                }
                file.load(false)
            }
            // A repair can arrive while the user is deciding.
            _ => file.load(false),
        };
    }
    match loaded {
        Ok(Some(c)) => {
            crate::i18n::apply(c.settings.language);
            c
        }
        Ok(None) => {
            let cfg = if crate::rdimport::available() {
                match crate::rdimport::import(Default::default()) {
                    Ok((c, r)) => {
                        crate::util::log(&format!(
                            "imported RocketDock settings: {} items, {} skins, {} docklets skipped",
                            r.items, r.skins, r.skipped_docklets
                        ));
                        c
                    }
                    Err(_) => {
                        crate::util::log("RocketDock import failed");
                        Config::default()
                    }
                }
            } else {
                Config::default()
            };
            let cfg = match file.save(&cfg, &cfg) {
                Ok(saved) => saved,
                // The other process created the file during first-run import.
                Err(SaveError::Conflict) => file.load(false).ok().flatten().unwrap_or(cfg),
                Err(SaveError::Io(e)) => {
                    crate::util::log(&format!("saving config failed: {:?}", e.kind()));
                    cfg
                }
            };
            crate::i18n::apply(cfg.settings.language);
            cfg
        }
        Err(e) => {
            crate::util::log("configuration load failed, using defaults");
            let recovery = match crate::config::preserve_failed_config() {
                Ok(path) => format!(
                    "{} {}",
                    crate::i18n::tr("Backup:", "バックアップ先:"),
                    path.display()
                ),
                Err(err) => format!(
                    "{}\n{err}",
                    crate::i18n::tr(
                        "Backup failed. Saving is disabled to protect the original file.",
                        "退避に失敗しました。元のファイルを保護するため、保存を無効にしました。",
                    )
                ),
            };
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(format!(
                        "{}\n{recovery}\n\n{e}",
                        crate::i18n::tr(
                            "Starting with defaults. Automatic saving is paused until config.toml is repaired or moved.",
                            "設定ファイルを読み込めないため既定の設定で起動します。config.toml を修復するか移動するまで自動保存を停止します。",
                        )
                    )),
                    w!("GoliDeck"),
                    MB_ICONWARNING,
                );
            }
            Config::default()
        }
    }
}

pub(crate) fn register_class() -> windows::core::Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: crate::ipc::DOCK_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
    Ok(())
}

pub(crate) fn create_window(topmost: bool) -> windows::core::Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if topmost {
            ex |= WS_EX_TOPMOST;
        }
        CreateWindowExW(
            ex,
            crate::ipc::DOCK_CLASS,
            w!("GoliDeck"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
}

pub fn run() {
    init_process();
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("GoliDeck.Dock.Instance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Already running: show the settings instead.
            crate::ipc::open_settings(None, None);
            return;
        }
    }
    let mut file = ConfigFile::new();
    let cfg = load_or_create_config(&mut file);
    if let Err(e) = register_class() {
        crate::util::log(&format!("register class: {e}"));
        return;
    }
    let hwnd = match create_window(cfg.position.layering == Layering::Topmost) {
        Ok(h) => h,
        Err(e) => {
            crate::util::log(&format!("create window: {e}"));
            return;
        }
    };
    DOCK_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    let mut dock = match Dock::new(hwnd, cfg, file, false) {
        Ok(d) => d,
        Err(e) => {
            crate::util::log(&format!("init failed: {e}"));
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(format!(
                        "{}\n{e}",
                        crate::i18n::tr(
                            "Failed to start GoliDeck.",
                            "GoliDeck を起動できませんでした。"
                        )
                    )),
                    w!("GoliDeck"),
                    MB_ICONERROR,
                );
            }
            return;
        }
    };
    match stack::create_window() {
        Ok(h) => dock.stack_hwnd = h,
        Err(e) => crate::util::log(&format!("stack window: {e}")),
    }
    DOCK.with(|d| *d.borrow_mut() = Some(dock));
    with_dock(|d| d.start());

    unsafe {
        let target = dragdrop::new_target(drop_dispatch);
        if let Err(e) = RegisterDragDrop(hwnd, &target) {
            crate::util::log(&format!("RegisterDragDrop: {e}"));
        }
    }
    let hooks = install_hooks();

    message_loop();
    with_dock(|d| {
        d.close_panel();
        d.close_window_list();
        d.close_stack();
        d.save_last_deck();
    });

    unsafe {
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        let _ = RevokeDragDrop(hwnd);
    }
    DOCK.with(|d| *d.borrow_mut() = None);
}

fn drop_dispatch(f: &mut dyn FnMut(&mut dyn dragdrop::DropHandler)) {
    with_dock(|d| f(d));
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _idobject: i32,
    _idchild: i32,
    _thread: u32,
    _time: u32,
) {
    let h = DOCK_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(h as *mut _)),
                WM_APP_FS_EVENT,
                WPARAM(event as usize),
                LPARAM(hwnd.0 as isize),
            );
        }
    }
}

fn install_hooks() -> Vec<HWINEVENTHOOK> {
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    ];
    ranges
        .iter()
        .map(|&(a, b)| unsafe {
            SetWinEventHook(
                a,
                b,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        })
        .filter(|h| !h.is_invalid())
        .collect()
}

/// Message loop with frame pacing: while something animates, frames are rendered on a
/// high resolution timer at the display refresh rate; otherwise the loop sleeps in GetMessage.
fn message_loop() {
    unsafe {
        let timer = CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
        .unwrap_or_default();
        let mut armed = false;
        let mut msg = MSG::default();
        let mut handles: Vec<HANDLE> = Vec::new();
        loop {
            // Pace frame starts, not the gap after rendering and dispatching messages.
            let delay = with_dock(|d| {
                d.wants_frame()
                    .then(|| d.frame_interval.saturating_sub(d.last_update.elapsed()))
            })
            .flatten();
            if let Some(wait) = delay
                && !armed
                && !timer.is_invalid()
            {
                // A relative wait must be negative, even when the deadline has passed.
                let due = -(wait.as_nanos() as i64 / 100).max(1);
                armed = SetWaitableTimer(timer, &due, 0, None, None, false).is_ok();
            }
            // Frame timer first, then the folder change notifications.
            handles.clear();
            if armed {
                handles.push(timer);
            }
            let first_watch = handles.len();
            with_dock(|d| handles.extend(d.watches.iter().map(|w| w.handle())));
            // If the frame timer could not be armed, keep animations moving
            // without changing the idle wait or registering a second timer.
            let fallback = delay.is_some() && !armed;
            let r = MsgWaitForMultipleObjectsEx(
                Some(&handles),
                if fallback { 16 } else { INFINITE },
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            let k = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if armed && k == 0 {
                armed = false;
                with_dock(|d| d.frame());
            } else if k >= first_watch && k < handles.len() {
                with_dock(|d| d.on_watch(k - first_watch));
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    if !timer.is_invalid() {
                        let _ = CloseHandle(timer);
                    }
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if fallback {
                with_dock(|d| {
                    if d.wants_frame() {
                        d.frame()
                    }
                });
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_RBUTTONUP => {
            if let Some(Some(req)) = with_dock(|d| d.menu_request(lp)) {
                let cmd = menu::show_menu(hwnd, &req);
                let action = with_dock(|d| {
                    d.modal_open = false;
                    d.menu_command(cmd, &req)
                })
                .flatten();
                run_action(hwnd, action);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let action = with_dock(|d| d.on_lbutton_up(lp)).flatten();
            run_action(hwnd, action);
            return LRESULT(0);
        }
        WM_DESTROY => {
            with_dock(|d| {
                d.close_window_list();
                d.close_stack();
            });
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    if let Some(Some(r)) = with_dock(|d| d.handle(msg, wp, lp)) {
        return r;
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Runs a modal loop (menu, file dialog) while a helper thread keeps the dock animating.
pub(crate) fn modal<R>(hwnd: HWND, f: impl FnOnce() -> R) -> R {
    let interval = with_dock(|d| {
        d.modal_open = true;
        d.frame_interval
    })
    .unwrap_or(Duration::from_millis(16));
    ticker::enter(hwnd, interval);
    let r = f();
    ticker::leave();
    with_dock(|d| d.modal_open = false);
    r
}

pub(crate) fn run_action(hwnd: HWND, action: Option<Action>) {
    let Some(action) = action else { return };
    match action {
        Action::OpenSettings(i) => {
            let deck = with_dock(|d| d.deck.clone()).unwrap_or_default();
            crate::ipc::open_settings(i, Some(&deck));
        }
        Action::OpenPage(page) => {
            let deck = with_dock(|d| d.deck.clone()).unwrap_or_default();
            crate::ipc::open_settings_page(page, &deck);
        }
        Action::DeckMenu((x, y)) => {
            if let Some(id) = menu::show_deck_menu(hwnd, x, y) {
                with_dock(|d| d.go_to_deck(&id));
            }
        }
        Action::NewItem(kind, spot) => crate::ipc::open_settings_new(kind, spot.at, &spot.deck),
        Action::Quit => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        Action::PickFiles(spot) => {
            let files = modal(hwnd, || crate::shortcuts::pick_files(true));
            if !files.is_empty() {
                let paths: Vec<String> = files
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                with_dock(|d| d.add_paths(&paths, spot));
            }
        }
        Action::PickFolder(spot) => {
            let folder = modal(hwnd, || {
                rfd::FileDialog::new()
                    .set_title(crate::i18n::tr(
                        "Add folder to dock",
                        "ドックに追加するフォルダ",
                    ))
                    .pick_folder()
            });
            if let Some(f) = folder {
                with_dock(|d| d.add_paths(&[f.to_string_lossy().to_string()], spot));
            }
        }
        Action::PickStackFolder(spot) => {
            let folder = modal(hwnd, || {
                rfd::FileDialog::new()
                    .set_title(crate::i18n::tr(
                        "Select folder for stack",
                        "スタックに表示するフォルダ",
                    ))
                    .pick_folder()
            });
            if let Some(f) = folder {
                let path = f.to_string_lossy().to_string();
                with_dock(|d| {
                    d.modify_config(|c| {
                        c.insert_into_deck(&spot.deck, spot.at, vec![Item::stack("", path)]);
                    })
                });
            }
        }
    }
}

pub(crate) fn lparam_point(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Asks for one WM_MOUSELEAVE. True if it will come.
pub(crate) fn track_mouse_leave(hwnd: HWND) -> bool {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe { TrackMouseEvent(&mut tme).is_ok() }
}

pub(crate) fn key_down(vk: i32) -> bool {
    unsafe { GetKeyState(vk) < 0 }
}

impl Dock {
    fn schedule_relayout(&mut self) {
        // Mouse-up can arrive before the debounce timer fires.
        self.cancel_layout_input();
        self.finish_transition();
        self.layout_pending = true;
        self.needs_redraw |= self.live_glass.active();
        self.live_glass.stop(self.hwnd);
        unsafe { SetTimer(Some(self.hwnd), TIMER_RELAYOUT, 300, None) };
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lp);
                self.on_mouse_move(x, y);
                return Some(LRESULT(0));
            }
            WM_MOUSELEAVE => {
                self.tracking_leave = false;
                self.needs_redraw = true;
                return Some(LRESULT(0));
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lp);
                self.on_lbutton_down(x, y);
                return Some(LRESULT(0));
            }
            WM_CAPTURECHANGED => {
                if (self.drag.is_some() || self.press.is_some() || self.scroll_hold.is_some())
                    && unsafe { GetCapture() } != self.hwnd
                {
                    self.drag = None;
                    self.press = None;
                    self.scroll_hold = None;
                    self.needs_redraw = true;
                }
                return Some(LRESULT(0));
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_POLL => {
                        if self.registration.is_some() {
                            self.finish_registration();
                        }
                        self.finish_recycle();
                        self.update_tracking();
                        self.update_window_hover();
                        // Avoid an extra frame between animation ticks. Modal loops
                        // still need the poll as a fallback if the ticker is unavailable.
                        let scheduled = !self.modal_open && self.wants_frame();
                        self.needs_redraw |= self.live_glass.refresh(self.hwnd);
                        if !scheduled && (self.needs_redraw || self.wants_poll()) {
                            self.frame();
                        }
                    }
                    TIMER_FULLSCREEN => {
                        self.check_fullscreen();
                        self.check_desktop();
                    }
                    TIMER_FS_DEBOUNCE => unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_FS_DEBOUNCE);
                        self.check_fullscreen();
                        self.check_desktop();
                    },
                    TIMER_RECYCLE => {
                        self.free_idle_picture(Instant::now());
                        self.free_spare_icons();
                        if self.window_visible {
                            self.ask_recycle();
                        }
                        if self.config_file.blocked()
                            && let Ok(Some(c)) = self.config_file.load(false)
                        {
                            self.apply_config(c);
                            self.fetch_web_info();
                            self.frame();
                        }
                    }
                    TIMER_WEB_RETRY => self.fetch_web_info(),
                    TIMER_DECK => self.on_deck_timer(),
                    TIMER_NOTICE => self.on_notice_timer(),
                    TIMER_TILES => self.on_tiles_timer(),
                    TIMER_RELAYOUT => unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_RELAYOUT);
                        self.close_stack();
                        self.frame_interval = animation::display_frame_interval();
                        let before = self.geom;
                        self.sync_theme();
                        self.relayout();
                        // Only the colors have changed if the dock is where it was, for
                        // example by the switch for the dark mode on the panel itself.
                        if self.geom != before {
                            self.close_panel();
                        }
                        if let Some(marker) = &self.desktop_marker {
                            marker.sink();
                        }
                        self.check_desktop();
                        self.apply_layering();
                        self.check_fullscreen();
                        self.frame();
                    },
                    TIMER_SETTINGS => {
                        if !crate::ipc::settings_window_open() {
                            self.set_settings_open(false);
                        }
                    }
                    TIMER_WATCH => unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_WATCH);
                        self.apply_watch_hits();
                    },
                    _ => {}
                }
                return Some(LRESULT(0));
            }
            ticker::WM_APP_TICK => {
                ticker::ack();
                if self.wants_frame() || self.wants_poll() {
                    self.frame();
                }
                ticker::set_wants_frames(self.wants_frame());
                return Some(LRESULT(0));
            }
            WM_APP_WEB_DONE => {
                let pending: Vec<crate::web::PageInfo> = WEB_DONE_QUEUE
                    .lock()
                    .map(|mut q| std::mem::take(&mut *q))
                    .unwrap_or_default();
                for info in pending {
                    self.on_page_info(info);
                }
                return Some(LRESULT(0));
            }
            WM_APP_FS_EVENT => {
                self.running.system_event(wp.0 as u32, lp.0);
                if wp.0 as u32 == EVENT_SYSTEM_FOREGROUND {
                    // Windows of this process never cause the event.
                    self.last_foreground = lp.0;
                    let fg = unsafe { GetForegroundWindow() };
                    let panel = self.panel.as_ref().map_or(HWND::default(), |p| p.hwnd());
                    let ours = [self.stack_hwnd, self.hwnd, self.windows_hwnd, panel];
                    if !ours.contains(&fg) && !stack::is_field(fg) && !panel::is_field(fg) {
                        self.close_stack();
                        self.close_panel();
                        if self.window_list.as_ref().is_some_and(|p| !p.hover) {
                            self.close_window_list();
                        }
                    }
                }
                self.check_desktop();
                if self.cfg.behavior.hide_on_fullscreen || self.watches_desktop() {
                    unsafe { SetTimer(Some(self.hwnd), TIMER_FS_DEBOUNCE, 150, None) };
                }
                return Some(LRESULT(0));
            }
            stack::WM_APP_STACK_CLOSE => {
                self.close_stack();
                return Some(LRESULT(0));
            }
            stack::WM_APP_STACK_JOBS => {
                self.take_stack_results();
                self.frame();
                return Some(LRESULT(0));
            }
            WM_APP_WINDOWS_CLOSE => {
                self.close_window_list();
                return Some(LRESULT(0));
            }
            WM_APP_WIDGET_DONE => {
                self.on_widgets_done();
                return Some(LRESULT(0));
            }
            WM_APP_PANEL_CLOSE => {
                self.close_panel();
                self.frame();
                return Some(LRESULT(0));
            }
            crate::live::WM_APP_LIVE => {
                self.on_live();
                return Some(LRESULT(0));
            }
            WM_COPYDATA => {
                if lp.0 == 0 || wp.0 == 0 {
                    return Some(LRESULT(0));
                }
                let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
                if cds.dwData != crate::ipc::PREVIEW_MAGIC
                    || cds.lpData.is_null()
                    || cds.cbData as usize > crate::ipc::MAX_PREVIEW_BYTES
                {
                    return Some(LRESULT(0));
                }
                let bytes = unsafe {
                    std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
                };
                if !crate::ipc::confirm_preview(HWND(wp.0 as *mut _), self.hwnd, bytes) {
                    return Some(LRESULT(0));
                }
                match std::str::from_utf8(bytes)
                    .map_err(|e| e.to_string())
                    .and_then(|t| toml::from_str::<Config>(t).map_err(|e| e.to_string()))
                {
                    Ok(c) => {
                        self.apply_config(c.sanitized());
                        self.frame();
                        return Some(LRESULT(1));
                    }
                    Err(_) => crate::util::log("preview rejected: invalid configuration"),
                }
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                // Windows can send the wheel to the dock although the pointer is on the popup.
                let (x, y) = lparam_point(lp);
                if self.over_stack(x, y) {
                    if msg == WM_MOUSEWHEEL {
                        self.stack_wheel(((wp.0 >> 16) & 0xFFFF) as i16 as i32);
                    }
                    return Some(LRESULT(0));
                }
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
                if self.over_panel(x, y) {
                    if msg == WM_MOUSEWHEEL {
                        self.panel_wheel_at(x, y, delta);
                    }
                    return Some(LRESULT(0));
                }
                // The volume under the pointer comes before scrolling and changing decks.
                if msg == WM_MOUSEWHEEL && self.turn_widget(self.to_axes(x, y).0, delta) {
                    self.frame();
                    return Some(LRESULT(0));
                }
                if msg == WM_MOUSEWHEEL && self.wheel_changes_deck() {
                    self.deck_wheel(delta);
                    return Some(LRESULT(0));
                }
                if !self.cfg.icons.scroll_wheel || self.transition.is_some() {
                    return Some(LRESULT(0));
                }
                self.wheel_accum += if msg == WM_MOUSEWHEEL { -delta } else { delta };
                let notches = self.wheel_accum / 120;
                self.wheel_accum %= 120;
                if notches != 0 {
                    // Accumulate bursts and present once on the next frame tick.
                    let step = self.geom.size + self.geom.spacing;
                    self.scroll_by(notches as f32 * step);
                }
                return Some(LRESULT(0));
            }
            WM_HOTKEY => {
                if wp.0 as i32 == HOTKEY_TOGGLE {
                    if self.fs_active {
                        self.fs_override = !self.fs_override;
                        if self.fs_override {
                            self.reveal_state = true;
                        }
                    } else {
                        self.user_hidden = !self.user_hidden;
                        if !self.user_hidden {
                            self.reveal_state = true;
                            self.edge_since = None;
                            self.leave_since = Some(Instant::now());
                        }
                    }
                    self.needs_redraw = true;
                    self.frame();
                }
                if (HOTKEY_DECK_PREVIOUS..HOTKEY_DECKS_END).contains(&(wp.0 as i32)) {
                    self.on_deck_hotkey(wp.0 as i32);
                }
                return Some(LRESULT(0));
            }
            WM_TIMECHANGE => {
                self.on_region_change();
                return Some(LRESULT(0));
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                self.tiles.hub.look();
                self.schedule_relayout();
                return Some(LRESULT(0));
            }
            WM_POWERBROADCAST
                if matches!(wp.0 as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) =>
            {
                self.schedule_relayout();
                return Some(LRESULT(1));
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                // SPI_SETWORKAREA = 0x2F. Do not dereference the optional
                // WM_SETTINGCHANGE string; compare the effective theme instead.
                if (msg == WM_SETTINGCHANGE && wp.0 == 0x2F)
                    || self.dark != glass::is_dark(self.cfg.glass.theme)
                {
                    self.schedule_relayout();
                }
                // Also the format of the time, the first day of the week, and the dark mode.
                self.on_region_change();
                return None;
            }
            WM_WINDOWPOSCHANGING => {
                if self.rests_at_bottom() {
                    let wpos = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
                    wpos.hwndInsertAfter = HWND_BOTTOM;
                    wpos.flags &= !SWP_NOZORDER;
                }
                return None;
            }
            _ => {}
        }
        if msg == self.taskbar_msg && msg != 0 {
            self.schedule_relayout();
            return Some(LRESULT(0));
        }
        if msg == self.reload_msg && msg != 0 {
            if wp.0 == crate::ipc::RELOAD_SKIN {
                self.reload_skin();
            }
            match self.config_file.load(false) {
                Ok(Some(c)) => {
                    self.apply_config(c);
                    self.fetch_web_info();
                }
                Ok(None) => {}
                Err(_) => crate::util::log("reload failed: saving disabled"),
            }
            self.frame();
            return Some(LRESULT(0));
        }
        if msg == self.settings_msg && msg != 0 {
            self.set_settings_open(wp.0 != 0);
            return Some(LRESULT(0));
        }
        if msg == self.deck_msg && msg != 0 {
            self.show_deck_by_hash(wp.0);
            return Some(LRESULT(0));
        }
        if msg == self.hotkey_msg && msg != 0 {
            let works = self.has_deck_hotkey(wp.0 as i32);
            let answer = if works { crate::ipc::HOTKEY_WORKS } else { crate::ipc::HOTKEY_REFUSED };
            return Some(LRESULT(answer));
        }
        None
    }
}
