//! One reversible registration edit, not a file operation. Keep only the
//! changed span (one item for a deletion); the live list is the other side.
use std::ops::Range;

use crate::config::Item;

pub(crate) struct ItemEdit {
    range: Range<usize>,
    previous: Vec<Item>,
    pub(crate) redo: bool,
}

impl ItemEdit {
    pub(crate) fn between(before: &[Item], after: &[Item], redo: bool) -> Option<Self> {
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
        Some(Self {
            range: start..after.len() - tail,
            previous: before[start..before.len() - tail].to_vec(),
            redo,
        })
    }

    /// The owner discards the edit on every intervening list change.
    pub(crate) fn apply(&self, items: &mut Vec<Item>) {
        items.splice(self.range.clone(), self.previous.iter().cloned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let undo = ItemEdit::between(&original, &edited, false).unwrap();
            let mut items = edited.clone();
            undo.apply(&mut items);
            assert_eq!(items, original);
            let redo = ItemEdit::between(&edited, &items, true).unwrap();
            redo.apply(&mut items);
            assert_eq!(items, edited);
        }
        assert!(ItemEdit::between(&original, &original, false).is_none());
        assert_eq!(
            ItemEdit::between(&original, &original[..2], false)
                .unwrap()
                .previous,
            [group]
        );
    }
}
