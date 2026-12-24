//! Stack popup: a second layered window that shows the contents of a stack item
//! next to the dock, either as a "fan" (a column of icons with labels, like
//! RocketDock's Stacks Docklet) or as a grid panel.
//!
//! The popup behaves like a standard Windows flyout: it takes focus while open and
//! closes on `Esc`, when focus moves to another window (`WM_ACTIVATE` / `WA_INACTIVE`),
//! when an item is launched, or when the stack icon is clicked again. No global
//! keyboard or mouse hooks are installed.

mod layout;
mod render;

use std::borrow::Cow;
use std::collections::BinaryHeap;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::Bmp;
use super::gfx::{Mask, RectF};
use super::menu::MenuEdits;
use super::{
    Action, DOCK_HWND, Dock, MAX_FOLDER_WATCHES, launch, lparam_point, run_action, with_dock,
};
use crate::config::{Item, ItemKind, StackEffect};
use crate::watch::DirWatch;

pub(crate) const STACK_CLASS: PCWSTR = w!("GoliDeck.Stack");
pub(crate) const WM_APP_STACK_CLOSE: u32 = WM_APP + 3;

const MAX_FOLDER_ENTRIES: usize = 150;
/// "Auto" uses the fan up to this many items.
pub(super) const AUTO_FAN_MAX: usize = 10;

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub(crate) struct Entry {
    pub item: Item,
    placeholder: bool,
    /// Index in the stack's `children` (None for the contents of a folder).
    pub child: Option<usize>,
    pub(super) icon: Option<Bmp>,
    pub(super) label: Option<(Rc<Mask>, f32, f32)>,
}

impl Entry {
    fn new(item: Item, child: Option<usize>, placeholder: bool) -> Self {
        Self {
            item,
            child,
            placeholder,
            icon: None,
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum View {
    Fan,
    Grid,
}

/// Placement of one entry, in window-local coordinates (final position).
#[derive(Clone, Copy, Debug)]
pub(super) struct Cell {
    pub(super) icon: RectF,
    /// Fan: the label pill. Grid: the cell (hover highlight).
    pub(super) pill: RectF,
    /// Top-left of the label text.
    pub(super) text: (f32, f32),
    pub(super) hit: RectF,
}

/// Part of the popup under the mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hit {
    Entry(usize),
    OpenFolder,
}

/// "Open Folder" button of a folder stack, in window-local coordinates.
pub(super) struct FolderButton {
    pub(super) rect: RectF,
    pub(super) glyph: Option<Bmp>,
    pub(super) glyph_rect: RectF,
    pub(super) label: Rc<Mask>,
    pub(super) text: (f32, f32),
}

pub(crate) struct Popup {
    pub owner: usize,
    pub view: View,
    pub entries: Vec<Entry>,
    pub(super) cells: Vec<Cell>,
    pub(super) pos: POINT,
    pub(super) w: i32,
    pub(super) h: i32,
    /// Center of the stack icon in the dock (local coordinates).
    pub(super) origin: (f32, f32),
    /// Unit vector pointing away from the dock.
    pub(super) dir: (f32, f32),
    pub(super) icon_px: f32,
    pub(super) panel: RectF,
    pub(super) title: Option<(Rc<Mask>, f32, f32)>,
    pub(super) title_pos: (f32, f32),
    /// Shown instead of entries when the stack is empty.
    pub(super) message: Option<(Rc<Mask>, f32, f32)>,
    pub(super) message_pill: RectF,
    pub(super) folder_button: Option<FolderButton>,
    pub hover: Option<Hit>,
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
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: STACK_CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        CreateWindowExW(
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
        )
    }
}

fn dock_hwnd() -> HWND {
    HWND(DOCK_HWND.load(Ordering::SeqCst) as *mut _)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if (wp.0 as u16) == VK_ESCAPE.0 && !MENU_OPEN.load(Ordering::SeqCst) {
                unsafe {
                    let _ =
                        PostMessageW(Some(dock_hwnd()), WM_APP_STACK_CLOSE, WPARAM(0), LPARAM(0));
                }
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            let state = (wp.0 & 0xFFFF) as u32;
            let other = lp.0;
            if state == WA_INACTIVE
                && !MENU_OPEN.load(Ordering::SeqCst)
                && other != DOCK_HWND.load(Ordering::SeqCst)
            {
                unsafe {
                    let _ =
                        PostMessageW(Some(dock_hwnd()), WM_APP_STACK_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_point(lp);
            with_dock(|d| d.stack_mouse_move(x, y));
            return LRESULT(0);
        }
        WM_MOUSELEAVE_MSG => {
            with_dock(|d| d.stack_mouse_leave());
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_point(lp);
            let action = with_dock(|d| d.stack_click(x, y)).flatten();
            run_action(dock_hwnd(), action);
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
                    d.stack_menu_command(cmd, &req)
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
        if launch::locatable(&req.item) {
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

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct FolderEntry {
    file: bool,
    key: String,
    order: usize,
    path: PathBuf,
    attributes: u32,
}

impl FolderEntry {
    fn into_entry(self, load_local: impl FnOnce(&str) -> Item) -> Entry {
        // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS. In particular don't
        // parse .url contents or ask Shell to resolve a cloud-only .lnk.
        let placeholder = self.attributes & (0x1000 | 0x40000 | 0x400000) != 0;
        let path = self.path.to_string_lossy();
        let item = if placeholder {
            let name = if self.file {
                self.path.file_stem()
            } else {
                self.path.file_name()
            };
            Item::shortcut(name.unwrap_or_default().to_string_lossy(), path)
        } else {
            load_local(&path)
        };
        Entry::new(item, None, placeholder)
    }
}

/// Keep the same stable, folder-first order without sorting or retaining
/// thousands of paths that cannot be displayed.
fn first_entries(
    entries: impl Iterator<Item = FolderEntry>,
    limit: usize,
    mut load_local: impl FnMut(&str) -> Item,
) -> Vec<Entry> {
    let mut first = BinaryHeap::new();
    for entry in entries {
        if first.len() < limit {
            first.push(entry);
        } else if let Some(mut last) = first.peek_mut()
            && entry < *last
        {
            *last = entry;
        }
    }
    first
        .into_sorted_vec()
        .into_iter()
        .map(|e| e.into_entry(&mut load_local))
        .collect()
}

/// Items shown by a stack, or a message when there is nothing to show.
pub(crate) fn contents(stack: &Item, limit: usize) -> (Vec<Entry>, Option<String>) {
    if !stack.is_folder_stack() {
        let items: Vec<_> = stack
            .children
            .iter()
            .take(limit)
            .cloned()
            .enumerate()
            .map(|(i, it)| Entry::new(it, Some(i), false))
            .collect();
        let msg = if items.is_empty() {
            Some(
                crate::i18n::tr(
                    "Empty group (drop items here to add)",
                    "空のグループです（アイテムをドロップすると追加できます）",
                )
                .to_string(),
            )
        } else {
            None
        };
        return (items, msg);
    }
    let dir = crate::util::expand_env(stack.target.trim());
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return (
            Vec::new(),
            Some(crate::i18n::tr("Folder unavailable", "フォルダにアクセスできません").into()),
        );
    };
    let entries = rd.flatten().enumerate().filter_map(|(order, e)| {
        let meta = e.metadata().ok()?;
        // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
        if meta.file_attributes() & 0x6 != 0 {
            return None;
        }
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.eq_ignore_ascii_case("desktop.ini") {
            return None;
        }
        Some(FolderEntry {
            file: !meta.is_dir(),
            key: name.to_lowercase(),
            order,
            path: e.path(),
            attributes: meta.file_attributes(),
        })
    });
    let items = first_entries(entries, limit.min(MAX_FOLDER_ENTRIES), |path| {
        crate::shortcuts::stack_entry(super::item_from_path(path))
    });
    let msg = if items.is_empty() {
        Some(crate::i18n::tr("Folder is empty", "フォルダは空です").to_string())
    } else {
        None
    };
    (items, msg)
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
            if !self.offscreen
                && let Some(item) = self.cfg.items.get(idx).filter(|i| i.is_folder_stack())
            {
                let path = PathBuf::from(crate::util::expand_env(item.target.trim()));
                DirWatch::ensure_folder(&mut self.watches, path, MAX_FOLDER_WATCHES);
            }
            self.open_stack(idx);
        }
    }

    /// Closes the popup, playing its closing animation if it has one.
    pub(crate) fn close_stack(&mut self) {
        let Some(mut p) = self.stack.take() else {
            return;
        };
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

    fn stack_hit(&self, x: i32, y: i32) -> Option<Hit> {
        let p = self.stack.as_ref()?;
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if p.folder_button
            .as_ref()
            .is_some_and(|b| contains(&b.rect, fx, fy))
        {
            return Some(Hit::OpenFolder);
        }
        let i = p.cells.iter().position(|c| contains(&c.hit, fx, fy))?;
        Some(Hit::Entry(i))
    }

    /// Folder shown by the stack item `owner` (None for a group).
    fn stack_folder(&self, owner: usize) -> Option<String> {
        let stack = self.cfg.items.get(owner)?;
        stack
            .is_folder_stack()
            .then(|| crate::util::expand_env(stack.target.trim()))
    }

    pub(crate) fn stack_mouse_move(&mut self, x: i32, y: i32) {
        let hit = self.stack_hit(x, y);
        let hwnd = self.stack_hwnd;
        let Some(p) = &mut self.stack else { return };
        if p.hover != hit {
            p.hover = hit;
            p.needs_redraw = true;
        }
        if !p.tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                if TrackMouseEvent(&mut tme).is_ok() {
                    p.tracking = true;
                }
            }
        }
    }

    pub(crate) fn stack_mouse_leave(&mut self) {
        if let Some(p) = &mut self.stack {
            p.tracking = false;
            if p.hover.take().is_some() {
                p.needs_redraw = true;
            }
        }
    }

    pub(crate) fn stack_click(&mut self, x: i32, y: i32) -> Option<Action> {
        let i = match self.stack_hit(x, y)? {
            Hit::Entry(i) => i,
            Hit::OpenFolder => {
                let folder = self.stack_folder(self.stack_owner()?);
                self.close_stack();
                launch::open_path(&folder?);
                return None;
            }
        };
        let (item, owner, child) = {
            let p = self.stack.as_ref()?;
            let e = p.entries.get(i)?;
            (e.item.clone(), p.owner, e.child)
        };
        self.close_stack();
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
        let e = p.entries.get(i)?;
        let req = MenuReq {
            revision: self.item_revision,
            edits: MenuEdits::capture(self.cfg.behavior.lock_items),
            owner: p.owner,
            child: e.child,
            item: e.item.clone(),
            folder: self.stack_folder(p.owner),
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
                        let it = c.items[owner].children.remove(k);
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
    use std::path::Path;

    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{Config, Edge, StackView, tests::file_at};
    use crate::util::ComGuard;

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn folder_button_is_reachable_in_every_view_and_on_every_edge() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let root = std::env::temp_dir().join(format!("golideck-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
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
                for item in &mut cfg.items {
                    item.view = view;
                }
                let mut dock = Dock::new(HWND::default(), cfg, file_at(Path::new("")), true).unwrap();
                dock.open_stack(0);
                assert!(dock.stack.as_ref().unwrap().folder_button.is_none());
                assert_eq!(dock.stack_folder(0), None);
                for owner in 1..dock.cfg.items.len() {
                    let case = format!("{edge:?} {view:?} item {owner}");
                    dock.open_stack(owner);
                    let p = dock.stack.as_ref().unwrap();
                    let r = p.folder_button.as_ref().expect(&case).rect;
                    assert!(
                        r.left >= 0.0 && r.top >= 0.0 && r.right <= p.w as f32 && r.bottom <= p.h as f32,
                        "{case}: outside the window"
                    );
                    let apart = |o: &RectF| {
                        o.right <= r.left || o.left >= r.right || o.bottom <= r.top || o.top >= r.bottom
                    };
                    assert!(p.cells.iter().all(|c| apart(&c.hit)), "{case}: covers an entry");
                    assert!(p.message.is_none() || apart(&p.message_pill), "{case}: covers the text");
                    let (x, y) = center(&r);
                    assert_eq!(dock.stack_hit(x as i32, y as i32), Some(Hit::OpenFolder), "{case}");
                    assert!(dock.stack_menu_request(x as i32, y as i32).is_none());
                    assert!(!dock.modal_open);
                    let folder = dock.stack_folder(owner).unwrap();
                    assert_eq!(Path::new(&folder).parent(), Some(root.as_path()));
                }
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_folder_selection_preserves_order_and_avoids_placeholder_reads() {
        let entries = (0..5000).rev().map(|i| FolderEntry {
            file: i < 4998,
            key: format!("{i:04}"),
            order: i,
            path: PathBuf::from(format!("{i:04}.url")),
            attributes: [0x1000, 0x40000, 0x400000][i % 3],
        });
        let first = first_entries(entries, 9, |_| panic!("must not load a cloud placeholder"));
        assert_eq!(first.len(), 9);
        assert_eq!(first[0].item.target, "4998.url");
        assert_eq!(first[1].item.target, "4999.url");
        assert_eq!(first[2].item.target, "0000.url");
        assert_eq!(first[8].item.target, "0006.url");
        assert!(first.iter().all(|entry| entry.picture().target.is_empty()));
    }

    #[test]
    fn only_visible_local_entries_reach_the_file_loader() {
        let entries = (0..200).rev().map(|i| FolderEntry {
            file: true,
            key: format!("{i:04}"),
            order: i,
            path: PathBuf::from(format!("{i:04}.lnk")),
            attributes: if i == 0 { 0x400000 } else { 0 },
        });
        let mut calls = 0;
        let first = first_entries(entries, MAX_FOLDER_ENTRIES, |path| {
            calls += 1;
            assert_eq!(path, format!("{calls:04}.lnk"));
            Item::shortcut("Local", path)
        });
        assert_eq!(first.len(), 150);
        assert_eq!(calls, 149);
        assert!(first[0].picture().target.is_empty());
        assert_eq!(first[149].picture().target, "0149.lnk");
    }
}
