//! Change notifications for folders (skins, folder stacks).
//!
//! The handles are waited on by the dock's message loop together with its frame timer,
//! so watching costs nothing while nothing changes.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::core::HSTRING;

/// What a watched folder is for.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchKind {
    /// A folder that contains skins.
    Skins,
    /// The folder shown by a folder stack.
    Folder(PathBuf),
}

pub struct DirWatch {
    pub kind: WatchKind,
    pub path: PathBuf,
    handle: HANDLE,
}

impl DirWatch {
    /// Watches a folder for added, removed, renamed and changed files.
    pub fn new(path: &Path, subtree: bool, kind: WatchKind) -> Option<DirWatch> {
        if !path.is_dir() {
            return None;
        }
        let filter: FILE_NOTIFY_CHANGE = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_SIZE;
        let handle = unsafe { FindFirstChangeNotificationW(&HSTRING::from(path.as_os_str()), subtree, filter).ok()? };
        if handle.is_invalid() {
            return None;
        }
        Some(DirWatch { kind, path: path.to_path_buf(), handle })
    }

    pub fn handle(&self) -> HANDLE {
        self.handle
    }

    /// Must be called after the handle was signaled, to wait for the next change.
    pub fn rearm(&self) -> bool {
        unsafe { FindNextChangeNotification(self.handle).is_ok() }
    }
}

impl Drop for DirWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.handle);
        }
    }
}
