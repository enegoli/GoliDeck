//! Changing decks: the one place where every way to do so ends up (menu, wheel, hotkeys,
//! widgets, the settings window), and what the dock remembers about it.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_MENU,
    VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::state::{Dock, IconRes};
use super::{
    HOTKEY_DECK_NEXT, HOTKEY_DECK_PREVIOUS, HOTKEY_DECKS, HOTKEY_TOGGLE, TIMER_DECK, hotkey,
};
use crate::config::{Config, ConfigFile, DeckView, ItemKind, MAX_DECKS, SharedPlace, WheelKey};

/// How long after the last change the shown deck is written down.
const SAVE_AFTER: Duration = Duration::from_millis(1000);
/// How long the name of the new deck is shown.
pub(super) const NAME_FOR: Duration = Duration::from_millis(1100);
/// The icons of the deck before are kept this long, for going back and forth.
const KEEP_ICONS: Duration = Duration::from_secs(10);
const MAX_SPARE_ICONS: usize = 96;

/// Which deck was shown last. Not part of `config.toml`: changing decks must neither
/// rewrite the configuration nor get in the way of someone who edits it.
pub(super) struct LastDeck {
    path: PathBuf,
    saved: String,
}

/// Small enough to read by hand, and anything else in it is ignored.
fn parse_last(text: &str) -> Option<String> {
    let value: toml::Table = text.parse().ok()?;
    Some(value.get("deck")?.as_str()?.to_string())
}

pub(crate) fn last_deck(file: &ConfigFile) -> Option<String> {
    parse_last(&std::fs::read_to_string(file.sibling("state.toml")).ok()?)
}

impl LastDeck {
    pub(super) fn load(file: &ConfigFile) -> Self {
        Self { path: file.sibling("state.toml"), saved: last_deck(file).unwrap_or_default() }
    }

    /// The remembered deck, or the first one if it is gone.
    pub(super) fn choose(&self, cfg: &Config) -> String {
        let known = cfg.deck_index(&self.saved).is_some();
        if known { self.saved.clone() } else { cfg.deck_id(0).to_string() }
    }

    fn save(&mut self, deck: &str) {
        // Without a second deck there is nothing to remember.
        if self.saved == deck || (self.saved.is_empty() && deck == crate::config::MAIN_DECK) {
            return;
        }
        let text = format!("deck = {}\n", toml::Value::from(deck));
        match golideck_core::fs_util::write_atomic(&self.path, text.as_bytes()) {
            Ok(()) => self.saved = deck.into(),
            Err(e) => crate::util::log(&format!("saving the shown deck failed: {:?}", e.kind())),
        }
    }
}

/// Everything about decks that lives as long as the dock runs.
pub(super) struct DeckState {
    pub(super) last: LastDeck,
    /// Where the other decks were scrolled to.
    scroll: HashMap<String, f32>,
    /// Icons of the deck shown before, by key.
    pub(super) spare: HashMap<String, IconRes>,
    changed: Option<Instant>,
    hotkeys: Vec<i32>,
    wheel: i32,
}

impl DeckState {
    pub(super) fn new(last: LastDeck) -> Self {
        Self {
            last,
            scroll: HashMap::new(),
            spare: HashMap::new(),
            changed: None,
            hotkeys: Vec::new(),
            wheel: 0,
        }
    }
}

/// What becomes of a combination that was entered for the decks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum KeyUse {
    Unset,
    Invalid,
    /// The entry with this id has the same one and keeps it.
    Taken(i32),
    Free(HOT_KEY_MODIFIERS, u32),
}

/// Every entry for a hotkey of the decks with its id, in the order in which they count: a
/// combination belongs to the first one, so that nothing that worked before stops working.
pub(crate) fn deck_keys(cfg: &Config) -> Vec<(i32, KeyUse)> {
    let toggle = hotkey::parse(&cfg.behavior.toggle_hotkey);
    let mut taken: Vec<(u32, u32, i32)> =
        toggle.iter().map(|k| (k.0.0, k.1, HOTKEY_TOGGLE)).collect();
    let decks = &cfg.decks;
    let all = [(HOTKEY_DECK_PREVIOUS, &decks.previous_hotkey), (HOTKEY_DECK_NEXT, &decks.next_hotkey)]
        .into_iter()
        .chain((HOTKEY_DECKS..).zip(decks.list.iter().take(MAX_DECKS).map(|d| &d.hotkey)));
    all.map(|(id, text)| {
        if text.trim().is_empty() {
            return (id, KeyUse::Unset);
        }
        let Some((mods, vk)) = hotkey::parse(text) else { return (id, KeyUse::Invalid) };
        if let Some(first) = taken.iter().find(|t| (t.0, t.1) == (mods.0, vk)) {
            return (id, KeyUse::Taken(first.2));
        }
        taken.push((mods.0, vk, id));
        (id, KeyUse::Free(mods, vk))
    })
    .collect()
}

/// The combinations to register.
fn deck_hotkeys(cfg: &Config) -> Vec<(i32, HOT_KEY_MODIFIERS, u32)> {
    let free = |(id, key)| match key {
        KeyUse::Free(mods, vk) => Some((id, mods, vk)),
        _ => None,
    };
    deck_keys(cfg).into_iter().filter_map(free).collect()
}

/// Whole steps out of wheel movements of any size. `total` keeps the rest.
pub(super) fn wheel_steps(total: &mut i32, delta: i32) -> i32 {
    if *total != 0 && (*total > 0) != (delta > 0) {
        // Turning back starts afresh.
        *total = 0;
    }
    *total += delta;
    let steps = *total / 120;
    *total %= 120;
    steps
}

impl Dock {
    pub(super) fn view_of(&self, cfg: &Config, deck: &str) -> DeckView {
        cfg.deck_view(deck, cfg.decks.shows_shared())
    }

    /// Shared items ahead of the deck's own ones that are not shown.
    fn hidden_head(&self) -> usize {
        if self.cfg.decks.shows_shared() {
            0
        } else {
            self.cfg.items.iter().filter(|it| it.shared == SharedPlace::Start).count()
        }
    }

    /// The place among all items of the deck, for `Config::insert_into_deck`.
    pub(super) fn full_place(&self, at: usize) -> usize {
        at + self.hidden_head()
    }

    /// Between which places of the view a new item can go: into the deck's own part.
    pub(super) fn new_places(&self) -> Range<usize> {
        self.view.head..self.view.tail
    }

    /// Between which places, counted without it, an item can be dragged: what is shared
    /// stays shared, what is not stays in its deck.
    pub(super) fn drag_places(&self, item: usize) -> Range<usize> {
        let shared = self.cfg.items.get(item).map_or(SharedPlace::No, |it| it.shared);
        let part = self.view.range(shared);
        part.start..part.end.saturating_sub(1).max(part.start)
    }

    pub(crate) fn step_deck(&mut self, forward: bool) {
        let to = self.cfg.deck_beside(&self.deck, forward).to_string();
        self.show_deck(&to, forward);
    }

    /// Goes straight to a deck. The direction follows the order of the list.
    pub(crate) fn go_to_deck(&mut self, id: &str) {
        let forward = self.cfg.deck_index(id) > self.cfg.deck_index(&self.deck);
        self.show_deck(id, forward);
    }

    /// Only the display changes: nothing is started, saved to the configuration or put
    /// into the history of edits.
    fn show_deck(&mut self, id: &str, forward: bool) {
        if id == self.deck || self.cfg.deck_index(id).is_none() {
            return;
        }
        self.leave_deck();
        let motion = self.deck_motion().filter(|&(scope, motion, _)| self.start_leaving(scope, motion));
        if motion.is_none() {
            self.finish_transition();
        }
        self.enter_deck(id.to_string());
        if let Some((_, _, time)) = motion {
            self.start_arriving(forward, time);
        }
        if self.cfg.decks.show_name
            && let Some(i) = self.cfg.deck_index(id)
        {
            let moving = motion.map_or(Duration::ZERO, |(_, _, time)| time);
            self.show_notice(self.cfg.deck_title(i), None, NAME_FOR + moving);
        }
        self.deck_changed();
        self.needs_redraw = true;
        self.frame();
    }

    /// Lets go of everything that refers to the shown items.
    fn leave_deck(&mut self) {
        // A button that is held down belongs to the old deck, also when it is released.
        self.cancel_item_drag();
        if let Some(drag) = &mut self.ext_drag {
            drag.at = super::DropAt::None;
        }
        self.close_stack();
        self.close_window_list();
        self.hide_notice();
        self.deck_state.scroll.insert(self.deck.clone(), self.scroll_target);
    }

    fn enter_deck(&mut self, id: String) {
        self.deck = id;
        self.view = self.view_of(&self.cfg, &self.deck);
        self.appear.clear();
        self.ghosts.clear();
        self.content_pos.clear();
        self.gliding = false;
        let view = &self.view;
        self.effects.retain(|i, _| view.items.contains(i));
        self.label_cache.retain(|i, _| view.items.contains(i));
        if self.shows_kind(ItemKind::RecycleBin) {
            self.recycle_full = super::watch_web::query_recycle_full();
        }
        self.reload_icons_for_deck();
        self.refresh_watches();
        self.scroll = self.deck_state.scroll.get(&self.deck).copied().unwrap_or(0.0);
        self.scroll_target = self.scroll;
        self.wheel_accum = 0;
        self.layout = self.compute_layout();
        self.scroll = self.scroll.clamp(0.0, self.layout.scroll_max);
        self.scroll_target = self.scroll;
        self.layout = self.compute_layout();
    }

    pub(super) fn shows_kind(&self, kind: ItemKind) -> bool {
        self.view.items.iter().any(|&i| self.cfg.items[i].kind == kind)
    }

    /// Writes the deck down once no more changes follow.
    pub(super) fn deck_changed(&mut self) {
        self.deck_state.changed = Some(Instant::now());
        if !self.offscreen {
            // Setting it again starts the time anew.
            unsafe { SetTimer(Some(self.hwnd), TIMER_DECK, SAVE_AFTER.as_millis() as u32, None) };
        }
    }

    pub(super) fn on_deck_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_DECK);
        }
        self.save_last_deck();
    }

    pub(super) fn save_last_deck(&mut self) {
        if self.deck_state.changed.take().is_some() && !self.offscreen {
            self.deck_state.last.save(&self.deck);
        }
    }

    /// Frees the icons of the deck before once it is unlikely to come back soon.
    pub(super) fn free_spare_icons(&mut self) {
        let recent = self.deck_state.changed.is_some()
            || self.last_deck_change.is_some_and(|t| t.elapsed() < KEEP_ICONS);
        if !self.deck_state.spare.is_empty() && !recent {
            self.deck_state.spare = HashMap::new();
            crate::util::compact_heap();
        }
    }

    fn reload_icons_for_deck(&mut self) {
        self.last_deck_change = Some(Instant::now());
        let spare = std::mem::take(&mut self.deck_state.spare);
        let rest = self.load_icons(spare);
        if rest.len() <= MAX_SPARE_ICONS {
            self.deck_state.spare = rest;
        }
    }

    /// Registers the hotkeys of the decks. Those of a former configuration are released.
    pub(super) fn register_deck_hotkeys(&mut self) {
        if self.offscreen {
            return;
        }
        for id in std::mem::take(&mut self.deck_state.hotkeys) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
        for (id, mods, vk) in deck_hotkeys(&self.cfg) {
            match unsafe { RegisterHotKey(Some(self.hwnd), id, mods, vk) } {
                Ok(()) => self.deck_state.hotkeys.push(id),
                Err(e) => crate::util::log(&format!("deck hotkey {id} unavailable: {e}")),
            }
        }
    }

    /// Tells the settings window whether Windows accepted a hotkey.
    pub(super) fn has_deck_hotkey(&self, id: i32) -> bool {
        self.deck_state.hotkeys.contains(&id)
    }

    pub(super) fn on_deck_hotkey(&mut self, id: i32) {
        // A drag keeps the dock as it is. It can be given up with Esc.
        if self.drag.is_some() || self.ext_drag.is_some() {
            return;
        }
        match id {
            HOTKEY_DECK_PREVIOUS => self.step_deck(false),
            HOTKEY_DECK_NEXT => self.step_deck(true),
            _ => {
                let at = usize::try_from(id - HOTKEY_DECKS).ok();
                if let Some(deck) = at.and_then(|i| self.cfg.decks.list.get(i)) {
                    let id = deck.id.clone();
                    self.go_to_deck(&id);
                }
            }
        }
    }

    /// Whether a turn of the wheel over the dock is meant for the decks. In all other
    /// cases it scrolls as before.
    pub(super) fn wheel_changes_deck(&self) -> bool {
        let key = match self.cfg.decks.wheel_key {
            WheelKey::Shift => VK_SHIFT,
            WheelKey::Ctrl => VK_CONTROL,
            WheelKey::Alt => VK_MENU,
        };
        self.cfg.decks.wheel
            && self.cfg.deck_count() > 1
            && self.drag.is_none()
            && self.ext_drag.is_none()
            && unsafe { GetAsyncKeyState(key.0 as i32) } < 0
    }

    pub(super) fn deck_wheel(&mut self, delta: i32) {
        // Up is a positive delta and means the previous deck.
        let steps = -wheel_steps(&mut self.deck_state.wheel, delta);
        let steps = if self.cfg.decks.wheel_reverse { -steps } else { steps };
        // Straight to the last one: the decks in between are not worth loading.
        let mut to = self.deck.clone();
        for _ in 0..steps.unsigned_abs() % self.cfg.deck_count().max(1) as u32 {
            to = self.cfg.deck_beside(&to, steps > 0).to_string();
        }
        self.show_deck(&to, steps > 0);
    }

    /// The settings window names a deck by a number that fits into a message.
    pub(super) fn show_deck_by_hash(&mut self, hash: usize) {
        let ids = (0..self.cfg.deck_count()).map(|i| self.cfg.deck_id(i));
        let id = ids.map(str::to_string).find(|id| crate::ipc::deck_hash(id) == hash);
        if let Some(id) = id {
            self.go_to_deck(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::file_at;

    #[test]
    fn small_wheel_movements_add_up_and_turning_back_starts_over() {
        let mut total = 0;
        assert_eq!(wheel_steps(&mut total, 120), 1);
        assert_eq!(wheel_steps(&mut total, -360), -3);
        assert_eq!([40, 40, 40, 40].map(|d| wheel_steps(&mut total, d)), [0, 0, 1, 0]);
        assert_eq!(wheel_steps(&mut total, -80), 0);
        assert_eq!(wheel_steps(&mut total, -40), -1);
        assert_eq!(total, 0);
    }

    #[test]
    fn a_taken_combination_keeps_its_first_meaning() {
        let mut cfg = Config::default();
        assert!(deck_hotkeys(&cfg).is_empty(), "none by default");
        cfg.behavior.toggle_hotkey = "Ctrl+Alt+R".into();
        cfg.decks.previous_hotkey = "Alt+Ctrl+R".into();
        cfg.decks.next_hotkey = "Ctrl+Alt+N".into();
        let b = cfg.add_deck("B", None);
        cfg.decks.list[0].hotkey = "Ctrl+Alt+1".into();
        cfg.decks.list[1].hotkey = "Ctrl+Alt+N".into();
        let ids: Vec<i32> = deck_hotkeys(&cfg).iter().map(|k| k.0).collect();
        assert_eq!(ids, [HOTKEY_DECK_NEXT, HOTKEY_DECKS]);
        // The settings window says why the others do nothing.
        let keys = deck_keys(&cfg);
        assert_eq!(keys[0], (HOTKEY_DECK_PREVIOUS, KeyUse::Taken(HOTKEY_TOGGLE)));
        assert_eq!(keys[3], (HOTKEY_DECKS + 1, KeyUse::Taken(HOTKEY_DECK_NEXT)));
        cfg.decks.list[1].hotkey = "N".into();
        assert_eq!(deck_keys(&cfg)[3].1, KeyUse::Invalid);
        cfg.decks.list[1].hotkey = "Ctrl+Alt+2".into();
        assert_eq!(deck_hotkeys(&cfg).last().unwrap().0, HOTKEY_DECKS + 1);
        assert_eq!(cfg.deck_index(&b), Some(1));
    }

    #[test]
    fn the_last_deck_comes_back_and_a_lost_one_is_replaced() {
        let dir = std::env::temp_dir().join(format!("golideck-last-deck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let file = file_at(&dir.join("config.toml"));
        let state = dir.join("state.toml");
        let mut cfg = Config::default();
        let b = cfg.add_deck("B", None);

        let mut last = LastDeck::load(&file);
        assert_eq!(last.choose(&cfg), crate::config::MAIN_DECK);
        last.save(crate::config::MAIN_DECK);
        assert!(!state.exists(), "a single deck leaves no file behind");
        last.save(&b);
        assert_eq!(LastDeck::load(&file).choose(&cfg), b);
        cfg.remove_deck(&b);
        assert_eq!(LastDeck::load(&file).choose(&cfg), crate::config::MAIN_DECK);
        for broken in ["", "deck = 5", "deck", "other = 'x'"] {
            std::fs::write(&state, broken).unwrap();
            assert_eq!(LastDeck::load(&file).choose(&cfg), crate::config::MAIN_DECK);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod offscreen_tests {
    use std::path::Path;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    use super::*;
    use crate::config::{DeckScope, Item, MAIN_DECK, tests::file_at};
    use crate::dock::SlotRef;
    use crate::dock::undo::ItemChange;
    use crate::util::ComGuard;

    fn item(name: &str) -> Item {
        Item { kind: ItemKind::Quit, title: name.into(), ..Default::default() }
    }

    fn shared(name: &str, place: SharedPlace) -> Item {
        Item { shared: place, ..item(name) }
    }

    /// Two shared items around the decks "main" (7 items), B (2 items) and C (none).
    fn test_dock() -> (Dock, String, String) {
        let mut cfg = Config::default();
        cfg.effects.glow = false;
        cfg.icons.max_visible = 3;
        cfg.items = vec![shared("head", SharedPlace::Start)];
        cfg.items.extend((0..7).map(|i| item(&format!("a{i}"))));
        cfg.items.push(shared("tail", SharedPlace::End));
        let b = cfg.add_deck("B", None);
        let c = cfg.add_deck("C", None);
        cfg.insert_into_deck(&b, 0, vec![item("b0"), item("b1")]);
        let file = file_at(Path::new(""));
        let mut dock = Dock::new(HWND::default(), cfg.sanitized(), file, true).unwrap();
        dock.window_visible = true;
        dock.reveal = 1.0;
        dock.reveal_state = true;
        dock.layout = dock.compute_layout();
        (dock, b, c)
    }

    fn shown(dock: &Dock) -> Vec<String> {
        let name = |r: &SlotRef| match r {
            SlotRef::Item(i) => dock.cfg.items[*i].title.clone(),
            other => format!("{other:?}"),
        };
        dock.slot_order().iter().map(name).collect()
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn decks_take_turns_without_touching_the_configuration() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let (mut dock, b, c) = test_dock();
        let before = dock.cfg.clone();
        let revision = dock.item_revision;
        assert_eq!(shown(&dock).len(), 9);
        dock.step_deck(true);
        assert_eq!((dock.deck.as_str(), shown(&dock)), (b.as_str(), vec!["head".into(), "b0".into(), "b1".into(), "tail".into()]));
        // Only what is shown takes up memory.
        for (i, icon) in dock.icons.iter().enumerate() {
            assert_eq!(icon.is_some(), dock.view.items.contains(&i), "icon {i}");
        }
        dock.step_deck(true);
        assert_eq!((dock.deck.as_str(), shown(&dock)), (c.as_str(), vec!["head".into(), "tail".into()]));
        dock.step_deck(true);
        assert_eq!(dock.deck, MAIN_DECK, "the first follows the last");
        dock.step_deck(false);
        assert_eq!(dock.deck, c);
        dock.go_to_deck(&b);
        let first = dock.last_deck_change;
        dock.go_to_deck(&b);
        dock.go_to_deck("gone");
        assert_eq!((dock.deck.as_str(), dock.last_deck_change), (b.as_str(), first), "nothing to do");
        assert!(dock.cfg == before && dock.item_revision == revision);
        assert!(dock.item_history.next(ItemChange::Undo).is_none());
        assert!(dock.appear.is_empty() && dock.ghosts.is_empty() && dock.effects.is_empty());
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn each_deck_remembers_where_it_was_scrolled_to() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let (mut dock, b, _) = test_dock();
        let step = dock.geom.size + dock.geom.spacing;
        // The shared items stay outside of the part that scrolls.
        assert_eq!(dock.layout.scroll_range, Some((1, 8)));
        assert!((dock.layout.scroll_max - 4.0 * step).abs() < 0.5);
        dock.scroll_by(step * 3.0);
        dock.go_to_deck(&b);
        assert_eq!((dock.scroll, dock.layout.scroll_max), (0.0, 0.0));
        dock.go_to_deck(MAIN_DECK);
        assert_eq!((dock.scroll, dock.scroll_target), (step * 3.0, step * 3.0));
        // Fewer items than before: the place is brought into the new range.
        dock.go_to_deck(&b);
        let mut fewer = dock.cfg.clone();
        fewer.items.retain(|it| !["a4", "a5", "a6"].contains(&it.title.as_str()));
        dock.apply_config(fewer);
        dock.go_to_deck(MAIN_DECK);
        assert_eq!(dock.scroll, step);
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn a_change_lets_go_of_the_pressed_button_and_open_stack() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let (mut dock, b, _) = test_dock();
        let x = dock.layout.slots[2].center() as i32;
        let (l, t, _, _) = dock.canon_rect(x as f32, x as f32, dock.layout.base, dock.layout.base + 4.0);
        dock.on_lbutton_down(l as i32, t as i32);
        assert!(dock.press.is_some());
        dock.go_to_deck(&b);
        assert!(dock.press.is_none() && dock.drag.is_none() && dock.stack.is_none());
        let lp = windows::Win32::Foundation::LPARAM(((t as i32) << 16 | (l as i32 & 0xFFFF)) as isize);
        assert!(dock.on_lbutton_up(lp).is_none(), "released over an item of the next deck");
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn the_dock_follows_edits_of_the_decks() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let (mut dock, b, c) = test_dock();
        dock.go_to_deck(&b);
        // Renamed and moved: still the same deck.
        let mut cfg = dock.cfg.clone();
        cfg.rename_deck(&b, "Other");
        cfg.move_deck(1, 0);
        dock.apply_config(cfg);
        assert_eq!(dock.deck, b);
        // Removed: the one after it.
        let mut cfg = dock.cfg.clone();
        assert!(cfg.remove_deck(&b));
        dock.apply_config(cfg.clone());
        assert_eq!((dock.deck.as_str(), shown(&dock).len()), (MAIN_DECK, 9));
        dock.go_to_deck(&c);
        assert!(cfg.remove_deck(&c));
        dock.apply_config(cfg);
        assert_eq!(dock.deck, MAIN_DECK, "the last one is followed by the one before");
        assert!(dock.appear.is_empty() && dock.ghosts.is_empty());
        // Without the shared items the deck has the dock to itself.
        let mut cfg = dock.cfg.clone();
        cfg.decks.scope = DeckScope::Dock;
        cfg.decks.include_shared = false;
        dock.apply_config(cfg);
        assert_eq!(shown(&dock).len(), 7);
        assert_eq!(dock.cfg.items.len(), 9);
        assert_eq!(dock.full_place(0), 1);
        dock.modify_config(|c| c.decks.include_shared = true);
    }

    #[test]
    #[ignore = "Offscreen Windows dock with WIC"]
    fn dragging_stays_within_the_part_of_the_item() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let (dock, _, _) = test_dock();
        let place = |title: &str| {
            let i = dock.cfg.items.iter().position(|it| it.title == title).unwrap();
            dock.drag_places(i)
        };
        assert_eq!((place("head"), place("a0"), place("tail")), (0..0, 1..7, 8..8));
        assert_eq!(dock.new_places(), 1..8);
    }
}
