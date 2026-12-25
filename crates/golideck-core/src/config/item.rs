//! Dock item model, stack/group options, and item migration helpers.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::deck::{SharedPlace, lenient};
use super::stack::FolderOptions;
use super::style::IconStyle;
use super::widget::Widget;
use crate::i18n::tr;
use crate::security::cmd::file_name_of;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    /// Application, file or folder (or any target the shell can open).
    #[default]
    Shortcut,
    Separator,
    /// Marks the start or end of the scrollable region when `max_visible` is set.
    ScrollBoundary,
    RecycleBin,
    Settings,
    Quit,
    /// Shows the contents of the folder `target` when clicked.
    Stack,
    /// A group of registered items (`children`) that pops up when clicked.
    Group,
    /// A web page (`target` is the URL).
    Web,
    /// A command as typed into "Run" (Win+R): `cmd`, `services.msc`, `ms-settings:` ...
    Command,
    /// Presses a key combination (`target`, such as `Win+Shift+C`).
    Keys,
    /// Does one of the built-in things (`widget`).
    Widget,
}

impl ItemKind {
    pub const ALL: [ItemKind; 12] = [
        ItemKind::Shortcut,
        ItemKind::Web,
        ItemKind::Command,
        ItemKind::Keys,
        ItemKind::Widget,
        ItemKind::Group,
        ItemKind::Stack,
        ItemKind::Separator,
        ItemKind::ScrollBoundary,
        ItemKind::RecycleBin,
        ItemKind::Settings,
        ItemKind::Quit,
    ];
    /// Kinds that can be put into a group.
    pub const IN_GROUP: [ItemKind; 8] = [
        ItemKind::Shortcut,
        ItemKind::Web,
        ItemKind::Command,
        ItemKind::Keys,
        ItemKind::Widget,
        ItemKind::RecycleBin,
        ItemKind::Settings,
        ItemKind::Quit,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ItemKind::Shortcut => tr("App / File / Folder", "アプリ・ファイル・フォルダ"),
            ItemKind::Separator => tr("Separator", "区切り線"),
            ItemKind::ScrollBoundary => tr("Scroll Boundary", "スクロール境界"),
            ItemKind::RecycleBin => tr("Recycle Bin", "ごみ箱"),
            ItemKind::Settings => tr("Dock Settings", "ドックの設定"),
            ItemKind::Quit => tr("Quit GoliDeck", "GoliDeckを終了"),
            ItemKind::Stack => tr("Stack (Folder Contents)", "スタック（フォルダの中身）"),
            ItemKind::Group => tr("Group", "グループ"),
            ItemKind::Web => tr("Web Page", "Web ページ"),
            ItemKind::Command => tr("Command", "コマンド"),
            ItemKind::Keys => tr("Keyboard Shortcut", "ショートカットキー"),
            ItemKind::Widget => tr("Widget", "ウィジェット"),
        }
    }
    /// Stack or group: pops up a list of items.
    pub fn is_container(self) -> bool {
        matches!(self, ItemKind::Stack | ItemKind::Group)
    }
    /// Non-interactive visual divider (separator or scroll range boundary).
    pub fn is_divider(self) -> bool {
        matches!(self, ItemKind::Separator | ItemKind::ScrollBoundary)
    }
}

/// What the dock icon of a stack or group shows.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StackPreview {
    /// Small versions of the icons inside (like a folder on a phone's home screen).
    #[default]
    Mini,
    /// The item's own icon (`icon`).
    Icon,
    /// A folder icon.
    Folder,
}

impl StackPreview {
    pub const ALL: [StackPreview; 3] =
        [StackPreview::Mini, StackPreview::Icon, StackPreview::Folder];
    pub fn label(self) -> &'static str {
        match self {
            StackPreview::Mini => tr("Mini grid of contained icons", "中のアイコンを縮小して並べる"),
            StackPreview::Icon => tr("Custom icon", "指定したアイコン"),
            StackPreview::Folder => tr("Folder icon", "フォルダのアイコン"),
        }
    }
}

/// How a stack shows its contents.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StackView {
    /// Fan for a few items, grid when they do not fit.
    #[default]
    Auto,
    /// A column of icons with labels, growing away from the dock.
    Fan,
    /// A panel with a grid of icons.
    Grid,
    /// One line per entry: icon and full name.
    List,
}

impl StackView {
    pub const ALL: [StackView; 4] = [
        StackView::Auto,
        StackView::Fan,
        StackView::Grid,
        StackView::List,
    ];
    pub fn label(self) -> &'static str {
        match self {
            StackView::Auto => tr("Auto (grid when many)", "自動（多いときはグリッド）"),
            StackView::Fan => tr("Fan (vertical list)", "ファン（縦に並べる）"),
            StackView::Grid => tr("Grid", "グリッド"),
            StackView::List => tr("List (one line per item)", "リスト（1行に1件）"),
        }
    }
}

pub(super) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum RunMode {
    #[default]
    Normal,
    Minimized,
    Maximized,
}

impl RunMode {
    pub const ALL: [RunMode; 3] = [RunMode::Normal, RunMode::Minimized, RunMode::Maximized];
    pub fn label(self) -> &'static str {
        match self {
            RunMode::Normal => tr("Normal window", "通常のウィンドウ"),
            RunMode::Minimized => tr("Minimized", "最小化"),
            RunMode::Maximized => tr("Maximized", "最大化"),
        }
    }
}

/// Existing `[items.style]` tables override both parts unless explicitly scoped.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StyleScope {
    #[default]
    Both,
    Background,
    Image,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Item {
    pub kind: ItemKind,
    pub title: String,
    /// File, folder, URL, shell path (`::{CLSID}`, `shell:...`) or key combination.
    pub target: String,
    /// A picked file can literally be named `%OS%.lnk`. Typed paths still expand variables.
    #[serde(skip_serializing_if = "is_default")]
    pub literal_target: bool,
    pub args: String,
    /// Keep a link's existing argument string verbatim, including literal percent signs.
    #[serde(skip_serializing_if = "is_default")]
    pub literal_args: bool,
    pub workdir: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Explains a managed copy or a fallback to the original file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shortcut_note: String,
    /// Image file, `file.exe?index`, or empty to use the target's own icon.
    pub icon: String,
    /// Second state image (recycle bin when full). Empty = same as `icon`.
    pub icon2: String,
    pub run: RunMode,
    /// Command and shortcut: run as administrator.
    #[serde(skip_serializing_if = "is_default")]
    pub admin: bool,
    /// Web page: browser to open it with (path of the exe); empty = the default browser.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub browser: String,
    /// Stack and group: how the contents are shown.
    #[serde(skip_serializing_if = "is_default")]
    pub view: StackView,
    /// Stack and group: what the dock icon shows.
    #[serde(skip_serializing_if = "is_default")]
    pub preview: StackPreview,
    /// Stack only: order, conditions, list columns and subfolders.
    #[serde(skip_serializing_if = "is_default")]
    pub folder: FolderOptions,
    /// Own look of this icon; None = the dock's common look (`Config::icon_style`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<IconStyle>,
    #[serde(skip_serializing_if = "is_default")]
    pub style_scope: StyleScope,
    /// The deck it belongs to. Empty = [`MAIN_DECK`](super::MAIN_DECK).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub deck: String,
    /// Shown by every deck. `deck` has no meaning then.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub shared: SharedPlace,
    /// Widget only: what it does.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub widget: Widget,
    /// Group only: the items in the group.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Item>,
}

impl Item {
    pub fn separator() -> Self {
        Item {
            kind: ItemKind::Separator,
            ..Default::default()
        }
    }
    pub fn scroll_boundary() -> Self {
        Item {
            kind: ItemKind::ScrollBoundary,
            ..Default::default()
        }
    }
    pub fn shortcut(title: impl Into<String>, target: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Shortcut,
            title: title.into(),
            target: target.into(),
            ..Default::default()
        }
    }
    pub fn group(title: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Group,
            title: title.into(),
            ..Default::default()
        }
    }
    pub fn stack(title: impl Into<String>, folder: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Stack,
            title: title.into(),
            target: folder.into(),
            ..Default::default()
        }
    }
    pub fn web(title: impl Into<String>, url: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Web,
            title: title.into(),
            target: url.into(),
            ..Default::default()
        }
    }
    pub fn command(title: impl Into<String>, command: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Command,
            title: title.into(),
            target: command.into(),
            ..Default::default()
        }
    }
    pub fn keys(title: impl Into<String>, chord: impl Into<String>) -> Self {
        Item {
            kind: ItemKind::Keys,
            title: title.into(),
            target: chord.into(),
            ..Default::default()
        }
    }
    pub fn widget(widget: Widget) -> Self {
        Item {
            kind: ItemKind::Widget,
            widget,
            ..Default::default()
        }
    }
    pub fn display_title(&self) -> String {
        match self.kind {
            ItemKind::Separator => "――――".into(),
            ItemKind::ScrollBoundary => tr("Scroll Boundary", "スクロール境界").into(),
            _ if !self.title.is_empty() => self.title.clone(),
            ItemKind::RecycleBin => tr("Recycle Bin", "ごみ箱").into(),
            ItemKind::Settings => tr("Dock Settings", "ドックの設定").into(),
            ItemKind::Quit => tr("Quit GoliDeck", "GoliDeckを終了").into(),
            ItemKind::Group => tr("Group", "グループ").into(),
            ItemKind::Stack => {
                file_name_of(self.target.trim()).unwrap_or_else(|| tr("Stack", "スタック").into())
            }
            ItemKind::Shortcut | ItemKind::Web | ItemKind::Command => self.target.clone(),
            ItemKind::Keys => crate::hotkey::tidy_chord(&self.target),
            ItemKind::Widget => self.widget.label().into(),
        }
    }
    /// Stack whose contents come from a folder.
    pub fn is_folder_stack(&self) -> bool {
        self.kind == ItemKind::Stack
    }
    /// The URL of a web page item (also of older shortcuts that point to a web page).
    pub fn web_url(&self) -> Option<&str> {
        let t = self.target.trim();
        match self.kind {
            ItemKind::Web => Some(t),
            ItemKind::Shortcut if is_web_url(t) => Some(t),
            _ => None,
        }
    }
    pub fn custom_background(&self) -> Option<&IconStyle> {
        self.style.as_ref().filter(|_| self.style_scope != StyleScope::Image)
    }

    pub fn custom_image(&self) -> Option<&IconStyle> {
        self.style.as_ref().filter(|_| self.style_scope != StyleScope::Background)
    }

    /// Resolve both parts when composing a bitmap. Per-frame lens drawing only
    /// needs the background and can borrow it directly without cloning colors.
    pub fn style_or<'a>(&'a self, common: &'a IconStyle) -> Cow<'a, IconStyle> {
        let (background, image) = match (self.custom_background(), self.custom_image()) {
            (None, None) => return Cow::Borrowed(common),
            (Some(style), Some(_)) => return Cow::Borrowed(style),
            (Some(background), None) => (background, common),
            (None, Some(image)) => (common, image),
        };
        Cow::Owned(IconStyle {
            scale: image.scale,
            opacity: image.opacity,
            color_mode: image.color_mode,
            color: image.color.clone(),
            ..background.clone()
        })
    }

    /// Start newly enabled controls at the current shared values, preserving
    /// the other part even when switching from a legacy full override.
    pub fn set_style_overrides(&mut self, common: &IconStyle, background: bool, image: bool) {
        self.style = (background || image).then(|| self.style_or(common).into_owned());
        self.style_scope = match (background, image) {
            (true, false) => StyleScope::Background,
            (false, true) => StyleScope::Image,
            _ => StyleScope::Both,
        };
    }
}

/// True for http(s) addresses.
pub fn is_web_url(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && l.len() > 8
}

/// Splits a sequence into `(middle_start, middle_end)` based on scroll boundary items:
/// - 0 boundaries -> `(0, len)` (everything scrolls)
/// - 1 boundary at `b0` -> `(b0 + 1, len)` (items up to `b0` stay fixed at the start)
/// - 2+ boundaries (first `b0`, last `b1`) -> `(b0 + 1, b1)` (items between them scroll; both ends stay fixed)
pub fn scroll_bounds<T>(slice: &[T], is_boundary: impl Fn(&T) -> bool) -> (usize, usize) {
    let mut first = None;
    let mut last = None;
    for (i, item) in slice.iter().enumerate() {
        if is_boundary(item) {
            if first.is_none() {
                first = Some(i);
            }
            last = Some(i);
        }
    }
    match (first, last) {
        (None, _) => (0, slice.len()),
        (Some(b0), Some(b1)) if b0 == b1 => ((b0 + 1).min(slice.len()), slice.len()),
        (Some(b0), Some(b1)) => ((b0 + 1).min(b1), b1),
        (Some(_), None) => unreachable!(),
    }
}

/// Groups cannot contain separators, scroll boundaries, stacks or other groups: nested
/// groups are flattened, stacks become plain links to their folder.
fn flatten_children(children: Vec<Item>) -> Vec<Item> {
    let mut out = Vec::with_capacity(children.len());
    for c in children {
        match c.kind {
            ItemKind::Separator | ItemKind::ScrollBoundary => {}
            ItemKind::Group => out.extend(flatten_children(c.children)),
            ItemKind::Stack if c.target.trim().is_empty() => {
                out.extend(flatten_children(c.children))
            }
            ItemKind::Stack => out.push(Item {
                kind: ItemKind::Shortcut,
                children: Vec::new(),
                ..c
            }),
            _ => out.push(Item {
                children: Vec::new(),
                ..c
            }),
        }
    }
    out
}

/// Converts the item model of older versions: a stack without a folder was the way to
/// group items, which is now a group.
pub(crate) fn migrate_item(item: &mut Item) {
    if item.kind == ItemKind::Stack && item.target.trim().is_empty() {
        item.kind = ItemKind::Group;
    }
    match item.kind {
        ItemKind::Group => {
            item.children = flatten_children(std::mem::take(&mut item.children));
        }
        _ => item.children.clear(),
    }
    if let Some(s) = &mut item.style {
        s.sanitize();
    }
}
