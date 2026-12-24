//! Folder stack logic without any OS calls: which entries are shown and in what order,
//! searching, shortening of long file names, and the way through subfolders.

use std::cmp::Ordering;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::config::{FolderOptions, StackShow, StackSort};

/// Part of a text that several rows can share.
#[derive(Clone)]
pub struct Name {
    all: Arc<str>,
    from: u32,
    to: u32,
}

impl Name {
    fn new(text: &str) -> Self {
        Self {
            to: text.len() as u32,
            all: text.into(),
            from: 0,
        }
    }
}

impl Deref for Name {
    type Target = str;

    fn deref(&self) -> &str {
        &self.all[self.from as usize..self.to as usize]
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Name {}

/// Puts the names of `rows` into one allocation. Tens of thousands of tiny ones would
/// leave the memory of a dock that runs for weeks in pieces.
pub fn share_names(rows: &mut [FileRow]) {
    let mut all = String::new();
    for row in rows.iter() {
        all.push_str(&row.name);
        all.push_str(row.lower.as_deref().unwrap_or(""));
    }
    if u32::try_from(all.len()).is_err() {
        return;
    }
    let all: Arc<str> = all.into();
    let mut at = 0;
    for row in rows {
        for name in std::iter::once(&mut row.name).chain(&mut row.lower) {
            let from = at;
            at += name.to - name.from;
            *name = Name { all: Arc::clone(&all), from, to: at };
        }
    }
}

/// What a directory listing says about one entry. Nothing here needs the file itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub name: Name,
    /// Lowercase name, if it differs from `name`.
    lower: Option<Name>,
    pub folder: bool,
    /// A junction or symbolic link: it can lead anywhere, even back to a parent.
    pub link: bool,
    /// Windows file time (100 ns units since 1601).
    pub modified: u64,
    pub size: u64,
    pub attributes: u32,
}

impl FileRow {
    pub fn new(name: &str, folder: bool) -> Self {
        let lower = name.to_lowercase();
        Self {
            lower: (lower != name).then(|| Name::new(&lower)),
            name: Name::new(name),
            folder,
            link: false,
            modified: 0,
            size: 0,
            attributes: 0,
        }
    }

    pub fn key(&self) -> &str {
        self.lower.as_deref().unwrap_or(&self.name)
    }

    /// Lowercase extension of a file ("" for folders and names like ".gitignore").
    fn extension(&self) -> &str {
        match self.key().rsplit_once('.') {
            Some((stem, ext)) if !self.folder && !stem.is_empty() => ext,
            _ => "",
        }
    }
}

/// Full-width Latin letters, digits and signs as a Japanese IME types them.
fn narrow(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{3000}' => ' ',
        _ => c,
    }
}

fn is_wide(c: char) -> bool {
    narrow(c) != c
}

/// Extensions from free text: "PDF、xlsx, .png *.TXT" -> pdf, xlsx, png, txt.
pub fn parse_extensions(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let text: String = text.chars().map(narrow).collect();
    for part in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '、' | '，' | '；' | '､')) {
        let ext = part.trim_start_matches('*').trim_start_matches('.').to_lowercase();
        if !ext.is_empty() && !out.contains(&ext) {
            out.push(ext);
        }
    }
    out
}

/// The saved conditions of a stack.
pub struct Filter {
    show: StackShow,
    extensions: Vec<String>,
}

impl Filter {
    pub fn new(options: &FolderOptions) -> Self {
        Self {
            show: options.show,
            extensions: parse_extensions(&options.extensions),
        }
    }

    pub fn everything() -> Self {
        Self {
            show: StackShow::All,
            extensions: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.show != StackShow::All || !self.extensions.is_empty()
    }

    pub fn accepts(&self, row: &FileRow) -> bool {
        match self.show {
            StackShow::Files if row.folder => return false,
            StackShow::Folders if !row.folder => return false,
            _ => {}
        }
        // "tar.gz" is an extension here too, so compare the end of the name.
        row.folder
            || self.extensions.is_empty()
            || self.extensions.iter().any(|ext| {
                row.key()
                    .strip_suffix(ext.as_str())
                    .and_then(|rest| rest.strip_suffix('.'))
                    .is_some_and(|stem| !stem.is_empty())
            })
    }
}

/// Text typed into the search field: matches any part of a name, ignoring case and the
/// width of Latin letters. Never saved or logged.
pub struct Query(String);

impl Query {
    pub fn new(text: &str) -> Self {
        let text: String = text.chars().map(narrow).collect();
        Self(text.trim().to_lowercase())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, row: &FileRow) -> bool {
        let key = row.key();
        if key.contains(is_wide) {
            key.chars().map(narrow).collect::<String>().contains(&self.0)
        } else {
            key.contains(&self.0)
        }
    }
}

/// Order of two entries. Equal ones are ordered by name, whatever the direction.
pub fn compare(options: &FolderOptions, a: &FileRow, b: &FileRow) -> Ordering {
    let group = if options.folders_first {
        b.folder.cmp(&a.folder)
    } else {
        Ordering::Equal
    };
    let size = |r: &FileRow| if r.folder { 0 } else { r.size };
    let main = match options.sort {
        StackSort::Name => a.key().cmp(b.key()),
        StackSort::Modified => a.modified.cmp(&b.modified),
        StackSort::Kind => a.extension().cmp(b.extension()),
        StackSort::Size => size(a).cmp(&size(b)),
    };
    let main = if options.descending { main.reverse() } else { main };
    group
        .then(main)
        .then_with(|| a.key().cmp(b.key()))
        .then_with(|| a.name.cmp(&b.name))
}

/// The first `limit` of all `items` in the order of `cmp`, holding at most twice as many.
pub fn first_by<T>(
    items: impl Iterator<Item = T>,
    limit: usize,
    mut cmp: impl FnMut(&T, &T) -> Ordering,
) -> Vec<T> {
    let mut kept = Vec::new();
    if limit == 0 {
        return kept;
    }
    let mut cut = |kept: &mut Vec<T>| {
        if kept.len() > limit {
            kept.select_nth_unstable_by(limit - 1, &mut cmp);
            kept.truncate(limit);
        }
    };
    for item in items {
        kept.push(item);
        if kept.len() >= limit.saturating_mul(2) {
            cut(&mut kept);
        }
    }
    cut(&mut kept);
    kept.sort_unstable_by(cmp);
    kept
}

/// Indices of the first `limit` rows to show, and how many match in total.
pub fn select(
    rows: &[FileRow],
    options: &FolderOptions,
    filter: &Filter,
    query: &Query,
    limit: usize,
) -> (Vec<usize>, usize) {
    let mut total = 0;
    let matching = (0..rows.len())
        .filter(|&i| filter.accepts(&rows[i]) && query.matches(&rows[i]))
        .inspect(|_| total += 1);
    let first = first_by(matching, limit, |&a, &b| compare(options, &rows[a], &rows[b]));
    (first, total)
}

/// Byte ranges of what a reader sees as one character: accents, variation selectors,
/// emoji joined into one picture and flags stay together.
fn clusters(text: &str) -> Vec<&str> {
    let extends = |c: char| {
        matches!(c as u32,
            0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x200D | 0x20D0..=0x20FF | 0x3099 | 0x309A
            | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
    };
    let regional = |c: char| matches!(c as u32, 0x1F1E6..=0x1F1FF);
    let mut starts = Vec::new();
    let mut previous = '\0';
    let mut flags = 0;
    for (i, c) in text.char_indices() {
        flags = if regional(c) { flags + 1 } else { 0 };
        let joined = i > 0 && (extends(c) || previous == '\u{200D}' || (flags > 0 && flags % 2 == 0));
        if !joined {
            starts.push(i);
        }
        previous = c;
    }
    starts
        .iter()
        .enumerate()
        .map(|(k, &from)| &text[from..starts.get(k + 1).copied().unwrap_or(text.len())])
        .collect()
}

/// Shortens a file name in the middle: the beginning, the last characters and the
/// extension stay. None if it fits into `max` as it is.
pub fn shorten(name: &str, max: f32, mut width: impl FnMut(&str) -> f32) -> Option<String> {
    if width(name) <= max {
        return None;
    }
    let parts = clusters(name);
    let ext = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && clusters(ext).len() <= 8 => clusters(ext).len() + 1,
        _ => 0,
    };
    let build = |keep: usize| {
        let tail = (ext + (keep.saturating_sub(ext) * 2 / 5).max(6)).min(keep.saturating_sub(1));
        let head = keep - tail;
        format!("{}…{}", parts[..head].concat(), parts[parts.len() - tail..].concat())
    };
    // The most characters that still fit (at least one, however narrow the column is).
    let (mut lo, mut hi) = (1, parts.len().saturating_sub(1).max(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&build(mid)) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Some(build(lo))
}

/// "0 KB", "12 KB", "3.4 MB": like Explorer, never less than 1 KB for a file with contents.
pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        return format!("{} KB", bytes.div_ceil(1024));
    }
    let mut value = bytes as f64 / (1024.0 * 1024.0);
    let mut unit = "MB";
    for next in ["GB", "TB", "PB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if value < 100.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// What to return to in a folder that was left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Name of the selected entry.
    pub selected: Option<String>,
    /// First visible row.
    pub scroll: usize,
    /// Entries loaded so far ("Show more"). 0 = one page.
    pub limit: usize,
    /// Text in the search field, if it was open.
    pub query: Option<String>,
}

/// Where a popup is below its registered folder, and how it got there. Folders are names
/// below the root, so there is no way to anything above it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trail {
    path: Vec<String>,
    history: Vec<(Vec<String>, Place)>,
}

impl Trail {
    const MAX_HISTORY: usize = 100;

    /// Names of the folders below the root, down to the current one.
    pub fn path(&self) -> &[String] {
        &self.path
    }

    pub fn can_go_back(&self) -> bool {
        !self.history.is_empty()
    }

    fn leave(&mut self, place: Place) {
        if self.history.len() == Self::MAX_HISTORY {
            self.history.remove(0);
        }
        self.history.push((self.path.clone(), place));
    }

    /// Goes into a subfolder. It starts afresh, without the search of its parent.
    pub fn enter(&mut self, child: &str, leaving: Place) -> bool {
        if matches!(child, "" | "." | "..") || child.contains(['\\', '/', ':', '\0']) {
            return false;
        }
        self.leave(leaving);
        self.path.push(child.to_owned());
        true
    }

    /// Goes to the folder `depth` levels below the root, as it was when it was left.
    pub fn jump(&mut self, depth: usize, leaving: Place) -> Option<Place> {
        if depth >= self.path.len() {
            return None;
        }
        let target = self.path[..depth].to_vec();
        let place = self
            .history
            .iter()
            .rev()
            .find(|(path, _)| *path == target)
            .map(|(_, place)| place.clone());
        // Without a record (the history is limited) at least select where we come from.
        let place = place.unwrap_or_else(|| Place {
            selected: Some(self.path[depth].clone()),
            ..Default::default()
        });
        self.leave(leaving);
        self.path = target;
        Some(place)
    }

    /// Returns to the folder shown before.
    pub fn back(&mut self) -> Option<Place> {
        let (path, place) = self.history.pop()?;
        self.path = path;
        Some(place)
    }
}

/// Breadcrumbs that fit into `avail`: always the current folder, then the root, then the
/// parents nearest to the current one. `None` stands for the folders left out.
pub fn fit_crumbs(widths: &[f32], separator: f32, ellipsis: f32, avail: f32) -> Vec<Option<usize>> {
    let n = widths.len();
    let full: f32 = widths.iter().sum::<f32>() + separator * n.saturating_sub(1) as f32;
    if n <= 1 || full <= avail {
        return (0..n).map(Some).collect();
    }
    let gap = ellipsis + separator;
    let mut used = widths[n - 1] + gap;
    let root = used + widths[0] + separator <= avail;
    if root {
        used += widths[0] + separator;
    }
    let mut first = n - 1;
    while first > 1 && used + widths[first - 1] + separator <= avail {
        first -= 1;
        used += widths[first] + separator;
    }
    let mut out = Vec::new();
    if root {
        out.push(Some(0));
    }
    if first > 1 || !root {
        out.push(None);
    }
    out.extend((first..n).map(Some));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> FileRow {
        FileRow::new(name, false)
    }

    fn folder(name: &str) -> FileRow {
        FileRow::new(name, true)
    }

    fn shown(rows: &[FileRow], options: &FolderOptions, query: &str, limit: usize) -> (Vec<String>, usize) {
        let (first, total) = select(rows, options, &Filter::new(options), &Query::new(query), limit);
        (first.iter().map(|&i| rows[i].name.to_string()).collect(), total)
    }

    #[test]
    fn the_newest_file_is_found_even_if_its_name_sorts_last() {
        let mut rows: Vec<_> = (0..300).map(|i| file(&format!("{i:03}.txt"))).collect();
        for (i, row) in rows.iter_mut().enumerate() {
            row.modified = 1000 - i as u64;
        }
        rows[299].name = Name::new("299-検収.txt");
        rows[299].modified = 5000;
        let options = FolderOptions {
            sort: StackSort::Modified,
            descending: true,
            ..Default::default()
        };
        let (names, total) = shown(&rows, &options, "", 150);
        assert_eq!((names.len(), total), (150, 300));
        assert_eq!(names[..2], ["299-検収.txt", "000.txt"]);
        for options in [options, FolderOptions::default()] {
            assert_eq!(shown(&rows, &options, "検収", 150), (vec!["299-検収.txt".to_string()], 1));
        }
    }

    #[test]
    fn pages_continue_without_gaps_or_duplicates() {
        for n in [0, 1, 9, 10, 11, 149, 150, 151, 301] {
            // Listed in reverse, many of them equal in the sorted column.
            let mut rows: Vec<_> = (0..n).rev().map(|i| file(&format!("{i:04}.txt"))).collect();
            for row in &mut rows {
                row.size = 7;
            }
            let options = FolderOptions {
                sort: StackSort::Size,
                descending: true,
                ..Default::default()
            };
            let all: Vec<_> = (0..n).map(|i| format!("{i:04}.txt")).collect();
            for limit in [9, 150, 300, 450] {
                let (names, total) = shown(&rows, &options, "", limit);
                assert_eq!(total, n);
                assert_eq!(names, all[..n.min(limit)], "{n} files, limit {limit}");
            }
        }
    }

    #[test]
    fn default_order_is_the_old_one() {
        let rows = [file("b.txt"), folder("Zoo"), file("A.txt"), folder("alpha"), file("図面.pdf")];
        assert_eq!(
            shown(&rows, &FolderOptions::default(), "", 9).0,
            ["alpha", "Zoo", "A.txt", "b.txt", "図面.pdf"]
        );
    }

    #[test]
    fn direction_and_folder_grouping_are_independent() {
        let mut rows = [file("a.txt"), file("b.pdf"), folder("c"), file("d.pdf"), folder("e")];
        for (row, modified) in rows.iter_mut().zip([3, 3, 9, 1, 2]) {
            row.modified = modified;
            row.size = modified * 10;
        }
        let order = |sort, descending, folders_first| {
            let options = FolderOptions { sort, descending, folders_first, ..Default::default() };
            shown(&rows, &options, "", 9).0.concat()
        };
        assert_eq!(order(StackSort::Name, true, true), "ecd.pdfb.pdfa.txt");
        assert_eq!(order(StackSort::Name, true, false), "ed.pdfcb.pdfa.txt");
        assert_eq!(order(StackSort::Modified, true, false), "ca.txtb.pdfed.pdf");
        assert_eq!(order(StackSort::Modified, false, false), "d.pdfea.txtb.pdfc");
        assert_eq!(order(StackSort::Modified, true, true), "cea.txtb.pdfd.pdf");
        assert_eq!(order(StackSort::Kind, false, true), "ceb.pdfd.pdfa.txt");
        assert_eq!(order(StackSort::Kind, true, true), "cea.txtb.pdfd.pdf");
        // Folders have no size of their own.
        assert_eq!(order(StackSort::Size, true, false), "a.txtb.pdfd.pdfce");
    }

    #[test]
    fn extensions_accept_every_notation_and_leave_folders_alone() {
        assert_eq!(parse_extensions("PDF、xlsx, .png;*.TXT　ｐｄｆ"), ["pdf", "xlsx", "png", "txt"]);
        assert!(parse_extensions(" 、,. *.").is_empty());
        let rows = [
            file("A.PDF"), file("b.xlsx"), file("c.txt"), folder("d.txt"), file("pdf"),
            file(".pdf"), file("e.tar.gz"), file("f.gz"),
        ];
        let names = |extensions: &str, show| {
            let options = FolderOptions { extensions: extensions.into(), show, ..Default::default() };
            shown(&rows, &options, "", 9).0.join(" ")
        };
        assert_eq!(names("pdf .XLSX", StackShow::All), "d.txt A.PDF b.xlsx");
        assert_eq!(names("pdf .XLSX", StackShow::Files), "A.PDF b.xlsx");
        assert_eq!(names("pdf", StackShow::Folders), "d.txt");
        assert_eq!(names("tar.gz", StackShow::Files), "e.tar.gz");
        assert_eq!(names("", StackShow::Files).split(' ').count(), 7);
        assert!(!Filter::new(&FolderOptions::default()).is_active());
    }

    #[test]
    fn search_ignores_case_and_width_and_respects_the_saved_filter() {
        let rows = [file("Report-26045.PDF"), file("図面２６０４５.pdf"), file("図面.txt"), folder("承認済み図面")];
        let all = FolderOptions::default();
        assert_eq!(shown(&rows, &all, " 図面 ", 9).1, 3);
        assert_eq!(shown(&rows, &all, "REPORT", 9).1, 1);
        assert_eq!(shown(&rows, &all, "26045", 9).1, 2);
        assert_eq!(shown(&rows, &all, "２６０４５", 9).1, 2);
        assert_eq!(shown(&rows, &all, "該当なし", 9), (Vec::new(), 0));
        let pdf = FolderOptions { extensions: "pdf".into(), show: StackShow::Files, ..all };
        assert_eq!(shown(&rows, &pdf, "図面", 9).0, ["図面２６０４５.pdf"]);
    }

    #[test]
    fn long_names_keep_their_end_and_whole_characters() {
        let width = |s: &str| clusters(s).len() as f32;
        assert_eq!(shorten("短い名前.pdf", 10.0, width), None);
        let name = "2026年度_第3工場_製缶図面_承認依頼_rev12_最終.xlsx";
        for max in [14.0, 18.0, 25.0] {
            let short = shorten(name, max, width).unwrap();
            assert!(width(&short) <= max && width(&short) >= max - 1.0, "{short}");
            assert!(short.starts_with("20") && short.ends_with("12_最終.xlsx"), "{short}");
        }
        assert!(shorten(name, 1.0, width).unwrap().chars().count() <= 3);
        let long = "a".repeat(240) + ".7z";
        assert!(shorten(&long, 20.0, width).unwrap().ends_with("aaaaaa.7z"));

        // A family emoji, a flag, a skin tone and a decomposed "が" are never cut apart.
        let family = "👨‍👩‍👧";
        let pieces = [family, "🇯🇵", "👍🏽", "か\u{3099}", "é"];
        assert_eq!(clusters(&pieces.concat()), pieces);
        let name = pieces.concat().repeat(6);
        let short = shorten(&name, 11.0, width).unwrap();
        let (head, tail) = short.split_once('…').unwrap();
        assert!(name.starts_with(head) && name.ends_with(tail));
        assert!(clusters(head).iter().chain(&clusters(tail)).all(|c| pieces.contains(c)));
    }

    #[test]
    fn sharing_names_changes_nothing_but_their_place() {
        let separate: Vec<_> = ["図面.PDF", "a.txt", "", "İstanbul 📐.Xlsx", "B"]
            .map(|name| FileRow::new(name, name == "B"))
            .into();
        let mut shared = separate.clone();
        share_names(&mut shared);
        assert_eq!(shared, separate);
        for (a, b) in shared.iter().zip(&separate) {
            assert_eq!((a.key(), a.extension()), (b.key(), b.extension()));
            assert!(Arc::ptr_eq(&a.name.all, &shared[0].name.all));
        }
        share_names(&mut []);
    }

    #[test]
    fn sizes_are_short() {
        for (bytes, text) in [
            (0, "0 KB"), (1, "1 KB"), (1025, "2 KB"), (3_565_158, "3.4 MB"),
            (250 * 1024 * 1024, "250 MB"), (5 << 40, "5.0 TB"),
        ] {
            assert_eq!(format_size(bytes), text);
        }
    }

    fn place(selected: &str, scroll: usize, query: Option<&str>) -> Place {
        Place { selected: Some(selected.into()), scroll, limit: 0, query: query.map(Into::into) }
    }

    #[test]
    fn going_back_restores_selection_scroll_and_search() {
        let mut trail = Trail::default();
        assert!(!trail.can_go_back() && trail.back().is_none());
        assert!(trail.enter("26045", place("26045", 12, Some("260"))));
        assert!(trail.enter("図面", place("図面", 1, None)));
        assert!(trail.enter("承認済み", place("承認済み", 7, None)));
        assert_eq!(trail.path(), ["26045", "図面", "承認済み"]);
        assert_eq!(trail.back(), Some(place("承認済み", 7, None)));
        assert_eq!(trail.path(), ["26045", "図面"]);
        // A breadcrumb restores that folder; back then returns to where it was clicked.
        assert_eq!(trail.jump(1, place("x", 3, None)), Some(place("図面", 1, None)));
        assert_eq!(trail.path(), ["26045"]);
        assert_eq!(trail.back(), Some(place("x", 3, None)));
        assert_eq!(trail.path(), ["26045", "図面"]);
        assert_eq!(trail.jump(0, Place::default()), Some(place("26045", 12, Some("260"))));
        assert!(trail.path().is_empty());
        assert_eq!(trail.jump(0, Place::default()), None);
        assert_eq!(trail.jump(5, Place::default()), None);
    }

    #[test]
    fn nothing_leads_above_the_registered_folder() {
        let mut trail = Trail::default();
        for name in ["", ".", "..", r"..\x", "a/b", "C:", r"\\server\share", "a\0"] {
            assert!(!trail.enter(name, Place::default()), "{name}");
        }
        assert_eq!(trail, Trail::default());
        for i in 0..250 {
            assert!(trail.enter(&format!("{i}"), Place::default()));
        }
        assert_eq!(trail.history.len(), Trail::MAX_HISTORY);
        assert_eq!(trail.jump(3, Place::default()).unwrap().selected.as_deref(), Some("3"));
        while trail.back().is_some() {}
        assert!(!trail.can_go_back());
    }

    #[test]
    fn narrow_breadcrumbs_drop_the_middle_and_keep_the_current_folder() {
        let widths = [40.0, 50.0, 60.0, 70.0];
        let fit = |avail| fit_crumbs(&widths, 10.0, 12.0, avail);
        assert_eq!(fit(250.0), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(fit(240.0), [Some(0), None, Some(2), Some(3)]);
        assert_eq!(fit(160.0), [Some(0), None, Some(3)]);
        assert_eq!(fit(100.0), [None, Some(3)]);
        assert_eq!(fit(5.0), [None, Some(3)]);
        assert_eq!(fit_crumbs(&[40.0], 10.0, 12.0, 5.0), [Some(0)]);
        assert_eq!(fit_crumbs(&[40.0, 90.0], 10.0, 12.0, 100.0), [None, Some(1)]);
    }
}
