//! Mouse interaction, internal reordering drag, OLE external drag & drop, and item creation.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::LPARAM;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_CONTROL, VK_ESCAPE,
};

use super::frame_layout::ScrollHold;
use super::state::{Action, Dock, Drag, DropAt, ExtDrag, Ghost, Press, SlotRef, Spot};
use super::{dragdrop, key_down, launch, lparam_point};
use crate::config::{ClickEffect, Item, ItemKind, ShortcutMode, WindowClick};
use crate::i18n::tr;

pub(super) struct PendingRegistration {
    result: Receiver<Result<Vec<Item>, String>>,
    revision: u64,
    mode: ShortcutMode,
    locked: bool,
    to: Target,
}

/// Where dropped or picked files are registered.
#[derive(Clone)]
enum Target {
    /// The group with this index.
    Group(usize),
    Spot(Spot),
}

fn registration_items(data: &[dragdrop::Dropped], mode: ShortcutMode) -> Result<Vec<Item>, String> {
    data.iter()
        .map(|drop| crate::shortcuts::register(item_from_dropped(drop), mode))
        .collect()
}

impl ExtDrag {
    // Only ordinary shortcuts need classification. Results expire with this drag.
    fn probe_folder(&mut self, path: String) -> Option<bool> {
        let result = self.folder_probes.entry(path).or_insert_with_key(|path| {
            let result = Arc::new(OnceLock::new());
            let worker = Arc::clone(&result);
            let path = path.clone();
            let spawned = std::thread::Builder::new().spawn(move || {
                let _ = worker.set(Path::new(&path).is_dir());
            });
            if spawned.is_err() {
                let _ = result.set(false);
            }
            result
        });
        result.get().copied()
    }
}

/// None means a folder probe is pending: don't accidentally insert the files
/// as new dock items while the pointer is over the destination.
fn accepts_drop(
    item: &Item,
    all_files: bool,
    all_files_or_urls: bool,
    probe: impl FnOnce(String) -> Option<bool>,
) -> Option<bool> {
    if item.kind == ItemKind::Group || (all_files_or_urls && launch::accepts_files(item)) {
        return Some(true);
    }
    if !all_files {
        return Some(false);
    }
    if item.kind == ItemKind::RecycleBin {
        return Some(true);
    }
    let Some(folder) = launch::folder_candidate(item) else {
        return Some(false);
    };
    if item.is_folder_stack() {
        return Some(true);
    }
    probe(folder)
}

impl Dock {
    /// Hit indices and off-dock deletion decisions belong to the old geometry.
    pub(super) fn cancel_layout_input(&mut self) {
        if self.ext_drag.take().is_some() {
            self.needs_redraw = true;
        }
        self.cancel_item_drag();
    }

    pub(crate) fn cancel_item_drag(&mut self) {
        if self.drag.is_none() && self.press.is_none() && self.scroll_hold.is_none() {
            return;
        }
        self.drag = None;
        self.press = None;
        self.scroll_hold = None;
        self.needs_redraw = true;
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }

    pub(crate) fn check_drag_escape(&mut self) {
        // WS_EX_NOACTIVATE: there may be no WM_KEYDOWN for this window.
        if self.drag.is_some() && unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0 {
            self.cancel_item_drag();
        }
    }

    fn can_edit(&self) -> bool {
        !self.cfg.behavior.lock_items || key_down(VK_CONTROL.0 as i32)
    }

    pub(crate) fn on_mouse_move(&mut self, x: i32, y: i32) {
        let (along, cross) = self.local_to_axes(x, y);
        if self.hovering || self.hover_contains(along, cross) {
            (self.mouse_along, self.mouse_cross) = (along, cross);
            self.needs_redraw = true;
        }
        if let Some(p) = &self.press
            && self.drag.is_none()
            && ((x - p.x).abs() > 6 || (y - p.y).abs() > 6)
            && self.can_edit()
            && let Some(place) = self.view.place_of(p.item)
        {
            let item = p.item;
            self.finish_transition();
            self.close_stack();
            self.close_panel();
            self.drag = Some(Drag {
                item,
                insert: place,
                off: false,
                onto: None,
            });
        }
        if self.drag.is_some() {
            self.update_drag(along, cross);
        }
    }

    fn update_drag(&mut self, along: f32, cross: f32) {
        let g = self.geom;
        let off_limit = g.edge_offset.max(0.0) + g.bg_thick + g.size * 0.75;
        let (a0, a1) = (self.layout.bg_a0 - g.size, self.layout.bg_a1 + g.size);
        let off = cross > off_limit.max(self.layout.hover_top + 8.0) || along < a0 || along > a1;
        // Over the middle of a stack: put the item into it instead of reordering.
        let dragged_kind = self
            .drag
            .as_ref()
            .and_then(|d| self.cfg.items.get(d.item))
            .map(|i| i.kind);
        let mut onto = None;
        if !off
            && dragged_kind
                .map(|k| ItemKind::IN_GROUP.contains(&k))
                .unwrap_or(false)
            && let Some(si) = self.layout.hit(along)
            && let SlotRef::Item(j) = self.layout.order[si]
        {
            let target = &self.cfg.items[j];
            let slot = self.layout.slots[si];
            let t = (along - slot.start) / slot.len.max(1.0);
            if target.kind == ItemKind::Group && (0.2..=0.8).contains(&t) {
                onto = Some(j);
            }
        }
        // Insertion index among the other items, with hysteresis given by the gap position.
        let mut insert = 0;
        for (si, r) in self.layout.order.iter().enumerate() {
            if let SlotRef::Item(_) = r
                && self.layout.slot_is_before(si, along)
            {
                insert += 1;
            }
        }
        let places = self.drag.as_ref().map_or(0..0, |d| self.drag_places(d.item));
        let insert = insert.clamp(places.start, places.end);
        if let Some(d) = &mut self.drag {
            d.off = off;
            d.onto = onto;
            if onto.is_none() {
                // While over a stack the gap stays where it was, so the layout does not jump.
                d.insert = insert;
            }
        }
        self.needs_redraw = true;
    }

    pub(crate) fn on_lbutton_down(&mut self, x: i32, y: i32) {
        let (along, cross) = self.local_to_axes(x, y);
        if let Some(dir) = self.layout.hit_scroll_btn(along) {
            self.close_stack();
            if self.layout.can_scroll(dir) {
                self.scroll_by((self.geom.size + self.geom.spacing) * dir.sign());
                let now = Instant::now();
                self.scroll_hold = Some(ScrollHold {
                    dir,
                    started: now,
                    last_step: now,
                });
                unsafe { SetCapture(self.hwnd) };
                self.needs_redraw = true;
            }
            return;
        }
        let hit = self.item_at(along);
        if self.stack.is_some() && hit != self.stack_owner() {
            self.close_stack();
        }
        if let Some(list) = &self.window_list {
            // A click on the item that the list was opened for only closes the list.
            let only_close = !list.hover && hit.is_some() && hit == self.running.shown;
            self.close_window_list();
            if only_close {
                return;
            }
        }
        if self.minimized_slot_at(along) {
            self.open_minimized_windows(false);
            return;
        }
        if self.panel.is_some() && hit != self.panel_owner() {
            self.close_panel();
        }
        if let Some(item) = hit {
            let spot = self.tile_spot(along, cross).filter(|(i, _)| *i == item).map(|(_, spot)| spot);
            self.press = Some(Press { item, x, y, spot });
            self.note_window(item);
            unsafe { SetCapture(self.hwnd) };
        }
    }

    fn minimized_slot_at(&self, along: f32) -> bool {
        self.layout
            .hit(along)
            .is_some_and(|i| self.layout.order.get(i) == Some(&SlotRef::Minimized))
    }

    pub(crate) fn on_lbutton_up(&mut self, lp: LPARAM) -> Option<Action> {
        self.check_drag_escape();
        let (x, y) = lparam_point(lp);
        let press = self.press.take();
        let drag = self.drag.take();
        let was_scroll_hold = self.scroll_hold.take().is_some();
        unsafe {
            let _ = ReleaseCapture();
        }
        self.needs_redraw = true;
        if was_scroll_hold {
            return None;
        }
        if let Some(d) = drag {
            if d.item < self.cfg.items.len() {
                if let Some(j) = d.onto.filter(|&j| j != d.item && j < self.cfg.items.len()) {
                    // The dragged item leaves no ghost; the gap it had closes smoothly.
                    let group = if d.item < j { j - 1 } else { j };
                    self.instant_change = true;
                    let aspect = self.item_aspect(d.item);
                    let wrote_items = self.modify_config(|c| {
                        let it = c.items.remove(d.item);
                        c.items[group].children.push(it);
                    });
                    self.instant_change = false;
                    if wrote_items {
                        self.close_gap(d.insert, aspect);
                        self.start_effect(group);
                    }
                } else if d.off {
                    self.instant_change = true;
                    // Off the dock there was no gap any more: nothing to close.
                    self.modify_config(|c| {
                        c.items.remove(d.item);
                    });
                } else if self.view.place_of(d.item) != Some(d.insert) {
                    let deck = self.deck.clone();
                    self.modify_config(|c| {
                        let shared = c.decks.shows_shared();
                        c.move_in_deck(d.item, &deck, shared, d.insert);
                    });
                }
            }
            return None;
        }
        let press = press?;
        let (along, cross) = self.local_to_axes(x, y);
        if self.item_at(along) != Some(press.item) {
            return None;
        }
        // A button on a widget, not the widget. Released beside it: neither.
        let spot = self.tile_spot(along, cross).map(|(_, spot)| spot);
        if press.spot.is_some() || spot.is_some() {
            if press.spot == spot
                && let Some(track) = spot.and_then(|s| self.tile_act(press.item, s))
            {
                self.control_media(track);
            }
            return None;
        }
        self.activate(press.item)
    }

    fn activate(&mut self, idx: usize) -> Option<Action> {
        let item = self.cfg.items.get(idx)?.clone();
        if !item.kind.is_container() {
            self.close_stack();
        }
        if item.kind != ItemKind::Widget {
            self.close_panel();
        }
        match item.kind {
            ItemKind::Separator | ItemKind::ScrollBoundary => None,
            ItemKind::Stack | ItemKind::Group => {
                self.toggle_stack(idx);
                None
            }
            ItemKind::Settings => {
                self.start_effect(idx);
                Some(Action::OpenSettings(None))
            }
            ItemKind::Quit => Some(Action::Quit),
            ItemKind::Shortcut | ItemKind::RecycleBin | ItemKind::Web | ItemKind::Command => {
                self.activate_running(idx, None);
                None
            }
            ItemKind::Keys => {
                self.press_keys(idx, &item);
                None
            }
            ItemKind::Widget => self.run_widget(idx, &item),
        }
    }

    /// Clicked at `idx`, or in the group there. Never a matter of running windows.
    pub(super) fn press_keys(&mut self, idx: usize, item: &Item) {
        self.start_effect(idx);
        self.return_focus();
        launch::launch(item, Vec::new());
    }

    pub(super) fn item_or_child(&self, idx: usize, child: Option<usize>) -> Option<&Item> {
        let item = self.cfg.items.get(idx)?;
        match child {
            Some(child) => item.children.get(child),
            None => Some(item),
        }
    }

    pub(super) fn activate_running(&mut self, idx: usize, child: Option<usize>) {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
        let shift = super::key_down(VK_SHIFT.0 as i32);
        // List filters stay on the picker. A click still sees every matching window.
        let windows = match child {
            Some(child) => self.running.child_windows(idx, child),
            None => self.running.item_windows(idx),
        };
        // An unfinished scan is not evidence that the app is closed.
        if self.cfg.running.management
            && !shift
            && self.cfg.running.click != WindowClick::Launch
            && windows.is_empty()
            && self.running.scanning()
        {
            return;
        }
        match super::running::plan_click(
            self.cfg.running.management,
            self.cfg.running.click,
            shift,
            &windows,
        ) {
            super::running::ClickPlan::Launch => {
                if let Some(item) = self.item_or_child(idx, child).cloned()
                    && super::running::can_launch_item(&item)
                {
                    self.start_effect(idx);
                    launch::launch(&item, Vec::new());
                }
            }
            super::running::ClickPlan::Activate(i) | super::running::ClickPlan::Cycle(i) => {
                if let Some(row) = windows.get(i)
                    && self
                        .running
                        .operate(row, super::running::Operation::Activate)
                {
                    self.start_effect(idx);
                }
            }
            super::running::ClickPlan::ToggleMinimize(i) => {
                if let Some(row) = windows.get(i)
                    && self
                        .running
                        .operate(row, super::running::Operation::Minimize)
                {
                    self.start_effect(idx);
                }
            }
            super::running::ClickPlan::List => match child {
                Some(child) => self.open_child_windows(idx, child, false),
                None => self.open_item_windows(idx, false),
            },
        }
    }

    /// An empty slot at `at` (the gap of a finished drag) that shrinks away.
    fn close_gap(&mut self, at: usize, aspect: f32) {
        if self.cfg.effects.add_remove_on() && self.ghosts.len() < 32 {
            self.ghosts.push(Ghost {
                icon: None,
                separator: false,
                aspect,
                at,
                started: Instant::now(),
            });
            self.needs_redraw = true;
        }
    }

    pub(super) fn start_effect(&mut self, idx: usize) {
        if self.cfg.behavior.click_effect != ClickEffect::None {
            self.effects.insert(idx, Instant::now());
            self.needs_redraw = true;
        }
    }

    /// Length of the whole click / launch animation (all bounces).
    pub(crate) fn launch_total_ms(&self) -> u64 {
        let e = &self.cfg.effects;
        let repeat = if self.cfg.behavior.click_effect == ClickEffect::Bounce {
            e.launch_repeat.max(1)
        } else {
            1
        };
        e.launch_ms.max(100) as u64 * repeat as u64
    }

    pub(crate) fn add_paths(&mut self, paths: &[String], spot: Spot) {
        let data: Vec<dragdrop::Dropped> =
            paths.iter().map(|p| dragdrop::Dropped::file(p)).collect();
        self.add_dropped(&data, Target::Spot(spot));
    }

    /// The place `at` among the shown items.
    pub(super) fn spot(&self, at: usize) -> Spot {
        Spot { deck: self.deck.clone(), at: self.full_place(at) }
    }

    fn add_dropped(&mut self, data: &[dragdrop::Dropped], to: Target) -> bool {
        let mode = self.cfg.settings.shortcut_mode;
        if self.registration.is_some() {
            Self::warn(
                tr(
                    "Please wait for the current registration.",
                    "登録処理の完了をお待ちください。",
                )
                .into(),
            );
            return false;
        }
        if data.len() > 8
            || data
                .iter()
                .any(|d| d.is_file() && !crate::shortcuts::fixed_disk(Path::new(&d.target)))
        {
            // Never report an OLE success before the config is committed. A pending
            // batch owns only path strings, not the source's data object or files.
            let (send, result) = mpsc::channel();
            let data = data.to_vec();
            if std::thread::Builder::new()
                .spawn(move || {
                    let _ = send.send(registration_items(&data, mode));
                })
                .is_ok()
            {
                self.registration = Some(PendingRegistration {
                    result,
                    to,
                    mode,
                    revision: self.item_revision,
                    locked: self.cfg.behavior.lock_items,
                });
            } else {
                Self::warn(
                    tr(
                        "Could not start registration.",
                        "登録処理を開始できませんでした。",
                    )
                    .into(),
                );
            }
            return false;
        }
        self.insert_registered(&to, registration_items(data, mode))
    }

    pub(super) fn finish_registration(&mut self) {
        let Some(pending) = self.registration.as_ref() else {
            return;
        };
        let result = match pending.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(tr("Registration failed.", "登録に失敗しました。").into())
            }
            Ok(result) => result,
        };
        let stale = pending.revision != self.item_revision
            || pending.mode != self.cfg.settings.shortcut_mode
            || pending.locked != self.cfg.behavior.lock_items;
        let to = pending.to.clone();
        self.registration = None;
        if stale {
            Self::warn(
                tr(
                    "Items or settings changed. Please add the files again.",
                    "一覧または設定が変更されました。もう一度追加してください。",
                )
                .into(),
            );
        } else if self.insert_registered(&to, result)
            && let Target::Group(i) = to
        {
            self.start_effect(i);
        }
    }

    fn insert_registered(&mut self, to: &Target, result: Result<Vec<Item>, String>) -> bool {
        let items = match result {
            Ok(items) => items,
            Err(e) => {
                Self::warn(format!(
                    "{}\n{e}",
                    tr("No items added.", "アイテムを追加しませんでした。")
                ));
                return false;
            }
        };
        if items.is_empty() {
            return false;
        }
        // The user may intend to delete the originals immediately after a drop.
        // A managed copy has a data-relative target; an Explorer source is absolute.
        let referenced = items
            .iter()
            .find(|it| !it.shortcut_note.is_empty() && Path::new(&it.target).is_absolute())
            .map(|it| format!("{}: {}", it.display_title(), it.shortcut_note));
        let saved = self.modify_config(|c| match to {
            Target::Spot(spot) => {
                c.insert_into_deck(&spot.deck, spot.at, items);
            }
            Target::Group(i) => {
                if let Some(group) = c.items.get_mut(*i).filter(|it| it.kind == ItemKind::Group) {
                    group.children.extend(items);
                }
            }
        });
        if saved && let Some(reason) = referenced {
            Self::warn(format!(
                "{}\n{reason}",
                tr(
                    "Some shortcuts still refer to the original files. Keep them and check the item details.",
                    "元ファイルを参照する項目があります。削除せず、アイテムの詳細をご確認ください。",
                )
            ));
        }
        saved
    }

    /// Where a drop would go. New items always go into the shown deck, next to the shared
    /// ones if the pointer is over those.
    fn drop_location(&mut self, along: f32, cross: f32) -> DropAt {
        match self.drop_slot(along, cross) {
            DropAt::Insert(at) => {
                let places = self.new_places();
                DropAt::Insert(at.clamp(places.start, places.end))
            }
            at => at,
        }
    }

    fn drop_slot(&mut self, along: f32, cross: f32) -> DropAt {
        let l = &self.layout;
        // Don't mistake an invalidated layout for an empty dock. While a deck comes in,
        // nothing can be dropped on it.
        if l.order.is_empty() && !self.view.items.is_empty() || self.transition.is_some() {
            return DropAt::None;
        }
        let in_dock = along >= l.bg_a0 - self.geom.size * 0.5
            && along <= l.bg_a1 + self.geom.size * 0.5
            && cross <= l.hover_top + 4.0;
        if !in_dock {
            return DropAt::None;
        }
        let locked = self.cfg.behavior.lock_items;
        let Some(si) = l.hit(along) else {
            if locked {
                return DropAt::None;
            }
            let n = l
                .order
                .iter()
                .enumerate()
                .filter(|(si, r)| matches!(r, SlotRef::Item(_)) && l.slot_is_before(*si, along))
                .count();
            return DropAt::Insert(n);
        };
        let items_before = l.order[..si]
            .iter()
            .filter(|r| matches!(r, SlotRef::Item(_)))
            .count();
        let Some(drag) = &mut self.ext_drag else {
            return DropAt::None;
        };
        let all_files = drag.data.iter().all(|d| d.is_file());
        let all_files_or_urls = drag.data.iter().all(|d| d.is_file() || d.is_url());
        match l.order[si] {
            SlotRef::Gap | SlotRef::Ghost(_) | SlotRef::Minimized => {
                if locked {
                    DropAt::None
                } else {
                    DropAt::Insert(items_before)
                }
            }
            SlotRef::Item(idx) => {
                let item = &self.cfg.items[idx];
                let slot = &l.slots[si];
                let t = (along - slot.start) / slot.len.max(1.0);
                let middle = (0.25..=0.75).contains(&t) || !item.kind.is_divider() && locked;
                if !drag.data.is_empty() && (middle || locked) {
                    match accepts_drop(item, all_files, all_files_or_urls, |path| {
                        drag.probe_folder(path)
                    }) {
                        Some(true) => return DropAt::Onto(idx),
                        None => return DropAt::None,
                        Some(false) => {}
                    }
                }
                if locked || (middle && item.is_folder_stack() && all_files) {
                    DropAt::None
                } else if t < 0.5 {
                    DropAt::Insert(items_before)
                } else {
                    DropAt::Insert(items_before + 1)
                }
            }
        }
    }

    fn drop_effect(&self, at: DropAt, keys: u32) -> DROPEFFECT {
        match at {
            DropAt::None => DROPEFFECT_NONE,
            DropAt::Insert(_) => DROPEFFECT_LINK,
            DropAt::Onto(i) => {
                let item = &self.cfg.items[i];
                if item.kind == ItemKind::RecycleBin {
                    DROPEFFECT_MOVE
                } else if item.kind == ItemKind::Group {
                    DROPEFFECT_LINK
                } else if keys & 0x4 != 0 && launch::folder_candidate(item).is_some() {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_COPY
                }
            }
        }
    }

    fn update_ext_drag(&mut self, x: i32, y: i32, keys: u32) -> DROPEFFECT {
        let (along, cross) = self.to_axes(x, y);
        let at = self.drop_location(along, cross);
        self.mouse_along = along;
        if let Some(e) = &mut self.ext_drag {
            e.keys = keys;
            if e.at != at {
                e.at = at;
                self.needs_redraw = true;
            }
        }
        self.needs_redraw = true;
        if self
            .ext_drag
            .as_ref()
            .map(|e| e.data.is_empty())
            .unwrap_or(true)
        {
            return DROPEFFECT_NONE;
        }
        self.drop_effect(at, keys)
    }
}

/// The cursor during drag-over is only a proposal. Acknowledge a registration
/// to the OLE source and play feedback only after the item list was committed.
fn registration_result(
    wrote_items: bool,
    effect: DROPEFFECT,
    on_saved: impl FnOnce(),
) -> DROPEFFECT {
    if !wrote_items {
        return DROPEFFECT_NONE;
    }
    on_saved();
    effect
}

impl dragdrop::DropHandler for Dock {
    fn drag_enter(
        &mut self,
        data: Vec<dragdrop::Dropped>,
        x: i32,
        y: i32,
        keys: u32,
    ) -> DROPEFFECT {
        self.ext_drag = Some(ExtDrag {
            data,
            at: DropAt::None,
            keys,
            folder_probes: Default::default(),
        });
        self.update_ext_drag(x, y, keys)
    }

    fn drag_over(&mut self, x: i32, y: i32, keys: u32) -> DROPEFFECT {
        self.update_ext_drag(x, y, keys)
    }

    fn drag_leave(&mut self) {
        self.ext_drag = None;
        self.needs_redraw = true;
    }

    fn drop_files(&mut self, x: i32, y: i32, keys: u32, source: DROPEFFECT) -> DROPEFFECT {
        let effect = dragdrop::allowed(self.update_ext_drag(x, y, keys), source);
        let Some(e) = self.ext_drag.take() else {
            return DROPEFFECT_NONE;
        };
        self.needs_redraw = true;
        if effect == DROPEFFECT_NONE {
            return DROPEFFECT_NONE;
        }
        match e.at {
            DropAt::None => DROPEFFECT_NONE,
            DropAt::Insert(pos) => {
                // Dropped into the open gap: no grow-in animation.
                self.instant_change = true;
                let wrote_items = self.add_dropped(&e.data, Target::Spot(self.spot(pos)));
                self.instant_change = false;
                registration_result(wrote_items, effect, || {})
            }
            DropAt::Onto(i) => {
                let item = self.cfg.items[i].clone();
                if item.kind == ItemKind::Group {
                    let wrote_items = self.add_dropped(&e.data, Target::Group(i));
                    return registration_result(wrote_items, effect, || self.start_effect(i));
                } else if item.kind == ItemKind::RecycleBin {
                    self.start_effect(i);
                    launch::recycle(e.files());
                    return DROPEFFECT_NONE;
                } else if let Some(folder) = launch::folder_candidate(&item) {
                    // Folder and launch validation run asynchronously. Starting
                    // an effect here would signal success even for refused drops.
                    if effect == DROPEFFECT_MOVE {
                        launch::move_into(e.files(), folder);
                    } else {
                        launch::copy_into(e.files(), folder);
                    }
                    // The dock performs the operation. The source must not delete anything.
                    return DROPEFFECT_NONE;
                } else if effect == DROPEFFECT_COPY && launch::accepts_files(&item) {
                    let args: Vec<String> = e.data.iter().map(|d| d.target.clone()).collect();
                    launch::launch(&item, args);
                } else {
                    return DROPEFFECT_NONE;
                }
                effect
            }
        }
    }
}

/// Creates an item for something dropped: a file, a Start menu app or a web link.
pub fn item_from_dropped(d: &dragdrop::Dropped) -> Item {
    let title = d.title.clone().filter(|t| !t.trim().is_empty());
    if d.is_url() {
        let title = title
            .or_else(|| crate::web::host_of(&d.target))
            .unwrap_or_default();
        return Item::web(title, d.target.trim());
    }
    let mut item = item_from_path(&d.target);
    if let Some(t) = title {
        // The Start menu's name ("Calculator") beats the file name of the shortcut.
        if item.kind == ItemKind::Shortcut {
            item.title = t;
        }
    }
    item
}

/// Creates an item for a dropped / picked file or folder.
pub fn item_from_path(p: &str) -> Item {
    if crate::resolve::is_apps_folder(p) {
        let id = p.rsplit('\\').next().unwrap_or(p);
        let title = id.split('!').next_back().unwrap_or(id).to_string();
        return Item {
            kind: ItemKind::Shortcut,
            title,
            target: p.to_string(),
            ..Default::default()
        };
    }
    let path = Path::new(p);
    // Link registration checks the source's drive and parent directories
    // before touching it. Do not probe a share just to derive a display name.
    let local_folder =
        !crate::shortcuts::link_path(p) && !crate::shortcuts::remote_path(p) && path.is_dir();
    let title = if local_folder {
        match path.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => p.trim_end_matches('\\').to_string(),
        }
    } else {
        path.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| p.to_string())
    };
    Item {
        kind: ItemKind::Shortcut,
        title,
        target: p.to_string(),
        literal_target: p.contains('%'),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_committed_registrations_acknowledge_the_drop_and_animate() {
        for source in [DROPEFFECT_LINK, DROPEFFECT_COPY] {
            let effect = dragdrop::allowed(DROPEFFECT_LINK, source);
            let mut animated = false;
            assert_eq!(
                registration_result(false, effect, || animated = true),
                DROPEFFECT_NONE
            );
            assert!(!animated);
            assert_eq!(
                registration_result(true, effect, || animated = true),
                source
            );
            assert!(animated);
        }
    }

    #[test]
    fn drag_over_does_not_probe_links_or_stacks() {
        let no_probe = |_| panic!("must defer verification until drop");
        let link = Item::shortcut("Editor", r"\\server\share\editor.LNK");
        assert_eq!(accepts_drop(&link, true, true, no_probe), Some(true));
        assert_eq!(accepts_drop(&link, false, true, no_probe), Some(true));
        assert_eq!(launch::folder_candidate(&link), None);
        let stack = Item::stack("Unavailable", r"\\server\share\missing");
        assert_eq!(accepts_drop(&stack, true, true, no_probe), Some(true));
        assert_eq!(accepts_drop(&stack, false, true, no_probe), Some(false));
        let empty = Item::stack("Empty", "");
        assert_eq!(accepts_drop(&empty, true, true, no_probe), Some(false));
    }

    #[test]
    fn plain_shortcuts_wait_for_folder_classification() {
        let item = Item::shortcut("Folder", r"C:\Folder");
        for result in [None, Some(true), Some(false)] {
            assert_eq!(accepts_drop(&item, true, true, |_| result), result);
        }
        assert_eq!(accepts_drop(&item, false, true, |_| panic!()), Some(false));
    }
}
