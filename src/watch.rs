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
    /// A subfolder on screen in an open stack. Ends with it.
    Level(PathBuf),
}

pub struct DirWatch {
    pub kind: WatchKind,
    pub path: PathBuf,
    handle: HANDLE,
}

impl DirWatch {
    /// Retry just the stack being opened. Never poll disconnected folders
    /// or count skin watches against the stack budget.
    pub fn ensure_folder(watches: &mut Vec<Self>, path: PathBuf, limit: usize) {
        let mut count = 0;
        for watch in watches.iter() {
            if let WatchKind::Folder(folder) = &watch.kind {
                if folder == &path {
                    return;
                }
                count += 1;
            }
        }
        if count < limit
            && let Some(watch) = Self::new(&path, false, WatchKind::Folder(path.clone()))
        {
            watches.push(watch);
        }
    }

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

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::WaitForSingleObject;

    #[test]
    #[ignore = "creates a Windows change notification for a temporary folder"]
    fn folder_retry_restores_notifications_without_duplicates() {
        let path = std::env::temp_dir().join(format!("golideck-watch-{}", std::process::id()));
        let mut watches = Vec::new();
        DirWatch::ensure_folder(&mut watches, path.clone(), 1);
        assert!(watches.is_empty());
        std::fs::create_dir(&path).unwrap();
        for _ in 0..2 {
            DirWatch::ensure_folder(&mut watches, path.clone(), 2);
        }
        let child = path.join("test");
        std::fs::create_dir(&child).unwrap();
        assert_eq!(unsafe { WaitForSingleObject(watches[0].handle(), 2000) }, WAIT_OBJECT_0);
        assert!(watches[0].rearm());
        DirWatch::ensure_folder(&mut watches, child.clone(), 1);
        assert_eq!(watches.len(), 1);
        watches.clear();
        DirWatch::ensure_folder(&mut watches, path.clone(), 1);
        std::fs::remove_dir(child).unwrap();
        assert_eq!(unsafe { WaitForSingleObject(watches[0].handle(), 2000) }, WAIT_OBJECT_0);
        drop(watches);
        std::fs::remove_dir(path).unwrap();
    }
}
