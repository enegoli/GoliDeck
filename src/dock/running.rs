//! One transient window index for indicators, click routing and the window picker.
//! Never construct an Item from an observed window or put runtime IDs in Config.
mod native;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_MINIMIZESTART, GetForegroundWindow};

use super::Dock;
use crate::config::{Item, ItemKind, MinimizedView, RunningConfig, WindowClick, WindowSort};
use crate::{resolve, shortcuts, util};

pub(super) use native::{Arrange, Refused};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Window {
    pub hwnd: isize,
    pub title: String,
    pub path: String,
    pub active: bool,
    pub minimized: bool,
    pub monitor: isize,
    app_id: Option<String>,
    identity: native::Identity,
    generation: u64,
}

impl Window {
    fn same_window(&self, other: &Self) -> bool {
        self.hwnd == other.hwnd
            && self.identity == other.identity
            && self.path == other.path
            && self.app_id == other.app_id
    }

    #[cfg(test)]
    pub(super) fn sample(hwnd: isize, path: &str, active: bool, minimized: bool) -> Self {
        Self {
            hwnd,
            title: format!("w{hwnd}"),
            path: path.into(),
            active,
            minimized,
            monitor: 1,
            app_id: None,
            identity: native::Identity::default(),
            generation: hwnd as u64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Activate,
    Minimize,
    Close,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Summary {
    pub count: usize,
    pub active: bool,
    pub minimized: bool,
}

impl Summary {
    fn include(&mut self, window: &Window) {
        self.active |= window.active && !window.minimized;
        self.minimized = (self.count == 0 || self.minimized) && window.minimized;
        self.count += 1;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Image(String),
    App(String),
}

fn image(path: &str) -> Key {
    Key::Image(path.replace('/', "\\").to_lowercase())
}

/// Never use a browser, interpreter, or shared host as a proxy for a document,
/// command line, URL or profile. Unresolved registrations keep launch semantics.
fn key(item: &Item) -> Option<Key> {
    if !matches!(item.kind, ItemKind::Shortcut | ItemKind::Command) || !item.args.trim().is_empty()
    {
        return None;
    }
    let expanded = util::item_target(item);
    let target = expanded.trim_matches('"');
    if let Some(id) = resolve::apps_folder_id(target) {
        return Some(Key::App(id.to_lowercase()));
    }
    let path = Path::new(target);
    if !path.is_absolute()
        || !path.extension()?.eq_ignore_ascii_case("exe")
        || target.contains(['"', '\0'])
        || target.starts_with("\\\\")
    {
        return None;
    }
    Some(image(target))
}

/// Every key that windows of this item can have. Reads shortcut files and searches the
/// program folders, which can take several milliseconds per item: worker thread only.
fn match_keys(item: &Item) -> Vec<Key> {
    let resolved = if shortcuts::is_shortcut(item) {
        let Some(link) = shortcuts::window_target(item) else {
            return Vec::new();
        };
        link
    } else {
        item.clone()
    };
    let mut id = key(&resolved);
    if id.is_none()
        && matches!(resolved.kind, ItemKind::Shortcut | ItemKind::Command)
        && resolved.args.trim().is_empty()
    {
        let target = util::item_target(&resolved);
        let name = target.trim_matches('"');
        if !name.contains(['\\', '/', ':', '"', ' ', '\t'])
            && Path::new(name)
                .extension()
                .is_none_or(|ext| ext.eq_ignore_ascii_case("exe"))
            && let Some(file) = resolve::find_program(name)
        {
            id = key(&Item::shortcut("", file));
        }
    }
    let Some(id) = id else { return Vec::new() };
    let mut keys = Vec::new();
    if let Key::Image(path) = &id {
        for (aumid, exe) in native::packaged_keys(path) {
            keys.push(Key::App(aumid.to_lowercase()));
            if Path::new(&exe).is_absolute() {
                keys.push(image(&exe));
            }
        }
    }
    keys.push(id);
    keys
}

/// An item (or an item of a group) and where it is in the dock.
type Slot = (usize, Option<usize>);
type Registrations = HashMap<Key, Vec<Slot>>;

fn slots(items: &[Item]) -> impl Iterator<Item = (Slot, &Item)> {
    items.iter().enumerate().flat_map(|(i, item)| {
        let (own, children) = if item.kind == ItemKind::Group {
            (None, item.children.as_slice())
        } else {
            (Some(((i, None), item)), Default::default())
        };
        let children = children.iter().enumerate();
        own.into_iter()
            .chain(children.map(move |(child, entry)| ((i, Some(child)), entry)))
    })
}

/// The keys of the items at the last scan, so that moving or renaming items does not
/// have to read all of them again.
#[derive(Default)]
struct Resolved(Vec<(Item, Vec<Key>)>);

impl Resolved {
    fn new(items: &[Item]) -> Self {
        Self(slots(items).map(|(_, item)| (item.clone(), match_keys(item))).collect())
    }

    /// None for an item that is new, or starts something else now.
    fn keys(&self, item: &Item) -> Option<&[Key]> {
        // Everything that the target of a shortcut is combined with, see `shortcuts`.
        let same = |known: &Item| {
            known.kind == item.kind
                && known.target == item.target
                && known.literal_target == item.literal_target
                && known.args == item.args
                && known.literal_args == item.literal_args
                && known.workdir == item.workdir
                && known.browser == item.browser
                && known.run == item.run
                && known.admin == item.admin
        };
        let (_, keys) = self.0.iter().find(|(known, _)| same(known))?;
        Some(keys)
    }

    fn registrations(&self, items: &[Item]) -> Registrations {
        let mut result = Registrations::new();
        for (slot, item) in slots(items) {
            for key in self.keys(item).unwrap_or_default() {
                let slots = result.entry(key.clone()).or_default();
                if !slots.contains(&slot) {
                    slots.push(slot);
                }
            }
        }
        result
    }
}

#[derive(Default, PartialEq, Eq)]
struct Index {
    summaries: HashMap<Slot, Summary>,
    matches: HashMap<Slot, Vec<isize>>,
    minimized: Vec<isize>,
}

impl Index {
    fn add(&mut self, slot: Slot, window: &Window) {
        let group = self.matches.entry(slot).or_default();
        if group.last() != Some(&window.hwnd) {
            group.push(window.hwnd);
            self.summaries.entry(slot).or_default().include(window);
        }
    }

    fn build(windows: &[Window], targets: &Registrations, cfg: &RunningConfig) -> Self {
        let mut index = Self::default();
        for w in windows {
            let mut registered = false;
            let app = w.app_id.as_ref().map(|id| Key::App(id.to_lowercase()));
            for k in [Some(image(&w.path)), app].into_iter().flatten() {
                if let Some(slots) = targets.get(&k) {
                    registered = true;
                    for &(i, child) in slots {
                        index.add((i, child), w);
                        if child.is_some() {
                            index.add((i, None), w);
                        }
                    }
                }
            }
            if cfg.management
                && w.minimized
                && match cfg.minimized_view {
                    MinimizedView::Registered => false,
                    MinimizedView::Group => true,
                    MinimizedView::Unregistered => !registered,
                }
            {
                index.minimized.push(w.hwnd);
            }
        }
        index
    }
}

struct Scan {
    windows: Vec<Window>,
    resolved: Resolved,
}

#[derive(Default)]
pub(super) struct Tracker {
    hooks: Option<native::Hooks>,
    scan: Option<Receiver<Scan>>,
    rescan: bool,
    resolved: Resolved,
    targets: Registrations,
    windows: Vec<Window>,
    pending: HashMap<isize, Instant>,
    recreate: HashSet<isize>,
    index: Index,
    generation: u64,
    foreground: isize,
    pub hover: Option<(usize, Instant)>,
    pub shown: Option<usize>,
}

impl Tracker {
    pub fn summary(&self, item: usize) -> Summary {
        self.index
            .summaries
            .get(&(item, None))
            .copied()
            .unwrap_or_default()
    }

    pub fn child_summary(&self, owner: usize, child: usize) -> Summary {
        self.index
            .summaries
            .get(&(owner, Some(child)))
            .copied()
            .unwrap_or_default()
    }

    pub fn minimized_count(&self) -> usize {
        self.index.minimized.len()
    }

    pub fn tracking(&self) -> bool {
        self.hooks.is_some()
    }

    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub fn item_windows(&self, item: usize) -> Vec<Window> {
        self.rows(Some((item, None)))
    }

    pub fn child_windows(&self, owner: usize, child: usize) -> Vec<Window> {
        self.rows(Some((owner, Some(child))))
    }

    pub fn minimized_windows(&self) -> Vec<Window> {
        self.rows(None)
    }

    pub fn operate(&self, row: &Window, op: Operation) -> bool {
        if !self.current(row) || !row.valid() {
            return false;
        }
        row.perform(op)
    }

    pub fn system_event(&mut self, event: u32, handle: isize) {
        if self.hooks.is_none() || handle == 0 {
            return;
        }
        let now = Instant::now();
        self.pending.entry(handle).or_insert(now);
        if event == EVENT_SYSTEM_MINIMIZESTART {
            // Windows sends START before the minimize animation changes IsIconic.
            self.pending
                .insert(handle, now + Duration::from_millis(280));
        }
    }

    fn start_scan(&mut self, items: &[Item]) {
        if self.scan.is_some() {
            self.rescan = true;
            return;
        }
        let (tx, rx) = mpsc::channel();
        let items = items.to_vec();
        self.rescan = false;
        self.pending.clear();
        if std::thread::Builder::new()
            .name("window-index".into())
            .spawn(move || {
                let _com = util::ComGuard::new(COINIT_APARTMENTTHREADED);
                let resolved = Resolved::new(&items);
                let windows = native::enumerate();
                let _ = tx.send(Scan { windows, resolved });
            })
            .is_ok()
        {
            self.scan = Some(rx);
        }
    }

    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn adopt_windows(&mut self, mut windows: Vec<Window>) {
        for window in &mut windows {
            let known = self.windows.iter().find(|old| old.same_window(window));
            let known = known.map(|old| old.generation);
            let recreated = self.recreate.remove(&window.hwnd);
            window.generation = match known {
                Some(generation) if !recreated => generation,
                _ => self.next_generation(),
            };
        }
        self.windows = windows;
    }

    /// The items were moved, edited or replaced. New ones match no window before the
    /// next scan, which reads them on its own thread.
    fn set_items(&mut self, items: &[Item]) {
        self.targets = self.resolved.registrations(items);
    }

    fn update_window(&mut self, handle: isize) -> bool {
        let mut old = self.windows.iter().position(|w| w.hwnd == handle);
        if self.recreate.remove(&handle)
            && let Some(i) = old
        {
            self.windows.remove(i);
            old = None;
        }
        let Some(mut window) = Window::read(handle) else {
            if let Some(i) = old {
                self.windows.remove(i);
            }
            return old.is_some();
        };
        if let Some(i) = old
            && window.same_window(&self.windows[i])
        {
            window.generation = self.windows[i].generation;
            let changed = window != self.windows[i];
            self.windows[i] = window;
            return changed;
        }
        if let Some(i) = old {
            self.windows.remove(i);
        }
        window.generation = self.next_generation();
        self.windows.push(window);
        true
    }

    /// Called by the existing 50 ms input poll. Idle ticks do not enumerate or
    /// query Windows. Limit incremental work even when an app creates many HWNDs.
    fn poll(&mut self, items: &[Item], cfg: &RunningConfig) -> bool {
        if self.hooks.is_none() {
            return false;
        }
        let changes = native::changes();
        self.rescan |= changes.rescan;
        self.recreate.extend(changes.recreate);
        let now = Instant::now();
        let mut dirty = false;
        for (handle, destroyed) in changes.handles {
            if destroyed && let Some(i) = self.windows.iter().position(|w| w.hwnd == handle) {
                self.windows.remove(i);
                dirty = true;
            }
            self.pending.entry(handle).or_insert(now);
        }
        if let Some(rx) = &self.scan {
            match rx.try_recv() {
                Ok(scan) if !self.rescan => {
                    self.scan = None;
                    self.adopt_windows(scan.windows);
                    self.resolved = scan.resolved;
                    self.set_items(items);
                    dirty = true;
                }
                Err(TryRecvError::Empty) => return false,
                _ => self.scan = None,
            }
        }
        if self.rescan {
            self.start_scan(items);
            return false;
        }
        if self.pending.is_empty() && !dirty {
            return false;
        }
        let due: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, when)| **when <= now)
            .take(8)
            .map(|(&h, _)| h)
            .collect();
        for h in due {
            self.pending.remove(&h);
            dirty |= self.update_window(h);
        }
        let foreground = unsafe { GetForegroundWindow() }.0 as isize;
        if self.foreground != foreground || dirty {
            self.foreground = foreground;
            if let Some(i) = self.windows.iter().position(|w| w.hwnd == foreground)
                && i != 0
            {
                let top = self.windows.remove(i);
                self.windows.insert(0, top);
            }
            for w in &mut self.windows {
                w.active = w.hwnd == foreground;
            }
            return self.reindex(cfg);
        }
        false
    }

    fn reindex(&mut self, cfg: &RunningConfig) -> bool {
        let next = Index::build(&self.windows, &self.targets, cfg);
        let redraw = (cfg.indicator && self.index.summaries != next.summaries)
            || self.index.minimized.len() != next.minimized.len();
        self.index = next;
        redraw
    }

    fn rows(&self, slot: Option<Slot>) -> Vec<Window> {
        let handles = match slot {
            Some(slot) => self
                .index
                .matches
                .get(&slot)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            None => &self.index.minimized,
        };
        let wanted: HashSet<_> = handles.iter().copied().collect();
        self.windows
            .iter()
            .filter(|w| wanted.contains(&w.hwnd))
            .cloned()
            .collect()
    }

    fn listed(&self, row: &Window) -> bool {
        self.windows
            .iter()
            .any(|w| w.generation == row.generation && w.same_window(row))
    }

    pub(super) fn current(&self, row: &Window) -> bool {
        self.hooks.is_some() && self.listed(row)
    }
}

/// Groups and stacks open a popup. They are not launch targets.
pub(super) fn can_launch_item(item: &Item) -> bool {
    matches!(
        item.kind,
        ItemKind::Shortcut | ItemKind::Web | ItemKind::Command | ItemKind::RecycleBin
    )
}

impl Dock {
    pub(super) fn configure_tracking(&mut self, items_changed: bool) {
        let cfg = &self.cfg.running;
        if self.offscreen || !(cfg.indicator || cfg.management) {
            self.running = Tracker::default();
            return;
        }
        let tracker = &mut self.running;
        tracker.hover = None;
        tracker.shown = None;
        if items_changed || tracker.hooks.is_none() {
            tracker.hooks.get_or_insert_with(native::Hooks::install);
            // Keep the last window index until the new scan arrives. Clearing it
            // would make a management click look like the app is not running.
            if items_changed {
                tracker.set_items(&self.cfg.items);
                tracker.reindex(cfg);
            }
            tracker.start_scan(&self.cfg.items);
        } else {
            tracker.reindex(cfg);
        }
    }

    pub(super) fn update_tracking(&mut self) {
        let before = self.running.minimized_count();
        if !self.running.tracking() {
            return;
        }
        let redraw = self.running.poll(&self.cfg.items, &self.cfg.running);
        self.needs_redraw |= redraw;
        if self.cfg.running.management && before != self.running.minimized_count() {
            self.relayout();
            self.needs_redraw = true;
        }
    }

    pub(super) fn filtered_windows(&self, mut rows: Vec<Window>) -> Vec<Window> {
        let cfg = &self.cfg.running;
        if cfg.only_minimized {
            rows.retain(|w| w.minimized);
        }
        if cfg.current_monitor
            && let Some(mon) = &self.monitor
        {
            let handle = mon.handle.0 as isize;
            rows.retain(|w| w.monitor == handle);
        }
        match cfg.sort {
            WindowSort::Recent => {}
            WindowSort::Title => rows.sort_by_key(|a| a.title.to_lowercase()),
            WindowSort::Minimized => rows.sort_by_key(|w| !w.minimized),
        }
        rows
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClickPlan {
    Launch,
    Activate(usize),
    ToggleMinimize(usize),
    List,
    Cycle(usize),
}

/// Decide the click action from a stable snapshot. Shift always launches.
pub(super) fn plan_click(
    management: bool,
    click: WindowClick,
    shift: bool,
    windows: &[Window],
) -> ClickPlan {
    if !management || shift || click == WindowClick::Launch || windows.is_empty() {
        return ClickPlan::Launch;
    }
    match click {
        WindowClick::Launch => ClickPlan::Launch,
        WindowClick::Activate => ClickPlan::Activate(0),
        WindowClick::Toggle => {
            if windows.iter().any(|w| w.active && !w.minimized) {
                let i = windows
                    .iter()
                    .position(|w| w.active && !w.minimized)
                    .unwrap_or(0);
                ClickPlan::ToggleMinimize(i)
            } else {
                ClickPlan::Activate(0)
            }
        }
        WindowClick::List => {
            if windows.len() > 1 {
                ClickPlan::List
            } else {
                ClickPlan::Activate(0)
            }
        }
        WindowClick::Cycle => {
            if let Some(i) = windows.iter().position(|w| w.active && !w.minimized) {
                ClickPlan::Cycle((i + 1) % windows.len())
            } else {
                ClickPlan::Activate(0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Item, ItemKind};

    fn window(hwnd: isize, path: &str, active: bool, minimized: bool) -> Window {
        Window::sample(hwnd, path, active, minimized)
    }

    #[test]
    fn arguments_and_urls_are_never_treated_as_running_apps() {
        let mut item = Item::shortcut("Doc", r"C:\Apps\editor.exe");
        item.args = "file.txt".into();
        assert!(key(&item).is_none());
        let web = Item {
            kind: ItemKind::Web,
            target: "https://example.com".into(),
            ..Default::default()
        };
        assert!(key(&web).is_none());
        let exe = Item::shortcut("Editor", r"C:\Apps\editor.exe");
        assert_eq!(key(&exe), Some(image(r"C:\Apps\editor.exe")));
        let store = Item::shortcut("Store", r"shell:AppsFolder\Contoso.App_123!App");
        assert!(matches!(key(&store), Some(Key::App(_))));
    }

    #[test]
    fn grouped_and_duplicate_registrations_share_the_same_windows() {
        let items = vec![
            Item::shortcut("A", r"C:\Apps\a.exe"),
            Item {
                kind: ItemKind::Group,
                children: vec![Item::shortcut("A2", r"C:\Apps\a.exe")],
                ..Default::default()
            },
        ];
        let targets = Resolved::new(&items).registrations(&items);
        let windows = [
            window(10, r"C:\Apps\a.exe", true, false),
            window(11, r"C:\Apps\a.exe", false, true),
        ];
        let index = Index::build(
            &windows,
            &targets,
            &RunningConfig {
                indicator: true,
                ..Default::default()
            },
        );
        assert_eq!(index.summaries.get(&(0, None)).map(|s| s.count), Some(2));
        assert_eq!(index.summaries.get(&(1, None)).map(|s| s.count), Some(2));
        assert_eq!(index.summaries.get(&(1, Some(0))).map(|s| s.count), Some(2));
        assert!(index.summaries.get(&(0, None)).unwrap().active);
        assert!(!index.summaries.get(&(0, None)).unwrap().minimized);
        assert!(index.minimized.is_empty());
    }

    #[test]
    fn unregistered_minimized_windows_stay_out_of_saved_items() {
        let items = [Item::shortcut("A", r"C:\Apps\a.exe")];
        let targets = Resolved::new(&items).registrations(&items);
        let windows = [
            window(10, r"C:\Apps\a.exe", false, true),
            window(20, r"C:\Apps\other.exe", false, true),
        ];
        let cfg = RunningConfig {
            management: true,
            minimized_view: MinimizedView::Unregistered,
            ..Default::default()
        };
        let index = Index::build(&windows, &targets, &cfg);
        assert_eq!(index.minimized, [20]);
        let saved = crate::config::Config {
            items: items.to_vec(),
            running: cfg.clone(),
            ..Default::default()
        };
        let text = toml::to_string(&saved).unwrap();
        assert_eq!(saved.items, items);
        assert!(!text.contains("hwnd"));
        let grouped = Index::build(
            &windows,
            &targets,
            &RunningConfig {
                management: true,
                minimized_view: MinimizedView::Group,
                ..cfg
            },
        );
        assert_eq!(grouped.minimized, [10, 20]);
    }

    #[test]
    fn click_plan_keeps_launch_as_the_default_and_shift_override() {
        let idle = [window(1, r"C:\a.exe", false, false)];
        let two = [
            window(1, r"C:\a.exe", true, false),
            window(2, r"C:\a.exe", false, false),
        ];
        assert_eq!(
            plan_click(false, WindowClick::Toggle, false, &idle),
            ClickPlan::Launch
        );
        assert_eq!(
            plan_click(true, WindowClick::Toggle, true, &idle),
            ClickPlan::Launch
        );
        assert_eq!(
            plan_click(true, WindowClick::Launch, false, &idle),
            ClickPlan::Launch
        );
        assert_eq!(
            plan_click(true, WindowClick::Activate, false, &idle),
            ClickPlan::Activate(0)
        );
        assert_eq!(
            plan_click(true, WindowClick::Toggle, false, &two),
            ClickPlan::ToggleMinimize(0)
        );
        assert_eq!(
            plan_click(true, WindowClick::List, false, &idle),
            ClickPlan::Activate(0)
        );
        assert_eq!(
            plan_click(true, WindowClick::List, false, &two),
            ClickPlan::List
        );
        assert_eq!(
            plan_click(true, WindowClick::Cycle, false, &two),
            ClickPlan::Cycle(1)
        );
        assert_eq!(
            plan_click(true, WindowClick::Activate, false, &[]),
            ClickPlan::Launch
        );
    }

    #[test]
    fn reused_hwnd_with_a_new_generation_is_not_the_same_live_window() {
        let mut tracker = Tracker::default();
        let mut live = window(10, r"C:\Apps\a.exe", true, false);
        live.generation = 4;
        tracker.windows.push(live.clone());
        let mut stale = live.clone();
        stale.generation = 3;
        assert!(tracker.listed(&live));
        assert!(!tracker.listed(&stale));
        assert!(!tracker.current(&live));
    }

    #[test]
    fn rescan_keeps_generation_for_the_same_live_window() {
        let mut tracker = Tracker::default();
        let mut live = window(10, r"C:\Apps\a.exe", true, false);
        live.generation = 7;
        tracker.windows.push(live.clone());
        tracker.generation = 7;
        let mut scanned = live.clone();
        scanned.generation = 0;
        tracker.adopt_windows(vec![scanned]);
        assert_eq!(tracker.windows[0].generation, 7);
        assert!(tracker.listed(&live));

        tracker.recreate.insert(10);
        let mut recreated = live.clone();
        recreated.generation = 0;
        tracker.adopt_windows(vec![recreated]);
        assert_ne!(tracker.windows[0].generation, 7);
        assert!(!tracker.listed(&live));
    }

    #[test]
    fn moved_and_renamed_items_keep_their_windows_until_the_next_scan() {
        let app = |name: &str| Item::shortcut(name, format!(r"C:\Apps\{name}.exe"));
        let mut tracker = Tracker::default();
        tracker.windows.push(window(10, r"C:\Apps\a.exe", false, false));
        tracker.resolved = Resolved::new(&[app("a"), app("b")]);

        let mut renamed = app("a");
        renamed.title = "Editor".into();
        let group = Item {
            kind: ItemKind::Group,
            children: vec![app("b"), renamed],
            ..Default::default()
        };
        tracker.set_items(&[app("new"), group]);
        tracker.reindex(&RunningConfig::default());
        assert_eq!(tracker.child_windows(1, 1).len(), 1);
        assert_eq!(tracker.item_windows(1).len(), 1);
        assert!(tracker.item_windows(0).is_empty());

        // The same file with arguments is something else.
        let mut other = app("a");
        other.args = "/new".into();
        tracker.set_items(&[other]);
        tracker.reindex(&RunningConfig::default());
        assert!(tracker.item_windows(0).is_empty());
    }

    #[test]
    fn unfinished_scan_is_not_treated_as_a_closed_app() {
        let mut tracker = Tracker::default();
        assert!(!tracker.scanning());
        tracker.start_scan(&[]);
        assert!(tracker.scanning());
        assert!(tracker.item_windows(0).is_empty());
    }

    #[test]
    fn groups_and_stacks_cannot_open_a_new_window() {
        assert!(!can_launch_item(&Item {
            kind: ItemKind::Group,
            ..Default::default()
        }));
        assert!(!can_launch_item(&Item {
            kind: ItemKind::Stack,
            target: r"C:\Apps".into(),
            ..Default::default()
        }));
        assert!(can_launch_item(&Item::shortcut("A", r"C:\Apps\a.exe")));
    }

    #[test]
    fn appexeclink_reads_the_package_id_and_image_path() {
        let mut data = Vec::new();
        data.extend(3u32.to_le_bytes());
        for text in [
            "Contoso.App_123",
            "Contoso.App_123!App",
            r"C:\Program Files\WindowsApps\Contoso.App\app.exe",
            "0",
        ] {
            for unit in text.encode_utf16() {
                data.extend(unit.to_le_bytes());
            }
            data.extend(0u16.to_le_bytes());
        }
        let mut buffer = vec![0u8; 8 + data.len()];
        buffer[0..4].copy_from_slice(&0x8000_001Bu32.to_le_bytes());
        buffer[4..6].copy_from_slice(&(data.len() as u16).to_le_bytes());
        buffer[8..].copy_from_slice(&data);
        assert_eq!(
            native::parse_appexeclink(&buffer),
            Some((
                "Contoso.App_123!App".into(),
                r"C:\Program Files\WindowsApps\Contoso.App\app.exe".into()
            ))
        );
        assert_eq!(native::parse_appexeclink(&[0; 8]), None);
    }

    #[test]
    fn packaged_stub_lookup_ignores_an_unrelated_folder() {
        assert!(native::packaged_keys(r"C:\Tools\notepad.exe").is_empty());
    }
}
