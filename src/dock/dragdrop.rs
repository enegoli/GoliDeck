//! OLE drop target: files from Explorer, apps from the Start menu (also Store apps,
//! which have no file), and links dragged out of a web browser.

use windows::Win32::Foundation::{HGLOBAL, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, HDROP, ILCombine, ILFree, SHGetNameFromIDList, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::w;
use windows_core::{Ref, Result, implement};

/// One thing dropped onto the dock.
#[derive(Clone, Debug, PartialEq)]
pub struct Dropped {
    /// A file system path, a shell target (`shell:AppsFolder\…`) or a web URL.
    pub target: String,
    /// Display name offered by the source (the app name, the page title).
    pub title: Option<String>,
}

impl Dropped {
    pub fn file(path: &str) -> Dropped {
        Dropped { target: path.to_string(), title: None }
    }

    pub fn is_url(&self) -> bool {
        crate::config::is_web_url(&self.target)
    }

    /// A file or folder (something that can be copied, moved or recycled).
    pub fn is_file(&self) -> bool {
        // "::{...}" names a shell object such as This PC.
        !self.is_url()
            && !self.target.starts_with("::")
            && !self.target.to_ascii_lowercase().starts_with("shell:")
    }
}

/// Callbacks into the dock.
pub trait DropHandler {
    fn drag_enter(&mut self, data: Vec<Dropped>, x: i32, y: i32, keys: u32) -> DROPEFFECT;
    fn drag_over(&mut self, x: i32, y: i32, keys: u32) -> DROPEFFECT;
    fn drag_leave(&mut self);
    fn drop_files(&mut self, x: i32, y: i32, keys: u32, source: DROPEFFECT) -> DROPEFFECT;
}

pub type HandlerBridge = fn(&mut dyn FnMut(&mut dyn DropHandler));

#[implement(IDropTarget)]
pub struct DropTarget {
    pub handler: HandlerBridge,
}

fn format(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Runs `f` with the bytes of a clipboard format of the data object (HGLOBAL only).
fn with_data<R>(obj: &IDataObject, cf: u16, f: impl FnOnce(&[u8]) -> Option<R>) -> Option<R> {
    if cf == 0 {
        return None;
    }
    unsafe {
        let mut medium = obj.GetData(&format(cf)).ok()?;
        let hglobal: HGLOBAL = medium.u.hGlobal;
        let ptr = GlobalLock(hglobal);
        let mut out = None;
        if !ptr.is_null() {
            let size = GlobalSize(hglobal).min(16 << 20);
            out = f(std::slice::from_raw_parts(ptr as *const u8, size));
            let _ = GlobalUnlock(hglobal);
        }
        ReleaseStgMedium(&mut medium);
        out
    }
}

fn utf16_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn files_of(obj: &IDataObject) -> Vec<Dropped> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = obj.GetData(&format(CF_HDROP.0)) else { return out };
        let hglobal = medium.u.hGlobal;
        let ptr = GlobalLock(hglobal);
        if !ptr.is_null() {
            let hdrop = HDROP(ptr);
            let n = DragQueryFileW(hdrop, u32::MAX, None).min(1000);
            for i in 0..n {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                out.push(Dropped::file(&crate::util::from_wide(&buf)));
            }
            let _ = GlobalUnlock(hglobal);
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

fn name_of(pidl: *const ITEMIDLIST, sigdn: SIGDN) -> Option<String> {
    unsafe { SHGetNameFromIDList(pidl, sigdn).ok().and_then(crate::util::take_co_string) }
}

/// Items of a "Shell IDList Array": what the Start menu and Explorer put on a drag.
/// Start menu apps (including Store apps) have no file, only a parsing name in the
/// Applications folder, which is turned into a `shell:AppsFolder\…` target.
fn shell_items_of(obj: &IDataObject) -> Vec<Dropped> {
    let cf = unsafe { RegisterClipboardFormatW(w!("Shell IDList Array")) } as u16;
    with_data(obj, cf, |bytes| {
        let cida = golideck_core::security::cida::parse_cida(bytes)?;
        let parent = unsafe { bytes.as_ptr().add(cida.parent_offset) } as *const ITEMIDLIST;
        let parent_is_apps = name_of(parent, SIGDN_DESKTOPABSOLUTEPARSING)
            .is_some_and(|p| crate::resolve::is_apps_folder_root(&p));
        let mut out = Vec::new();
        for off in cida.item_offsets {
            let child = unsafe { bytes.as_ptr().add(off) } as *const ITEMIDLIST;
            let full = unsafe { ILCombine(Some(parent), Some(child)) };
            if full.is_null() {
                continue;
            }
            let apps_target = crate::resolve::pidl_apps_folder_target(full);
            let path = name_of(full, SIGDN_FILESYSPATH);
            let parsing = name_of(full, SIGDN_DESKTOPABSOLUTEPARSING)
                .or_else(|| name_of(full, SIGDN_PARENTRELATIVEPARSING));
            let title = name_of(full, SIGDN_NORMALDISPLAY);
            unsafe { ILFree(Some(full)) };
            let target = if let Some(t) = apps_target {
                t
            } else if parent_is_apps {
                match parsing.as_deref().and_then(crate::resolve::make_apps_folder_target) {
                    Some(t) => t,
                    None => continue,
                }
            } else {
                match (path, parsing) {
                    (Some(p), _) if !p.is_empty() => p,
                    (_, Some(p)) => crate::resolve::apps_folder_target(&p).unwrap_or(p),
                    _ => continue,
                }
            };
            out.push(Dropped { target, title: title.filter(|t| !t.trim().is_empty()) });
        }
        Some(out)
    })
    .unwrap_or_default()
}

/// A link dragged from a browser: the URL and, when offered, the page title.
fn url_of(obj: &IDataObject) -> Option<Dropped> {
    let reg = |name: windows::core::PCWSTR| unsafe { RegisterClipboardFormatW(name) } as u16;
    // Firefox: "url\ntitle".
    if let Some(d) = with_data(obj, reg(w!("text/x-moz-url")), |b| {
        let text = utf16_text(b);
        let mut lines = text.lines();
        let url = lines.next()?.trim().to_string();
        let title = lines.next().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        crate::config::is_web_url(&url).then_some(Dropped { target: url, title })
    }) {
        return Some(d);
    }
    let url = with_data(obj, reg(w!("UniformResourceLocatorW")), |b| Some(utf16_text(b)))
        .or_else(|| with_data(obj, CF_UNICODETEXT.0, |b| Some(utf16_text(b))))
        .map(|u| u.trim().to_string())
        .filter(|u| crate::config::is_web_url(u) && !u.contains(char::is_whitespace))?;
    // Chromium: the title is the name of the virtual "Title.url" file it offers.
    let title = with_data(obj, reg(w!("FileGroupDescriptorW")), |b| {
        // FILEGROUPDESCRIPTORW: u32 count, then FILEDESCRIPTORW (cFileName at offset 72, 260 WCHARs).
        let name = b.get(4 + 72..4 + 72 + 520)?;
        let name = utf16_text(name);
        let stem = name.strip_suffix(".url").or_else(|| name.strip_suffix(".URL")).unwrap_or(&name);
        let stem = stem.trim();
        (!stem.is_empty()).then(|| stem.to_string())
    });
    Some(Dropped { target: url, title })
}

/// Everything usable in a data object, best source first.
fn dropped_of(obj: &IDataObject) -> Vec<Dropped> {
    let shell = shell_items_of(obj);
    // Prefer the shell items when they reach things a file list cannot (Store apps).
    if !shell.is_empty() && shell.iter().any(|d| !d.is_file()) {
        return shell;
    }
    let files = files_of(obj);
    if !files.is_empty() {
        return files;
    }
    if !shell.is_empty() {
        return shell;
    }
    url_of(obj).into_iter().collect()
}

/// Creating a dock entry can copy the offered data. Never substitute a file
/// operation or tell a move-only source to delete its original for a link.
pub(super) fn allowed(effect: DROPEFFECT, source: DROPEFFECT) -> DROPEFFECT {
    if effect.0 & source.0 != 0 {
        effect
    } else if effect == DROPEFFECT_LINK && source.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        if pdweffect.is_null() {
            return Ok(());
        }
        let data = pdataobj.ok().map(dropped_of).unwrap_or_default();
        let mut effect = DROPEFFECT_NONE;
        let (x, y, k) = (pt.x, pt.y, grfkeystate.0);
        (self.handler)(&mut |h| effect = h.drag_enter(data.clone(), x, y, k));
        unsafe { *pdweffect = allowed(effect, *pdweffect) };
        Ok(())
    }

    fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        if pdweffect.is_null() {
            return Ok(());
        }
        let mut effect = DROPEFFECT_NONE;
        let (x, y, k) = (pt.x, pt.y, grfkeystate.0);
        (self.handler)(&mut |h| effect = h.drag_over(x, y, k));
        unsafe { *pdweffect = allowed(effect, *pdweffect) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        (self.handler)(&mut |h| h.drag_leave());
        Ok(())
    }

    fn Drop(
        &self,
        _pdataobj: Ref<IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        if pdweffect.is_null() {
            return Ok(());
        }
        let mut effect = DROPEFFECT_NONE;
        let (x, y, k) = (pt.x, pt.y, grfkeystate.0);
        let source_allows = unsafe { *pdweffect };
        (self.handler)(&mut |h| effect = h.drop_files(x, y, k, source_allows));
        unsafe { *pdweffect = effect };
        Ok(())
    }
}

pub fn new_target(handler: HandlerBridge) -> IDropTarget {
    DropTarget { handler }.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::DROPEFFECT_MOVE;

    #[test]
    fn effects_follow_the_source() {
        let both = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0);
        assert_eq!(allowed(DROPEFFECT_LINK, both), DROPEFFECT_LINK);
        assert_eq!(allowed(DROPEFFECT_MOVE, both), DROPEFFECT_NONE);
        assert_eq!(allowed(DROPEFFECT_MOVE, DROPEFFECT_MOVE), DROPEFFECT_MOVE);
        assert_eq!(allowed(DROPEFFECT_COPY, DROPEFFECT_LINK), DROPEFFECT_NONE);
        assert_eq!(allowed(DROPEFFECT_LINK, DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(allowed(DROPEFFECT_LINK, DROPEFFECT_COPY), DROPEFFECT_COPY);
        assert_eq!(allowed(DROPEFFECT_NONE, both), DROPEFFECT_NONE);
    }

    #[test]
    fn dropped_kinds() {
        assert!(Dropped::file(r"C:\x\a.txt").is_file());
        assert!(!Dropped::file("shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App").is_file());
        assert!(!Dropped::file("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}").is_file());
        let u = Dropped { target: "https://example.com/".into(), title: None };
        assert!(u.is_url() && !u.is_file());
    }
}
