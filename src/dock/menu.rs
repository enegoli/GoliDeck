//! Context menu construction and command handling for the dock window.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR};

use super::state::{Action, Dock, MenuReq, SlotRef, Spot};
use super::undo::ItemChange;
use super::{key_down, launch, lparam_point, modal, with_dock};
use crate::config::{Edge, FullscreenMode, Item, ItemKind, SharedPlace};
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
const CMD_ADD_WIDGET: u32 = 8;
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
/// In the order of `SharedPlace::ALL`.
const CMD_PLACE_BASE: u32 = 50;
/// Monitors offered in the menu. Their ids must stay below CMD_AUTOHIDE.
const MAX_MONITORS: usize = 16;
const CMD_AUTOHIDE: u32 = 60;
const CMD_LOCK: u32 = 61;
const CMD_FULLSCREEN_BASE: u32 = 62;
const CMD_SETTINGS: u32 = 70;
const CMD_QUIT: u32 = 71;
const CMD_MANAGE_DECKS: u32 = 90;
const CMD_MANAGE_WIDGETS: u32 = 91;
/// Each followed by room for the decks.
const CMD_DECK_BASE: u32 = 100;
const CMD_MOVE_BASE: u32 = 200;
const CMD_COPY_BASE: u32 = 300;
const DECK_COMMANDS: u32 = 100;

/// The deck of a command, if it is one of those that start at `base`.
fn deck_command(cmd: u32, base: u32) -> Option<usize> {
    (base..base + DECK_COMMANDS).contains(&cmd).then(|| (cmd - base) as usize)
}

/// What a menu shows for a text: `&` would underline the next character.
fn menu_text(text: &str) -> String {
    let short: String = text.chars().take(60).collect();
    short.replace('&', "&&")
}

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
        let places = CMD_PLACE_BASE..CMD_PLACE_BASE + SharedPlace::ALL.len() as u32;
        let edits = matches!(cmd, CMD_ITEM_DELETE | CMD_ITEM_UNDO | CMD_ITEM_REDO)
            || places.contains(&cmd)
            || deck_command(cmd, CMD_MOVE_BASE).is_some()
            || deck_command(cmd, CMD_COPY_BASE).is_some();
        !edits || self.allowed(locked_now)
    }
}

impl MenuReq {
    fn accepts(&self, cmd: u32, revision: u64, locked: bool) -> bool {
        self.revision == revision && self.edits.dock_command(cmd, locked)
    }
}

pub(crate) fn show_menu(hwnd: HWND, req: &MenuReq) -> u32 {
    let Some((cfg, deck, can_undo, can_redo, boundaries)) = with_dock(|d| {
        (
            d.cfg.clone(),
            d.deck.clone(),
            d.item_history.next(ItemChange::Undo).is_some(),
            d.item_history.next(ItemChange::Redo).is_some(),
            d.shown_boundaries(),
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
        let popup = |m: HMENU, sub: HMENU, text: &str| {
            let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, &HSTRING::from(text));
        };
        let titles: Vec<String> =
            (0..cfg.deck_count()).map(|i| menu_text(&cfg.deck_title(i))).collect();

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
            // With a single deck there is nothing to choose.
            if (titles.len() > 1 || item.shared != SharedPlace::No)
                && let Ok(sub) = CreatePopupMenu()
            {
                for (k, place) in SharedPlace::ALL.into_iter().enumerate() {
                    let text = match place {
                        // Coming back from the shared items, this is where it goes.
                        SharedPlace::No if item.shared != SharedPlace::No => {
                            let to = cfg.deck_index(&deck).and_then(|i| titles.get(i));
                            format!("{} → {}", place.label(), to.map_or("", String::as_str))
                        }
                        _ => place.label().to_string(),
                    };
                    let possible =
                        place == SharedPlace::No || item.kind != ItemKind::ScrollBoundary;
                    add(sub, CMD_PLACE_BASE + k as u32, &text, item.shared == place, possible);
                }
                if titles.len() > 1 {
                    sep(sub);
                    let own = |id: &str| item.shared == SharedPlace::No && item.deck_id() == id;
                    for (base, text) in [
                        (CMD_MOVE_BASE, tr("Move to Deck", "別のデッキへ移動")),
                        (CMD_COPY_BASE, tr("Copy to Deck", "デッキへコピー")),
                    ] {
                        let Ok(list) = CreatePopupMenu() else { continue };
                        for (k, title) in titles.iter().enumerate() {
                            let here = base == CMD_MOVE_BASE && own(cfg.deck_id(k));
                            add(list, base + k as u32, title, here, !here);
                        }
                        popup(sub, list, text);
                    }
                }
                popup(menu, sub, tr("Shown On", "表示するデッキ"));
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
            add(sub, CMD_ADD_WIDGET, tr("Widget...", "ウィジェット..."), false, true);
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
        if let Ok(sub) = CreatePopupMenu() {
            for (k, title) in titles.iter().enumerate() {
                add(sub, CMD_DECK_BASE + k as u32, title, cfg.deck_id(k) == deck, true);
            }
            sep(sub);
            add(sub, CMD_MANAGE_DECKS, tr("Manage Decks...", "デッキの管理..."), false, true);
            popup(menu, sub, tr("Decks", "デッキ"));
        }
        add(menu, CMD_MANAGE_WIDGETS, tr("Widgets...", "ウィジェット..."), false, true);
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

/// Lists the decks at a point of the screen. Returns the id of the chosen one.
pub(crate) fn show_deck_menu(hwnd: HWND, x: i32, y: i32) -> Option<String> {
    let (cfg, deck) = with_dock(|d| (!d.modal_open).then(|| (d.cfg.clone(), d.deck.clone())))??;
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for i in 0..cfg.deck_count() {
            let checked = if cfg.deck_id(i) == deck { MF_CHECKED } else { MF_STRING };
            let text = HSTRING::from(menu_text(&cfg.deck_title(i)));
            let _ = AppendMenuW(menu, MF_STRING | checked, i + 1, &text);
        }
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let cmd = modal(hwnd, || TrackPopupMenu(menu, flags, x, y, None, hwnd, None));
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let i = usize::try_from(cmd.0).ok()?.checked_sub(1)?;
        Some(cfg.deck_id(i).to_string())
    }
}

impl Dock {
    pub(super) fn shown_boundaries(&self) -> usize {
        let shown = self.view.items.iter().map(|&i| &self.cfg.items[i]);
        shown.filter(|it| it.kind == ItemKind::ScrollBoundary).count()
    }

    /// Where a menu that belongs to an item opens (screen coordinates).
    pub(super) fn menu_anchor(&self, idx: usize) -> (i32, i32) {
        let l = &self.layout;
        let slot = l.order.iter().position(|r| *r == SlotRef::Item(idx));
        let along = slot.and_then(|i| l.slots.get(i)).map_or((l.bg_a0 + l.bg_a1) * 0.5, |s| s.start);
        let far = l.c0 + self.geom.bg_thick;
        let (x0, y0, x1, y1) = self.canon_rect(along, along, far, far);
        let (x, y) = match self.geom.edge {
            Edge::Bottom | Edge::Right => (x0, y0),
            Edge::Top | Edge::Left => (x1, y1),
        };
        (x as i32 + self.geom.x, y as i32 + self.geom.y)
    }

    pub(crate) fn menu_request(&mut self, lp: LPARAM) -> Option<MenuReq> {
        self.finish_transition();
        if self.modal_open || (self.layout.order.is_empty() && !self.view.items.is_empty()) {
            return None;
        }
        let (x, y) = lparam_point(lp);
        let (along, _) = self.local_to_axes(x, y);
        self.close_stack();
        let item = self.item_at(along);
        let insert_at = match item.and_then(|i| self.view.place_of(i)) {
            Some(place) => place + 1,
            None => self
                .layout
                .order
                .iter()
                .enumerate()
                .filter(|(si, r)| {
                    matches!(r, SlotRef::Item(_)) && self.layout.slot_is_before(*si, along)
                })
                .count(),
        };
        let places = self.new_places();
        let insert_at = insert_at.clamp(places.start, places.end);
        self.modal_open = true;
        Some(MenuReq {
            revision: self.item_revision,
            edits: MenuEdits::capture(self.cfg.behavior.lock_items),
            item,
            spot: self.spot(insert_at),
            decks: (0..self.cfg.deck_count()).map(|i| self.cfg.deck_id(i).to_string()).collect(),
            x: x + self.geom.x,
            y: y + self.geom.y,
            monitors: monitors::enumerate(),
        })
    }

    fn insert_at(&mut self, spot: &Spot, item: Item) {
        self.modify_config(|c| {
            c.insert_into_deck(&spot.deck, spot.at, vec![item]);
        });
    }

    pub(crate) fn menu_command(&mut self, cmd: u32, req: &MenuReq) -> Option<Action> {
        if !req.accepts(cmd, self.item_revision, self.cfg.behavior.lock_items) {
            return None;
        }
        let spot = || req.spot.clone();
        let deck = |base: u32| deck_command(cmd, base).and_then(|k| req.decks.get(k));
        if let Some(id) = deck(CMD_DECK_BASE) {
            self.go_to_deck(id);
            return None;
        }
        if let Some(i) = req.item.filter(|&i| i < self.cfg.items.len()) {
            if let Some(id) = deck(CMD_MOVE_BASE) {
                self.modify_config(|c| {
                    c.place_item(i, SharedPlace::No, id);
                });
                return None;
            }
            if let Some(id) = deck(CMD_COPY_BASE) {
                self.modify_config(|c| {
                    c.copy_item(i, id);
                });
                return None;
            }
            let place = cmd.checked_sub(CMD_PLACE_BASE).and_then(|k| SharedPlace::ALL.get(k as usize));
            if let Some(&place) = place {
                let deck = self.deck.clone();
                self.modify_config(|c| {
                    c.place_item(i, place, &deck);
                });
                return None;
            }
        }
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
            CMD_MANAGE_DECKS => Some(Action::OpenPage("decks")),
            CMD_MANAGE_WIDGETS => Some(Action::OpenPage("widgets")),
            CMD_ADD_FILE => Some(Action::PickFiles(spot())),
            CMD_ADD_FOLDER => Some(Action::PickFolder(spot())),
            CMD_ADD_STACK => Some(Action::PickStackFolder(spot())),
            CMD_ADD_WEB => Some(Action::NewItem(ItemKind::Web, spot())),
            CMD_ADD_COMMAND => Some(Action::NewItem(ItemKind::Command, spot())),
            CMD_ADD_KEYS => Some(Action::NewItem(ItemKind::Keys, spot())),
            CMD_ADD_WIDGET => Some(Action::NewItem(ItemKind::Widget, spot())),
            CMD_ADD_SCROLL_BOUNDARY => {
                if self.shown_boundaries() < 2 {
                    self.insert_at(&req.spot, Item::scroll_boundary());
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
                self.insert_at(&req.spot, item);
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
    use crate::config::MAX_DECKS;

    #[test]
    fn stale_menu_rejects_undo_and_redo_even_with_ctrl() {
        let req = MenuReq {
            revision: 4,
            edits: MenuEdits {
                locked: true,
                ctrl: true,
            },
            item: None,
            spot: Spot { deck: String::new(), at: 0 },
            decks: vec![],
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
        for cmd in [
            CMD_ITEM_DELETE,
            CMD_ITEM_UNDO,
            CMD_ITEM_REDO,
            CMD_PLACE_BASE,
            CMD_PLACE_BASE + 2,
            CMD_MOVE_BASE,
            CMD_COPY_BASE + MAX_DECKS as u32 - 1,
        ] {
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
            CMD_DECK_BASE,
            CMD_DECK_BASE + 1,
            CMD_MANAGE_DECKS,
        ] {
            assert!(locked.dock_command(cmd, true));
        }
    }

    #[test]
    fn deck_commands_do_not_overlap_others() {
        assert!(MAX_DECKS as u32 <= DECK_COMMANDS);
        let bases = [CMD_DECK_BASE, CMD_MOVE_BASE, CMD_COPY_BASE];
        for cmd in 0..CMD_DECK_BASE {
            assert!(bases.iter().all(|&b| deck_command(cmd, b).is_none()), "{cmd}");
        }
        for (i, base) in bases.into_iter().enumerate() {
            for k in [0, DECK_COMMANDS - 1] {
                let hits: Vec<_> = bases.iter().map(|&b| deck_command(base + k, b)).collect();
                assert_eq!(hits.iter().flatten().count(), 1);
                assert_eq!(hits[i], Some(k as usize));
            }
        }
        assert_eq!(menu_text("R&D"), "R&&D");
    }
}
