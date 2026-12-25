//! Context menu construction and command handling for the dock window.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR};

use super::state::{Action, Dock, MenuReq, SlotRef};
use super::undo::ItemChange;
use super::{key_down, launch, lparam_point, modal, with_dock};
use crate::config::{Edge, FullscreenMode, Item, ItemKind};
use crate::i18n::tr;
use crate::monitors;

const CMD_ITEM_WINDOWS: u32 = 80;
const CMD_ITEM_LAUNCH: u32 = 81;
const CMD_ITEM_MINIMIZE: u32 = 82;
const CMD_ITEM_SETTINGS: u32 = 1;
const CMD_ITEM_DELETE: u32 = 2;
const CMD_ITEM_LOCATE: u32 = 3;
const CMD_ITEM_OPEN_FOLDER: u32 = 4;
const CMD_ITEM_UNDO: u32 = 5;
const CMD_ITEM_REDO: u32 = 6;
const CMD_ADD_KEYS: u32 = 7;
const CMD_ADD_SCROLL_BOUNDARY: u32 = 9;
const CMD_ADD_FILE: u32 = 10;
const CMD_ADD_FOLDER: u32 = 11;
const CMD_ADD_SEPARATOR: u32 = 12;
const CMD_ADD_RECYCLE: u32 = 13;
const CMD_ADD_SETTINGS: u32 = 14;
const CMD_ADD_QUIT: u32 = 15;
const CMD_ADD_STACK: u32 = 16;
const CMD_ADD_GROUP: u32 = 17;
const CMD_ADD_WEB: u32 = 18;
const CMD_ADD_COMMAND: u32 = 19;
const CMD_EDGE_BASE: u32 = 20;
const CMD_MON_BASE: u32 = 30;
/// Monitors offered in the menu. Their ids must stay below CMD_AUTOHIDE.
const MAX_MONITORS: usize = 16;
const CMD_AUTOHIDE: u32 = 60;
const CMD_LOCK: u32 = 61;
const CMD_FULLSCREEN_BASE: u32 = 62;
const CMD_SETTINGS: u32 = 70;
const CMD_QUIT: u32 = 71;

/// Ctrl applies to the right-click, not to the later menu selection.
/// Without Ctrl, require an unlocked dock both before and after TrackPopupMenu.
pub(super) struct MenuEdits {
    locked: bool,
    ctrl: bool,
}

impl MenuEdits {
    pub(super) fn capture(locked: bool) -> Self {
        Self {
            locked,
            ctrl: key_down(VK_CONTROL.0 as i32),
        }
    }

    pub(super) fn allowed(&self, locked_now: bool) -> bool {
        self.ctrl || !(self.locked || locked_now)
    }

    pub(super) fn enabled(&self) -> bool {
        self.allowed(self.locked)
    }

    fn dock_command(&self, cmd: u32, locked_now: bool) -> bool {
        !matches!(cmd, CMD_ITEM_DELETE | CMD_ITEM_UNDO | CMD_ITEM_REDO) || self.allowed(locked_now)
    }
}

impl MenuReq {
    fn accepts(&self, cmd: u32, revision: u64, locked: bool) -> bool {
        self.revision == revision && self.edits.dock_command(cmd, locked)
    }
}

pub(crate) fn show_menu(hwnd: HWND, req: &MenuReq) -> u32 {
    let Some((cfg, can_undo, can_redo)) = with_dock(|d| {
        (
            d.cfg.clone(),
            d.item_history.next(ItemChange::Undo).is_some(),
            d.item_history.next(ItemChange::Redo).is_some(),
        )
    }) else {
        return 0;
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let add = |m: HMENU, id: u32, text: &str, checked: bool, enabled: bool| {
            let mut flags = MF_STRING;
            if checked {
                flags |= MF_CHECKED;
            }
            if !enabled || !req.edits.dock_command(id, cfg.behavior.lock_items) {
                flags |= MF_GRAYED;
            }
            let _ = AppendMenuW(m, flags, id as usize, &HSTRING::from(text));
        };
        let sep = |m: HMENU| {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        };

        if let Some(item) = req.item.and_then(|i| cfg.items.get(i)) {
            let running = with_dock(|d| {
                d.cfg
                    .running
                    .management
                    .then(|| d.running.summary(req.item.unwrap_or(0)).count)
            })
            .flatten()
            .unwrap_or(0);
            if running > 0 {
                add(
                    menu,
                    CMD_ITEM_WINDOWS,
                    tr("Windows", "ウィンドウ"),
                    false,
                    true,
                );
                if super::running::can_launch_item(item) {
                    add(
                        menu,
                        CMD_ITEM_LAUNCH,
                        tr("Open New Window", "新しいウィンドウを開く"),
                        false,
                        true,
                    );
                }
                add(
                    menu,
                    CMD_ITEM_MINIMIZE,
                    tr("Minimize Windows", "ウィンドウを最小化"),
                    false,
                    true,
                );
                sep(menu);
            }
            add(
                menu,
                CMD_ITEM_SETTINGS,
                tr("Icon Settings...", "アイコンの設定..."),
                false,
                true,
            );
            if launch::locatable(item) {
                add(
                    menu,
                    CMD_ITEM_LOCATE,
                    tr("Open File Location", "ファイルの場所を開く"),
                    false,
                    true,
                );
            }
            if item.is_folder_stack() {
                add(
                    menu,
                    CMD_ITEM_OPEN_FOLDER,
                    tr("Open Folder", "フォルダを開く"),
                    false,
                    true,
                );
            }
            add(
                menu,
                CMD_ITEM_DELETE,
                tr("Remove from Dock", "ドックから削除"),
                false,
                true,
            );
            sep(menu);
        }

        if can_undo {
            let label = tr("Undo Dock Item Change", "ドックの登録変更を元に戻す");
            add(menu, CMD_ITEM_UNDO, label, false, true);
        }
        if can_redo {
            let label = tr("Redo Dock Item Change", "ドックの登録変更をやり直す");
            add(menu, CMD_ITEM_REDO, label, false, true);
        }

        if let Ok(sub) = CreatePopupMenu() {
            add(
                sub,
                CMD_ADD_FILE,
                tr("App / File...", "アプリ・ファイル..."),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_FOLDER,
                tr("Folder...", "フォルダ..."),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_WEB,
                tr("Web Page...", "Web ページ..."),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_COMMAND,
                tr("Command...", "コマンド..."),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_KEYS,
                tr("Keyboard Shortcut...", "ショートカットキー..."),
                false,
                true,
            );
            sep(sub);
            add(sub, CMD_ADD_GROUP, tr("Group", "グループ"), false, true);
            add(
                sub,
                CMD_ADD_STACK,
                tr(
                    "Stack (Folder Contents)...",
                    "スタック（フォルダの中身）...",
                ),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_SEPARATOR,
                tr("Separator", "区切り線"),
                false,
                true,
            );
            let boundaries = cfg
                .items
                .iter()
                .filter(|i| i.kind == ItemKind::ScrollBoundary)
                .count();
            add(
                sub,
                CMD_ADD_SCROLL_BOUNDARY,
                tr("Scroll Boundary", "スクロール境界"),
                false,
                boundaries < 2,
            );
            add(
                sub,
                CMD_ADD_RECYCLE,
                tr("Recycle Bin", "ごみ箱"),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_SETTINGS,
                tr("Dock Settings", "ドックの設定"),
                false,
                true,
            );
            add(
                sub,
                CMD_ADD_QUIT,
                tr("Quit GoliDeck", "GoliDeckを終了"),
                false,
                true,
            );
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                sub.0 as usize,
                &HSTRING::from(tr("Add Item", "アイテムを追加")),
            );
        }
        sep(menu);
        if let Ok(sub) = CreatePopupMenu() {
            for (k, e) in Edge::ALL.iter().enumerate() {
                add(
                    sub,
                    CMD_EDGE_BASE + k as u32,
                    e.label(),
                    cfg.position.edge == *e,
                    true,
                );
            }
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                sub.0 as usize,
                &HSTRING::from(tr("Screen Position", "画面の位置")),
            );
        }
        if req.monitors.len() > 1
            && let Ok(sub) = CreatePopupMenu()
        {
            // The monitor it belongs to, also while it is elsewhere because of a fullscreen app.
            let cur = with_dock(|d| d.home_monitor(&req.monitors).map(|m| m.name))
                .flatten()
                .unwrap_or_default();
            for (k, m) in req.monitors.iter().enumerate().take(MAX_MONITORS) {
                add(
                    sub,
                    CMD_MON_BASE + k as u32,
                    &m.describe(k),
                    m.name == cur,
                    true,
                );
            }
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                sub.0 as usize,
                &HSTRING::from(tr("Monitor", "モニター")),
            );
        }
        add(
            menu,
            CMD_AUTOHIDE,
            tr("Auto-Hide", "自動的に隠す"),
            cfg.behavior.auto_hide,
            true,
        );
        add(
            menu,
            CMD_LOCK,
            tr("Lock Items", "アイテムをロック"),
            cfg.behavior.lock_items,
            true,
        );
        if let Ok(sub) = CreatePopupMenu() {
            let cur = cfg.behavior.fullscreen_mode();
            for (k, mode) in FullscreenMode::ALL.iter().enumerate() {
                add(
                    sub,
                    CMD_FULLSCREEN_BASE + k as u32,
                    mode.label(),
                    cur == *mode,
                    *mode != FullscreenMode::Move || cur == *mode || req.monitors.len() > 1,
                );
            }
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                sub.0 as usize,
                &HSTRING::from(tr("When an App Is Fullscreen", "フルスクリーンのとき")),
            );
        }
        sep(menu);
        add(
            menu,
            CMD_SETTINGS,
            tr("Dock Settings...", "ドックの設定..."),
            false,
            true,
        );
        add(
            menu,
            CMD_QUIT,
            tr("Quit GoliDeck", "GoliDeck を終了"),
            false,
            true,
        );

        let _ = SetForegroundWindow(hwnd);
        let cmd = modal(hwnd, || {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                req.x,
                req.y,
                None,
                hwnd,
                None,
            )
        });
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as u32
    }
}

impl Dock {
    pub(crate) fn menu_request(&mut self, lp: LPARAM) -> Option<MenuReq> {
        if self.modal_open || (self.layout.order.is_empty() && !self.cfg.items.is_empty()) {
            return None;
        }
        let (x, y) = lparam_point(lp);
        let (along, _) = self.local_to_axes(x, y);
        self.close_stack();
        let item = self.item_at(along);
        let insert_at = match item {
            Some(i) => i + 1,
            None => self
                .layout
                .order
                .iter()
                .enumerate()
                .filter(|(si, r)| {
                    matches!(r, SlotRef::Item(_)) && self.layout.slot_is_before(*si, along)
                })
                .count()
                .min(self.cfg.items.len()),
        };
        self.modal_open = true;
        Some(MenuReq {
            revision: self.item_revision,
            edits: MenuEdits::capture(self.cfg.behavior.lock_items),
            item,
            insert_at,
            x: x + self.geom.x,
            y: y + self.geom.y,
            monitors: monitors::enumerate(),
        })
    }

    pub(crate) fn menu_command(&mut self, cmd: u32, req: &MenuReq) -> Option<Action> {
        if !req.accepts(cmd, self.item_revision, self.cfg.behavior.lock_items) {
            return None;
        }
        let pos = req.insert_at.min(self.cfg.items.len());
        match cmd {
            0 => None,
            CMD_ITEM_UNDO => {
                self.replay_item_edit(ItemChange::Undo);
                None
            }
            CMD_ITEM_REDO => {
                self.replay_item_edit(ItemChange::Redo);
                None
            }
            CMD_ITEM_WINDOWS => {
                if let Some(i) = req.item {
                    self.open_item_windows(i, false);
                }
                None
            }
            CMD_ITEM_LAUNCH => {
                if let Some(item) = req.item.and_then(|i| self.cfg.items.get(i)).cloned()
                    && super::running::can_launch_item(&item)
                {
                    launch::launch(&item, Vec::new());
                }
                None
            }
            CMD_ITEM_MINIMIZE => {
                if let Some(i) = req.item {
                    for row in self.running.item_windows(i) {
                        let _ = self
                            .running
                            .operate(&row, super::running::Operation::Minimize);
                    }
                }
                None
            }
            CMD_ITEM_SETTINGS => Some(Action::OpenSettings(req.item)),
            CMD_ITEM_DELETE => {
                if let Some(i) = req.item {
                    self.modify_config(|c| {
                        if i < c.items.len() {
                            c.items.remove(i);
                        }
                    });
                }
                None
            }
            CMD_ITEM_LOCATE => {
                if let Some(item) = req.item.and_then(|i| self.cfg.items.get(i)) {
                    launch::reveal_in_explorer(item);
                }
                None
            }
            CMD_ITEM_OPEN_FOLDER => {
                if let Some(item) = req.item.and_then(|i| self.cfg.items.get(i)) {
                    launch::open_path(&crate::util::item_target(item));
                }
                None
            }
            CMD_ADD_FILE => Some(Action::PickFiles(pos)),
            CMD_ADD_FOLDER => Some(Action::PickFolder(pos)),
            CMD_ADD_STACK => Some(Action::PickStackFolder(pos)),
            CMD_ADD_WEB => Some(Action::NewItem(ItemKind::Web, pos)),
            CMD_ADD_COMMAND => Some(Action::NewItem(ItemKind::Command, pos)),
            CMD_ADD_KEYS => Some(Action::NewItem(ItemKind::Keys, pos)),
            CMD_ADD_SCROLL_BOUNDARY => {
                if self
                    .cfg
                    .items
                    .iter()
                    .filter(|i| i.kind == ItemKind::ScrollBoundary)
                    .count()
                    < 2
                {
                    self.modify_config(|c| c.items.insert(pos, Item::scroll_boundary()));
                }
                None
            }
            CMD_ADD_SEPARATOR | CMD_ADD_RECYCLE | CMD_ADD_SETTINGS | CMD_ADD_QUIT
            | CMD_ADD_GROUP => {
                let item = match cmd {
                    CMD_ADD_GROUP => Item::group(tr("New Group", "新しいグループ")),
                    CMD_ADD_SEPARATOR => Item::separator(),
                    CMD_ADD_RECYCLE => Item {
                        kind: ItemKind::RecycleBin,
                        title: tr("Recycle Bin", "ごみ箱").into(),
                        ..Default::default()
                    },
                    CMD_ADD_SETTINGS => Item {
                        kind: ItemKind::Settings,
                        ..Default::default()
                    },
                    _ => Item {
                        kind: ItemKind::Quit,
                        ..Default::default()
                    },
                };
                self.modify_config(|c| c.items.insert(pos, item));
                None
            }
            c if (CMD_EDGE_BASE..CMD_EDGE_BASE + 4).contains(&c) => {
                let e = Edge::ALL[(c - CMD_EDGE_BASE) as usize];
                self.modify_config(|cfg| cfg.position.edge = e);
                None
            }
            c if (CMD_MON_BASE..CMD_MON_BASE + MAX_MONITORS as u32).contains(&c) => {
                let k = (c - CMD_MON_BASE) as usize;
                if let Some(m) = req.monitors.get(k) {
                    let name = m.name.clone();
                    self.modify_config(|cfg| {
                        cfg.position.monitor_name = name;
                        cfg.position.monitor_index = k;
                    });
                }
                None
            }
            CMD_AUTOHIDE => {
                self.modify_config(|c| c.behavior.auto_hide = !c.behavior.auto_hide);
                None
            }
            CMD_LOCK => {
                self.modify_config(|c| c.behavior.lock_items = !c.behavior.lock_items);
                None
            }
            c if (CMD_FULLSCREEN_BASE..CMD_FULLSCREEN_BASE + 3).contains(&c) => {
                let mode = FullscreenMode::ALL[(c - CMD_FULLSCREEN_BASE) as usize];
                self.modify_config(|c| c.behavior.set_fullscreen_mode(mode));
                None
            }
            CMD_SETTINGS => Some(Action::OpenSettings(None)),
            CMD_QUIT => Some(Action::Quit),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_menu_rejects_undo_and_redo_even_with_ctrl() {
        let req = MenuReq {
            revision: 4,
            edits: MenuEdits {
                locked: true,
                ctrl: true,
            },
            item: None,
            insert_at: 0,
            x: 0,
            y: 0,
            monitors: vec![],
        };
        for cmd in [CMD_ITEM_UNDO, CMD_ITEM_REDO] {
            assert!(req.accepts(cmd, 4, true));
            assert!(!req.accepts(cmd, 5, true));
        }
    }

    #[test]
    fn item_lock_covers_removal_and_history_but_not_settings() {
        for cmd in [CMD_ITEM_DELETE, CMD_ITEM_UNDO, CMD_ITEM_REDO] {
            let open = MenuEdits {
                locked: false,
                ctrl: false,
            };
            assert!(open.dock_command(cmd, false));
            assert!(!open.dock_command(cmd, true));
            let locked = MenuEdits {
                locked: true,
                ctrl: false,
            };
            assert!(!locked.dock_command(cmd, true));
            assert!(!locked.dock_command(cmd, false));
            assert!(
                MenuEdits {
                    locked: true,
                    ctrl: true
                }
                .dock_command(cmd, true)
            );
        }
        let locked = MenuEdits {
            locked: true,
            ctrl: false,
        };
        for cmd in [
            CMD_ITEM_SETTINGS,
            CMD_ITEM_LOCATE,
            CMD_ITEM_OPEN_FOLDER,
            CMD_LOCK,
            CMD_ADD_FILE,
        ] {
            assert!(locked.dock_command(cmd, true));
        }
    }
}
