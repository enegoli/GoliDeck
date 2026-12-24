//! What an open stack shows: the current folder, the entries that match, the selection and
//! the way back. Knows nothing about windows or drawing.

use std::path::PathBuf;

use golideck_core::stack::{Filter, Place, Query, Trail, select};

use super::Entry;
use super::folder::{self, Listing, Trouble};
use super::keys::Key;
use crate::config::{FolderOptions, Item};
use crate::i18n::tr;

/// Entries of a folder shown at first, and added by "Show more".
pub(super) const PAGE: usize = 150;

/// What an entry is, wherever it moves to when the list changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Id {
    /// Index in the children of a group.
    Child(usize),
    /// Name in the current folder.
    Name(String),
}

enum Content {
    Loading,
    Ready(Listing),
    Failed(Trouble),
}

/// Why there is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    EmptyGroup,
    Loading,
    Denied,
    Unavailable,
    /// Reading stopped before the first entry.
    Unread,
    EmptyFolder,
    /// The saved conditions of the stack leave nothing.
    Filtered,
    NoHit,
    /// Nothing found, but not everything was read.
    NoHitSoFar,
}

impl Notice {
    pub fn text(self) -> &'static str {
        match self {
            Notice::EmptyGroup => tr(
                "Empty group (drop items here to add)",
                "空のグループです（アイテムをドロップすると追加できます）",
            ),
            Notice::Loading => tr("Loading...", "読み込み中..."),
            Notice::Denied => tr(
                "No permission to open this folder",
                "このフォルダを開く権限がありません",
            ),
            Notice::Unavailable => tr("Folder unavailable", "フォルダにアクセスできません"),
            Notice::Unread => tr(
                "The folder could not be read completely",
                "フォルダを最後まで読み込めませんでした",
            ),
            Notice::EmptyFolder => tr("Folder is empty", "フォルダは空です"),
            Notice::Filtered => tr(
                "No items match the conditions of this stack",
                "スタックの表示条件に一致する項目はありません",
            ),
            Notice::NoHit => tr("No matching items", "条件に一致する項目はありません"),
            Notice::NoHitSoFar => tr(
                "No match so far (only part of the folder was read)",
                "読み込めた範囲には一致する項目がありません（一部のみ確認）",
            ),
        }
    }
}

struct Folder {
    root: PathBuf,
    options: FolderOptions,
    trail: Trail,
    content: Content,
    /// The request whose result is awaited. Any other result is outdated.
    ticket: u64,
    limit: usize,
    /// Text in the search field while it is open. Never saved or logged.
    query: Option<String>,
    /// Scroll position, selection and limit from before the search.
    before_search: Option<(usize, Option<Id>, usize)>,
    /// The saved conditions are lifted until the popup closes.
    everything: bool,
}

impl Folder {
    fn filter(&self) -> Filter {
        if self.everything {
            Filter::everything()
        } else {
            Filter::new(&self.options)
        }
    }

    fn dir(&self) -> PathBuf {
        let mut dir = self.root.clone();
        dir.extend(self.trail.path());
        dir
    }
}

pub(crate) struct Browse {
    /// The entries shown, in order. Only the first `PAGE` (or more on request) of a folder.
    pub entries: Vec<Entry>,
    /// How many entries match, shown or not.
    total: usize,
    /// The same without the search.
    unsearched: usize,
    pub selected: Option<Id>,
    /// First visible row, and entries per row.
    pub scroll: usize,
    pub cols: usize,
    /// Scroll to the selection when the list is laid out next.
    pub reveal: bool,
    /// Select the first entry once the folder is loaded (it was opened with the keyboard).
    select_first: bool,
    folder: Option<Folder>,
}

impl Browse {
    pub fn new(stack: &Item) -> Self {
        let folder = stack.is_folder_stack().then(|| Folder {
            root: folder::folder_of(stack),
            options: stack.folder.clone(),
            trail: Trail::default(),
            content: Content::Loading,
            ticket: 0,
            limit: PAGE,
            query: None,
            before_search: None,
            everything: false,
        });
        let entries = if folder.is_none() {
            super::group_entries(stack, usize::MAX)
        } else {
            Vec::new()
        };
        Self {
            total: entries.len(),
            unsearched: entries.len(),
            entries,
            selected: None,
            scroll: 0,
            cols: 1,
            reveal: false,
            select_first: false,
            folder,
        }
    }

    // --- The current folder ---

    pub fn is_folder(&self) -> bool {
        self.folder.is_some()
    }

    /// The folder shown right now (None for a group).
    pub fn dir(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(Folder::dir)
    }

    /// Levels below the registered folder.
    pub fn depth(&self) -> usize {
        self.folder.as_ref().map_or(0, |f| f.trail.path().len())
    }

    /// Names of the folders below the registered one.
    pub fn path(&self) -> &[String] {
        self.folder.as_ref().map_or(&[], |f| f.trail.path())
    }

    /// Subfolders open inside the popup.
    pub fn navigates(&self) -> bool {
        self.folder.as_ref().is_some_and(|f| f.options.navigate)
    }

    pub fn can_go_back(&self) -> bool {
        self.folder.as_ref().is_some_and(|f| f.trail.can_go_back())
    }

    pub fn columns(&self) -> (bool, bool) {
        self.folder
            .as_ref()
            .map_or((false, false), |f| (f.options.show_modified, f.options.show_size))
    }

    // --- Contents ---

    pub fn await_ticket(&mut self, ticket: u64) {
        if let Some(f) = &mut self.folder {
            f.ticket = ticket;
        }
    }

    pub fn awaits(&self, ticket: u64) -> bool {
        self.folder.as_ref().is_some_and(|f| f.ticket == ticket)
    }

    pub fn is_loaded(&self) -> bool {
        self.folder
            .as_ref()
            .is_none_or(|f| matches!(f.content, Content::Ready(_)))
    }

    /// Takes a new listing of the current folder. The selection and the first visible
    /// entry stay where they are, whatever was added or removed.
    pub fn apply(&mut self, result: Result<Listing, Trouble>) {
        let first = self.entries.get(self.scroll * self.cols).map(Entry::id);
        let Some(f) = &mut self.folder else { return };
        let refresh = matches!(f.content, Content::Ready(_));
        f.content = match result {
            Ok(listing) => Content::Ready(listing),
            Err(trouble) => Content::Failed(trouble),
        };
        self.rebuild();
        if refresh
            && self.scroll > 0
            && let Some(i) = first.and_then(|id| self.index_of(&id))
        {
            self.scroll = i / self.cols;
        }
        if self.is_loaded() && std::mem::take(&mut self.select_first) && self.selected.is_none() {
            self.select(0);
        }
    }

    /// Frees the listing: the popup is closing.
    pub fn release(&mut self) {
        if let Some(f) = &mut self.folder {
            f.content = Content::Loading;
            f.ticket = 0;
            f.query = None;
        }
    }

    fn rebuild(&mut self) {
        let Some(f) = &self.folder else { return };
        let Content::Ready(listing) = &f.content else {
            self.entries.clear();
            (self.total, self.unsearched) = (0, 0);
            return;
        };
        let filter = f.filter();
        let query = Query::new(f.query.as_deref().unwrap_or(""));
        let (shown, total) = select(&listing.rows, &f.options, &filter, &query, f.limit);
        self.total = total;
        self.unsearched = if query.is_empty() {
            total
        } else {
            listing.rows.iter().filter(|r| filter.accepts(r)).count()
        };
        let dir = f.dir();
        self.entries = shown.iter().map(|&i| folder::entry(&dir, &listing.rows[i])).collect();
        if self.selected_index().is_none() {
            self.selected = None;
        }
    }

    pub fn total(&self) -> usize {
        self.total
    }

    pub fn unsearched(&self) -> usize {
        self.unsearched
    }

    pub fn has_more(&self) -> bool {
        self.entries.len() < self.total
    }

    /// Reading the folder stopped early.
    pub fn is_partial(&self) -> bool {
        self.folder
            .as_ref()
            .is_some_and(|f| matches!(&f.content, Content::Ready(l) if !l.complete))
    }

    pub fn filter_lifted(&self) -> bool {
        self.folder.as_ref().is_some_and(|f| f.everything)
    }

    /// Everything that matches is shown, and the folder was read to the end.
    pub fn is_whole(&self) -> bool {
        !self.has_more() && !self.is_partial() && !self.filter_lifted()
    }

    pub fn show_more(&mut self) {
        if self.has_more()
            && let Some(f) = &mut self.folder
        {
            f.limit += PAGE;
            self.rebuild();
        }
    }

    pub fn lift_filter(&mut self) {
        if let Some(f) = &mut self.folder {
            f.everything = true;
            self.rebuild();
        }
    }

    /// Before asking again: a failure gives way to "Loading", contents stay visible.
    pub fn retry(&mut self) {
        if let Some(f) = &mut self.folder
            && matches!(f.content, Content::Failed(_))
        {
            f.content = Content::Loading;
        }
    }

    pub(super) fn notice(&self) -> Option<Notice> {
        if !self.entries.is_empty() {
            return None;
        }
        let Some(f) = &self.folder else {
            return Some(Notice::EmptyGroup);
        };
        let listing = match &f.content {
            Content::Loading => return Some(Notice::Loading),
            Content::Failed(Trouble::Denied) => return Some(Notice::Denied),
            Content::Failed(Trouble::Unavailable) => return Some(Notice::Unavailable),
            Content::Ready(listing) => listing,
        };
        Some(match listing.complete {
            false if listing.rows.is_empty() => Notice::Unread,
            false => Notice::NoHitSoFar,
            true if listing.rows.is_empty() => Notice::EmptyFolder,
            true if self.unsearched == 0 => Notice::Filtered,
            true => Notice::NoHit,
        })
    }

    // --- Search ---

    pub fn query(&self) -> Option<&str> {
        self.folder.as_ref()?.query.as_deref()
    }

    /// There is something to search, or there may be once it is loaded.
    pub fn searchable(&self) -> bool {
        self.folder.as_ref().is_some_and(|f| match &f.content {
            Content::Loading => true,
            Content::Ready(listing) => !listing.rows.is_empty(),
            Content::Failed(_) => false,
        })
    }

    pub fn start_search(&mut self) -> bool {
        if !self.searchable() || self.query().is_some() {
            return false;
        }
        let before = (self.scroll, self.selected.clone(), 0);
        let Some(f) = &mut self.folder else { return false };
        f.before_search = Some((before.0, before.1, f.limit));
        f.query = Some(String::new());
        self.scroll = 0;
        self.reveal = true;
        true
    }

    /// The text changed: the best match is selected, so that Enter opens it.
    pub fn search(&mut self, text: &str) -> bool {
        let Some(f) = &mut self.folder else { return false };
        if f.query.as_deref().is_none_or(|old| old == text) {
            return false;
        }
        f.query = Some(text.to_owned());
        f.limit = PAGE;
        self.scroll = 0;
        self.selected = None;
        self.rebuild();
        if !Query::new(text).is_empty() {
            self.select(0);
        }
        true
    }

    /// Back to how the folder looked before the search.
    pub fn end_search(&mut self) -> bool {
        let Some(f) = &mut self.folder else { return false };
        if f.query.take().is_none() {
            return false;
        }
        if let Some((scroll, selected, limit)) = f.before_search.take() {
            f.limit = limit;
            self.scroll = scroll;
            self.selected = selected;
        } else {
            self.scroll = 0;
            self.reveal = true;
        }
        self.rebuild();
        true
    }

    // --- Subfolders ---

    fn place(&self) -> Place {
        let f = self.folder.as_ref();
        Place {
            selected: match &self.selected {
                Some(Id::Name(name)) => Some(name.clone()),
                _ => None,
            },
            scroll: self.scroll,
            limit: f.map_or(0, |f| f.limit),
            query: f.and_then(|f| f.query.clone()),
        }
    }

    fn arrive(&mut self, place: Place) {
        let Some(f) = &mut self.folder else { return };
        f.content = Content::Loading;
        f.ticket = 0;
        f.limit = place.limit.max(PAGE);
        f.query = place.query;
        f.before_search = None;
        self.selected = place.selected.map(Id::Name);
        self.scroll = place.scroll;
        self.reveal = false;
        self.select_first = false;
        self.rebuild();
    }

    /// Shows a subfolder of the current one. Links are left to Explorer: they can lead
    /// out of the registered folder or back to a parent.
    pub fn enter(&mut self, i: usize, keyboard: bool) -> bool {
        let Some(name) = self
            .entries
            .get(i)
            .filter(|e| e.folder && !e.link)
            .map(|e| e.name.clone())
        else {
            return false;
        };
        if !self.navigates() {
            return false;
        }
        self.selected = Some(Id::Name(name.clone()));
        let place = self.place();
        let Some(f) = &mut self.folder else { return false };
        if !f.trail.enter(&name, place) {
            return false;
        }
        self.arrive(Place::default());
        self.select_first = keyboard;
        true
    }

    pub fn back(&mut self) -> bool {
        let Some(place) = self.folder.as_mut().and_then(|f| f.trail.back()) else {
            return false;
        };
        self.arrive(place);
        true
    }

    /// Goes to a parent, `depth` levels below the registered folder.
    pub fn jump(&mut self, depth: usize) -> bool {
        let leaving = self.place();
        let Some(place) = self.folder.as_mut().and_then(|f| f.trail.jump(depth, leaving)) else {
            return false;
        };
        self.arrive(place);
        true
    }

    // --- Selection ---

    pub fn index_of(&self, id: &Id) -> Option<usize> {
        match id {
            Id::Child(child) => self.entries.iter().position(|e| e.child == Some(*child)),
            Id::Name(name) => self
                .entries
                .iter()
                .position(|e| e.child.is_none() && e.name == *name),
        }
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.index_of(self.selected.as_ref()?)
    }

    fn select(&mut self, i: usize) {
        if let Some(e) = self.entries.get(i) {
            self.selected = Some(e.id());
            self.reveal = true;
        }
    }

    /// Moves the selection with the keyboard. `page` = visible rows.
    pub fn step(&mut self, key: Key, page: usize) {
        let at = self.selected_index();
        let onward = matches!(key, Key::Down | Key::PageDown);
        // Going on past the last entry loads the next ones.
        if onward && self.has_more() && at.is_some_and(|i| i / self.cols + 1 >= self.entries.len().div_ceil(self.cols)) {
            self.show_more();
        }
        if let Some(i) = step(key, at, self.entries.len(), self.cols, page) {
            self.select(i);
        }
    }

    /// Keeps the scroll position valid for `page` visible rows, and shows the selection
    /// if it was moved.
    pub fn settle(&mut self, page: usize) {
        if !self.is_loaded() {
            // A position to return to: wait for the entries.
            return;
        }
        if std::mem::take(&mut self.reveal)
            && let Some(row) = self.selected_index().map(|i| i / self.cols)
        {
            self.scroll = self.scroll.clamp((row + 1).saturating_sub(page), row);
        }
        self.scroll = self.scroll.min(self.max_scroll(page));
    }

    pub fn max_scroll(&self, page: usize) -> usize {
        self.entries.len().div_ceil(self.cols).saturating_sub(page)
    }

    /// Scrolls by rows (down = positive). Returns whether anything moved.
    pub fn scroll_by(&mut self, rows: isize, page: usize) -> bool {
        let to = self.scroll.saturating_add_signed(rows).min(self.max_scroll(page));
        std::mem::replace(&mut self.scroll, to) != to
    }
}

/// The entry an arrow or page key leads to.
fn step(key: Key, at: Option<usize>, n: usize, cols: usize, page: usize) -> Option<usize> {
    let last = n.checked_sub(1)?;
    let Some(at) = at else {
        return match key {
            Key::Down | Key::Right | Key::PageDown | Key::Home => Some(0),
            Key::Up | Key::Left | Key::PageUp | Key::End => Some(last),
            _ => None,
        };
    };
    let down = |rows: usize| {
        let to = at + rows * cols;
        // A shorter last row: still go there.
        if to <= last { to } else if at / cols < last / cols { last } else { at }
    };
    let up = |rows: usize| at - (at / cols).min(rows) * cols;
    match key {
        Key::Up => Some(up(1)),
        Key::Down => Some(down(1)),
        Key::PageUp => Some(up(page.max(1))),
        Key::PageDown => Some(down(page.max(1))),
        Key::Left if cols > 1 => Some(at.saturating_sub(1)),
        Key::Right if cols > 1 => Some((at + 1).min(last)),
        Key::Home => Some(0),
        Key::End => Some(last),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use golideck_core::stack::FileRow;

    use super::*;
    use crate::config::{StackShow, StackSort};

    fn row(name: &str, folder: bool, modified: u64) -> FileRow {
        let mut row = FileRow::new(name, folder);
        row.modified = modified;
        row
    }

    fn files(n: usize) -> Vec<FileRow> {
        (0..n).map(|i| row(&format!("{i:04}.txt"), false, i as u64)).collect()
    }

    fn listing(rows: Vec<FileRow>) -> Result<Listing, Trouble> {
        Ok(Listing { rows, complete: true })
    }

    fn browse(options: FolderOptions, rows: Vec<FileRow>) -> Browse {
        let mut stack = Item::stack("案件", r"C:\案件");
        stack.folder = options;
        let mut b = Browse::new(&stack);
        assert_eq!(b.notice(), Some(Notice::Loading));
        b.apply(listing(rows));
        b
    }

    fn navigating() -> FolderOptions {
        FolderOptions { navigate: true, ..Default::default() }
    }

    fn names(b: &Browse) -> Vec<&str> {
        b.entries.iter().map(|e| e.name.as_str()).collect()
    }

    fn selected(b: &Browse) -> Option<&str> {
        b.selected_index().map(|i| b.entries[i].name.as_str())
    }

    fn at(b: &Browse, name: &str) -> usize {
        b.index_of(&Id::Name(name.into())).unwrap()
    }

    #[test]
    fn the_newest_file_beyond_the_first_page_comes_first_and_is_found() {
        let mut rows = files(299);
        rows.push(row("最後の見積書.xlsx", false, 1_000_000));
        let newest = FolderOptions {
            sort: StackSort::Modified,
            descending: true,
            ..Default::default()
        };
        let b = browse(newest, rows.clone());
        assert_eq!((b.entries.len(), b.total()), (PAGE, 300));
        assert_eq!(names(&b)[..2], ["最後の見積書.xlsx", "0298.txt"]);
        // By name it is on the second page, and still the only hit.
        let mut b = browse(FolderOptions::default(), rows);
        assert!(!names(&b).contains(&"最後の見積書.xlsx"));
        assert!(b.start_search());
        assert!(b.search("見積"));
        assert_eq!((names(&b), b.total()), (vec!["最後の見積書.xlsx"], 1));
        assert_eq!(selected(&b), Some("最後の見積書.xlsx"));
    }

    #[test]
    fn pages_lose_and_repeat_nothing() {
        for n in [0, 1, 9, 10, 11, 149, 150, 151, 300, 451] {
            let mut b = browse(FolderOptions::default(), files(n));
            let mut pages = 1;
            assert_eq!(b.is_whole(), n <= PAGE);
            while b.has_more() {
                assert_eq!(b.entries.len(), pages * PAGE);
                b.show_more();
                pages += 1;
            }
            let expected: Vec<_> = (0..n).map(|i| format!("{i:04}.txt")).collect();
            assert_eq!(names(&b), expected, "{n} entries");
            assert_eq!(b.notice().is_some(), n == 0);
        }
    }

    #[test]
    fn stepping_past_the_last_entry_loads_the_next_page() {
        let mut b = browse(FolderOptions::default(), files(151));
        b.step(Key::End, 10);
        assert_eq!(selected(&b), Some("0149.txt"));
        b.step(Key::Down, 10);
        assert_eq!((selected(&b), b.has_more()), (Some("0150.txt"), false));
        b.settle(10);
        assert_eq!(b.scroll, 141);
        b.step(Key::Down, 10);
        assert_eq!(selected(&b), Some("0150.txt"));
    }

    #[test]
    fn steps_follow_the_shape_of_the_view() {
        // Rows of three: 0 1 2 / 3 4 5 / 6 7
        let go = |key, at| step(key, Some(at), 8, 3, 2);
        assert_eq!([go(Key::Down, 1), go(Key::Down, 5), go(Key::Down, 7)], [Some(4), Some(7), Some(7)]);
        assert_eq!([go(Key::Up, 7), go(Key::Up, 2)], [Some(4), Some(2)]);
        assert_eq!([go(Key::Left, 3), go(Key::Right, 2), go(Key::Right, 7)], [Some(2), Some(3), Some(7)]);
        assert_eq!([go(Key::PageDown, 0), go(Key::PageUp, 7), go(Key::PageUp, 4)], [Some(6), Some(1), Some(1)]);
        assert_eq!([go(Key::Home, 5), go(Key::End, 5)], [Some(0), Some(7)]);
        assert_eq!(step(Key::Left, Some(3), 8, 1, 2), None);
        assert_eq!([step(Key::Down, None, 8, 3, 2), step(Key::Up, None, 8, 3, 2)], [Some(0), Some(7)]);
        assert_eq!(step(Key::Down, None, 0, 1, 2), None);
    }

    #[test]
    fn going_back_restores_selection_scroll_pages_and_search() {
        let mut b = browse(navigating(), vec![row("26045", true, 0), row("26046", true, 0)]);
        assert!(b.enter(at(&b, "26045"), false));
        assert_eq!((b.notice(), b.depth()), (Some(Notice::Loading), 1));
        assert_eq!(b.dir().unwrap(), PathBuf::from(r"C:\案件\26045"));

        let mut drawings: Vec<_> = (0..400).map(|i| row(&format!("図面{i:03}"), true, 0)).collect();
        drawings.push(row("承認済み", true, 0));
        b.apply(listing(drawings.clone()));
        assert!(b.start_search());
        b.search("図面");
        b.show_more();
        b.scroll_by(180, 10);
        assert!(b.enter(at(&b, "図面185"), false));
        // The subfolder starts afresh, without the search of its parent.
        assert_eq!((b.query(), b.scroll, b.selected.clone()), (None, 0, None));
        b.apply(listing(vec![row("a", true, 0)]));
        assert!(b.enter(0, true));
        b.apply(listing(files(3)));
        assert_eq!(selected(&b), Some("0000.txt"), "opened with the keyboard");
        assert_eq!(b.path(), ["26045", "図面185", "a"]);

        // Breadcrumb "26045": as it was left.
        assert!(b.jump(1));
        assert_eq!((b.query(), b.scroll), (Some("図面"), 180));
        b.settle(10);
        assert_eq!(b.scroll, 180, "nothing is lost while loading");
        b.apply(listing(drawings.clone()));
        b.settle(10);
        assert_eq!((selected(&b), b.scroll, b.entries.len()), (Some("図面185"), 180, 300));
        // Without the search again.
        assert!(b.end_search());
        assert_eq!((b.query(), b.entries.len()), (None, 300));

        // Back: the folder shown before, then its parents.
        assert!(b.back());
        assert_eq!(b.path(), ["26045", "図面185", "a"]);
        for (selected_name, depth) in [("a", 2), ("図面185", 1), ("26045", 0)] {
            assert!(b.back());
            assert_eq!(b.depth(), depth);
            assert_eq!(b.selected, Some(Id::Name(selected_name.into())));
        }
        assert!(!b.can_go_back() && !b.back());
        assert_eq!(b.dir().unwrap(), PathBuf::from(r"C:\案件"));
    }

    #[test]
    fn files_links_and_ordinary_stacks_never_navigate() {
        let mut junction = row("loop", true, 0);
        junction.link = true;
        let rows = vec![junction, row("folder", true, 0), row("file", false, 0)];
        let mut b = browse(navigating(), rows.clone());
        for name in ["loop", "file"] {
            assert!(!b.enter(at(&b, name), false), "{name}");
        }
        assert!(!b.enter(99, false));
        assert_eq!(b.depth(), 0);
        let mut b = browse(FolderOptions::default(), rows);
        assert!(!b.enter(at(&b, "folder"), false));
        assert!(!b.can_go_back());
    }

    #[test]
    fn a_refresh_keeps_the_selection_and_the_visible_entries() {
        let mut b = browse(FolderOptions::default(), files(100));
        b.scroll_by(40, 10);
        b.step(Key::End, 10);
        b.selected = Some(Id::Name("0045.txt".into()));
        let mut rows = files(100);
        rows.extend([row("!new 1", false, 0), row("!new 2", false, 0)]);
        b.apply(listing(rows.clone()));
        assert_eq!((selected(&b), b.scroll), (Some("0045.txt"), 42));
        // At the top, new entries appear.
        b.scroll_by(-100, 10);
        rows.push(row("!!newest", false, 0));
        b.apply(listing(rows));
        assert_eq!((names(&b)[0], b.scroll), ("!!newest", 0));
        // A deleted entry is not replaced by the one that takes its place.
        b.apply(listing(files(45)));
        assert_eq!(b.selected, None);
    }

    #[test]
    fn only_the_awaited_result_counts() {
        let mut b = browse(navigating(), vec![row("a", true, 0), row("b", true, 0)]);
        b.await_ticket(7);
        assert!(b.awaits(7));
        b.enter(0, false);
        assert!(!b.awaits(7), "the parent's late result is outdated");
        b.await_ticket(8);
        assert!(b.awaits(8) && !b.awaits(7));
        b.release();
        assert!(!b.awaits(8));
    }

    #[test]
    fn every_reason_for_an_empty_view_has_its_own_message() {
        let docs = FolderOptions {
            show: StackShow::Files,
            extensions: "PDF".into(),
            ..Default::default()
        };
        let mut b = browse(docs, files(3));
        assert_eq!(b.notice(), Some(Notice::Filtered));
        b.lift_filter();
        assert_eq!((b.notice(), b.entries.len(), b.is_whole()), (None, 3, false));
        b.start_search();
        b.search("no such name");
        assert_eq!(b.notice(), Some(Notice::NoHit));
        // Not everything was read: that is no proof that there is none.
        b.apply(Ok(Listing { rows: files(3), complete: false }));
        assert_eq!((b.notice(), b.is_partial()), (Some(Notice::NoHitSoFar), true));
        b.apply(Ok(Listing { rows: Vec::new(), complete: false }));
        assert_eq!(b.notice(), Some(Notice::Unread));
        b.apply(listing(Vec::new()));
        assert_eq!(b.notice(), Some(Notice::EmptyFolder));
        assert!(b.end_search());
        assert!(!b.start_search(), "nothing to search");
        for (trouble, notice) in [
            (Trouble::Denied, Notice::Denied),
            (Trouble::Unavailable, Notice::Unavailable),
        ] {
            b.apply(Err(trouble));
            assert_eq!(b.notice(), Some(notice));
            b.retry();
            assert_eq!(b.notice(), Some(Notice::Loading));
        }
        assert_eq!(Browse::new(&Item::group("g")).notice(), Some(Notice::EmptyGroup));
    }

    #[test]
    fn a_failure_keeps_the_way_back_and_the_place_for_a_retry() {
        let mut b = browse(navigating(), vec![row("a", true, 0)]);
        b.enter(0, false);
        b.apply(listing(files(50)));
        b.scroll_by(20, 10);
        b.selected = Some(Id::Name("0025.txt".into()));
        b.apply(Err(Trouble::Unavailable));
        assert!(b.can_go_back() && b.entries.is_empty());
        b.settle(10);
        b.retry();
        b.apply(listing(files(50)));
        b.settle(10);
        assert_eq!((selected(&b), b.scroll), (Some("0025.txt"), 20));
    }

    #[test]
    fn ending_a_search_returns_to_the_former_place() {
        let mut b = browse(FolderOptions::default(), files(400));
        b.show_more();
        b.scroll_by(200, 10);
        b.selected = Some(Id::Name("0205.txt".into()));
        assert!(b.start_search() && !b.start_search());
        assert!(b.search("39") && !b.search("39"));
        assert_eq!(selected(&b), Some("0039.txt"));
        assert!(b.search(""));
        assert_eq!((b.entries.len(), b.selected.clone()), (PAGE, None));
        assert!(b.end_search() && !b.end_search());
        b.settle(10);
        assert_eq!((selected(&b), b.scroll, b.entries.len()), (Some("0205.txt"), 200, 300));
    }

    #[test]
    fn groups_keep_their_manual_order() {
        let mut group = Item::group("g");
        group.children = ["z", "a", "m"].map(|t| Item::shortcut(t, t)).into();
        let mut b = Browse::new(&group);
        let titles: Vec<_> = b.entries.iter().map(|e| e.item.title.as_str()).collect();
        assert_eq!(titles, ["z", "a", "m"]);
        assert!(b.is_whole() && !b.searchable() && !b.start_search() && b.dir().is_none());
        b.step(Key::Down, 5);
        b.step(Key::Down, 5);
        assert_eq!(b.selected, Some(Id::Child(1)));
    }
}
