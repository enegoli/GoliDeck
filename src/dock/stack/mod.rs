//! Stack popup: a second layered window that shows the contents of a stack item
//! next to the dock, either as a "fan" (a column of icons with labels, like
//! RocketDock's Stacks Docklet), as a grid panel or as a list with one line per entry.
//!
//! The popup behaves like a standard Windows flyout: it takes focus while open and
//! closes on `Esc`, when focus moves to another window (`WM_ACTIVATE` / `WA_INACTIVE`),
//! when an item is launched, or when the stack icon is clicked again. No global
//! keyboard or mouse hooks are installed.
//!
//! `browse` knows what is shown, `folder` reads folders and icons on worker threads
//! (`jobs`), `layout` and `render` draw it, `keys` and `search` handle the keyboard.

mod browse;
mod folder;
mod jobs;
mod keys;
mod layout;
mod render;
mod search;

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use self::browse::{Browse, Id};
use self::folder::{Done, Listing, Trouble};
pub(crate) use self::folder::{
    Jobs, PREVIEW_ENTRIES, PreviewJob, WM_APP_STACK_JOBS, folder_of, preview_entries,
};
pub(crate) use self::jobs::Request;
use self::keys::Key;
use self::layout::{Anchor, Label};
pub(crate) use self::search::Field;
use super::Bmp;
use super::gfx::{Mask, RectF};
use super::menu::MenuEdits;
use super::{
    Action, DOCK_HWND, Dock, MAX_FOLDER_WATCHES, WM_MOUSELEAVE, launch, lparam_point, run_action,
    track_mouse_leave, with_dock,
};
use crate::config::{Item, ItemKind, StackEffect};
use crate::watch::{DirWatch, WatchKind};

pub(crate) const STACK_CLASS: PCWSTR = w!("GoliDeck.Stack");
pub(crate) const WM_APP_STACK_CLOSE: u32 = WM_APP + 3;

/// "Auto" uses the fan up to this many items.
pub(super) const AUTO_FAN_MAX: usize = 10;
/// A folder that answers within this time appears without "Loading".
const QUICK: Duration = Duration::from_millis(30);
/// Delay before the full name of a shortened entry is shown.
const TIP_MS: u32 = 400;
const TIMER_TIP: usize = 1;


static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static STACK_HWND: AtomicIsize = AtomicIsize::new(0);

pub(crate) struct Entry {
    pub item: Item,
    placeholder: bool,
    /// Index in the stack's `children` (None for the contents of a folder).
    pub child: Option<usize>,
    /// Contents of a folder: the full file name and what the listing says about it.
    name: String,
    folder: bool,
    /// A junction or link to a folder.
    link: bool,
    modified: u64,
    size: u64,
    // Only while the entry is visible.
    icon: Option<Bmp>,
    icon_key: String,
    label: Option<Label>,
}

impl Entry {
    fn new(item: Item, child: Option<usize>, placeholder: bool) -> Self {
        Self {
            item,
            child,
            placeholder,
            name: String::new(),
            folder: false,
            link: false,
            modified: 0,
            size: 0,
            icon: None,
            icon_key: String::new(),
            label: None,
        }
    }

    /// An empty target uses only the built-in fallback, even if the first
    /// icon load fails. Keep the real path for an explicit click.
    pub(crate) fn picture(&self) -> Cow<'_, Item> {
        if self.placeholder {
            Cow::Owned(Item::default())
        } else {
            Cow::Borrowed(&self.item)
        }
    }

    fn id(&self) -> Id {
        match self.child {
            Some(child) => Id::Child(child),
            None => Id::Name(self.name.clone()),
        }
    }

    fn hide(&mut self) {
        self.icon = None;
        self.icon_key.clear();
        self.label = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum View {
    Fan,
    Grid,
    List,
}

/// Placement of one visible entry, in window-local coordinates (final position).
#[derive(Clone, Debug)]
pub(super) struct Cell {
    /// Index in the entries.
    pub(super) entry: usize,
    pub(super) icon: RectF,
    /// Fan: the label pill. Grid and list: the cell (hover highlight).
    pub(super) pill: RectF,
    /// Top-left of the label text.
    pub(super) text: (f32, f32),
    pub(super) hit: RectF,
}

/// The rows of a grid or list, in window-local coordinates.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Tiles {
    pub(super) area: RectF,
    pub(super) cell: (f32, f32),
    /// Visible rows.
    pub(super) rows: usize,
    /// List: widths of the date and size columns (0 = none).
    pub(super) columns: (f32, f32),
}

/// Part of the popup under the mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hit {
    Entry(usize),
    OpenFolder,
    Search,
    ClearSearch,
    Back,
    /// A parent folder, this many levels below the registered one.
    Crumb(usize),
    Retry,
    /// Lift the saved conditions of the stack.
    ShowAll,
    More,
}

/// A button, in window-local coordinates.
pub(super) struct Button {
    pub(super) hit: Hit,
    pub(super) enabled: bool,
    /// Without a frame (breadcrumbs, the cross in the search field).
    pub(super) flat: bool,
    pub(super) rect: RectF,
    pub(super) glyph: Option<Bmp>,
    pub(super) glyph_rect: RectF,
    pub(super) label: Option<Rc<Mask>>,
    pub(super) text: (f32, f32),
}

/// Text that is not part of an entry or button.
pub(super) struct Caption {
    pub(super) mask: Rc<Mask>,
    pub(super) at: (f32, f32),
    pub(super) opacity: f32,
}

pub(super) struct Tip {
    pub(super) label: Label,
    pub(super) rect: RectF,
}

pub(crate) struct Popup {
    pub owner: usize,
    pub view: View,
    pub browse: Browse,
    pub(super) anchor: Anchor,
    pub(super) cells: Vec<Cell>,
    pub(super) tiles: Tiles,
    pub(super) pos: POINT,
    pub(super) w: i32,
    pub(super) h: i32,
    /// Center of the stack icon in the dock (local coordinates).
    pub(super) origin: (f32, f32),
    pub(super) icon_px: f32,
    pub(super) panel: RectF,
    /// Bottom of the panel's header.
    pub(super) line_y: f32,
    pub(super) captions: Vec<Caption>,
    /// List: date and size of the visible entries.
    pub(super) columns: Vec<Caption>,
    pub(super) buttons: Vec<Button>,
    /// Fan: shown instead of entries when there are none.
    pub(super) message: Option<Label>,
    pub(super) message_pill: RectF,
    /// The search field.
    pub(super) field: Option<RectF>,
    pub(super) tip: Option<Tip>,
    pub hover: Option<Hit>,
    /// What the mouse button went down on. Whatever moves meanwhile, only this is opened.
    press: Option<(Hit, Option<Id>)>,
    /// The last click went into another folder: its double-click must not go on there.
    clicked_through: bool,
    /// A listing that arrived while the mouse button was down.
    held_back: Option<Result<Listing, Trouble>>,
    wheel: i32,
    pub(super) opened: Instant,
    /// 0 = closed, 1 = fully open. Runs back to 0 while closing.
    pub(super) anim: f32,
    /// Length of the opening animation (0 = none).
    pub(super) open_secs: f32,
    /// Closing: (started, anim when it started).
    pub(super) closing: Option<(Instant, f32)>,
    pub(super) effect: StackEffect,
    pub needs_redraw: bool,
    pub(super) tracking: bool,
}

impl Popup {
    pub fn animating(&self) -> bool {
        self.anim < 1.0 || self.needs_redraw
    }

    #[cfg(all(test, feature = "live-os-tests"))]
    fn button(&self, hit: Hit) -> Option<&Button> {
        self.buttons.iter().find(|b| b.hit == hit)
    }
}

pub(crate) struct MenuReq {
    revision: u64,
    edits: MenuEdits,
    owner: usize,
    child: Option<usize>,
    item: Item,
    folder: Option<String>,
    x: i32,
    y: i32,
}

const SCMD_LOCATE: u32 = 1;
const SCMD_TO_DOCK: u32 = 2;
const SCMD_REMOVE: u32 = 3;
const SCMD_OPEN_FOLDER: u32 = 4;
const SCMD_STACK_SETTINGS: u32 = 5;

// ---------------------------------------------------------------------------
// Window
// ---------------------------------------------------------------------------

pub(crate) fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            // Tells the second click of a double-click apart.
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: STACK_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            STACK_CLASS,
            w!("GoliDeck Stack"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        STACK_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        Ok(hwnd)
    }
}

fn dock_hwnd() -> HWND {
    HWND(DOCK_HWND.load(Ordering::SeqCst) as *mut _)
}

fn request_close() {
    unsafe {
        let _ = PostMessageW(Some(dock_hwnd()), WM_APP_STACK_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// The popup or its search field lost the focus to the window `other`.
fn focus_lost(other: isize) {
    let ours = [DOCK_HWND.load(Ordering::SeqCst), search::hwnd()];
    let popup = STACK_HWND.load(Ordering::SeqCst);
    if !MENU_OPEN.load(Ordering::SeqCst) && other != popup && (other == 0 || !ours.contains(&other)) {
        request_close();
    }
}

/// A key pressed in the popup or its search field. False if it means nothing here.
fn on_key(wp: WPARAM, lp: LPARAM, typing: bool) -> bool {
    if MENU_OPEN.load(Ordering::SeqCst) {
        return false;
    }
    let press = keys::Press {
        vk: wp.0 as u16,
        ctrl: super::key_down(VK_CONTROL.0 as i32),
        alt: super::key_down(VK_MENU.0 as i32),
        repeat: lp.0 & (1 << 30) != 0,
        typing,
    };
    let Some(key) = keys::command(press) else {
        return false;
    };
    let action = with_dock(|d| d.stack_key(key)).flatten();
    run_action(dock_hwnd(), action);
    true
}

/// The edit control of an open search.
pub(super) fn is_field(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && hwnd.0 as isize == search::hwnd()
}

fn on_wheel(wp: WPARAM) {
    let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
    with_dock(|d| d.stack_wheel(delta));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if on_key(wp, lp, false) {
                return LRESULT(0);
            }
        }
        // Alt+F4 must not destroy the window: it is used again.
        WM_CLOSE => {
            request_close();
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE if search::hwnd() != 0 => {
            // Clicks don't take the focus from the search field.
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                focus_lost(lp.0);
            } else {
                unsafe {
                    let _ = SetFocus(Some(hwnd));
                }
            }
            return LRESULT(0);
        }
        WM_COMMAND if lp.0 != 0 && lp.0 == search::hwnd() => {
            if (wp.0 >> 16) as u32 == EN_CHANGE {
                with_dock(|d| d.stack_query_changed());
            }
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => return search::colors(wp),
        WM_TIMER if wp.0 == TIMER_TIP => {
            with_dock(|d| d.show_stack_tip());
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            on_wheel(wp);
            return LRESULT(0);
        }
        WM_MOUSEHWHEEL => return LRESULT(0),
        WM_MOUSEMOVE => {
            let (x, y) = lparam_point(lp);
            with_dock(|d| d.stack_mouse_move(x, y));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_dock(|d| d.stack_mouse_leave());
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = lparam_point(lp);
            with_dock(|d| d.stack_press(x, y, msg == WM_LBUTTONDBLCLK));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_point(lp);
            let action = with_dock(|d| d.stack_click(x, y)).flatten();
            run_action(dock_hwnd(), action);
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_dock(|d| d.stack_press_lost());
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (x, y) = lparam_point(lp);
            if let Some(Some(req)) = with_dock(|d| d.stack_menu_request(x, y)) {
                MENU_OPEN.store(true, Ordering::SeqCst);
                let cmd = show_menu(&req);
                MENU_OPEN.store(false, Ordering::SeqCst);
                let action = with_dock(|d| {
                    d.modal_open = false;
                    let action = d.stack_menu_command(cmd, &req);
                    d.focus_stack();
                    action
                })
                .flatten();
                run_action(dock_hwnd(), action);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn stack_command_enabled(cmd: u32, edits_allowed: bool) -> bool {
    edits_allowed || !matches!(cmd, SCMD_REMOVE | SCMD_TO_DOCK)
}

#[test]
fn locked_group_allows_navigation_but_not_removal_or_moving() {
    for cmd in [SCMD_REMOVE, SCMD_TO_DOCK] {
        assert!(!stack_command_enabled(cmd, false));
        assert!(stack_command_enabled(cmd, true));
    }
    for cmd in [SCMD_LOCATE, SCMD_OPEN_FOLDER, SCMD_STACK_SETTINGS] {
        assert!(stack_command_enabled(cmd, false));
    }
}

fn show_menu(req: &MenuReq) -> u32 {
    let owner = dock_hwnd();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let add = |id: u32, text: &str| {
            let flags = if stack_command_enabled(id, req.edits.enabled()) {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let _ = AppendMenuW(menu, flags, id as usize, &HSTRING::from(text));
        };
        // An entry of a folder was just listed: don't ask a slow share again.
        if req.child.is_none() || launch::locatable(&req.item) {
            add(
                SCMD_LOCATE,
                crate::i18n::tr("Open File Location", "ファイルの場所を開く"),
            );
        }
        if req.child.is_some() {
            add(
                SCMD_TO_DOCK,
                crate::i18n::tr("Move to Dock", "ドックへ移動"),
            );
            add(
                SCMD_REMOVE,
                crate::i18n::tr("Remove from Group", "グループから削除"),
            );
        }
        if req.folder.is_some() {
            add(
                SCMD_OPEN_FOLDER,
                crate::i18n::tr("Open Folder", "フォルダを開く"),
            );
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(
            SCMD_STACK_SETTINGS,
            if req.folder.is_some() {
                crate::i18n::tr("Stack Settings...", "スタックの設定...")
            } else {
                crate::i18n::tr("Group Settings...", "グループの設定...")
            },
        );
        let _ = SetForegroundWindow(owner);
        let cmd = super::modal(owner, || {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                req.x,
                req.y,
                None,
                owner,
                None,
            )
        });
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as u32
    }
}

// ---------------------------------------------------------------------------
// Contents
// ---------------------------------------------------------------------------

/// The items of a group, in their manual order.
pub(crate) fn group_entries(group: &Item, limit: usize) -> Vec<Entry> {
    let children = group.children.iter().take(limit).cloned().enumerate();
    children.map(|(i, it)| Entry::new(it, Some(i), false)).collect()
}

pub(super) fn contains(r: &RectF, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub(super) fn center(r: &RectF) -> (f32, f32) {
    ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5)
}

// ---------------------------------------------------------------------------
// Dock lifecycle & interaction
// ---------------------------------------------------------------------------

impl Dock {
    pub(crate) fn stack_owner(&self) -> Option<usize> {
        self.stack.as_ref().map(|p| p.owner)
    }

    pub(crate) fn toggle_stack(&mut self, idx: usize) {
        if self.stack_owner() == Some(idx) {
            self.close_stack();
        } else {
            self.open_stack(idx);
            self.watch_opened_folder(idx);
        }
    }

    pub(crate) fn open_stack(&mut self, idx: usize) {
        self.close_stack();
        self.finish_closing();
        let Some(stack) = self.cfg.items.get(idx).filter(|i| i.kind.is_container()) else {
            return;
        };
        let mut stack = stack.clone();
        for child in stack.children.iter_mut().filter(|c| c.kind == ItemKind::Widget) {
            child.title = self.cfg.item_title(child).into_owned();
        }
        let browse = Browse::new(&stack);
        let Some(anchor) = self.stack_anchor(idx) else {
            return;
        };
        let effect = self.cfg.effects.stack_effect;
        let open_secs = if effect == StackEffect::None {
            0.0
        } else {
            self.cfg.effects.stack_ms as f32 / 1000.0
        };
        self.stack = Some(Popup {
            owner: idx,
            view: View::Fan,
            browse,
            anchor,
            cells: Vec::new(),
            tiles: Tiles::default(),
            pos: POINT::default(),
            w: 1,
            h: 1,
            origin: (0.0, 0.0),
            icon_px: 0.0,
            panel: RectF::default(),
            line_y: 0.0,
            captions: Vec::new(),
            columns: Vec::new(),
            buttons: Vec::new(),
            message: None,
            message_pill: RectF::default(),
            field: None,
            tip: None,
            hover: None,
            press: None,
            clicked_through: false,
            held_back: None,
            wheel: 0,
            opened: Instant::now(),
            anim: if self.offscreen || open_secs <= 0.0 { 1.0 } else { 0.0 },
            open_secs,
            closing: None,
            effect,
            needs_redraw: true,
            tracking: false,
        });
        self.load_stack_folder(true);
        self.arrange_stack();
        if !self.offscreen {
            unsafe {
                let _ = ShowWindow(self.stack_hwnd, SW_SHOW);
                let _ = SetWindowPos(
                    self.stack_hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE,
                );
                let _ = SetForegroundWindow(self.stack_hwnd);
            }
        }
        self.needs_redraw = true;
    }

    /// Closes the popup, playing its closing animation if it has one.
    pub(crate) fn close_stack(&mut self) {
        let Some(mut p) = self.stack.take() else {
            return;
        };
        self.stack_field = None;
        self.stack_jobs.cancel_popup();
        self.watches.retain(|w| !matches!(w.kind, WatchKind::Level(_)));
        p.browse.release();
        p.held_back = None;
        p.tip = None;
        if p.press.take().is_some() && unsafe { GetCapture() } == self.stack_hwnd {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if !self.offscreen && p.open_secs > 0.0 && p.anim > 0.0 && self.window_visible {
            p.closing = Some((Instant::now(), p.anim));
            p.hover = None;
            p.needs_redraw = true;
            self.stack_closing = Some(p);
            self.needs_redraw = true;
            return;
        }
        self.stack_closing = None;
        self.hide_stack_window();
        self.needs_redraw = true;
    }

    /// Ends a closing animation at once (a new popup is about to use the window).
    pub(super) fn finish_closing(&mut self) {
        if self.stack_closing.take().is_some() && self.stack.is_none() {
            self.hide_stack_window();
        }
    }

    pub(super) fn hide_stack_window(&mut self) {
        if !self.offscreen {
            unsafe {
                let _ = ShowWindow(self.stack_hwnd, SW_HIDE);
            }
            // The popup bitmap can be large (grid view); it is recreated on the next open.
            self.stack_surf.free();
            // Keep the icons of small stacks for a quick reopen, not those of big folders.
            if self.stack_icons.len() > 40 {
                self.stack_icons.clear();
            }
            crate::util::compact_heap();
        }
        self.needs_redraw = true;
    }

    /// Advances the opening / closing animation; called every frame.
    pub(crate) fn update_stack(&mut self) {
        if let Some(p) = &mut self.stack_closing {
            let (started, from) = p.closing.unwrap_or((Instant::now(), 0.0));
            // Closing is a little quicker than opening.
            let secs = (p.open_secs * 0.75).max(0.01);
            p.anim = (from - started.elapsed().as_secs_f32() / secs).max(0.0);
            if p.anim <= 0.0 {
                self.stack_closing = None;
                if self.stack.is_none() {
                    self.hide_stack_window();
                }
            } else if self.stack.is_none() {
                self.render_stack();
            }
        }
        let Some(p) = &mut self.stack else { return };
        if p.anim < 1.0 {
            p.anim = if p.open_secs > 0.0 {
                (p.opened.elapsed().as_secs_f32() / p.open_secs).min(1.0)
            } else {
                1.0
            };
            p.needs_redraw = true;
        }
        if p.needs_redraw {
            self.render_stack();
        }
    }

    // --- Contents ---

    /// Asks for the contents of the current folder. `wait`: a moment, so that a folder that
    /// answers at once does not flash "Loading".
    fn load_stack_folder(&mut self, wait: bool) {
        let Some(p) = &mut self.stack else { return };
        let Some(dir) = p.browse.dir() else { return };
        let below_root = p.browse.depth() > 0;
        if self.offscreen {
            p.browse.apply(folder::list(&dir, below_root, &AtomicBool::new(false)));
            return;
        }
        let ticket = self.stack_jobs.next_ticket();
        p.browse.await_ticket(ticket);
        self.stack_jobs.list(dir, folder::ListJob { ticket, below_root });
        if wait && let Some(result) = self.stack_jobs.wait_for(ticket, QUICK) {
            p.browse.apply(result);
            self.watch_stack_level();
        }
    }

    /// Reads the current folder again. What is shown stays until the result is there.
    fn refresh_stack(&mut self) {
        let Some(p) = &mut self.stack else { return };
        p.browse.retry();
        self.load_stack_folder(true);
        self.arrange_stack();
    }

    /// Results of the worker threads have arrived.
    pub(crate) fn take_stack_results(&mut self) {
        let mut rearrange = false;
        for done in folder::take_done() {
            match done {
                Done::Listed { ticket, result } => {
                    let Some(p) = self.stack.as_mut().filter(|p| p.browse.awaits(ticket)) else {
                        continue;
                    };
                    if p.press.is_some() {
                        p.held_back = Some(result);
                    } else {
                        p.browse.apply(result);
                        self.watch_stack_level();
                        rearrange = true;
                    }
                }
                Done::Icon { key, picture } => self.set_stack_icon(key, picture.map(Rc::new)),
                Done::Preview { key, small, large, outdated } => {
                    self.set_preview(&key, small, large, outdated);
                }
                Done::Probed { path, reachable } => self.folder_probed(path, reachable),
            }
        }
        if rearrange {
            self.arrange_stack();
        }
    }

    /// Goes to another folder inside the popup.
    fn browse_stack(&mut self, go: impl FnOnce(&mut Browse) -> bool) {
        let Some(p) = &mut self.stack else { return };
        if !go(&mut p.browse) {
            return;
        }
        p.hover = None;
        p.held_back = None;
        self.watches.retain(|w| !matches!(w.kind, WatchKind::Level(_)));
        self.load_stack_folder(true);
        self.arrange_stack();
    }

    /// Changes something about what is shown of the current folder.
    fn change_stack(&mut self, change: impl FnOnce(&mut Browse)) {
        if let Some(p) = &mut self.stack {
            change(&mut p.browse);
            self.arrange_stack();
        }
    }

    /// A subfolder shown in the popup is watched only as long as it is shown.
    fn watch_stack_level(&mut self) {
        let Some(b) = self.stack.as_ref().map(|p| &p.browse) else {
            return;
        };
        if self.offscreen || b.depth() == 0 || !b.is_loaded() {
            return;
        }
        let Some(dir) = b.dir() else { return };
        let kind = WatchKind::Level(dir.clone());
        let folders = self.watches.iter().filter(|w| w.kind != WatchKind::Skins);
        if folders.count() < MAX_FOLDER_WATCHES
            && !self.watches.iter().any(|w| w.kind == kind)
            && let Some(watch) = DirWatch::new(&dir, false, kind)
        {
            self.watches.push(watch);
        }
    }

    /// The contents of `folder` changed: refresh it if it is on screen.
    pub(super) fn stack_folder_changed(&mut self, folder: &std::path::Path) {
        let Some(p) = &self.stack else { return };
        if p.browse.dir().as_deref() == Some(folder) {
            self.load_stack_folder(false);
        }
    }

    /// Self-test: goes through subfolders by name, searches and points at the first entry.
    pub(super) fn show_stack_place(&mut self, path: &[&str], query: Option<&str>) -> Result<(), String> {
        for name in path {
            let entered = |b: &mut Browse| {
                b.index_of(&Id::Name(name.to_string())).is_some_and(|i| b.enter(i, false))
            };
            let depth = |d: &Self| d.stack.as_ref().map_or(0, |p| p.browse.depth());
            let before = depth(self);
            self.browse_stack(entered);
            if depth(self) == before {
                return Err("the stack does not show this subfolder".into());
            }
        }
        if let Some(text) = query {
            self.start_stack_search();
            self.change_stack(|b| {
                b.search(text);
            });
        }
        if let Some(p) = &mut self.stack {
            p.hover = Some(Hit::Entry(0));
        }
        self.show_stack_tip();
        Ok(())
    }

    // --- Search ---

    pub(super) fn start_stack_search(&mut self) {
        if let Some(p) = &mut self.stack
            && p.browse.start_search()
        {
            self.arrange_stack();
        }
    }

    /// The text in the search field changed.
    fn stack_query_changed(&mut self) {
        let Some(text) = self.stack_field.as_ref().map(Field::text) else {
            return;
        };
        if let Some(p) = &mut self.stack
            && p.browse.search(&text)
        {
            self.arrange_stack();
        }
    }

    /// Keyboard focus back to the popup after its menu.
    fn focus_stack(&self) {
        if self.stack.is_none() || self.offscreen {
            return;
        }
        if let Some(field) = &self.stack_field {
            field.focus();
        } else {
            unsafe {
                let _ = SetForegroundWindow(self.stack_hwnd);
            }
        }
    }

    // --- Keyboard ---

    fn stack_key(&mut self, key: Key) -> Option<Action> {
        let p = self.stack.as_mut()?;
        // A dragged or held mouse button and the keyboard don't mix.
        if p.press.is_some() && key != Key::Escape {
            return None;
        }
        match key {
            Key::Escape => {
                if p.browse.end_search() {
                    self.arrange_stack();
                } else {
                    self.close_stack();
                }
            }
            Key::Enter => {
                let i = p.browse.selected_index()?;
                return self.open_stack_entry(i, true);
            }
            Key::Back => self.browse_stack(Browse::back),
            Key::Search => self.start_stack_search(),
            Key::Refresh => self.refresh_stack(),
            _ => {
                // A fan grows upward from a dock at the bottom.
                let key = match key {
                    Key::Up if p.view == View::Fan && p.anchor.dir.1 < 0.0 => Key::Down,
                    Key::Down if p.view == View::Fan && p.anchor.dir.1 < 0.0 => Key::Up,
                    key => key,
                };
                let shown = p.browse.entries.len();
                p.browse.step(key, p.tiles.rows);
                if p.browse.entries.len() == shown {
                    self.scroll_stack_view();
                } else {
                    self.arrange_stack();
                }
                self.start_stack_tip();
            }
        }
        None
    }

    /// Wheel over the popup (or in its search field).
    pub(super) fn stack_wheel(&mut self, delta: i32) {
        let Some(p) = &mut self.stack else { return };
        p.wheel -= delta;
        let notches = p.wheel / 120;
        p.wheel %= 120;
        let rows = if p.view == View::List { 3 } else { 1 };
        if notches != 0
            && p.view != View::Fan
            && p.press.is_none()
            && p.browse.scroll_by(notches as isize * rows, p.tiles.rows)
        {
            self.scroll_stack_view();
            // Another entry is under the pointer now.
            if let Some(p) = &mut self.stack {
                p.hover = None;
            }
        }
    }

    /// Whether a point of the screen is over the open popup.
    pub(super) fn over_stack(&self, x: i32, y: i32) -> bool {
        self.stack.as_ref().is_some_and(|p| {
            (p.pos.x..p.pos.x + p.w).contains(&x)
                && (p.pos.y..p.pos.y + p.h).contains(&y)
                && (p.view == View::Fan || contains(&p.panel, (x - p.pos.x) as f32, (y - p.pos.y) as f32))
        })
    }

    // --- Mouse ---

    fn stack_hit(&self, x: i32, y: i32) -> Option<Hit> {
        let p = self.stack.as_ref()?;
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if let Some(b) = p.buttons.iter().find(|b| contains(&b.rect, fx, fy)) {
            return b.enabled.then_some(b.hit);
        }
        let cell = p.cells.iter().find(|c| contains(&c.hit, fx, fy))?;
        Some(Hit::Entry(cell.entry))
    }

    /// Folder shown by the open popup (None for a group).
    fn stack_folder(&self) -> Option<String> {
        let dir = self.stack.as_ref()?.browse.dir()?;
        Some(dir.to_string_lossy().into_owned())
    }

    pub(crate) fn stack_mouse_move(&mut self, x: i32, y: i32) {
        let hit = self.stack_hit(x, y);
        let hwnd = self.stack_hwnd;
        let Some(p) = &mut self.stack else { return };
        let moved = p.hover != hit;
        if moved {
            p.hover = hit;
            p.needs_redraw = true;
        }
        if !p.tracking {
            p.tracking = track_mouse_leave(hwnd);
        }
        if moved {
            self.start_stack_tip();
        }
    }

    pub(crate) fn stack_mouse_leave(&mut self) {
        if let Some(p) = &mut self.stack {
            p.tracking = false;
            if p.hover.take().is_some() {
                p.tip = None;
                p.needs_redraw = true;
            }
        }
    }

    /// Hides the full name of an entry and shows that of another one after a moment.
    fn start_stack_tip(&mut self) {
        let Some(p) = &mut self.stack else { return };
        if p.tip.take().is_some() {
            p.needs_redraw = true;
        }
        if !self.offscreen {
            unsafe { SetTimer(Some(self.stack_hwnd), TIMER_TIP, TIP_MS, None) };
        }
    }

    fn show_stack_tip(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.stack_hwnd), TIMER_TIP);
        }
        let Some(p) = &self.stack else { return };
        let entry = match p.hover {
            Some(Hit::Entry(i)) => Some(i),
            _ => p.browse.selected_index(),
        };
        let tip = entry.and_then(|i| self.stack_tip(i));
        if let Some(p) = &mut self.stack
            && (tip.is_some() || p.tip.is_some())
        {
            p.tip = tip;
            p.needs_redraw = true;
        }
    }

    fn stack_press(&mut self, x: i32, y: i32, second_click: bool) {
        let hit = self.stack_hit(x, y);
        let hwnd = self.stack_hwnd;
        let Some(p) = &mut self.stack else { return };
        let repeated = std::mem::take(&mut p.clicked_through) && second_click;
        let Some(hit) = hit else { return };
        if repeated && matches!(hit, Hit::Entry(_) | Hit::Crumb(_)) {
            return;
        }
        let id = match hit {
            Hit::Entry(i) => p.browse.entries.get(i).map(Entry::id),
            _ => None,
        };
        p.press = Some((hit, id));
        if !self.offscreen {
            unsafe { SetCapture(hwnd) };
        }
    }

    fn stack_press_lost(&mut self) {
        if let Some(p) = &mut self.stack
            && p.press.take().is_some()
        {
            self.apply_held_back();
        }
    }

    /// A listing that would have moved entries under the pressed mouse button.
    fn apply_held_back(&mut self) {
        if let Some(p) = &mut self.stack
            && let Some(result) = p.held_back.take()
        {
            p.browse.apply(result);
            self.watch_stack_level();
            self.arrange_stack();
        }
    }

    /// The mouse button was released: acts if that is where it went down.
    pub(crate) fn stack_click(&mut self, x: i32, y: i32) -> Option<Action> {
        let hit = self.stack_hit(x, y);
        let (pressed, id) = self.stack.as_mut()?.press.take()?;
        if !self.offscreen {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        let same = match (hit, pressed) {
            (Some(Hit::Entry(i)), Hit::Entry(_)) => {
                let p = self.stack.as_ref()?;
                id.is_some() && p.browse.entries.get(i).map(Entry::id) == id
            }
            (hit, pressed) => hit == Some(pressed),
        };
        let action = if same { self.stack_do(hit?) } else { None };
        self.apply_held_back();
        action
    }

    fn stack_do(&mut self, hit: Hit) -> Option<Action> {
        match hit {
            Hit::Entry(i) => return self.open_stack_entry(i, false),
            Hit::OpenFolder => {
                let folder = self.stack_folder()?;
                self.close_stack();
                launch::open_path(&folder);
            }
            Hit::Search => self.start_stack_search(),
            Hit::ClearSearch => self.change_stack(|b| {
                b.end_search();
            }),
            Hit::Back => self.browse_stack(Browse::back),
            Hit::Crumb(depth) => {
                self.browse_stack(|b| b.jump(depth));
                self.stack.as_mut()?.clicked_through = true;
            }
            Hit::Retry => self.refresh_stack(),
            Hit::ShowAll => self.change_stack(Browse::lift_filter),
            Hit::More => self.change_stack(Browse::show_more),
        }
        None
    }

    fn open_stack_entry(&mut self, i: usize, keyboard: bool) -> Option<Action> {
        let depth = self.stack.as_ref()?.browse.depth();
        self.browse_stack(|b| b.enter(i, keyboard));
        let p = self.stack.as_mut()?;
        if p.browse.depth() != depth {
            p.clicked_through = !keyboard;
            return None;
        }
        let e = p.browse.entries.get(i)?;
        let (mut item, owner, child) = (e.item.clone(), p.owner, e.child);
        let local = child.is_none() && !e.placeholder && !e.folder;
        self.close_stack();
        if local {
            // A .url file opens as the web page it stands for.
            item = crate::shortcuts::stack_entry(item);
        }
        match item.kind {
            ItemKind::Settings => Some(Action::OpenSettings(None)),
            ItemKind::Quit => Some(Action::Quit),
            ItemKind::Shortcut | ItemKind::RecycleBin | ItemKind::Web | ItemKind::Command => {
                if let Some(child) = child {
                    self.activate_running(owner, Some(child));
                } else {
                    launch::launch(&item, Vec::new());
                }
                None
            }
            ItemKind::Keys => {
                self.press_keys(owner, &item);
                None
            }
            // Only a registered one. A folder contains none.
            ItemKind::Widget if child.is_some() => self.run_widget(owner, &item),
            ItemKind::Widget => None,
            ItemKind::Separator | ItemKind::ScrollBoundary | ItemKind::Stack | ItemKind::Group => {
                None
            }
        }
    }

    pub(crate) fn stack_menu_request(&mut self, x: i32, y: i32) -> Option<MenuReq> {
        if self.modal_open {
            return None;
        }
        let Hit::Entry(i) = self.stack_hit(x, y)? else {
            return None;
        };
        let p = self.stack.as_ref()?;
        let e = p.browse.entries.get(i)?;
        let req = MenuReq {
            revision: self.item_revision,
            edits: MenuEdits::capture(self.cfg.behavior.lock_items),
            owner: p.owner,
            child: e.child,
            item: e.item.clone(),
            folder: self.stack_folder(),
            x: x + p.pos.x,
            y: y + p.pos.y,
        };
        self.modal_open = true;
        Some(req)
    }

    pub(crate) fn stack_menu_command(&mut self, cmd: u32, req: &MenuReq) -> Option<Action> {
        if req.revision != self.item_revision
            || !stack_command_enabled(cmd, req.edits.allowed(self.cfg.behavior.lock_items))
        {
            return None;
        }
        let owner = req.owner;
        let valid = |c: &crate::config::Config| {
            c.items
                .get(owner)
                .map(|s| s.kind == ItemKind::Group)
                .unwrap_or(false)
        };
        match cmd {
            SCMD_LOCATE => {
                self.close_stack();
                launch::reveal_in_explorer(&req.item);
                None
            }
            SCMD_OPEN_FOLDER => {
                self.close_stack();
                if let Some(f) = &req.folder {
                    launch::open_path(f);
                }
                None
            }
            SCMD_TO_DOCK => {
                let k = req.child?;
                if valid(&self.cfg) && k < self.cfg.items[owner].children.len() {
                    self.modify_config(|c| {
                        let group = &mut c.items[owner];
                        let mut it = group.children.remove(k);
                        // It stays where the group is: in its deck or among the shared items.
                        it.deck.clone_from(&group.deck);
                        it.shared = group.shared;
                        c.items.insert(owner + 1, it);
                    });
                }
                None
            }
            SCMD_REMOVE => {
                let k = req.child?;
                if valid(&self.cfg) && k < self.cfg.items[owner].children.len() {
                    let removed = self.modify_config(|c| {
                        c.items[owner].children.remove(k);
                    });
                    // A conflict reload may put a different stack at this index.
                    if removed {
                        self.open_stack(owner);
                    }
                }
                None
            }
            SCMD_STACK_SETTINGS => {
                self.close_stack();
                Some(Action::OpenSettings(Some(owner)))
            }
            _ => None,
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod offscreen_tests {
    use std::path::{Path, PathBuf};

    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{Config, Edge, StackView, tests::file_at};
    use crate::util::ComGuard;

    fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("golideck-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn dock(cfg: Config) -> Dock {
        Dock::new(HWND::default(), cfg, file_at(Path::new("")), true).unwrap()
    }

    /// Everything that can be clicked is inside the window and covers nothing else.
    fn check_places(p: &Popup, case: &str) {
        let inside = |r: &RectF| {
            r.left >= 0.0 && r.top >= 0.0 && r.right <= p.w as f32 && r.bottom <= p.h as f32
        };
        let apart = |r: &RectF, o: &RectF| {
            o.right <= r.left || o.left >= r.right || o.bottom <= r.top || o.top >= r.bottom
        };
        for (i, b) in p.buttons.iter().enumerate() {
            let what = format!("{case}: {:?}", b.hit);
            assert!(inside(&b.rect), "{what} is outside the window");
            assert!(p.cells.iter().all(|c| apart(&b.rect, &c.hit)), "{what} covers an entry");
            assert!(p.message.is_none() || apart(&b.rect, &p.message_pill), "{what} covers the text");
            for other in &p.buttons[i + 1..] {
                assert!(apart(&b.rect, &other.rect), "{what} covers {:?}", other.hit);
            }
            if b.hit != Hit::ClearSearch {
                assert!(p.field.is_none_or(|f| apart(&b.rect, &f)), "{what} covers the search");
            }
        }
        assert!(p.cells.iter().all(|c| inside(&c.hit)), "{case}: an entry is cut off");
    }

    fn click(dock: &mut Dock, r: RectF) {
        let (x, y) = center(&r);
        dock.stack_press(x as i32, y as i32, false);
        assert!(dock.stack_click(x as i32, y as i32).is_none());
    }

    fn press_button(dock: &mut Dock, hit: Hit) {
        let r = dock.stack.as_ref().unwrap().button(hit).expect("button").rect;
        click(dock, r);
    }

    fn cell(dock: &Dock, name: &str) -> RectF {
        let p = dock.stack.as_ref().unwrap();
        let i = p.browse.index_of(&Id::Name(name.into())).unwrap();
        p.cells.iter().find(|c| c.entry == i).unwrap().hit
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn folder_button_is_reachable_in_every_view_and_on_every_edge() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("stack");
        let mut group = Item::group("Group");
        group.children = vec![Item::shortcut("Child", "child.txt")];
        let mut cfg = Config {
            items: vec![group],
            ..Default::default()
        };
        for (name, files) in [("empty", 0), ("few", 3), ("many", 170)] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for i in 0..files {
                std::fs::write(dir.join(format!("{i:03}.txt")), b"").unwrap();
            }
            cfg.items.push(Item::stack(name, dir.to_string_lossy()));
        }
        let missing = root.join("missing");
        cfg.items.push(Item::stack("missing", missing.to_string_lossy()));
        for edge in Edge::ALL {
            for view in StackView::ALL {
                let mut cfg = cfg.clone();
                cfg.position.edge = edge;
                for (i, item) in cfg.items.iter_mut().enumerate() {
                    item.view = view;
                    item.folder.navigate = i % 2 == 0;
                }
                let mut dock = dock(cfg);
                dock.open_stack(0);
                assert!(dock.stack.as_ref().unwrap().buttons.is_empty());
                assert_eq!(dock.stack_folder(), None);
                for owner in 1..dock.cfg.items.len() {
                    let case = format!("{edge:?} {view:?} item {owner}");
                    dock.open_stack(owner);
                    let p = dock.stack.as_ref().unwrap();
                    check_places(p, &case);
                    let r = p.button(Hit::OpenFolder).expect(&case).rect;
                    let (x, y) = center(&r);
                    assert_eq!(dock.stack_hit(x as i32, y as i32), Some(Hit::OpenFolder), "{case}");
                    assert!(dock.stack_menu_request(x as i32, y as i32).is_none());
                    assert!(!dock.modal_open);
                    let folder = dock.stack_folder().unwrap();
                    assert_eq!(Path::new(&folder).parent(), Some(root.as_path()));

                    // The same while searching, with and without a match.
                    dock.start_stack_search();
                    for text in ["", "2", "no match"] {
                        dock.change_stack(|b| {
                            b.search(text);
                        });
                        let p = dock.stack.as_ref().unwrap();
                        check_places(p, &format!("{case} search {text:?}"));
                        assert!(p.button(Hit::OpenFolder).is_some(), "{case}");
                    }
                }
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// #28: the gloss of the small labels looked like bars across a panel.
    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_panel_has_one_color_from_top_to_bottom() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("one-color");
        for i in 0..60 {
            std::fs::create_dir(root.join(format!("Folder {i:02}"))).unwrap();
        }
        let mut group = Item::group("Group");
        group.children = vec![Item::shortcut("Child", "child.txt")];
        let items = vec![group, Item::stack("Folder", root.to_string_lossy())];
        for view in [StackView::Grid, StackView::List] {
            let mut cfg = Config { items: items.clone(), ..Default::default() };
            for item in &mut cfg.items {
                item.view = view;
            }
            let mut dock = dock(cfg);
            for (dark, owner) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
                let case = format!("{view:?} dark {dark} item {owner}");
                dock.dark = dark;
                dock.open_stack(owner);
                dock.render_stack();
                let (r, s) = (dock.stack.as_ref().unwrap().panel, dock.geom.scale);
                // Between the round corners, left of everything that lies on the panel.
                let x = (r.left + 6.0 * s) as usize;
                let rows = (r.top + 18.0 * s) as usize..(r.bottom - 18.0 * s) as usize;
                assert!(rows.len() > 40, "{case}");
                let surf = &dock.stack_surf;
                let colors: std::collections::BTreeSet<[u8; 4]> = rows
                    .map(|y| {
                        let i = (y * surf.width as usize + x) * 4;
                        surf.pixels()[i..i + 4].try_into().unwrap()
                    })
                    .collect();
                assert_eq!(colors.len(), 1, "{case}: {colors:?}");
                assert!(colors.iter().all(|c| c[3] > 200), "{case}: {colors:?}");
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn subfolders_open_in_place_and_the_registered_folder_stays_the_drop_target() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("navigate");
        let drawings = root.join("26045").join("図面");
        std::fs::create_dir_all(drawings.join("承認済み")).unwrap();
        for i in 0..60 {
            std::fs::create_dir(drawings.join(format!("部品{i:02}"))).unwrap();
        }
        let mut item = Item::stack("案件", root.to_string_lossy());
        item.folder.navigate = true;
        for (edge, scale) in Edge::ALL.into_iter().zip([1.0, 1.25, 1.5, 2.0]) {
            for view in StackView::ALL {
                let case = format!("{edge:?} {view:?} {scale}");
                item.view = view;
                let mut cfg = Config {
                    items: vec![item.clone()],
                    ..Default::default()
                };
                cfg.position.edge = edge;
                let mut dock = dock(cfg);
                dock.geom.scale = scale;
                dock.open_stack(0);
                for name in ["26045", "図面"] {
                    let r = cell(&dock, name);
                    click(&mut dock, r);
                    check_places(dock.stack.as_ref().unwrap(), &case);
                }
                assert_eq!(dock.stack_folder().unwrap(), drawings.to_string_lossy(), "{case}");

                // Scroll to the end, where "承認済み" or the last part is, and go there.
                dock.stack_key(Key::End);
                let p = dock.stack.as_ref().unwrap();
                let (scroll, last) = (p.browse.scroll, p.browse.selected.clone());
                let Some(Id::Name(name)) = last.clone() else { panic!("{case}") };
                let r = cell(&dock, &name);
                click(&mut dock, r);
                // An empty folder still has the way back and its own Explorer button.
                let p = dock.stack.as_ref().unwrap();
                check_places(p, &case);
                assert_eq!(p.browse.path(), ["26045", "図面", name.as_str()], "{case}");
                for hit in [Hit::Back, Hit::OpenFolder, Hit::Crumb(3)] {
                    assert!(p.button(hit).is_some(), "{case} {hit:?}");
                }
                assert_eq!(dock.stack_folder().unwrap(), drawings.join(&name).to_string_lossy());

                // The stack icon still takes files for the registered folder.
                let target = launch::folder_candidate(&dock.cfg.items[0]).unwrap();
                assert_eq!(target, root.to_string_lossy());

                press_button(&mut dock, Hit::Back);
                let b = &dock.stack.as_ref().unwrap().browse;
                assert_eq!((b.scroll, b.selected.clone()), (scroll, last), "{case}");
                press_button(&mut dock, Hit::Crumb(1));
                assert_eq!(dock.stack_folder().unwrap(), root.join("26045").to_string_lossy());
                dock.stack_key(Key::Back);
                assert_eq!(dock.stack_folder().unwrap(), drawings.to_string_lossy());
                // Opened again it starts at the registered folder.
                dock.close_stack();
                dock.open_stack(0);
                assert_eq!(dock.stack_folder().unwrap(), root.to_string_lossy());
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A small or strongly scaled screen: a full row of the grid is wider than it.
    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn popups_stay_inside_a_narrow_screen() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("narrow");
        for i in 0..60 {
            std::fs::create_dir(root.join(format!("Folder {i:02}"))).unwrap();
        }
        for (edge, scale) in Edge::ALL.into_iter().flat_map(|e| [(e, 1.0), (e, 2.0)]) {
            for (view, navigate) in StackView::ALL.into_iter().flat_map(|v| [(v, false), (v, true)]) {
                let case = format!("{edge:?} {view:?} {scale} {navigate}");
                let mut item = Item::stack("Narrow", root.to_string_lossy());
                item.view = view;
                item.folder.navigate = navigate;
                let mut cfg = Config { items: vec![item], ..Default::default() };
                cfg.position.edge = edge;
                let mut dock = dock(cfg);
                dock.geom.scale = scale;
                let mon = dock.monitor.as_mut().unwrap();
                let (left, right) = (mon.bounds.left, mon.bounds.right);
                let width = (500.0 * scale) as i32;
                let left = match edge {
                    Edge::Left => left,
                    Edge::Right => right - width,
                    Edge::Top | Edge::Bottom => (left + right - width) / 2,
                };
                (mon.bounds.left, mon.bounds.right) = (left, left + width);
                (mon.work.left, mon.work.right) = (left, left + width);
                dock.open_stack(0);
                let p = dock.stack.as_ref().unwrap();
                check_places(p, &case);
                assert!(p.panel.left >= 0.0 && p.panel.right <= p.w as f32, "{case}: panel is cut off");
                assert!(!p.cells.is_empty() && p.button(Hit::OpenFolder).is_some(), "{case}");
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_click_never_reaches_an_entry_that_moved_under_the_pointer() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("moving");
        for name in ["b", "c", "d"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let mut item = Item::stack("moving", root.to_string_lossy());
        item.folder.navigate = true;
        item.view = StackView::List;
        let mut dock = dock(Config {
            items: vec![item],
            ..Default::default()
        });
        dock.open_stack(0);
        let (x, y) = center(&cell(&dock, "b"));
        let (x, y) = (x as i32, y as i32);
        dock.stack_press(x, y, false);
        std::fs::create_dir(root.join("a")).unwrap();
        dock.refresh_stack();
        assert_eq!(dock.stack_hit(x, y), Some(Hit::Entry(0)), "another entry is there now");
        assert!(dock.stack_click(x, y).is_none());
        assert_eq!(dock.stack.as_ref().unwrap().browse.depth(), 0);
        // The entry that is there when the button goes down opens.
        dock.stack_press(x, y, false);
        dock.stack_click(x, y);
        assert_eq!(dock.stack.as_ref().unwrap().browse.path(), ["a"]);

        // The second click of a double-click does not go on in the folder that appears.
        std::fs::create_dir_all(root.join("c").join("x")).unwrap();
        dock.open_stack(0);
        let r = cell(&dock, "c");
        click(&mut dock, r);
        let (x, y) = center(&cell(&dock, "x"));
        dock.stack_press(x as i32, y as i32, true);
        dock.stack_click(x as i32, y as i32);
        assert_eq!(dock.stack.as_ref().unwrap().browse.path(), ["c"]);
        dock.stack_press(x as i32, y as i32, false);
        dock.stack_click(x as i32, y as i32);
        assert_eq!(dock.stack.as_ref().unwrap().browse.path(), ["c", "x"]);

        // Deleted while on screen: a message, and still the way back.
        std::fs::remove_dir_all(root.join("c")).unwrap();
        dock.stack_key(Key::Refresh);
        let p = dock.stack.as_ref().unwrap();
        assert!(p.button(Hit::Retry).is_some() && p.button(Hit::Back).is_some());
        press_button(&mut dock, Hit::Crumb(0));
        assert_eq!(dock.stack.as_ref().unwrap().browse.entries.len(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn only_visible_entries_hold_icons_and_long_names_keep_their_end() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = temp("visible");
        let long = "株式会社サンプル御中_見積書📐_とても長いファイル名の例_2026年度_最終版_承認済み_rev12.xlsx";
        std::fs::write(root.join(long), b"").unwrap();
        for i in 0..400 {
            std::fs::write(root.join(format!("{i:03}.txt")), b"").unwrap();
        }
        let mut item = Item::stack("visible", root.to_string_lossy());
        for view in [StackView::Grid, StackView::List] {
            item.view = view;
            let mut dock = dock(Config {
                items: vec![item.clone()],
                ..Default::default()
            });
            dock.open_stack(0);
            let mut seen = std::collections::BTreeSet::new();
            loop {
                let p = dock.stack.as_ref().unwrap();
                let held = p.browse.entries.iter().filter(|e| e.icon.is_some()).count();
                assert_eq!(held, p.cells.len(), "{view:?}");
                assert!(p.cells.len() < 150, "{view:?}");
                seen.extend(p.cells.iter().map(|c| p.browse.entries[c.entry].name.clone()));
                let before = p.browse.scroll;
                dock.stack_wheel(-120);
                let p = dock.stack.as_ref().unwrap();
                if p.browse.scroll > before {
                    continue;
                }
                if p.button(Hit::More).is_none() {
                    break;
                }
                press_button(&mut dock, Hit::More);
            }
            assert_eq!(seen.len(), 401, "{view:?}: every entry can be reached");

            let i = dock.stack.as_ref().unwrap().browse.index_of(&Id::Name(long.into())).unwrap();
            let p = dock.stack.as_ref().unwrap();
            assert!(p.browse.entries[i].label.as_ref().unwrap().cut, "{view:?}");
            let tip = dock.stack_tip(i).expect("the whole name");
            assert!(tip.rect.left >= p.panel.left && tip.rect.right <= p.panel.right, "{view:?}");
            assert!(tip.rect.top >= 0.0 && tip.rect.bottom <= p.h as f32, "{view:?}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use golideck_core::stack::FileRow;

    use super::folder::first_entries;
    use super::*;
    use crate::config::FolderOptions;

    fn row(name: String, folder: bool, attributes: u32) -> FileRow {
        let mut row = FileRow::new(&name, folder);
        row.attributes = attributes;
        row
    }

    #[test]
    fn bounded_folder_selection_preserves_order_and_avoids_placeholder_reads() {
        let rows = (0..5000).rev().map(|i| {
            row(format!("{i:04}.url"), i >= 4998, [0x1000, 0x40000, 0x400000][i % 3])
        });
        let first = first_entries(Path::new(r"C:\x"), rows, &FolderOptions::default(), 9, |_| {
            panic!("must not load a cloud placeholder")
        });
        assert_eq!(first.len(), 9);
        assert_eq!(first[0].item.target, r"C:\x\4998.url");
        assert_eq!(first[1].item.target, r"C:\x\4999.url");
        assert_eq!(first[2].item.target, r"C:\x\0000.url");
        assert_eq!(first[8].item.target, r"C:\x\0006.url");
        assert!(first.iter().all(|entry| entry.picture().target.is_empty()));
    }

    #[test]
    fn only_visible_local_entries_reach_the_file_loader() {
        let rows = (0..200)
            .rev()
            .map(|i| row(format!("{i:04}.lnk"), false, if i == 0 { 0x400000 } else { 0 }));
        let mut calls = 0;
        let first = first_entries(Path::new("C:"), rows, &FolderOptions::default(), 150, |item| {
            calls += 1;
            assert!(item.target.ends_with(&format!("{calls:04}.lnk")));
            Item::shortcut("Local", item.target)
        });
        assert_eq!(first.len(), 150);
        assert_eq!(calls, 149);
        assert!(first[0].picture().target.is_empty());
        assert!(first[149].picture().target.ends_with("0149.lnk"));
    }
}
