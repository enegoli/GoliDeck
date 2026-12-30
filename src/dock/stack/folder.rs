//! Reading folders and pictures for stacks. Everything here can take long on a slow
//! drive: outside of the offscreen self-tests it runs on worker threads only.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use golideck_core::stack::{FileRow, Filter, compare, first_by, share_names};
use windows::Win32::Foundation::{FILETIME, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::jobs::{Lane, Queue, Request};
use super::{Entry, dock_hwnd};
use crate::config::{FolderOptions, IconStyle, Item};
use crate::dock::gfx::Bitmap;
use crate::dock::state::{MiniLook, mini_icon, styled_icon};
use crate::i18n::trf;
use crate::images::ImageLoader;
use crate::util::ComGuard;

/// Results of the workers are waiting in `DONE`.
pub(crate) const WM_APP_STACK_JOBS: u32 = WM_APP + 7;

/// A folder is not read further than this. The popup then says that it is incomplete.
const MAX_ROWS: usize = 100_000;
const MAX_TIME: Duration = Duration::from_secs(15);
/// Icons in the miniature preview on the dock.
pub(crate) const PREVIEW_ENTRIES: usize = 9;

/// OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS: reading the file would download it.
const CLOUD_ONLY: u32 = 0x1000 | 0x40000 | 0x400000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    Denied,
    Unavailable,
}

impl From<std::io::Error> for Trouble {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::PermissionDenied => Trouble::Denied,
            _ => Trouble::Unavailable,
        }
    }
}

/// Names and dates of everything in one folder.
#[derive(Debug)]
pub(crate) struct Listing {
    pub rows: Vec<FileRow>,
    /// False if reading stopped early: entries may be missing.
    pub complete: bool,
}

/// Calls `each` for the visible entries of a folder. Returns whether it got to the end.
fn read_rows(
    dir: &Path,
    stop: &AtomicBool,
    limit: usize,
    mut each: impl FnMut(FileRow),
) -> Result<bool, Trouble> {
    let started = Instant::now();
    let mut count = 0;
    for entry in std::fs::read_dir(dir)? {
        // The directory iterator repeats an error (a lost connection) for ever.
        let Ok(entry) = entry else { return Ok(false) };
        if stop.load(Ordering::Relaxed) || count == limit || started.elapsed() > MAX_TIME {
            return Ok(false);
        }
        // Part of the directory listing on Windows: does not touch the file.
        let Ok(meta) = entry.metadata() else { continue };
        let attributes = meta.file_attributes();
        let name = entry.file_name();
        // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
        if attributes & 0x6 != 0 || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        count += 1;
        // FILE_ATTRIBUTE_DIRECTORY, also for junctions and links to folders.
        let mut row = FileRow::new(&name.to_string_lossy(), attributes & 0x10 != 0);
        row.link = meta.file_type().is_symlink();
        row.modified = meta.last_write_time();
        row.size = meta.file_size();
        row.attributes = attributes;
        each(row);
    }
    Ok(true)
}

/// `below_root`: a subfolder reached inside the popup, which must not have become a link.
pub(super) fn list(dir: &Path, below_root: bool, stop: &AtomicBool) -> Result<Listing, Trouble> {
    if below_root && std::fs::symlink_metadata(dir)?.is_symlink() {
        return Err(Trouble::Unavailable);
    }
    let mut rows = Vec::new();
    let mut separate = 0;
    let complete = read_rows(dir, stop, MAX_ROWS, |row| {
        rows.push(row);
        if rows.len() - separate == 256 {
            share_names(&mut rows[separate..]);
            separate = rows.len();
        }
    })?;
    share_names(&mut rows[separate..]);
    Ok(Listing { rows, complete })
}

/// The item for one entry, made from the listing alone.
pub(super) fn entry(dir: &Path, row: &FileRow) -> Entry {
    let name = Path::new(&*row.name);
    let title = if row.folder { None } else { name.file_stem() };
    let target = dir.join(name).to_string_lossy().into_owned();
    let mut item = Item::shortcut(title.unwrap_or(name.as_os_str()).to_string_lossy(), target);
    item.literal_target = item.target.contains('%');
    let mut entry = Entry::new(item, None, row.attributes & CLOUD_ONLY != 0);
    entry.name = row.name.to_string();
    entry.folder = row.folder;
    entry.link = row.link;
    entry.modified = row.modified;
    entry.size = row.size;
    entry
}

/// Local date and time of a file ("" if there is none).
pub(super) fn date_text(modified: u64) -> String {
    let time = FILETIME {
        dwLowDateTime: modified as u32,
        dwHighDateTime: (modified >> 32) as u32,
    };
    let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let known = modified != 0
        && unsafe {
            FileTimeToSystemTime(&time, &mut utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &utc, &mut t).is_ok()
        };
    if !known {
        return String::new();
    }
    trf!(
        "{year}-{month}-{day} {time}",
        "{year}/{month}/{day} {time}",
        year = format!("{:04}", t.wYear),
        month = format!("{:02}", t.wMonth),
        day = format!("{:02}", t.wDay),
        time = format!("{:02}:{:02}", t.wHour, t.wMinute),
    )
}

/// The first entries for the preview on the dock, without keeping all of them.
pub(super) fn first_entries(
    dir: &Path,
    rows: impl Iterator<Item = FileRow>,
    options: &FolderOptions,
    limit: usize,
    mut load_local: impl FnMut(Item) -> Item,
) -> Vec<Entry> {
    let filter = Filter::new(options);
    first_by(rows.filter(|r| filter.accepts(r)), limit, |a, b| compare(options, a, b))
        .iter()
        .map(|row| {
            let mut e = entry(dir, row);
            // In particular don't parse a cloud-only .url or .lnk.
            if !e.placeholder {
                e.item = load_local(e.item);
            }
            e
        })
        .collect()
}

/// The registered folder of a stack.
pub(crate) fn folder_of(stack: &Item) -> PathBuf {
    PathBuf::from(crate::util::item_target(stack))
}

/// Contents of the preview on the dock: the saved conditions of the registered folder.
pub(crate) fn preview_entries(stack: &Item, stop: &AtomicBool) -> Vec<Entry> {
    let dir = folder_of(stack);
    let mut best: Vec<FileRow> = Vec::new();
    let filter = Filter::new(&stack.folder);
    let _ = read_rows(&dir, stop, MAX_ROWS, |row| {
        if filter.accepts(&row) {
            best.push(row);
        }
        if best.len() == 512 {
            let first = std::mem::take(&mut best).into_iter();
            best = first_by(first, PREVIEW_ENTRIES, |a, b| compare(&stack.folder, a, b));
        }
    });
    first_entries(&dir, best.into_iter(), &stack.folder, PREVIEW_ENTRIES, crate::shortcuts::stack_entry)
}

// ---------------------------------------------------------------------------
// Workers
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(super) struct ListJob {
    pub ticket: u64,
    pub below_root: bool,
}

#[derive(Clone)]
pub(super) struct IconJob {
    pub item: Item,
    pub placeholder: bool,
    pub common: IconStyle,
    pub px: f32,
    pub scale: f32,
}

#[derive(Clone)]
pub(crate) struct PreviewJob {
    pub item: Item,
    pub look: MiniLook,
}

pub(crate) enum Done {
    Listed { ticket: u64, result: Result<Listing, Trouble> },
    Icon { key: String, picture: Option<Bitmap> },
    Preview {
        key: String,
        small: Option<Bitmap>,
        large: Option<Bitmap>,
        /// The folder changed meanwhile: a newer picture follows.
        outdated: bool,
    },
    /// Whether a folder that is not on a fixed disk can be reached and watched now.
    Probed { path: PathBuf, reachable: bool },
}

static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());
static ARRIVED: Condvar = Condvar::new();

fn deliver(result: Done) {
    let mut done = DONE.lock().unwrap_or_else(PoisonError::into_inner);
    let first = done.is_empty();
    done.push(result);
    drop(done);
    ARRIVED.notify_all();
    if first {
        // One message for everything that piles up until the dock looks.
        unsafe {
            let _ = PostMessageW(Some(dock_hwnd()), WM_APP_STACK_JOBS, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) fn take_done() -> Vec<Done> {
    std::mem::take(&mut *DONE.lock().unwrap_or_else(PoisonError::into_inner))
}

fn list_worker(queue: &Queue<PathBuf, ListJob>) {
    while let Some(task) = queue.next() {
        let result = list(&task.key, task.job.below_root, &task.stop);
        if let Some((_, job, _)) = queue.finish(task) {
            deliver(Done::Listed { ticket: job.ticket, result });
        }
    }
}

/// Runs `make` for every task with an image loader that belongs to this thread.
fn picture_worker<J: Clone>(
    queue: &Queue<String, J>,
    make: impl Fn(&ImageLoader, &J, &AtomicBool) -> Box<dyn FnOnce(String, bool) -> Done>,
) {
    let _com = ComGuard::new(COINIT_APARTMENTTHREADED);
    let loader = ImageLoader::new();
    while let Some(task) = queue.next() {
        let Ok(loader) = &loader else {
            queue.finish(task);
            continue;
        };
        let result = make(loader, &task.job, &task.stop);
        if let Some((key, _, again)) = queue.finish(task) {
            deliver(result(key, again));
        }
    }
}

fn icon_worker(queue: &Queue<String, IconJob>) {
    picture_worker(queue, |loader, job, _| {
        let picture = load_icon(loader, job);
        Box::new(|key, _| Done::Icon { key, picture })
    });
}

pub(super) fn load_icon(loader: &ImageLoader, job: &IconJob) -> Option<Bitmap> {
    // A cloud-only file gets the generic icon.
    let item = if job.placeholder {
        Item::default()
    } else {
        crate::shortcuts::stack_entry(job.item.clone())
    };
    styled_icon(loader, &item, &job.common, job.px, job.scale)
}

fn preview_worker(queue: &Queue<String, PreviewJob>) {
    picture_worker(queue, |loader, job, stop| {
        let entries = preview_entries(&job.item, stop);
        // One at a time, like the icons of a popup (see `Jobs::new`).
        static PICTURES: Mutex<()> = Mutex::new(());
        let _one = PICTURES.lock().unwrap_or_else(PoisonError::into_inner);
        let (small, large) = mini_icon(loader, &job.item, &entries, &job.look);
        Box::new(|key, outdated| Done::Preview { key, small, large, outdated })
    });
}

fn probe_worker(queue: &Queue<PathBuf, ()>) {
    while let Some(task) = queue.next() {
        let reachable = task.key.is_dir();
        if let Some((path, (), _)) = queue.finish(task) {
            deliver(Done::Probed { path, reachable });
        }
    }
}

/// All background work for stacks. Has no threads while nothing is going on.
pub(crate) struct Jobs {
    lists: Lane<PathBuf, ListJob>,
    icons: Lane<String, IconJob>,
    pub previews: Lane<String, PreviewJob>,
    probes: Lane<PathBuf, ()>,
    ticket: u64,
}

impl Jobs {
    pub fn new() -> Self {
        Self {
            // A share that hangs does not hold up the next folder.
            lists: Lane::new(1, 3, list_worker),
            // One at a time: with two threads in the shell's icon code at once, Windows
            // keeps more memory each time a popup opens.
            icons: Lane::new(1, 2, icon_worker),
            previews: Lane::new(3, 3, preview_worker),
            probes: Lane::new(2, 2, probe_worker),
            ticket: 0,
        }
    }

    pub fn next_ticket(&mut self) -> u64 {
        self.ticket += 1;
        self.ticket
    }

    /// Replaces any earlier request for a listing. If this folder is just being read, that
    /// result comes first and is followed by a new one.
    pub(super) fn list(&self, dir: PathBuf, job: ListJob) {
        self.lists.request(vec![Request { key: dir, job, again: true }]);
    }

    /// The popup closed: nothing it asked for is needed any more.
    pub(super) fn cancel_popup(&self) {
        self.lists.request(Vec::new());
        self.icons.request(Vec::new());
    }

    pub(super) fn icons(&self, wanted: Vec<(String, IconJob)>) {
        let request = |(key, job)| Request { key, job, again: false };
        self.icons.request(wanted.into_iter().map(request).collect());
    }

    pub(crate) fn probe(&self, folders: Vec<PathBuf>) {
        let request = |key| Request { key, job: (), again: false };
        self.probes.request(folders.into_iter().map(request).collect());
    }

    /// Waits a moment for a listing, so that a fast folder never flashes "Loading".
    pub(super) fn wait_for(&self, ticket: u64, time: Duration) -> Option<Result<Listing, Trouble>> {
        let deadline = Instant::now() + time;
        let mut done = DONE.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let found = done
                .iter()
                .position(|d| matches!(d, Done::Listed { ticket: t, .. } if *t == ticket));
            if let Some(i) = found
                && let Done::Listed { result, .. } = done.remove(i)
            {
                return Some(result);
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            done = ARRIVED.wait_timeout(done, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ItemKind, StackShow, StackSort};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn listing_reports_what_it_could_not_read() {
        let dir = temp("list");
        std::fs::create_dir(dir.join("図面 v1.2")).unwrap();
        std::fs::write(dir.join("報告.txt"), b"12345").unwrap();
        std::fs::write(dir.join("Desktop.INI"), b"").unwrap();
        let go = AtomicBool::new(false);
        let mut all = list(&dir, true, &go).unwrap();
        all.rows.sort_by(|a, b| a.name.cmp(&b.name));
        assert!(all.complete);
        let facts: Vec<_> = all.rows.iter().map(|r| (&*r.name, r.folder, r.link, r.size)).collect();
        assert_eq!(facts[0], ("図面 v1.2", true, false, all.rows[0].size));
        assert_eq!(facts[1], ("報告.txt", false, false, 5));
        assert!(all.rows[1].modified > 0);

        // Titles as before: folders keep everything, files lose the extension.
        let made: Vec<_> = all.rows.iter().map(|r| entry(&dir, r)).collect();
        assert_eq!((made[0].item.title.as_str(), made[1].item.title.as_str()), ("図面 v1.2", "報告"));
        assert_eq!(made[1].item.target, dir.join("報告.txt").to_string_lossy());

        let mut one = Vec::new();
        assert_eq!(read_rows(&dir, &go, 1, |r| one.push(r)), Ok(false));
        assert_eq!(one.len(), 1);
        assert!(!list(&dir, false, &AtomicBool::new(true)).unwrap().complete);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(list(&dir, false, &go).unwrap_err(), Trouble::Unavailable);
        assert_eq!(list(&dir, true, &go).unwrap_err(), Trouble::Unavailable);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(Trouble::from(denied), Trouble::Denied);
    }

    #[test]
    fn preview_follows_the_saved_order_and_filter_beyond_the_first_names() {
        let dir = temp("preview");
        for i in 0..700 {
            std::fs::write(dir.join(format!("{i:03}.txt")), vec![0; i % 7]).unwrap();
        }
        std::fs::create_dir(dir.join("folder")).unwrap();
        std::fs::write(dir.join("zz last.PDF"), vec![0; 90]).unwrap();
        let mut stack = Item::stack("s", dir.to_string_lossy());
        let titles = |stack: &Item| -> Vec<String> {
            let entries = preview_entries(stack, &AtomicBool::new(false));
            entries.into_iter().map(|e| e.item.title).collect()
        };
        let by_name = titles(&stack);
        assert_eq!((by_name.len(), by_name[0].as_str(), by_name[8].as_str()), (9, "folder", "007"));
        stack.folder.sort = StackSort::Size;
        stack.folder.descending = true;
        stack.folder.folders_first = false;
        assert_eq!(titles(&stack)[..2], ["zz last", "006"]);
        stack.folder.extensions = "pdf".into();
        stack.folder.show = StackShow::Files;
        assert_eq!(titles(&stack), ["zz last"]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(titles(&stack).is_empty());
    }

    #[test]
    fn a_literal_percent_name_is_not_a_variable() {
        let row = FileRow::new("%TEMP%.txt", false);
        let e = entry(Path::new(r"C:\x"), &row);
        assert!(e.item.literal_target && e.item.kind == ItemKind::Shortcut);
        assert_eq!(crate::util::item_target(&e.item), r"C:\x\%TEMP%.txt");
    }
}
