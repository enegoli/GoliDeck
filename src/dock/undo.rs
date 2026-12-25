//! Session-only registration history, never file operations. Each entry holds
//! only one side of the changed span; the other side comes from the live list.
use std::mem::size_of_val;
use std::ops::Range;

use crate::config::Item;

const MAX_EDITS: usize = 16;
const SPAN_BUDGET: usize =
    1024 * 1024 - size_of::<ItemHistory>() - MAX_EDITS * size_of::<ItemEdit>();

#[derive(Clone, Copy)]
pub(super) enum ItemChange {
    Edit,
    Undo,
    Redo,
    External,
}

impl ItemChange {
    /// A merge may return the requested list because another writer already
    /// saved it. Treat that like any other reload, not a step in our history.
    pub(super) fn saved(self, wrote_items: bool) -> Self {
        if wrote_items { self } else { Self::External }
    }
}

#[derive(Default)]
pub(super) struct ItemHistory {
    edits: Vec<ItemEdit>,
    // Entries before the cursor undo; entries from the cursor onward redo.
    cursor: usize,
}

impl ItemHistory {
    /// Preparing a save doesn't move the cursor or discard a redo branch.
    pub(super) fn next(&self, change: ItemChange) -> Option<&ItemEdit> {
        match change {
            ItemChange::Undo => self.edits.get(self.cursor.checked_sub(1)?),
            ItemChange::Redo => self.edits.get(self.cursor),
            ItemChange::Edit | ItemChange::External => None,
        }
    }

    /// Forgets all steps: they no longer fit the decks.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Called only when installing a configuration. A skipped step would leave
    /// all earlier ranges relative to the wrong list, so it is a history barrier.
    pub(super) fn observe(&mut self, before: &[Item], after: &[Item], change: ItemChange) -> bool {
        if before == after {
            return false;
        }
        match change {
            ItemChange::External => *self = Self::default(),
            ItemChange::Edit => {
                let Some(edit) = ItemEdit::between(before, after) else {
                    *self = Self::default();
                    return true;
                };
                self.edits.truncate(self.cursor);
                let mut bytes = self.edits.iter().map(|e| e.bytes).sum::<usize>() + edit.bytes;
                while self.edits.len() >= MAX_EDITS || bytes > SPAN_BUDGET {
                    bytes -= self.edits.remove(0).bytes;
                }
                self.edits.push(edit);
                self.cursor = self.edits.len();
            }
            ItemChange::Undo => {
                self.cursor -= 1;
                self.edits[self.cursor].reverse(before);
            }
            ItemChange::Redo => {
                self.edits[self.cursor].reverse(before);
                self.cursor += 1;
            }
        }
        true
    }
}

/// Estimate tightly cloned Vec and String payloads (not allocator overhead
/// or transient save buffers). Item includes the inline style and Vec headers.
fn clone_bytes(items: &[Item]) -> usize {
    let mut bytes = size_of_val(items);
    for item in items {
        bytes += item.title.len()
            + item.target.len()
            + item.args.len()
            + item.description.len()
            + item.shortcut_note.len()
            + item.workdir.len()
            + item.icon.len()
            + item.icon2.len()
            + item.browser.len()
            + item.folder.extensions.len()
            + item.deck.len()
            + item.widget.action.len()
            + item.widget.deck.len()
            + clone_bytes(&item.children);
        if let Some(style) = &item.style {
            bytes += style.bg_color.len()
                + style.bg_color2.len()
                + style.border_color.len()
                + style.color.len();
        }
    }
    bytes
}

pub(super) struct ItemEdit {
    range: Range<usize>,
    previous: Vec<Item>,
    bytes: usize,
}

impl ItemEdit {
    fn between(before: &[Item], after: &[Item]) -> Option<Self> {
        let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
        if start == before.len() && start == after.len() {
            return None;
        }
        let tail = before[start..]
            .iter()
            .rev()
            .zip(after[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let range = start..after.len() - tail;
        let previous = &before[start..before.len() - tail];
        // Reserve the larger side before cloning, so reversing a large addition
        // never evicts another step or overflows the shared undo/redo budget.
        let bytes = clone_bytes(previous).max(clone_bytes(&after[range.clone()]));
        (bytes <= SPAN_BUDGET).then(|| Self {
            range,
            previous: previous.to_vec(),
            bytes,
        })
    }

    /// The first index that the step changes.
    pub(super) fn start(&self) -> usize {
        self.range.start
    }

    pub(super) fn apply(&self, items: &mut Vec<Item>) {
        items.splice(self.range.clone(), self.previous.iter().cloned());
    }

    fn reverse(&mut self, before: &[Item]) {
        let removed = &before[self.range.clone()];
        self.range.end = self.range.start + self.previous.len();
        self.previous = removed.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ItemChange::{Edit, External, Redo, Undo};

    fn save(history: &mut ItemHistory, items: &mut Vec<Item>, next: Vec<Item>, change: ItemChange) {
        history.observe(items, &next, change);
        *items = next;
    }

    fn replay(history: &mut ItemHistory, items: &mut Vec<Item>, change: ItemChange) {
        let mut proposed = items.clone();
        history.next(change).unwrap().apply(&mut proposed);
        save(history, items, proposed, change);
    }

    #[test]
    fn multistep_replays_groups_duplicates_and_last_removal() {
        let a = Item::shortcut("日本語", "one");
        let mut group = Item::group("Group");
        group.children.push(a.clone());
        let states = [
            vec![a.clone(), a.clone(), Item::group("Group")],
            vec![a.clone(), group.clone()],
            vec![group.clone(), a],
            vec![group],
            vec![],
        ];
        let mut history = ItemHistory::default();
        let mut items = states[0].clone();
        for state in &states[1..] {
            save(&mut history, &mut items, state.clone(), Edit);
        }
        assert!(history.next(Redo).is_none());
        for state in states[..4].iter().rev() {
            replay(&mut history, &mut items, Undo);
            assert_eq!(&items, state);
            assert!(history.next(Redo).is_some());
        }
        assert!(history.next(Undo).is_none());
        for state in &states[1..] {
            replay(&mut history, &mut items, Redo);
            assert_eq!(&items, state);
            assert!(history.next(Undo).is_some());
        }
        assert!(history.next(Redo).is_none());
    }

    #[test]
    fn failed_and_noop_edits_keep_both_directions_until_a_saved_branch() {
        let mut history = ItemHistory::default();
        let mut items = vec![];
        let a = vec![Item::group("A")];
        let b = vec![Item::group("B")];
        let c = vec![Item::group("C")];
        save(&mut history, &mut items, a.clone(), Edit);
        save(&mut history, &mut items, b.clone(), Edit);
        replay(&mut history, &mut items, Undo);
        // Failed writes discard the proposal, without installing a configuration.
        for (change, expected) in [(Undo, vec![]), (Redo, b.clone())] {
            let mut proposal = items.clone();
            history.next(change).unwrap().apply(&mut proposal);
            assert_eq!(proposal, expected);
        }
        save(&mut history, &mut items, a.clone(), External);
        save(&mut history, &mut items, a.clone(), Edit);
        replay(&mut history, &mut items, Redo);
        assert_eq!(items, b);
        replay(&mut history, &mut items, Undo);
        save(&mut history, &mut items, c.clone(), Edit);
        assert!(history.next(Redo).is_none());
        replay(&mut history, &mut items, Undo);
        assert_eq!(items, a);
        replay(&mut history, &mut items, Undo);
        assert!(items.is_empty());
        replay(&mut history, &mut items, Redo);
        replay(&mut history, &mut items, Redo);
        assert_eq!(items, c);
    }

    #[test]
    fn external_list_changes_invalidate_both_directions() {
        let mut history = ItemHistory::default();
        let mut items = vec![];
        save(&mut history, &mut items, vec![Item::group("A")], Edit);
        save(&mut history, &mut items, vec![], Edit);
        replay(&mut history, &mut items, Undo);
        assert!(history.next(Undo).is_some() && history.next(Redo).is_some());
        save(
            &mut history,
            &mut items,
            vec![Item::group("renamed")],
            External,
        );
        assert!(history.next(Undo).is_none() && history.next(Redo).is_none());
    }

    #[test]
    fn matching_another_writers_save_does_not_advance_history() {
        let mut history = ItemHistory::default();
        let mut items = vec![];
        save(&mut history, &mut items, vec![Item::group("A")], Edit);
        save(&mut history, &mut items, vec![], Edit);
        let mut already_saved = items.clone();
        history.next(Undo).unwrap().apply(&mut already_saved);
        save(&mut history, &mut items, already_saved, Undo.saved(false));
        assert_eq!(items, [Item::group("A")]);
        assert!(history.next(Undo).is_none() && history.next(Redo).is_none());
    }

    #[test]
    fn history_evicts_oldest_by_depth_and_shared_heap_budget() {
        for (count, retained, bytes) in [(20, 16, 1), (4, 2, 400 * 1024)] {
            let mut history = ItemHistory::default();
            let mut items = vec![];
            for i in 0..count {
                let mut next = items.clone();
                next.push(Item::shortcut(i.to_string(), "x".repeat(bytes)));
                save(&mut history, &mut items, next, Edit);
            }
            for remaining in (count - retained..count).rev() {
                replay(&mut history, &mut items, Undo);
                assert_eq!(items.len(), remaining);
            }
            assert!(history.next(Undo).is_none());
            for _ in 0..retained {
                replay(&mut history, &mut items, Redo);
            }
            assert_eq!(items.len(), count);
            assert!(history.next(Redo).is_none());
        }
    }

    #[test]
    fn oversized_group_heap_is_rejected_in_both_directions() {
        let mut group = Item::group("Group");
        let mut child = Item::shortcut("子", "example");
        child.browser = "x".repeat(512 * 1024);
        child.style = Some(crate::config::IconStyle {
            border_color: "y".repeat(512 * 1024),
            ..Default::default()
        });
        group.children.push(child);
        let items = [group];
        assert!(ItemEdit::between(&items, &[]).is_none());
        assert!(ItemEdit::between(&[], &items).is_none());
        let mut history = ItemHistory::default();
        let mut current = vec![];
        save(&mut history, &mut current, vec![Item::group("A")], Edit);
        save(&mut history, &mut current, vec![], Edit);
        replay(&mut history, &mut current, Undo);
        save(&mut history, &mut current, Vec::from(items), Edit);
        assert!(history.next(Undo).is_none() && history.next(Redo).is_none());
    }

    #[test]
    fn stack_filters_count_toward_the_budget() {
        let mut stack = Item::group("Stack");
        stack.folder.extensions = "x".repeat(SPAN_BUDGET);
        assert!(ItemEdit::between(&[], &[stack]).is_none());
    }

    #[test]
    fn replay_every_single_item_move_in_both_directions() {
        let original: Vec<_> = ["A", "B", "C", "D"]
            .into_iter()
            .map(|name| Item::shortcut(name, name))
            .collect();
        for from in 0..original.len() {
            for to in 0..original.len() {
                let mut history = ItemHistory::default();
                let mut items = original.clone();
                let mut reordered = original.clone();
                let moved = reordered.remove(from);
                reordered.insert(to, moved);
                save(&mut history, &mut items, reordered.clone(), Edit);
                if from == to {
                    assert!(history.next(Undo).is_none());
                    continue;
                }
                replay(&mut history, &mut items, Undo);
                assert_eq!(items, original, "undo {from} -> {to}");
                replay(&mut history, &mut items, Redo);
                assert_eq!(items, reordered, "redo {from} -> {to}");
            }
        }
    }

    #[test]
    fn undo_and_redo_preserve_order_groups_and_duplicate_items() {
        let a = Item::shortcut("日本語", r"C:\example\one.txt");
        let mut group = Item::group("Group");
        group.children.push(a.clone());
        let original = vec![a.clone(), a.clone(), group.clone()];
        let mut moved = group.clone();
        moved.children.push(a.clone());
        for edited in [
            vec![a.clone(), a.clone()],
            vec![a.clone(), group.clone()],
            vec![group.clone(), a.clone(), a.clone()],
            vec![a.clone(), moved],
            vec![a.clone(), a.clone(), Item::group("Group")],
            vec![],
            vec![a.clone(), a.clone(), group.clone(), a.clone(), a.clone()],
        ] {
            let undo = ItemEdit::between(&original, &edited).unwrap();
            let mut items = edited.clone();
            undo.apply(&mut items);
            assert_eq!(items, original);
            let redo = ItemEdit::between(&edited, &items).unwrap();
            redo.apply(&mut items);
            assert_eq!(items, edited);
        }
        assert!(ItemEdit::between(&original, &original).is_none());
        assert_eq!(
            ItemEdit::between(&original, &original[..2])
                .unwrap()
                .previous,
            [group]
        );
    }
}
