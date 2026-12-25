//! Decks: sets of items that take turns in one dock, and how they change places.
//!
//! All items stay in the one list `Config::items`. An item says which deck it belongs to
//! ([`Item::deck`]) or that every deck shows it ([`Item::shared`]), so a configuration
//! without decks is the same as one with a single deck.

use std::borrow::Cow;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use super::item::is_default;
use super::{Config, Item, ItemKind, WidgetAction};
use crate::i18n::tr;

/// The deck that items without a deck id belong to: the only one of older files.
pub const MAIN_DECK: &str = "main";
/// Most decks the user interface creates.
pub const MAX_DECKS: usize = 64;
/// The time a change of decks may take.
pub const MOTION_MS: std::ops::RangeInclusive<u32> = 100..=600;

/// Reads a value of any type, so that a broken or unknown one does not cost the whole file.
fn any<'de, D: Deserializer<'de>>(d: D) -> Result<toml::Value, D::Error> {
    toml::Value::deserialize(d)
}

/// The default instead of an unknown value.
pub(super) fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    Ok(any(d)?.try_into().unwrap_or_default())
}

/// Whether every deck shows an item, and where.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum SharedPlace {
    /// Only its own deck.
    #[default]
    No,
    Start,
    End,
}

impl SharedPlace {
    pub const ALL: [Self; 3] = [Self::No, Self::Start, Self::End];

    pub fn label(self) -> &'static str {
        match self {
            Self::No => tr("This deck only", "このデッキのみ"),
            Self::Start => tr("Start of all decks", "全デッキの先頭"),
            Self::End => tr("End of all decks", "全デッキの末尾"),
        }
    }
}

/// What changes places when another deck is shown.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum DeckScope {
    /// The deck's own items. Shared items and the background stay.
    #[default]
    Items,
    /// The dock with everything in it.
    Dock,
}

impl DeckScope {
    pub const ALL: [Self; 2] = [Self::Items, Self::Dock];

    pub fn label(self) -> &'static str {
        match self {
            Self::Items => tr("Deck items only", "中央のみ"),
            Self::Dock => tr("Entire dock", "ドック全体"),
        }
    }

    pub fn motions(self) -> &'static [DeckMotion] {
        match self {
            Self::Items => &DeckMotion::ITEMS,
            Self::Dock => &DeckMotion::DOCK,
        }
    }

    pub fn default_motion(self) -> DeckMotion {
        match self {
            Self::Items => DeckMotion::Slide,
            Self::Dock => DeckMotion::Revolver,
        }
    }

    pub fn default_ms(self) -> u32 {
        match self {
            Self::Items => 220,
            Self::Dock => 320,
        }
    }
}

/// How the shown deck gives way to the next one.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum DeckMotion {
    #[default]
    None,
    Revolver,
    Slide,
    Crossfade,
    Zoom,
    Lift,
    Carousel,
    Wave,
    Flip,
    Card,
}

impl DeckMotion {
    pub const DOCK: [Self; 7] = [
        Self::Revolver,
        Self::Slide,
        Self::Crossfade,
        Self::Zoom,
        Self::Lift,
        Self::Carousel,
        Self::None,
    ];
    pub const ITEMS: [Self; 7] = [
        Self::Slide,
        Self::Crossfade,
        Self::Zoom,
        Self::Wave,
        Self::Flip,
        Self::Card,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => tr("None", "なし"),
            Self::Revolver => tr("Revolver", "リボルバー"),
            Self::Slide => tr("Slide", "スライド"),
            Self::Crossfade => tr("Crossfade", "クロスフェード"),
            Self::Zoom => tr("Zoom", "ズーム"),
            Self::Lift => tr("Lift", "リフト"),
            Self::Carousel => tr("Carousel", "カルーセル"),
            Self::Wave => tr("Wave", "ウェーブ"),
            Self::Flip => tr("Flip", "フリップ"),
            Self::Card => tr("Card Stack", "カード"),
        }
    }
}

/// The key that turns the mouse wheel over the dock from scrolling to changing decks.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum WheelKey {
    #[default]
    Shift,
    Ctrl,
    Alt,
}

impl WheelKey {
    pub const ALL: [Self; 3] = [Self::Shift, Self::Ctrl, Self::Alt];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Deck {
    /// Never changes and is never used again, so that nothing can end up with another deck.
    pub id: String,
    pub name: String,
    /// e.g. "Ctrl+Alt+1". Empty = none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hotkey: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct DecksConfig {
    #[serde(deserialize_with = "lenient")]
    pub scope: DeckScope,
    /// Motion and length for each scope, so that trying the other one loses nothing.
    #[serde(deserialize_with = "items_motion")]
    pub items_motion: DeckMotion,
    #[serde(deserialize_with = "items_ms")]
    pub items_ms: u32,
    #[serde(deserialize_with = "dock_motion")]
    pub dock_motion: DeckMotion,
    #[serde(deserialize_with = "dock_ms")]
    pub dock_ms: u32,
    /// Entire dock: the shared items take part. Off hides them, but only in that scope.
    pub include_shared: bool,
    /// Wheel over the dock with `wheel_key` held down.
    pub wheel: bool,
    #[serde(deserialize_with = "lenient")]
    pub wheel_key: WheelKey,
    pub wheel_reverse: bool,
    /// Show the name of the deck for a moment.
    pub show_name: bool,
    pub previous_hotkey: String,
    pub next_hotkey: String,
    /// In their order. Empty = one deck, [`MAIN_DECK`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<Deck>,
}

impl Default for DecksConfig {
    fn default() -> Self {
        Self {
            scope: DeckScope::Items,
            items_motion: DeckScope::Items.default_motion(),
            items_ms: DeckScope::Items.default_ms(),
            dock_motion: DeckScope::Dock.default_motion(),
            dock_ms: DeckScope::Dock.default_ms(),
            include_shared: true,
            wheel: true,
            wheel_key: WheelKey::Shift,
            wheel_reverse: false,
            show_name: false,
            previous_hotkey: String::new(),
            next_hotkey: String::new(),
            list: Vec::new(),
        }
    }
}

fn motion_of<'de, D: Deserializer<'de>>(d: D, scope: DeckScope) -> Result<DeckMotion, D::Error> {
    let known = any(d)?.try_into().ok();
    Ok(known
        .filter(|m| scope.motions().contains(m))
        .unwrap_or(scope.default_motion()))
}

fn ms_of<'de, D: Deserializer<'de>>(d: D, scope: DeckScope) -> Result<u32, D::Error> {
    Ok(any(d)?.try_into().unwrap_or(scope.default_ms()))
}

fn items_motion<'de, D: Deserializer<'de>>(d: D) -> Result<DeckMotion, D::Error> {
    motion_of(d, DeckScope::Items)
}

fn dock_motion<'de, D: Deserializer<'de>>(d: D) -> Result<DeckMotion, D::Error> {
    motion_of(d, DeckScope::Dock)
}

fn items_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    ms_of(d, DeckScope::Items)
}

fn dock_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    ms_of(d, DeckScope::Dock)
}

impl DecksConfig {
    pub(super) fn is_default(&self) -> bool {
        is_default(self)
    }

    /// Motion and length in milliseconds of the chosen scope.
    pub fn motion(&self) -> (DeckMotion, u32) {
        self.motion_for(self.scope)
    }

    pub fn motion_for(&self, scope: DeckScope) -> (DeckMotion, u32) {
        match scope {
            DeckScope::Items => (self.items_motion, self.items_ms),
            DeckScope::Dock => (self.dock_motion, self.dock_ms),
        }
    }

    /// Whether the dock shows the shared items.
    pub fn shows_shared(&self) -> bool {
        self.scope == DeckScope::Items || self.include_shared
    }
}

/// The items one deck shows, as indices into `Config::items`: the shared ones at the
/// start, its own, and the shared ones at the end.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DeckView {
    pub items: Vec<usize>,
    /// Its own items are `items[head..tail]`.
    pub head: usize,
    pub tail: usize,
}

impl DeckView {
    pub fn place_of(&self, item: usize) -> Option<usize> {
        self.items.iter().position(|&i| i == item)
    }

    /// The part of the view that an item with this tag belongs to.
    pub fn range(&self, shared: SharedPlace) -> std::ops::Range<usize> {
        match shared {
            SharedPlace::Start => 0..self.head,
            SharedPlace::No => self.head..self.tail,
            SharedPlace::End => self.tail..self.items.len(),
        }
    }
}

impl Item {
    /// The deck this item belongs to, unless it is a shared one.
    pub fn deck_id(&self) -> &str {
        if self.deck.is_empty() { MAIN_DECK } else { &self.deck }
    }

    /// Whether both are the same apart from the deck they are in.
    pub fn same_content(&self, other: &Item) -> bool {
        if self.kind != other.kind || self.title != other.title || self.target != other.target {
            return false;
        }
        self == other || {
            let mut moved = self.clone();
            moved.deck.clone_from(&other.deck);
            moved.shared = other.shared;
            moved == *other
        }
    }

    fn put_into(&mut self, shared: SharedPlace, deck: &str) {
        self.shared = shared;
        self.deck = if shared != SharedPlace::No || deck == MAIN_DECK {
            String::new()
        } else {
            deck.into()
        };
    }

    /// The item and what is in it.
    fn with_children(&self) -> impl Iterator<Item = &Item> {
        std::iter::once(self).chain(&self.children)
    }
}

fn plain(name: &str) -> String {
    name.replace(|c: char| c.is_control(), " ").trim().to_string()
}

impl Config {
    pub fn deck_count(&self) -> usize {
        self.decks.list.len().max(1)
    }

    /// The id of the deck at `index` (of the last one beyond the end).
    pub fn deck_id(&self, index: usize) -> &str {
        let list = &self.decks.list;
        list.get(index).or(list.last()).map_or(MAIN_DECK, |d| &d.id)
    }

    pub fn deck_index(&self, id: &str) -> Option<usize> {
        (0..self.deck_count()).find(|&i| self.deck_id(i) == id)
    }

    /// The name to show. Decks without a name are numbered, equal names told apart.
    pub fn deck_title(&self, index: usize) -> String {
        let name = |i: usize| match self.decks.list.get(i).map(|d| plain(&d.name)) {
            Some(name) if !name.is_empty() => name,
            _ => format!("{} {}", tr("Deck", "デッキ"), i + 1),
        };
        let mine = name(index);
        match (0..index).filter(|&i| name(i) == mine).count() {
            0 => mine,
            n => format!("{mine} ({})", n + 1),
        }
    }

    /// True if another deck has the same name, which is allowed but confusing.
    pub fn deck_name_taken(&self, index: usize) -> bool {
        let name = |i: usize| self.decks.list.get(i).map(|d| plain(&d.name)).unwrap_or_default();
        let mine = name(index);
        !mine.is_empty() && (0..self.deck_count()).any(|i| i != index && name(i) == mine)
    }

    /// The deck that follows or precedes `id`. The last one is followed by the first.
    pub fn deck_beside(&self, id: &str, forward: bool) -> &str {
        let n = self.deck_count();
        let at = self.deck_index(id).unwrap_or(0);
        self.deck_id((at + if forward { 1 } else { n - 1 }) % n)
    }

    /// Where to go when the shown deck is gone: to the one that followed it in `before`,
    /// or to the one ahead of it.
    pub fn deck_after_loss(&self, before: &Config, id: &str) -> String {
        let at = before.deck_index(id).unwrap_or(0);
        (at + 1..before.deck_count())
            .chain((0..at).rev())
            .map(|i| before.deck_id(i))
            .find(|id| self.deck_index(id).is_some())
            .unwrap_or(self.deck_id(0))
            .to_string()
    }

    pub fn deck_view(&self, id: &str, with_shared: bool) -> DeckView {
        let shared = |place: SharedPlace| {
            let items = self.items.iter().enumerate();
            items.filter(move |(_, it)| with_shared && it.shared == place).map(|(i, _)| i)
        };
        let own = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.shared == SharedPlace::No && it.deck_id() == id)
            .map(|(i, _)| i);
        let mut items: Vec<usize> = shared(SharedPlace::Start).collect();
        let head = items.len();
        items.extend(own);
        let tail = items.len();
        items.extend(shared(SharedPlace::End));
        DeckView { items, head, tail }
    }

    /// Number of items that only this deck shows.
    pub fn deck_items(&self, id: &str) -> usize {
        let own = |it: &&Item| it.shared == SharedPlace::No && it.deck_id() == id;
        self.items.iter().filter(own).count()
    }

    /// Number of widgets, also in groups, that go to this deck.
    pub fn widgets_to(&self, id: &str) -> usize {
        let goes = |it: &&Item| {
            it.kind == ItemKind::Widget
                && it.widget.action() == Some(WidgetAction::DeckGo)
                && it.widget.deck == id
        };
        self.items.iter().flat_map(Item::with_children).filter(goes).count()
    }

    /// False for a widget that cannot do anything: an unknown one, or one whose deck is gone.
    pub fn widget_ready(&self, item: &Item) -> bool {
        item.kind != ItemKind::Widget
            || match item.widget.action() {
                None => false,
                Some(WidgetAction::DeckGo) => self.deck_index(&item.widget.deck).is_some(),
                Some(_) => true,
            }
    }

    /// The title of an item. A widget that goes to a deck without a title of its own has
    /// the name of the deck, also after that was changed.
    pub fn item_title<'a>(&self, item: &'a Item) -> Cow<'a, str> {
        if item.kind == ItemKind::Widget
            && item.title.is_empty()
            && item.widget.action() == Some(WidgetAction::DeckGo)
            && let Some(i) = self.deck_index(&item.widget.deck)
        {
            return self.deck_title(i).into();
        }
        item.display_title().into()
    }

    /// Makes room at place `at` of a deck for an item with the tag `shared`: the index in
    /// `items` to insert it at. Places outside of its part of the deck mean the nearest end.
    pub fn insert_index(&self, deck: &str, shared: SharedPlace, at: usize) -> usize {
        let view = self.deck_view(deck, true);
        let part = view.range(shared);
        let at = at.clamp(part.start, part.end);
        if at < part.end {
            view.items[at]
        } else if part.start < part.end {
            view.items[part.end - 1] + 1
        } else {
            self.items.len()
        }
    }

    /// Puts new items at place `at` of a deck. Returns the index of the first one.
    pub fn insert_into_deck(&mut self, deck: &str, at: usize, items: Vec<Item>) -> usize {
        let deck = match self.deck_index(deck) {
            Some(_) => deck.to_string(),
            None => self.deck_id(0).to_string(),
        };
        let to = self.insert_index(&deck, SharedPlace::No, at);
        let items = items.into_iter().map(|mut it| {
            it.put_into(SharedPlace::No, &deck);
            it
        });
        self.items.splice(to..to, items);
        to
    }

    /// Moves an item within its part of the shown deck. `at` counts the other items.
    pub fn move_in_deck(&mut self, item: usize, deck: &str, with_shared: bool, at: usize) {
        if item >= self.items.len() {
            return;
        }
        let moved = self.items.remove(item);
        let hidden = if with_shared { 0 } else { self.deck_view(deck, true).head };
        let to = self.insert_index(deck, moved.shared, at + hidden);
        self.items.insert(to, moved);
    }

    /// Gives an item another place: shared by all decks, or only in `deck`. It goes next to
    /// where it was. Returns its new index.
    pub fn place_item(&mut self, item: usize, shared: SharedPlace, deck: &str) -> usize {
        let Some(it) = self.items.get(item) else { return item };
        let same_deck = it.shared != SharedPlace::No || it.deck_id() == deck;
        if it.shared == shared && (shared != SharedPlace::No || same_deck) {
            return item;
        }
        if shared != SharedPlace::No && it.kind == ItemKind::ScrollBoundary {
            return item;
        }
        let from = it.shared;
        let mut moved = self.items.remove(item);
        moved.put_into(shared, deck);
        // The end of the start, the start of the end, and either side of what is between.
        let at = match (shared, from) {
            (SharedPlace::End, _) | (SharedPlace::No, SharedPlace::Start) => 0,
            _ => usize::MAX,
        };
        let to = self.insert_index(deck, shared, at);
        self.items.insert(to, moved);
        to
    }

    /// An independent copy of an item at the end of a deck. Returns its index.
    pub fn copy_item(&mut self, item: usize, deck: &str) -> Option<usize> {
        let mut copy = self.items.get(item)?.clone();
        copy.put_into(SharedPlace::No, deck);
        let to = self.insert_index(deck, SharedPlace::No, usize::MAX);
        self.items.insert(to, copy);
        Some(to)
    }

    /// Writes down the one deck that older files do not mention.
    fn list_decks(&mut self) {
        if self.decks.list.is_empty() {
            self.decks.list.push(Deck { id: MAIN_DECK.into(), ..Default::default() });
        }
    }

    /// An id that nothing refers to, not even a widget whose deck is gone.
    fn new_deck_id(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_millis() as u64);
        let used = |id: &str| {
            self.deck_index(id).is_some()
                || self
                    .items
                    .iter()
                    .flat_map(Item::with_children)
                    .any(|it| it.deck == id || it.widget.deck == id)
        };
        (now..).map(|n| format!("d{n:x}")).find(|id| !used(id)).unwrap_or_default()
    }

    /// Adds an empty deck behind `after` (or at the end) and returns its id.
    pub fn add_deck(&mut self, name: &str, after: Option<&str>) -> String {
        self.list_decks();
        let id = self.new_deck_id();
        let at = after.and_then(|id| self.deck_index(id)).map_or(self.decks.list.len(), |i| i + 1);
        self.decks.list.insert(at, Deck { id: id.clone(), name: plain(name), ..Default::default() });
        id
    }

    /// Adds a deck with copies of the items that belong to `from`. The shared ones are
    /// there anyway.
    pub fn duplicate_deck(&mut self, from: &str, name: &str) -> String {
        let id = self.add_deck(name, Some(from));
        let copies: Vec<Item> = self
            .deck_view(from, false)
            .items
            .iter()
            .map(|&i| {
                let mut copy = self.items[i].clone();
                copy.put_into(SharedPlace::No, &id);
                copy
            })
            .collect();
        self.items.extend(copies);
        id
    }

    pub fn rename_deck(&mut self, id: &str, name: &str) {
        self.list_decks();
        if let Some(d) = self.decks.list.iter_mut().find(|d| d.id == id) {
            d.name = name.into();
        }
        self.sanitize_decks();
    }

    pub fn move_deck(&mut self, from: usize, to: usize) {
        let list = &mut self.decks.list;
        if from < list.len() && to < list.len() {
            let deck = list.remove(from);
            list.insert(to, deck);
        }
    }

    /// Removes a deck with its own items. The last one stays. Widgets that go to it keep
    /// its id and do nothing until they get another one.
    pub fn remove_deck(&mut self, id: &str) -> bool {
        let Some(at) = self.deck_index(id).filter(|_| self.deck_count() > 1) else {
            return false;
        };
        self.items.retain(|it| it.shared != SharedPlace::No || it.deck_id() != id);
        self.decks.list.remove(at);
        true
    }

    /// Brings the decks and the items that refer to them into agreement. Nothing is lost:
    /// items of a deck that does not exist show up in the first one.
    pub fn sanitize_decks(&mut self) {
        let d = &mut self.decks;
        d.items_ms = d.items_ms.clamp(*MOTION_MS.start(), *MOTION_MS.end());
        d.dock_ms = d.dock_ms.clamp(*MOTION_MS.start(), *MOTION_MS.end());
        let mut seen: Vec<String> = Vec::new();
        d.list.retain(|deck| {
            let new = !deck.id.trim().is_empty() && !seen.contains(&deck.id);
            seen.push(deck.id.clone());
            new
        });
        // A single deck without anything of its own is what no list means.
        if let [only] = &d.list[..]
            && *only == (Deck { id: MAIN_DECK.into(), ..Default::default() })
        {
            d.list.clear();
        }
        let first = self.deck_id(0).to_string();
        for i in 0..self.items.len() {
            let item = &self.items[i];
            let shared = match item.kind {
                ItemKind::ScrollBoundary => SharedPlace::No,
                _ => item.shared,
            };
            let deck = match self.deck_index(item.deck_id()) {
                Some(_) => item.deck_id().to_string(),
                None => first.clone(),
            };
            self.items[i].put_into(shared, &deck);
            for child in &mut self.items[i].children {
                child.put_into(SharedPlace::No, MAIN_DECK);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Widget;

    fn item(title: &str, deck: &str, shared: SharedPlace) -> Item {
        let mut it = Item::shortcut(title, title);
        it.put_into(shared, deck);
        it
    }

    /// Two decks: S | a b | T and S | c d e | T, with the items mixed up in the file.
    fn two() -> (Config, String) {
        let mut cfg = Config { items: vec![Item::shortcut("a", "a")], ..Default::default() };
        let dev = cfg.add_deck("Dev", None);
        cfg.items.extend([
            item("c", &dev, SharedPlace::No),
            item("T", "", SharedPlace::End),
            item("b", MAIN_DECK, SharedPlace::No),
            item("d", &dev, SharedPlace::No),
            item("S", "", SharedPlace::Start),
            item("e", &dev, SharedPlace::No),
        ]);
        (cfg.sanitized(), dev)
    }

    fn shown(cfg: &Config, deck: &str) -> String {
        let view = cfg.deck_view(deck, true);
        let title = |&i: &usize| cfg.items[i].title.clone();
        let part = |s| view.items[view.range(s)].iter().map(title).collect::<String>();
        [part(SharedPlace::Start), part(SharedPlace::No), part(SharedPlace::End)].join("|")
    }

    fn reload(cfg: &Config) -> Config {
        Config::from_toml(&toml::to_string_pretty(cfg).unwrap()).unwrap()
    }

    #[test]
    fn older_files_are_one_deck_and_stay_as_they_are() {
        let old = "[[items]]\ntarget = 'b'\n[[items]]\nkind = 'separator'\n[[items]]\ntarget = 'a'\n";
        let cfg = Config::from_toml(old).unwrap();
        assert_eq!((cfg.deck_count(), cfg.deck_id(0)), (1, MAIN_DECK));
        assert_eq!(cfg.deck_view(MAIN_DECK, true).items, [0, 1, 2]);
        assert_eq!(cfg.deck_beside(MAIN_DECK, true), MAIN_DECK);
        let text = toml::to_string_pretty(&cfg).unwrap();
        for word in ["deck", "shared", "widget"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
        assert_eq!(cfg.decks.motion(), (DeckMotion::Slide, 220));
    }

    #[test]
    fn a_deck_shows_the_shared_items_around_its_own() {
        let (mut cfg, dev) = two();
        assert_eq!(shown(&cfg, MAIN_DECK), "S|ab|T");
        assert_eq!(shown(&cfg, &dev), "S|cde|T");
        let own = cfg.deck_view(&dev, false);
        assert_eq!((own.items.len(), own.head, own.tail), (3, 0, 3));
        assert_eq!(reload(&cfg), cfg);
        // Hiding them is a matter of the whole dock only and changes no item.
        cfg.decks.include_shared = false;
        assert!(cfg.decks.shows_shared());
        cfg.decks.scope = DeckScope::Dock;
        assert!(!cfg.decks.shows_shared());
    }

    #[test]
    fn items_move_within_their_part_only() {
        let (cfg, dev) = two();
        let find = |cfg: &Config, t: &str| cfg.items.iter().position(|i| i.title == t).unwrap();
        for (title, at, expected) in [
            ("c", 0, "S|cde|T"),
            ("c", 2, "S|dce|T"),
            ("c", 9, "S|dec|T"),
            ("e", 1, "S|ecd|T"),
            ("S", 4, "S|cde|T"),
            ("T", 0, "S|cde|T"),
        ] {
            let mut c = cfg.clone();
            c.move_in_deck(find(&c, title), &dev, true, at);
            assert_eq!(shown(&c, &dev), expected, "{title} to {at}");
            assert_eq!(shown(&c, MAIN_DECK), "S|ab|T");
        }
        // Without the shared items the places start at the deck's own ones.
        let mut c = cfg.clone();
        c.move_in_deck(find(&c, "e"), &dev, false, 0);
        assert_eq!(shown(&c, &dev), "S|ecd|T");
    }

    #[test]
    fn sharing_an_item_and_taking_it_back_keeps_one_of_it() {
        let (mut cfg, dev) = two();
        let find = |cfg: &Config, t: &str| cfg.items.iter().position(|i| i.title == t).unwrap();
        let c = find(&cfg, "c");
        let at = cfg.place_item(c, SharedPlace::Start, &dev);
        assert_eq!(cfg.items[at].title, "c");
        assert_eq!((shown(&cfg, MAIN_DECK), shown(&cfg, &dev)), ("Sc|ab|T".into(), "Sc|de|T".into()));
        let e = find(&cfg, "e");
        cfg.place_item(e, SharedPlace::End, &dev);
        assert_eq!(shown(&cfg, MAIN_DECK), "Sc|ab|eT");
        // Back into another deck than the one it came from.
        let c = find(&cfg, "c");
        cfg.place_item(c, SharedPlace::No, MAIN_DECK);
        let e = find(&cfg, "e");
        cfg.place_item(e, SharedPlace::No, MAIN_DECK);
        assert_eq!((shown(&cfg, MAIN_DECK), shown(&cfg, &dev)), ("S|cabe|T".into(), "S|d|T".into()));
        assert_eq!(cfg.items.len(), 7);
        assert_eq!(reload(&cfg), cfg);
    }

    #[test]
    fn copies_are_independent_and_shared_items_are_not_copied() {
        let (mut cfg, dev) = two();
        let copy = cfg.duplicate_deck(&dev, "Dev 2");
        assert_eq!(cfg.deck_index(&copy), Some(2));
        assert_eq!(shown(&cfg, &copy), "S|cde|T");
        assert_eq!(cfg.items.len(), 10);
        let first = cfg.deck_view(&copy, false).items[0];
        cfg.items[first].title = "x".into();
        assert_eq!((shown(&cfg, &dev), shown(&cfg, &copy)), ("S|cde|T".into(), "S|xde|T".into()));
        let s = cfg.deck_view(&dev, true).items[0];
        cfg.copy_item(s, MAIN_DECK);
        assert_eq!(shown(&cfg, MAIN_DECK), "S|abS|T");
    }

    #[test]
    fn empty_decks_and_parts_take_new_items() {
        let mut cfg = Config { items: vec![], ..Default::default() };
        let b = cfg.add_deck("", None);
        assert_eq!(cfg.deck_view(&b, true), DeckView::default());
        assert_eq!(cfg.insert_index(&b, SharedPlace::No, 3), 0);
        cfg.items.push(item("T", "", SharedPlace::End));
        let at = cfg.insert_index(&b, SharedPlace::No, 0);
        cfg.items.insert(at, item("x", &b, SharedPlace::No));
        assert_eq!((shown(&cfg, &b), shown(&cfg, MAIN_DECK)), ("|x|T".into(), "||T".into()));
    }

    #[test]
    fn a_removed_deck_takes_its_items_but_not_the_widgets_that_go_there() {
        let (mut cfg, dev) = two();
        let mut group = Item::group("G");
        group.children = vec![Item::widget(Widget { deck: dev.clone(), ..WidgetAction::DeckGo.into() })];
        cfg.items.extend([group, Item::widget(Widget { deck: dev.clone(), ..WidgetAction::DeckGo.into() })]);
        assert_eq!((cfg.deck_items(&dev), cfg.widgets_to(&dev)), (3, 2));
        assert_eq!(cfg.item_title(cfg.items.last().unwrap()), "Dev");
        cfg.rename_deck(&dev, "Code");
        cfg.move_deck(1, 0);
        assert_eq!(cfg.item_title(cfg.items.last().unwrap()), "Code");

        let before = cfg.clone();
        assert!(cfg.remove_deck(&dev));
        assert!(!cfg.remove_deck(MAIN_DECK), "the last one stays");
        assert_eq!(cfg.deck_after_loss(&before, &dev), MAIN_DECK);
        assert_eq!(shown(&cfg, MAIN_DECK), "S|abGT|T".replace("GT|", "G|").as_str());
        let cfg = reload(&cfg);
        assert_eq!(cfg.widgets_to(&dev), 2, "the lost target is remembered");
        assert_eq!(cfg.deck_index(&dev), None);
        // A new deck never takes over the id.
        let mut again = cfg.clone();
        assert_ne!(again.add_deck("Dev", None), dev);
        assert_eq!(again.item_title(again.items.last().unwrap()), WidgetAction::DeckGo.label());
    }

    #[test]
    fn after_the_shown_deck_is_gone_comes_the_next_or_else_the_previous_one() {
        let mut cfg = Config::default();
        let b = cfg.add_deck("B", None);
        let c = cfg.add_deck("C", None);
        for (gone, expected) in [(MAIN_DECK, &b), (&b, &c), (&c, &b)] {
            let mut now = cfg.clone();
            assert!(now.remove_deck(gone));
            assert_eq!(&now.deck_after_loss(&cfg, gone), expected);
        }
    }

    #[test]
    fn going_past_the_end_starts_over() {
        let mut cfg = Config::default();
        let b = cfg.add_deck("B", None);
        let c = cfg.add_deck("C", None);
        assert_eq!(cfg.deck_beside(MAIN_DECK, true), b);
        assert_eq!(cfg.deck_beside(&c, true), MAIN_DECK);
        assert_eq!(cfg.deck_beside(MAIN_DECK, false), c);
        assert_eq!(cfg.deck_beside("gone", true), b);
    }

    #[test]
    fn names_may_be_missing_or_equal() {
        let mut cfg = Config::default();
        cfg.rename_deck(MAIN_DECK, " Work\n");
        cfg.add_deck("Work", None);
        cfg.add_deck("  ", None);
        assert_eq!((0..3).map(|i| cfg.deck_title(i)).collect::<Vec<_>>()[..2], ["Work", "Work (2)"]);
        assert!(cfg.deck_title(2).ends_with(" 3"));
        assert!(cfg.deck_name_taken(0) && cfg.deck_name_taken(1) && !cfg.deck_name_taken(2));
    }

    #[test]
    fn broken_references_lose_no_item() {
        let text = r#"
            [[decks.list]]
            id = "x"
            [[decks.list]]
            id = "x"
            name = "twice"
            [[decks.list]]
            name = "no id"
            [[items]]
            target = "a"
            deck = "gone"
            [[items]]
            target = "b"
            [[items]]
            target = "c"
            deck = "x"
            shared = "sideways"
            [[items]]
            kind = "scrollboundary"
            shared = "start"
        "#;
        let cfg = Config::from_toml(text).unwrap();
        assert_eq!(cfg.deck_count(), 1);
        assert_eq!(cfg.deck_view("x", true).items, [0, 1, 2, 3]);
        assert_eq!(cfg.deck_view("x", true).head, 0);
    }

    #[test]
    fn unknown_motions_fall_back_for_their_own_scope() {
        let read = |text: &str| Config::from_toml(&format!("[decks]\n{text}\n")).unwrap().decks;
        for (text, items, dock) in [
            ("scope = 'dock'", (DeckMotion::Slide, 220), (DeckMotion::Revolver, 320)),
            (
                "items_motion = 'revolver'\ndock_motion = 'wave'",
                (DeckMotion::Slide, 220),
                (DeckMotion::Revolver, 320),
            ),
            (
                "items_motion = 'teleport'\nitems_ms = 'fast'\ndock_ms = 5000",
                (DeckMotion::Slide, 220),
                (DeckMotion::Revolver, 600),
            ),
            (
                "items_motion = 'flip'\nitems_ms = 1\ndock_motion = 'none'\ndock_ms = -4",
                (DeckMotion::Flip, 100),
                (DeckMotion::None, 320),
            ),
        ] {
            let decks = read(text);
            assert_eq!(decks.motion_for(DeckScope::Items), items, "{text}");
            assert_eq!(decks.motion_for(DeckScope::Dock), dock, "{text}");
        }
        assert_eq!(read("scope = 'world'").scope, DeckScope::Items);
        assert_eq!(read("wheel_key = 7").wheel_key, WheelKey::Shift);
        assert_eq!(read("scope = 'dock'").motion(), (DeckMotion::Revolver, 320));
    }

    #[test]
    fn both_scopes_remember_their_motion_after_restart() {
        for scope in DeckScope::ALL {
            for &motion in scope.motions() {
                let mut cfg = Config::default();
                cfg.decks.scope = scope;
                match scope {
                    DeckScope::Items => (cfg.decks.items_motion, cfg.decks.items_ms) = (motion, 480),
                    DeckScope::Dock => (cfg.decks.dock_motion, cfg.decks.dock_ms) = (motion, 110),
                }
                cfg.decks.include_shared = false;
                let back = reload(&cfg);
                assert_eq!(back, cfg);
                assert_eq!(back.decks.motion().0, motion);
                let other = if scope == DeckScope::Items { DeckScope::Dock } else { DeckScope::Items };
                assert_eq!(
                    back.decks.motion_for(other),
                    (other.default_motion(), other.default_ms())
                );
            }
            assert_eq!(scope.motions().len(), 7);
        }
    }
}
