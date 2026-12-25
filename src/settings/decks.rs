//! The deck the window works on, and changes to the decks that can be taken back.
//!
//! Choosing a deck here does not change what the dock shows, and changing decks in the dock
//! does not change what is edited here.

use super::SettingsApp;
use crate::config::{Config, Deck, DeckView, Item, SharedPlace};
use crate::i18n::{is_ja, tr};

const MAX_STEPS: usize = 20;

/// All that a change of the decks can touch.
#[derive(Clone, PartialEq, Debug)]
struct Snapshot {
    list: Vec<Deck>,
    items: Vec<Item>,
}

impl Snapshot {
    fn of(cfg: &Config) -> Self {
        Self { list: cfg.decks.list.clone(), items: cfg.items.clone() }
    }

    fn is(&self, cfg: &Config) -> bool {
        self.list == cfg.decks.list && self.items == cfg.items
    }

    fn restore(&self, cfg: &mut Config) {
        cfg.decks.list.clone_from(&self.list);
        cfg.items.clone_from(&self.items);
    }
}

struct Step {
    what: String,
    before: Snapshot,
    after: Snapshot,
}

impl Step {
    /// The deck that this step removed, while it is still gone.
    fn lost(&self, cfg: &Config) -> Option<(usize, &Deck)> {
        // Fewer decks than before: the list of a single plain deck is empty.
        if self.before.list.len() <= self.after.list.len().max(1) {
            return None;
        }
        let gone = |d: &Deck| {
            !self.after.list.iter().any(|a| a.id == d.id) && cfg.deck_index(&d.id).is_none()
        };
        self.before.list.iter().enumerate().find(|(_, d)| gone(d))
    }

    /// Brings the removed deck back into a configuration that has changed since then.
    fn revive(&self, cfg: &mut Config) {
        let Some((at, deck)) = self.lost(cfg) else { return };
        if cfg.decks.list.is_empty() {
            let only = Deck { id: cfg.deck_id(0).to_string(), ..Default::default() };
            cfg.decks.list.push(only);
        }
        let own = |it: &&Item| it.shared == SharedPlace::No && it.deck_id() == deck.id;
        cfg.items.extend(self.before.items.iter().filter(own).cloned());
        cfg.decks.list.insert(at.min(cfg.decks.list.len()), deck.clone());
    }
}

/// Changes to the decks, newest last. Editing items is no part of it. A change that does
/// not fit what is there now is passed over, but a removed deck can always come back.
#[derive(Default)]
pub(super) struct DeckHistory {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl DeckHistory {
    fn note(&mut self, what: String, before: Snapshot, cfg: &Config) {
        if before.is(cfg) {
            return;
        }
        self.undone.clear();
        self.done.push(Step { what, before, after: Snapshot::of(cfg) });
        if self.done.len() > MAX_STEPS {
            self.done.remove(0);
        }
    }

    fn next_undo(&self, cfg: &Config) -> Option<usize> {
        self.done.iter().rposition(|s| s.after.is(cfg) || s.lost(cfg).is_some())
    }

    /// What `undo` and `redo` would do now.
    pub(super) fn offers(&self, cfg: &Config) -> (Option<&str>, Option<&str>) {
        let undo = self.next_undo(cfg).map(|i| self.done[i].what.as_str());
        let redo = self.undone.last().filter(|s| s.before.is(cfg)).map(|s| s.what.as_str());
        (undo, redo)
    }

    fn undo(&mut self, cfg: &mut Config) -> Option<String> {
        let at = self.next_undo(cfg)?;
        self.done.truncate(at + 1);
        let step = self.done.pop()?;
        let what = step.what.clone();
        if step.after.is(cfg) {
            step.before.restore(cfg);
            self.undone.push(step);
        } else {
            step.revive(cfg);
            self.undone.clear();
        }
        Some(what)
    }

    fn redo(&mut self, cfg: &mut Config) -> Option<String> {
        self.undone.last().filter(|s| s.before.is(cfg))?;
        let step = self.undone.pop()?;
        step.after.restore(cfg);
        let what = step.what.clone();
        self.done.push(step);
        Some(what)
    }
}

/// `name` in quotation marks, for use inside a sentence.
pub(super) fn quoted(name: &str) -> String {
    if is_ja() { format!("「{name}」") } else { format!("\"{name}\"") }
}

impl SettingsApp {
    /// The items of the edited deck with the shared ones, as indices into `cfg.items`.
    /// "Places" are positions in this view.
    pub(super) fn view(&self) -> DeckView {
        self.cfg.deck_view(&self.deck, true)
    }

    pub(super) fn deck_name(&self) -> String {
        self.cfg.deck_title(self.cfg.deck_index(&self.deck).unwrap_or(0))
    }

    pub(super) fn selected_place(&self) -> Option<usize> {
        self.selected.and_then(|i| self.view().place_of(i))
    }

    /// Edits another deck from now on.
    pub(super) fn edit_deck(&mut self, id: &str) {
        if self.deck != id && self.cfg.deck_index(id).is_some() {
            self.deck = id.to_string();
            self.select_first();
        }
    }

    pub(super) fn select_first(&mut self) {
        let view = self.view();
        self.selected = view.items.get(view.head).or(view.items.first()).copied();
        self.selected_child = None;
    }

    /// After a change: goes on with a deck that exists, and with an item that it shows.
    /// `place` is where the selected item was.
    pub(super) fn settle_deck(&mut self, before: &Config, place: Option<usize>) {
        if self.cfg.deck_index(&self.deck).is_none() {
            self.deck = self.cfg.deck_after_loss(before, &self.deck);
            self.select_first();
            return;
        }
        let view = self.view();
        let same = |i: usize| before.items.get(i) == self.cfg.items.get(i);
        if self.selected.is_some_and(|i| view.place_of(i).is_some() && same(i)) {
            return;
        }
        let last = view.items.len().checked_sub(1);
        self.selected = last.map(|last| view.items[place.unwrap_or(0).min(last)]);
        self.selected_child = None;
    }

    /// Changes the decks in a way that can be taken back.
    pub(super) fn change_decks(&mut self, what: String, change: impl FnOnce(&mut Config)) {
        let before = self.cfg.clone();
        let place = self.selected_place();
        change(&mut self.cfg);
        self.cfg.sanitize_decks();
        self.deck_history.note(what, Snapshot::of(&before), &self.cfg);
        self.settle_deck(&before, place);
    }

    pub(super) fn undo_decks(&mut self, redo: bool) {
        let before = self.cfg.clone();
        let place = self.selected_place();
        let history = &mut self.deck_history;
        let what = if redo { history.redo(&mut self.cfg) } else { history.undo(&mut self.cfg) };
        let Some(what) = what else { return };
        self.cfg.sanitize_decks();
        self.settle_deck(&before, place);
        let done = if redo { tr("Redone", "やり直しました") } else { tr("Undone", "元に戻しました") };
        self.set_status(format!("{done}: {what}"));
    }

    /// Adds an empty deck behind the edited one and goes on with it.
    pub(super) fn add_deck(&mut self) {
        let after = self.deck.clone();
        let mut id = String::new();
        let what = tr("Create a deck", "デッキの作成").to_string();
        self.change_decks(what, |cfg| id = cfg.add_deck("", Some(&after)));
        self.edit_deck(&id);
    }

    pub(super) fn duplicate_deck(&mut self, id: &str) {
        let Some(at) = self.cfg.deck_index(id) else { return };
        let title = self.cfg.deck_title(at);
        let (name, what) = if is_ja() {
            (format!("{title} のコピー"), format!("{}の複製", quoted(&title)))
        } else {
            (format!("{title} copy"), format!("Duplicate {}", quoted(&title)))
        };
        let mut copy = String::new();
        self.change_decks(what, |cfg| copy = cfg.duplicate_deck(id, &name));
        self.edit_deck(&copy);
    }

    pub(super) fn remove_deck(&mut self, id: &str) {
        let Some(at) = self.cfg.deck_index(id) else { return };
        let title = quoted(&self.cfg.deck_title(at));
        let what = if is_ja() { format!("{title}の削除") } else { format!("Delete {title}") };
        self.change_decks(what, |cfg| {
            cfg.remove_deck(id);
        });
        self.set_status(if is_ja() {
            format!("{title}を削除しました。「デッキ」タブの「元に戻す」で復元できます。")
        } else {
            format!("Deleted {title}. Undo on the Decks tab brings it back.")
        });
    }

    /// Moves the item at `place` of the edited deck in front of the one at `to`. What is
    /// shared stays shared, and what is not stays in its deck.
    pub(super) fn move_place(&mut self, place: usize, to: usize) {
        let view = self.view();
        let Some(&item) = view.items.get(place) else { return };
        let to = if to > place { to - 1 } else { to };
        let part = view.range(self.cfg.items[item].shared);
        let now = to.clamp(part.start, part.end - 1);
        self.cfg.move_in_deck(item, &self.deck, true, to);
        self.selected = self.view().items.get(now).copied();
        self.selected_child = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Widget, WidgetAction};

    /// Two decks: a b and c d, with a shared item and a widget that goes to the second.
    fn two() -> (Config, String) {
        let mut cfg = Config {
            items: vec![Item::shortcut("a", "a"), Item::shortcut("b", "b")],
            ..Config::default()
        };
        let dev = cfg.add_deck("Dev", None);
        cfg.insert_into_deck(&dev, 0, vec![Item::shortcut("c", "c"), Item::shortcut("d", "d")]);
        let goes = Widget { deck: dev.clone(), ..WidgetAction::DeckGo.into() };
        cfg.items.push(Item::widget(goes));
        let shared = Item { shared: SharedPlace::End, ..Item::shortcut("s", "s") };
        cfg.items.push(shared);
        cfg.sanitize_decks();
        (cfg, dev)
    }

    fn change(history: &mut DeckHistory, cfg: &mut Config, what: &str, f: impl FnOnce(&mut Config)) {
        let before = Snapshot::of(cfg);
        f(cfg);
        cfg.sanitize_decks();
        history.note(what.into(), before, cfg);
    }

    fn titles(cfg: &Config, deck: &str) -> String {
        cfg.deck_view(deck, true).items.iter().map(|&i| cfg.items[i].title.clone()).collect()
    }

    #[test]
    fn a_removed_deck_comes_back_as_it_was() {
        let (mut cfg, dev) = two();
        let original = cfg.clone();
        let mut history = DeckHistory::default();
        change(&mut history, &mut cfg, "remove", |c| {
            assert!(c.remove_deck(&dev));
        });
        let removed = cfg.clone();
        assert!(!cfg.widget_ready(&cfg.items[2]));
        assert_eq!(history.offers(&cfg), (Some("remove"), None));
        assert_eq!(history.undo(&mut cfg).as_deref(), Some("remove"));
        assert_eq!(cfg, original);
        assert!(cfg.items.iter().all(|it| cfg.widget_ready(it)));
        assert_eq!(history.redo(&mut cfg).as_deref(), Some("remove"));
        assert_eq!(cfg, removed);
        assert_eq!(history.redo(&mut cfg), None);
    }

    #[test]
    fn a_removed_deck_comes_back_after_other_edits_too() {
        let (mut cfg, dev) = two();
        let mut history = DeckHistory::default();
        change(&mut history, &mut cfg, "remove", |c| {
            c.remove_deck(&dev);
        });
        change(&mut history, &mut cfg, "rename", |c| c.rename_deck(crate::config::MAIN_DECK, "Home"));
        cfg.items[0].title = "A".into();
        cfg.items.push(Item::shortcut("n", "n"));
        // The new name cannot be told from the edits that followed. They all stay.
        assert_eq!(history.offers(&cfg), (Some("remove"), None));
        history.undo(&mut cfg);
        cfg.sanitize_decks();
        assert_eq!((cfg.deck_index(&dev), cfg.deck_title(0)), (Some(1), "Home".into()));
        assert_eq!(titles(&cfg, &dev), "cds");
        assert_eq!(titles(&cfg, crate::config::MAIN_DECK), "Abns");
        assert_eq!(history.offers(&cfg), (None, None), "nothing is brought back twice");
    }

    #[test]
    fn the_first_deck_can_go_and_come_back() {
        let (mut cfg, dev) = two();
        let original = cfg.clone();
        let mut history = DeckHistory::default();
        change(&mut history, &mut cfg, "remove", |c| {
            c.remove_deck(crate::config::MAIN_DECK);
        });
        assert_eq!((cfg.deck_count(), cfg.deck_id(0)), (1, dev.as_str()));
        assert!(!cfg.remove_deck(&dev), "one stays");
        cfg.items[0].args = "x".into();
        history.undo(&mut cfg);
        cfg.sanitize_decks();
        assert_eq!(titles(&cfg, crate::config::MAIN_DECK), titles(&original, crate::config::MAIN_DECK));
        assert_eq!(cfg.deck_index(crate::config::MAIN_DECK), Some(0));
        assert_eq!(cfg.items.len(), original.items.len());
    }

    #[test]
    fn a_change_that_no_longer_fits_is_not_offered() {
        let (mut cfg, dev) = two();
        let mut history = DeckHistory::default();
        change(&mut history, &mut cfg, "order", |c| c.move_deck(0, 1));
        change(&mut history, &mut cfg, "nothing", |c| c.rename_deck(&dev, "Dev"));
        assert_eq!(history.offers(&cfg), (Some("order"), None), "no change, no step");
        let moved = cfg.clone();
        cfg.items[0].title = "changed".into();
        assert_eq!(history.offers(&cfg), (None, None));
        assert_eq!(history.undo(&mut cfg), None);
        cfg = moved;
        assert_eq!(history.undo(&mut cfg).as_deref(), Some("order"));
        assert_eq!(cfg.deck_index(&dev), Some(1));
        // A redo is given up as soon as something else is done.
        change(&mut history, &mut cfg, "new", |c| {
            c.add_deck("New", None);
        });
        assert_eq!(history.offers(&cfg), (Some("new"), None));
    }
}
