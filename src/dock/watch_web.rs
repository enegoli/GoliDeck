//! Folder watchers (skins & folder stacks), background web title/icon fetches,
//! settings-window hold state, and Recycle Bin polling.

use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};
use windows::core::PCWSTR;

use super::skin::Skin;
use super::state::Dock;
use super::{MAX_FOLDER_WATCHES, TIMER_SETTINGS, TIMER_WATCH, WEB_DONE_QUEUE, WM_APP_WEB_DONE};
use crate::config::{Item, ItemKind, Layering};

pub(crate) fn query_recycle_full() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() && info.i64NumItems > 0 }
}

impl Dock {
    /// The settings window opened or closed: while it is open the dock is shown whatever
    /// the auto-hide setting, so changes can be seen; afterwards the normal state returns.
    pub(crate) fn set_settings_open(&mut self, open: bool) {
        if open == self.settings_open {
            return;
        }
        self.settings_open = open;
        unsafe {
            if open {
                SetTimer(Some(self.hwnd), TIMER_SETTINGS, 1500, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS);
            }
        }
        if open {
            self.reveal_state = true;
            self.edge_since = None;
            self.leave_since = None;
            self.check_fullscreen();
        } else {
            // Hide again after the usual delay (auto-hide), unless the cursor is on the dock.
            self.leave_since = Some(Instant::now());
            self.popped = false;
        }
        self.apply_layering();
        self.needs_redraw = true;
        self.frame();
    }

    /// Reads the current skin's files again (they were edited or the folder changed).
    /// A broken skin falls back to the built-in look inside `Skin::load`.
    pub(crate) fn reload_skin(&mut self) {
        self.skin = Skin::load_for(&self.loader, &self.cfg.style);
        self.skin_bmps = None;
        self.relayout();
        self.needs_redraw = true;
    }

    /// Watches the skin folders and the folders of folder stacks.
    pub(crate) fn refresh_watches(&mut self) {
        if self.offscreen {
            return;
        }
        let mut wanted: Vec<(PathBuf, bool, crate::watch::WatchKind)> = crate::paths::skin_dirs()
            .into_iter()
            .map(|d| (d, true, crate::watch::WatchKind::Skins))
            .collect();
        let mut folders: Vec<PathBuf> = Vec::new();
        for item in &self.cfg.items {
            if item.is_folder_stack() {
                let p = PathBuf::from(crate::util::expand_env(item.target.trim()));
                if !folders.contains(&p) && folders.len() < MAX_FOLDER_WATCHES {
                    folders.push(p);
                }
            }
        }
        wanted.extend(
            folders
                .into_iter()
                .map(|p| (p.clone(), false, crate::watch::WatchKind::Folder(p))),
        );
        // Keep the watches that are still wanted, open the new ones.
        let mut old = std::mem::take(&mut self.watches);
        for (path, subtree, kind) in wanted {
            if let Some(k) = old.iter().position(|w| w.path == path && w.kind == kind) {
                self.watches.push(old.swap_remove(k));
            } else if let Some(w) = crate::watch::DirWatch::new(&path, subtree, kind) {
                self.watches.push(w);
            }
        }
    }

    /// A watched folder changed: wait a moment for more changes, then react once.
    pub(crate) fn on_watch(&mut self, k: usize) {
        let Some(w) = self.watches.get(k) else { return };
        let kind = w.kind.clone();
        if !w.rearm() {
            self.watches.remove(k);
        }
        if !self.watch_hits.contains(&kind) {
            self.watch_hits.push(kind);
        }
        unsafe { SetTimer(Some(self.hwnd), TIMER_WATCH, 400, None) };
    }

    pub(crate) fn apply_watch_hits(&mut self) {
        let hits = std::mem::take(&mut self.watch_hits);
        for kind in hits {
            match kind {
                crate::watch::WatchKind::Skins => {
                    crate::util::log("skin folder changed: reloading the skin");
                    self.reload_skin();
                }
                crate::watch::WatchKind::Folder(path) => self.folder_changed(&path),
            }
        }
        self.frame();
    }

    /// The contents of a folder stack's folder changed.
    fn folder_changed(&mut self, path: &Path) {
        let matches = |item: &Item| {
            item.is_folder_stack()
                && Path::new(&crate::util::expand_env(item.target.trim())) == path
        };
        let owners: Vec<usize> = self
            .cfg
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| matches(it))
            .map(|(i, _)| i)
            .collect();
        for &i in &owners {
            if let Some(slot) = self.icons.get_mut(i) {
                *slot = None;
            }
        }
        if !owners.is_empty() {
            self.reload_icons();
        }
        if let Some(owner) = self.stack_owner()
            && owners.contains(&owner) {
                self.open_stack(owner);
            }
    }

    /// Starts fetching titles / icons of web items that have none cached yet.
    pub(crate) fn fetch_web_info(&mut self) {
        if self.offscreen {
            return;
        }
        let mut urls = Vec::new();
        let visit = |item: &Item, urls: &mut Vec<String>| {
            if let Some(url) = item.web_url()
                && item.icon.trim().is_empty()
                    && crate::web::needs_fetch(url)
                    && !self.web_pending.contains(url)
                {
                    urls.push(url.to_string());
                }
        };
        for item in &self.cfg.items {
            visit(item, &mut urls);
            for c in &item.children {
                visit(c, &mut urls);
            }
        }
        urls.sort();
        urls.dedup();
        if urls.is_empty() {
            return;
        }
        self.web_pending.extend(urls.iter().cloned());
        let target = self.hwnd.0 as isize;
        crate::web::spawn_fetch(urls, move |info| {
            if let Ok(mut q) = WEB_DONE_QUEUE.lock() {
                q.push(info);
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(target as *mut _)),
                    WM_APP_WEB_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    pub(crate) fn on_page_info(&mut self, info: crate::web::PageInfo) {
        self.web_pending.remove(&info.url);
        let same = |it: &Item| it.web_url() == Some(info.url.as_str());
        if let Some(title) = info.title.clone().filter(|t| !t.trim().is_empty()) {
            let untitled = |it: &Item| {
                same(it) && (it.title.trim().is_empty() || it.title.trim() == it.target.trim())
            };
            let needs = self
                .cfg
                .items
                .iter()
                .any(|it| untitled(it) || it.children.iter().any(untitled));
            if needs {
                self.modify_config(|c| {
                    for it in c.items.iter_mut() {
                        if untitled(it) {
                            it.title = title.clone();
                        }
                        for ch in it.children.iter_mut() {
                            if untitled(ch) {
                                ch.title = title.clone();
                            }
                        }
                    }
                });
            }
        }
        if info.icon.is_some() {
            for (i, item) in self.cfg.items.iter().enumerate() {
                if (same(item) || item.children.iter().any(same))
                    && let Some(slot) = self.icons.get_mut(i) {
                        *slot = None;
                    }
            }
            self.stack_icons.clear();
            self.reload_icons();
        }
        self.frame();
    }

    pub(crate) fn wants_poll(&self) -> bool {
        self.cfg.behavior.auto_hide
            || (self.cfg.behavior.popup_on_mouseover
                && self.cfg.position.layering == Layering::Normal)
            || self.hovering
            || self.zoom > 0.0
    }

    pub(crate) fn check_recycle(&mut self) {
        if !self.window_visible || !self.cfg.items.iter().any(|i| i.kind == ItemKind::RecycleBin) {
            return;
        }
        let full = query_recycle_full();
        if full != self.recycle_full {
            self.recycle_full = full;
            for (i, item) in self.cfg.items.iter().enumerate() {
                if item.kind == ItemKind::RecycleBin
                    && let Some(slot) = self.icons.get_mut(i) {
                        *slot = None;
                    }
            }
            self.reload_icons();
        }
    }
}
