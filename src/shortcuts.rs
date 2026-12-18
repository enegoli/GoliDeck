//! Registration only. Loading a profile, browsing a stack and passing files to an
//! existing launcher must never run the conversion policy.
mod internet;
mod lnk;
mod storage;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};

#[cfg(all(test, feature = "live-os-tests"))]
use windows::Win32::Storage::FileSystem::GetLongPathNameW;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
};
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NODEREFERENCELINKS,
    FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::HSTRING;

use crate::config::{Item, ItemKind, RunMode, ShortcutMode, is_web_url};
use crate::i18n::tr;
use crate::util::{ComGuard, expand_env, take_co_string};

/// ShellLink expands 8.3 aliases in TEMP. Build fixtures with the same long
/// parent name so exact path assertions also work after deleting the target.
#[cfg(all(test, feature = "live-os-tests"))]
pub(crate) fn link_test_temp_dir() -> PathBuf {
    let temp = HSTRING::from(std::env::temp_dir().as_os_str());
    let mut path = vec![0u16; 32768];
    let len = unsafe { GetLongPathNameW(&temp, Some(&mut path)) } as usize;
    assert!((1..path.len()).contains(&len), "Cannot expand test TEMP");
    PathBuf::from(String::from_utf16(&path[..len]).unwrap())
}

#[derive(Default, Debug)]
struct Details {
    target: String,
    args: String,
    workdir: String,
    icon: String,
    run: RunMode,
    admin: bool,
    description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    Invalid,
    Unavailable,
    NonLocal,
    Installer,
    Special,
    Nested,
    Relative,
    Conflict,
    CopyFailed,
    UnsupportedUrl,
    TooLarge,
    Protected,
}

impl Reason {
    fn message(self) -> &'static str {
        match self {
            Self::Invalid => tr(
                "Invalid or damaged shortcut",
                "不正または破損したショートカット",
            ),
            Self::Unavailable => tr(
                "Shortcut unavailable or offline",
                "ショートカットが見つからないか、オフラインです",
            ),
            Self::NonLocal => tr(
                "Cannot verify a local path to the shortcut; inspection and copying skipped",
                "ショートカットまでのパスがローカルと確認できないため、解析・コピーしません",
            ),
            Self::Installer => tr(
                "Windows Installer manages this link",
                "Windows Installer 管理のリンクです",
            ),
            Self::Special => tr(
                "Shell-specific data or unsupported format",
                "シェル固有の情報または未対応の形式です",
            ),
            Self::Nested => tr(
                "Nested or circular shortcut",
                "多段または循環参照のショートカットです",
            ),
            Self::Relative => tr(
                "Copying this relative link could change its target. Keep the original.",
                "相対リンクのコピーで起動先が変わる可能性があります。元ファイルを残してください。",
            ),
            Self::Conflict => tr(
                "Existing launch options cannot be combined safely",
                "既存の起動条件と安全に統合できません",
            ),
            Self::CopyFailed => tr(
                "Could not save the shortcut copy",
                "ショートカットのコピーを保存できません",
            ),
            Self::UnsupportedUrl => tr(
                "Unsupported URL or protocol",
                "未対応の URL またはプロトコルです",
            ),
            Self::TooLarge => tr(
                "Shortcut exceeds the size limit",
                "ショートカットがサイズ上限を超えています",
            ),
            Self::Protected => tr(
                "Keep Windows download protection",
                "Windows のダウンロード保護を維持します",
            ),
        }
    }
}

fn source(target: &str) -> &str {
    let s = target.trim();
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
}

pub(crate) fn link_path(target: &str) -> bool {
    let target = source(target);
    !target.starts_with("::")
        && crate::resolve::url_scheme(target).is_none()
        && Path::new(target)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("lnk") || s.eq_ignore_ascii_case("url"))
}

pub fn is_shortcut(item: &Item) -> bool {
    item.kind == ItemKind::Shortcut && link_path(&item.target)
}

fn source_path(item: &Item) -> PathBuf {
    let expanded = PathBuf::from(source(&crate::util::item_target(item)));
    if expanded.is_absolute() {
        expanded
    } else {
        crate::paths::data_dir().join(expanded)
    }
}

/// Only local fixed disks are candidates for advisory checks. A missing
/// removable or remote destination is not evidence of a broken registration.
pub(crate) fn fixed_disk(path: &Path) -> bool {
    let Some(Component::Prefix(p)) = path.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = p.kind() else {
        return false;
    };
    let drive = format!("{}:", char::from(letter));
    path.is_absolute()
        && storage::local_drive(&drive)
        && unsafe { GetDriveTypeW(&HSTRING::from(format!("{drive}\\"))) == 3 }
}

/// Shell image extraction runs on the UI thread. Do not let a link's
/// destination or IconLocation trigger a share connection during rendering.
pub(crate) fn remote_path(target: &str) -> bool {
    match Path::new(target).components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(letter) => !storage::local_drive(&format!("{}:", char::from(letter))),
            _ => true,
        },
        _ => false,
    }
}

/// Dynamic stacks can show the page icon without registering or copying the file.
pub fn stack_entry(mut item: Item) -> Item {
    let path = Path::new(&item.target);
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("url"))
        && let Ok(link) = inspect(path)
        && is_web_url(&link.target)
    {
        item.kind = ItemKind::Web;
        item.target = link.target;
        item.literal_target = false;
    }
    item
}

fn inspect(path: &Path) -> Result<Details, Reason> {
    let _parents = guard_source(path)?;
    inspect_local(path)
}

// Check only the shortcut's location, never the destination encoded inside it.
// Keep the checked directories open while reading the link, including via COM.
fn guard_source(path: &Path) -> Result<Vec<File>, Reason> {
    storage::checked_parents(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidInput {
            Reason::NonLocal
        } else {
            Reason::Unavailable
        }
    })
}

fn inspect_local(path: &Path) -> Result<Details, Reason> {
    // Keep the source stable from the download-zone check through COM/INI parsing.
    let source = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags((FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
        .map_err(|_| Reason::Unavailable)?;
    let meta = source.metadata().map_err(|_| Reason::Unavailable)?;
    if !meta.is_file() || meta.file_attributes() & 0x541400 != 0 {
        return Err(Reason::Unavailable);
    }
    let internet = path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("url"));
    let limit = if internet {
        internet::LIMIT
    } else {
        lnk::LIMIT
    };
    if meta.len() > limit {
        return Err(Reason::TooLarge);
    }
    // Bypassing a downloaded link can also bypass the Shell's open-file warning.
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    match std::fs::metadata(zone) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(Reason::Protected),
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    (&source)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Reason::Unavailable)?;
    if bytes.len() as u64 > limit {
        return Err(Reason::TooLarge);
    }
    if internet {
        internet::parse(&bytes, path.parent().ok_or(Reason::Invalid)?)
    } else {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED);
        lnk::inspect(path, &bytes)
    }
}

fn direct(mut item: Item, link: Details) -> Result<Item, Reason> {
    if link.target.is_empty() || link.target.contains('\0') {
        return Err(Reason::Invalid);
    }
    // Stop at the first additional hop. No recursion, including self-links and cycles.
    if link_path(&expand_env(&link.target)) {
        return Err(Reason::Nested);
    }
    let web = is_web_url(&link.target);
    let shell =
        link.target.starts_with("::") || link.target.to_ascii_lowercase().starts_with("shell:");
    let uri = !shell && crate::resolve::url_scheme(&link.target).is_some();
    if (!item.args.is_empty() && !link.args.is_empty())
        || (item.run != RunMode::Normal && link.run != RunMode::Normal && item.run != link.run)
        || (!item.workdir.is_empty()
            && !link.workdir.is_empty()
            && !expand_env(&item.workdir).eq_ignore_ascii_case(&link.workdir))
        || (uri && (!item.browser.is_empty() || !item.args.is_empty() || !link.args.is_empty()))
        || ((shell || uri)
            && (item.admin
                || link.admin
                || !item.workdir.is_empty()
                || !link.workdir.is_empty()
                || item.run != RunMode::Normal
                || link.run != RunMode::Normal))
        // Explorer's fallback for AppsFolder cannot forward arguments.
        || (shell && (!item.args.is_empty() || !link.args.is_empty()))
        || ((item.admin || link.admin)
            && expand_env(&link.target).eq_ignore_ascii_case(&crate::util::explorer_exe()))
    {
        return Err(Reason::Conflict);
    }
    if web {
        item.kind = ItemKind::Web;
    }
    if item.title.is_empty() {
        item.title = Path::new(source(&item.target))
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    item.target = link.target;
    item.literal_target = false;
    if item.args.is_empty() {
        item.literal_args = link.args.contains('%');
        item.args = link.args;
    }
    if item.workdir.is_empty() {
        item.workdir = link.workdir;
    }
    if item.run == RunMode::Normal {
        item.run = link.run;
    }
    item.admin |= link.admin;
    if item.icon.is_empty() {
        item.icon = link.icon;
    }
    if item.description.is_empty() {
        item.description = link.description;
    }
    item.shortcut_note.clear();
    Ok(item)
}

fn resolve(item: &Item, path: &Path) -> Result<Item, Reason> {
    direct(item.clone(), inspect(path)?)
}

/// Read-only registration lookup. Never copy a link, preserve icons or launch a target.
pub(crate) fn window_target(item: &Item) -> Option<Item> {
    resolve(item, &source_path(item)).ok()
}

fn preserve_icon(item: &mut Item, original: &Item) {
    if original.icon.is_empty() && !item.icon.is_empty() {
        item.icon = storage::preserve_icon(&item.icon, &item.target);
    }
}

pub fn register(mut item: Item, mode: ShortcutMode) -> Result<Item, String> {
    if mode == ShortcutMode::Reference || !is_shortcut(&item) {
        return Ok(item);
    }
    let path = source_path(&item);
    let _parents = match guard_source(&path) {
        Ok(parents) => parents,
        Err(reason) if mode == ShortcutMode::Automatic => {
            item.shortcut_note =
                format!("{}: {}", ShortcutMode::Reference.label(), reason.message());
            return Ok(item);
        }
        Err(reason) => return Err(format!("{}: {}", item.display_title(), reason.message())),
    };
    if path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(item);
    }
    let error = |reason: Reason| format!("{}: {}", item.display_title(), reason.message());
    let mut fallback = if mode == ShortcutMode::Copy {
        None
    } else {
        match inspect_local(&path).and_then(|link| direct(item.clone(), link)) {
            Ok(mut result) => {
                preserve_icon(&mut result, &item);
                return Ok(result);
            }
            Err(reason) if mode == ShortcutMode::Resolve => return Err(error(reason)),
            Err(reason) => Some(reason),
        }
    };
    // An unavailable source may be on a disconnected drive. Do not discard
    // it during import, or claim a copy exists when it could not be created.
    let copied = if matches!(
        fallback,
        Some(Reason::Unavailable | Reason::TooLarge | Reason::Invalid | Reason::Nested)
    ) {
        None
    } else {
        match storage::copy_shortcut(&path) {
            Ok(copy) => Some(copy),
            Err(reason) if mode == ShortcutMode::Copy => return Err(error(reason)),
            Err(reason) => {
                if reason != Reason::CopyFailed {
                    fallback = Some(reason);
                }
                None
            }
        }
    };
    let method = if let Some(copy) = copied {
        if item.title.is_empty() {
            item.title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        item.target = copy;
        item.literal_target = false;
        ShortcutMode::Copy
    } else {
        ShortcutMode::Reference
    };
    item.shortcut_note = match fallback {
        Some(reason) => format!("{}: {}", method.label(), reason.message()),
        None => method.label().to_owned(),
    };
    Ok(item)
}

#[derive(Default)]
pub struct Preview {
    pub total: usize,
    pub converted: usize,
    pub special: usize,
    pub broken: usize,
    pub lines: Vec<String>,
    pub items: Vec<Item>,
}

impl Preview {
    fn visit(&mut self, item: &mut Item) {
        if item.kind == ItemKind::Group {
            for child in &mut item.children {
                self.visit(child);
            }
        } else if is_shortcut(item) {
            self.total += 1;
            let before = format!("{}: {}", item.display_title(), item.target);
            match resolve(item, &source_path(item)) {
                Ok(new) => {
                    let path = PathBuf::from(expand_env(&new.target));
                    if fixed_disk(&path) && matches!(path.try_exists(), Ok(false)) {
                        self.broken += 1;
                        self.lines.push(format!(
                            "{before} → {} ({})",
                            new.target,
                            tr("Missing target; unchanged", "リンク先なし・変更しません")
                        ));
                        return;
                    }
                    self.converted += 1;
                    self.lines.push(format!(
                        "{before} → {}\n{}: {} → {}\n{}: {} → {}\n{} → {} · {}: {} → {}",
                        new.target,
                        tr("Arguments", "引数"),
                        item.args,
                        new.args,
                        tr("Working folder", "作業フォルダ"),
                        item.workdir,
                        new.workdir,
                        item.run.label(),
                        new.run.label(),
                        tr("Administrator", "管理者"),
                        item.admin,
                        new.admin
                    ));
                    *item = new;
                }
                Err(reason) => {
                    if matches!(reason, Reason::Unavailable | Reason::Invalid) {
                        self.broken += 1;
                    } else {
                        self.special += 1;
                    }
                    self.lines.push(format!("{before} — {}", reason.message()));
                }
            }
        }
    }
}

/// The preview is read-only. Commit the exact launch data the user saw; don't
/// reload a potentially changed file between confirmation and save.
pub fn preview(mut items: Vec<Item>) -> Preview {
    let mut plan = Preview::default();
    for item in &mut items {
        plan.visit(item);
    }
    plan.items = items;
    plan
}

pub fn preserve_preview_icons(before: &[Item], after: &mut [Item]) {
    for (old, new) in before.iter().zip(after) {
        if old.kind == ItemKind::Group {
            preserve_preview_icons(&old.children, &mut new.children);
        } else if old != new {
            preserve_icon(new, old);
        }
    }
}

/// Native open dialogs normally follow .lnk files before returning a path.
/// That would discard the arguments before registration even sees the link.
pub fn pick_files(multiple: bool) -> Vec<PathBuf> {
    fn pick(multiple: bool) -> windows::core::Result<Vec<PathBuf>> {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED);
        unsafe {
            let dlg: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options =
                dlg.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NODEREFERENCELINKS | FOS_NOCHANGEDIR;
            if multiple {
                options |= FOS_ALLOWMULTISELECT;
            }
            dlg.SetOptions(options)?;
            dlg.SetTitle(&HSTRING::from(tr(
                "Add files to dock",
                "ドックに追加するファイル",
            )))?;
            dlg.Show(None)?;
            let files = dlg.GetResults()?;
            let mut paths = Vec::new();
            for i in 0..files.GetCount()? {
                if let Some(path) =
                    take_co_string(files.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?)
                {
                    paths.push(PathBuf::from(path));
                }
            }
            Ok(paths)
        }
    }
    pick(multiple).unwrap_or_default()
}
