//! "Items" page: the list of dock items (drag to reorder, also into and out of groups)
//! and the editor of the selected item, the dialog for new items, and the editor of an
//! icon's look (shared with the "Icons" page).

mod draft;
mod editor;
mod strip;
mod style_editor;
mod target;
mod widget;

use eframe::egui;
use egui::{TextureHandle, Vec2};

pub use self::draft::WebFetcher;
pub use self::style_editor::style_editor;
pub(super) use self::style_editor::{shade_field, widget_look_editor};
pub(super) use self::target::TargetEdit;
pub(super) use self::widget::WidgetSearch;
use crate::config::{Item, ItemKind, SharedPlace};
use crate::i18n::tr;
use crate::settings::iconpick::IconTarget;
use crate::settings::{Draft, SettingsApp};

/// Where an item being edited lives (for the icon picker and the group editor).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Dock(usize),
    Child(usize, usize),
    Draft,
}

impl Place {
    pub(super) fn icon_target(self) -> IconTarget {
        match self {
            Place::Dock(i) => IconTarget::Item(i),
            Place::Child(i, k) => IconTarget::Child(i, k),
            Place::Draft => IconTarget::Draft,
        }
    }

    pub(super) fn salt(self) -> String {
        match self {
            Place::Dock(i) => format!("dock{i}"),
            Place::Child(i, k) => format!("child{i}-{k}"),
            Place::Draft => "draft".into(),
        }
    }
}

/// What a row of a list carries while it is dragged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct RowDrag {
    /// None = the dock's list, Some(g) = the children of the group `g`.
    pub(super) group: Option<usize>,
    pub(super) index: usize,
}

/// Default item of a kind, as created by the "add" menu.
pub fn new_item(kind: ItemKind) -> Item {
    let title = match kind {
        ItemKind::Shortcut => tr("New Item", "新しいアイテム"),
        ItemKind::RecycleBin => tr("Recycle Bin", "ごみ箱"),
        ItemKind::Group => tr("New Group", "新しいグループ"),
        ItemKind::Stack => tr("New Stack", "新しいスタック"),
        _ => "",
    };
    Item {
        kind,
        title: title.into(),
        ..Default::default()
    }
}

pub(super) fn kind_hint(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Shortcut => tr(
            "An application, file, folder, shortcut (.lnk), etc.",
            "アプリ、ファイル、フォルダ、ショートカット（.lnk）など。",
        ),
        ItemKind::Web => tr(
            "Opens in your browser when clicked. Page title and site icon are fetched automatically.",
            "クリックするとブラウザで開きます。名前とサイトのアイコンは自動で取得します。",
        ),
        ItemKind::Command => tr(
            "Runs a command just like the Windows Run dialog (Win+R).",
            "「ファイル名を指定して実行」（Win+R）と同じように入力したコマンドを実行します。",
        ),
        ItemKind::Keys => tr(
            "Presses keys together when clicked, like a PowerToys or app shortcut.",
            "クリックすると、登録したキーを同時に押します。PowerToys やアプリのショートカットキーに使えます。",
        ),
        ItemKind::Widget => tr(
            "Changes decks, volume, media, windows and more with one click.",
            "デッキの切り替え、音量、メディア、ウィンドウの操作などをワンクリックで行います。",
        ),
        ItemKind::Group => tr(
            "Groups multiple registered items under one icon and pops them up on click.",
            "登録したアイテムをまとめて、クリックで一覧を表示します。",
        ),
        ItemKind::Stack => tr(
            "Shows a folder's contents on click and updates automatically.",
            "フォルダの中身をクリックで一覧表示します。中身は自動で更新されます。",
        ),
        ItemKind::Separator => tr("A visual divider between icons.", "アイコンの間の区切りです。"),
        ItemKind::ScrollBoundary => tr(
            "Marks the boundary between the scrollable range and pinned end icons (up to 2). Drag left or right in the strip above to adjust.",
            "スクロールする可動範囲と、常に表示される固定範囲の境目です（最大 2 つ）。上の一覧で左右にドラッグして位置を調整できます。",
        ),
        ItemKind::RecycleBin => tr(
            "Opens the Recycle Bin. Drop files onto it to delete them.",
            "ごみ箱を開きます。ファイルをドロップすると削除します。",
        ),
        ItemKind::Settings => tr("Opens this settings window.", "この設定画面を開きます。"),
        ItemKind::Quit => tr("Exits GoliDeck.", "GoliDeck を終了します。"),
    }
}

pub(super) fn list_label(item: &Item) -> String {
    match item.kind {
        ItemKind::Separator => tr("—— Separator ——", "―― 区切り線 ――").into(),
        ItemKind::ScrollBoundary => tr("| Scroll Boundary |", "｜スクロール境界｜").into(),
        ItemKind::Group => {
            if crate::i18n::is_ja() {
                format!("{}（{}）", item.display_title(), item.children.len())
            } else {
                format!("{} ({})", item.display_title(), item.children.len())
            }
        }
        ItemKind::Stack => {
            if crate::i18n::is_ja() {
                format!("{}（フォルダ）", item.display_title())
            } else {
                format!("{} (Folder)", item.display_title())
            }
        }
        _ => item.display_title(),
    }
}

/// Truncates a label to fit cleanly in a single line under a horizontal icon tile.
pub(super) fn short_tile_label(text: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in text.chars() {
        let w = if c.is_ascii() { 1 } else { 2 };
        if units + w > max_units {
            out.push('…');
            return out;
        }
        out.push(c);
        units += w;
    }
    out
}

pub(super) fn image(ui: &mut egui::Ui, tex: &TextureHandle, size: f32) {
    ui.add(
        egui::Image::new(egui::load::SizedTexture::from_handle(tex))
            .fit_to_exact_size(Vec2::splat(size)),
    );
}

impl SettingsApp {
    /// The text for an item in a list.
    pub(super) fn label_of(&self, item: &Item) -> String {
        match item.kind {
            ItemKind::Widget => self.cfg.item_title(item).into_owned(),
            _ => list_label(item),
        }
    }

    /// Moves a dragged row to position `to` of the list `dest` (None = the edited deck,
    /// where positions are places in its view and `from.index` is an index into the items).
    pub(super) fn move_row(&mut self, from: RowDrag, dest: Option<usize>, to: usize) {
        let view = self.view();
        let items = &mut self.cfg.items;
        match (from.group, dest) {
            (None, None) => {
                if let Some(place) = view.place_of(from.index) {
                    self.move_place(place, to);
                }
            }
            (Some(g), Some(g2)) if g == g2 => {
                let Some(group) = items.get_mut(g) else {
                    return;
                };
                if from.index >= group.children.len() {
                    return;
                }
                let it = group.children.remove(from.index);
                let to = if to > from.index { to - 1 } else { to }.min(group.children.len());
                group.children.insert(to, it);
                self.selected_child = Some(to);
            }
            (Some(g), None) => {
                let Some(group) = items.get_mut(g) else {
                    return;
                };
                if from.index >= group.children.len() {
                    return;
                }
                let it = group.children.remove(from.index);
                self.selected = Some(self.cfg.insert_into_deck(&self.deck, to, vec![it]));
                self.selected_child = None;
            }
            (None, Some(g)) => {
                if from.index == g || from.index >= items.len() || g >= items.len() {
                    return;
                }
                if !ItemKind::IN_GROUP.contains(&items[from.index].kind) {
                    self.set_status(tr(
                        "This item type cannot be placed inside a group.",
                        "この種類のアイテムはグループに入れられません。",
                    ));
                    return;
                }
                let mut it = items.remove(from.index);
                // It is where the group is from now on.
                it.deck.clear();
                it.shared = SharedPlace::No;
                let g = if from.index < g { g - 1 } else { g };
                let children = &mut items[g].children;
                let to = to.min(children.len());
                children.insert(to, it);
                self.selected = Some(g);
                self.selected_child = Some(to);
            }
            (Some(_), Some(_)) => {}
        }
    }

    pub(super) fn add_items(&mut self, items: Vec<Item>, group: Option<usize>, pos: usize) {
        if items.is_empty() {
            return;
        }
        let n = items.len();
        let note = items.iter().find(|it| !it.shortcut_note.is_empty()).map(|it| it.shortcut_note.clone());
        match group {
            None => {
                self.selected = Some(self.cfg.insert_into_deck(&self.deck, pos, items));
                self.selected_child = None;
                self.show_selected = true;
            }
            Some(g) => {
                let Some(group) = self.cfg.items.get_mut(g).filter(|it| it.kind == ItemKind::Group) else {
                    self.set_status(tr("Group no longer available.", "追加先のグループが見つかりません。"));
                    return;
                };
                let pos = pos.min(group.children.len());
                group.children.splice(pos..pos, items);
                self.selected = Some(g);
                self.selected_child = Some(pos);
            }
        }
        let msg = if crate::i18n::is_ja() {
            format!("{n} 個のアイテムを追加しました。")
        } else if n == 1 {
            "Added 1 item.".to_string()
        } else {
            format!("Added {n} items.")
        };
        self.set_status(match note {
            Some(note) => format!("{msg} {note}"),
            None => msg,
        });
    }

    /// Number of scroll boundaries in the edited deck.
    pub(super) fn boundaries(&self) -> usize {
        let items = self.view().items;
        items.iter().filter(|&&i| self.cfg.items[i].kind == ItemKind::ScrollBoundary).count()
    }

    /// The "add" menu of a list (the dock's, or a group's).
    pub(super) fn add_menu(&mut self, ui: &mut egui::Ui, group: Option<usize>, pos: usize) {
        let kinds: &[ItemKind] = if group.is_some() {
            &ItemKind::IN_GROUP
        } else {
            &ItemKind::ALL
        };
        let mut add: Option<Vec<Item>> = None;
        let mut draft: Option<Item> = None;
        if ui.button(tr("App / File...", "アプリ・ファイル...")).clicked() {
            self.register_files(crate::shortcuts::pick_files(true), group, pos);
            ui.close();
        }
        if ui.button(tr("Folder...", "フォルダ...")).clicked() {
            if let Some(f) = rfd::FileDialog::new().pick_folder() {
                self.register_files(vec![f], group, pos);
            }
            ui.close();
        }
        if ui.button(tr("Web Page...", "Web ページ...")).clicked() {
            draft = Some(new_item(ItemKind::Web));
            ui.close();
        }
        if ui.button(tr("Command...", "コマンド...")).clicked() {
            draft = Some(new_item(ItemKind::Command));
            ui.close();
        }
        if ui.button(tr("Keyboard Shortcut...", "ショートカットキー...")).clicked() {
            draft = Some(new_item(ItemKind::Keys));
            ui.close();
        }
        if ui.button(tr("Widget...", "ウィジェット...")).clicked() {
            draft = Some(new_item(ItemKind::Widget));
            ui.close();
        }
        ui.separator();
        let boundaries = self.boundaries();
        for &kind in kinds {
            if matches!(kind, ItemKind::Web | ItemKind::Command | ItemKind::Keys | ItemKind::Widget) {
                continue;
            }
            let label = match kind {
                ItemKind::Shortcut => tr("Blank Item", "空のアイテム"),
                ItemKind::Stack => tr("Stack (Folder Contents)...", "スタック（フォルダの中身）..."),
                ItemKind::ScrollBoundary => tr("Scroll Boundary (up to 2)", "スクロール境界（最大 2 つ）"),
                k => k.label(),
            };
            let enabled = kind != ItemKind::ScrollBoundary || boundaries < 2;
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                if kind == ItemKind::Stack {
                    if let Some(f) = rfd::FileDialog::new()
                        .set_title(tr("Select folder for stack", "スタックに表示するフォルダ"))
                        .pick_folder()
                    {
                        let path = f.to_string_lossy().to_string();
                        let title = f
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        add = Some(vec![Item::stack(title, path)]);
                    }
                } else if kind == ItemKind::Shortcut {
                    draft = Some(new_item(kind));
                } else {
                    add = Some(vec![new_item(kind)]);
                }
                ui.close();
            }
        }
        if let Some(items) = add {
            self.add_items(items, group, pos);
        }
        if let Some(item) = draft {
            self.draft = Some(Draft::new(item, pos, group));
        }
    }
}
