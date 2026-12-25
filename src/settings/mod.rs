//! Settings window (egui). Runs as its own process (`GoliDeck.exe --settings`). Every
//! change is shown in the dock at once (live preview), saved to config.toml a moment
//! later, and the dock is told to reload. While the window is open the dock stays
//! visible (it is told so through `ipc::notify_settings_open`).

mod anim_preview;
mod apppick;
mod backdrop;
mod decks;
mod diagnostics;
mod history;
mod iconpick;
mod items;
mod motion_preview;
mod pages;
#[cfg(debug_assertions)]
mod script;
mod shortcut_jobs;
mod thumbs;
mod ui;
mod widget_preview;

use std::collections::HashMap;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{RichText, Vec2};

use crate::config::*;
use crate::monitors::Monitor;
use ui::{glyph, has_icons};

/// Tabs of the window. There are few of them, and each keeps everything about one thing,
/// animations included, so related settings sit next to each other: the icon size beside
/// the hover zoom, auto-hide beside the show / hide animation, and so on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Page {
    /// What is in the dock.
    Items,
    /// The widgets of a deck, how they look, and all there are.
    Widgets,
    /// The decks, how they change places, and what changes them.
    Decks,
    /// Each icon: size, look, labels, and how it reacts (zoom, glow, click, motion).
    Icons,
    /// Running apps: indicators, window clicks and the window list.
    Running,
    /// The dock as a whole: position, length and scrolling, showing and hiding, background.
    Dock,
    /// The settings window and the application.
    General,
}

impl Page {
    const ALL: [Page; 7] = [
        Page::Items,
        Page::Widgets,
        Page::Decks,
        Page::Icons,
        Page::Running,
        Page::Dock,
        Page::General,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Page::Items => crate::i18n::tr("Items", "アイテム"),
            Page::Widgets => crate::i18n::tr("Widgets", "ウィジェット"),
            Page::Decks => crate::i18n::tr("Decks", "デッキ"),
            Page::Icons => crate::i18n::tr("Icons", "アイコン"),
            Page::Running => crate::i18n::tr("Running", "起動中"),
            Page::Dock => crate::i18n::tr("Dock", "ドック"),
            Page::General => crate::i18n::tr("General", "全般"),
        }
    }
    /// Tab named on the command line (`--page fullscreen`, `--page icons`, ...).
    /// Accepts the names of earlier versions' pages too.
    pub fn from_arg(s: &str) -> Option<Page> {
        match s.to_ascii_lowercase().as_str() {
            "items" => Some(Page::Items),
            "widgets" | "widget" => Some(Page::Widgets),
            "decks" | "deck" | "motion" | "motions" => Some(Page::Decks),
            "icons" | "icon" | "zoom" | "labels" | "animations" | "animation" | "effects" => {
                Some(Page::Icons)
            }
            "running" | "windows" | "indicator" | "indicators" => Some(Page::Running),
            "dock" | "scroll" | "appearance" | "theme" | "background" | "behavior" | "position"
            | "fullscreen" | "autohide" => Some(Page::Dock),
            "general" => Some(Page::General),
            _ => None,
        }
    }
    fn glyph(self) -> char {
        match self {
            Page::Items => glyph::APPS,
            Page::Widgets => glyph::TILES,
            Page::Decks => glyph::LAYERS,
            Page::Icons => glyph::PHOTO,
            Page::Running => glyph::APPS,
            Page::Dock => glyph::DOCK,
            Page::General => glyph::SETTINGS,
        }
    }
}

/// Widest the content gets in one column, and the width from which the cards go in two
/// columns (and how wide those two get at most).
const ONE_COLUMN_MAX: f32 = 1000.0;
const TWO_COLUMNS_FROM: f32 = 1180.0;
const TWO_COLUMNS_MAX: f32 = 1600.0;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Confirm {
    Import,
    Discard,
    Conflict,
    ResetAll,
    ResetPage(Page),
    /// The deck `SettingsApp::doomed`.
    RemoveDeck,
}

/// A new item being filled in (from the dock's menu or the "add" menu), shown in a
/// dialog first so an empty item never appears in the dock.
pub(crate) struct Draft {
    pub item: Item,
    /// Position in the edited deck, or in the group `group`.
    pub pos: usize,
    pub group: Option<usize>,
    /// The item to change instead of adding one (widgets only).
    edit: Option<items::Place>,
    /// What the list of widgets is narrowed down to.
    search: items::WidgetSearch,
}

impl Draft {
    pub fn new(item: Item, pos: usize, group: Option<usize>) -> Self {
        Draft { item, pos, group, edit: None, search: Default::default() }
    }
}

/// What the window opens with.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Start {
    /// The selected item.
    pub item: Option<usize>,
    /// Adds an item of this kind at this place of the deck.
    pub new: Option<(ItemKind, usize)>,
    pub page: Option<Page>,
    /// The deck to edit.
    pub deck: Option<String>,
}

pub(crate) const FONT_SUGGESTIONS: [&str; 8] = [
    "Yu Gothic UI",
    "Meiryo UI",
    "BIZ UDPGothic",
    "Segoe UI",
    "Tahoma",
    "MS UI Gothic",
    "Arial",
    "Verdana",
];

struct PathCheck {
    exists: Option<bool>,
    hint: Option<String>,
}

pub(crate) struct SettingsApp {
    pub cfg: Config,
    saved: Config,
    changed_at: Option<Instant>,
    config_file: ConfigFile,
    history: Option<Vec<HistoryEntry>>,
    diagnostics: Option<String>,
    last_file_check: Instant,
    /// Last configuration sent to the dock as a live preview.
    previewed: Config,
    preview_at: Instant,
    page: Page,
    /// The deck whose items are edited. Not necessarily the one that the dock shows.
    deck: String,
    deck_history: decks::DeckHistory,
    /// The deck that the user is asked about before it is removed.
    doomed: String,
    motion_preview: motion_preview::MotionPreview,
    widget_previews: widget_preview::Previews,
    /// The part of the "Widgets" tab that is open, and what its gallery is narrowed down to.
    widget_view: pages::WidgetView,
    widget_search: items::WidgetSearch,
    /// The selected item came to the strip a moment ago: it is brought into view.
    show_selected: bool,
    /// The hotkeys of the decks that Windows refused, and when the dock was asked.
    refused_keys: Option<(Instant, Vec<i32>)>,
    /// Width of the content column this frame, and whether its cards go in two columns.
    col_w: f32,
    pub wide: bool,
    search: String,
    pub selected: Option<usize>,
    /// Selected item inside the selected group.
    pub selected_child: Option<usize>,
    /// The item list changed while an editor worked on a copy: do not write it back.
    pub structure_changed: bool,
    pub thumbs: thumbs::Thumbs,
    monitors: Vec<Monitor>,
    skins: Vec<String>,
    skins_checked: Instant,
    /// The skin list was open last frame (opening it reloads the skins).
    skin_combo_open: bool,
    autostart: bool,
    rocketdock_autostart: bool,
    status: Option<(String, Instant)>,
    shortcut_job: Option<shortcut_jobs::ShortcutJob>,
    target_edit: Option<items::TargetEdit>,
    target_check: Option<(String, JoinHandle<PathCheck>)>,
    path_hint: Option<(String, String)>,
    confirm: Option<Confirm>,
    replacement: Option<Replacement>,
    new_ignore: String,
    dock_running: bool,
    draft: Option<Draft>,
    pub icon_picker: Option<iconpick::Picker>,
    pub app_picker: Option<apppick::Picker>,
    pub web: items::WebFetcher,
    /// Theme applied to the window, and when the Windows setting was last read.
    dark: Option<bool>,
    theme_checked: Instant,
    /// Executable of an exclusion rule and its friendly name.
    programs: HashMap<String, (Option<String>, Option<String>)>,
    /// The native window (for the backdrop and title bar), and whether it was made
    /// transparent so the blurred desktop can show through.
    hwnd: isize,
    transparent_window: bool,
    /// The blurred backdrop is on (the background is then painted translucent).
    backdrop_on: bool,
    /// (dark, glass wanted, Windows transparency switch) last applied to the window.
    backdrop_state: Option<(bool, bool, bool)>,
    theme_seen: Option<(ThemeMode, bool)>,
    lang_applied: Option<crate::i18n::Lang>,
    /// Talks to no dock (a window driven by a test script).
    isolated: bool,
    #[cfg(debug_assertions)]
    script: Option<script::Script>,
}

/// Picks an image or icon file; paths inside the data folder are kept relative, so the
/// configuration stays portable.
pub(crate) fn pick_icon_file() -> Option<String> {
    let mut dlg = rfd::FileDialog::new()
        .add_filter(
            crate::i18n::tr("Images & Icons", "画像・アイコン"),
            &[
                "png", "ico", "svg", "jpg", "jpeg", "bmp", "gif", "exe", "dll",
            ],
        )
        .add_filter(crate::i18n::tr("All Files", "すべてのファイル"), &["*"]);
    let icons = crate::paths::icons_dir();
    if icons.is_dir() {
        dlg = dlg.set_directory(&icons);
    }
    let f = dlg.pick_file()?;
    let data = crate::paths::data_dir();
    Some(match f.strip_prefix(&data) {
        Ok(rel) => rel.to_string_lossy().to_string(),
        Err(_) => f.to_string_lossy().to_string(),
    })
}

impl SettingsApp {
    fn new(
        cfg: Config,
        config_file: ConfigFile,
        start: Start,
        isolated: bool,
    ) -> Self {
        let lang = crate::i18n::apply(cfg.settings.language);
        let deck = crate::dock::last_deck(&config_file)
            .filter(|id| cfg.deck_index(id).is_some())
            .unwrap_or_else(|| cfg.deck_id(0).to_string());
        let mut app = SettingsApp {
            saved: cfg.clone(),
            previewed: cfg.clone(),
            preview_at: Instant::now(),
            cfg,
            changed_at: None,
            config_file,
            history: None,
            diagnostics: None,
            last_file_check: Instant::now(),
            page: Page::Items,
            deck,
            deck_history: Default::default(),
            doomed: String::new(),
            motion_preview: Default::default(),
            widget_previews: widget_preview::Previews::new(),
            widget_view: Default::default(),
            widget_search: Default::default(),
            show_selected: false,
            refused_keys: None,
            col_w: ONE_COLUMN_MAX,
            wide: false,
            search: String::new(),
            selected: None,
            selected_child: None,
            structure_changed: false,
            thumbs: thumbs::Thumbs::new(),
            monitors: crate::monitors::enumerate(),
            skins: crate::paths::list_skins(),
            skins_checked: Instant::now(),
            skin_combo_open: false,
            autostart: crate::autostart::is_enabled(),
            rocketdock_autostart: crate::autostart::rocketdock_registered(),
            status: None,
            shortcut_job: None,
            target_edit: None,
            target_check: None,
            path_hint: None,
            confirm: None,
            replacement: None,
            new_ignore: String::new(),
            dock_running: !isolated && crate::ipc::dock_running(),
            draft: None,
            icon_picker: None,
            app_picker: None,
            web: items::WebFetcher::new(),
            dark: None,
            theme_checked: Instant::now(),
            programs: HashMap::new(),
            isolated,
            hwnd: 0,
            transparent_window: false,
            backdrop_on: false,
            backdrop_state: None,
            theme_seen: None,
            lang_applied: Some(lang),
            #[cfg(debug_assertions)]
            script: None,
        };
        app.select_first();
        app.go_to(start);
        app
    }

    /// Goes where the dock's menu asked for.
    fn go_to(&mut self, start: Start) {
        if let Some(deck) = &start.deck {
            self.edit_deck(deck);
        }
        if let Some(page) = start.page {
            self.page = page;
            self.search.clear();
        }
        if let Some(i) = start.item.filter(|&i| i < self.cfg.items.len()) {
            if self.view().place_of(i).is_none() {
                let deck = self.cfg.items[i].deck_id().to_string();
                self.edit_deck(&deck);
            }
            self.page = Page::Items;
            self.search.clear();
            self.selected = Some(i);
            self.selected_child = None;
        }
        if let Some((kind, pos)) = start.new {
            self.start_new(kind, pos);
        }
    }

    /// Starts adding an item of `kind` at the place `pos` of the edited deck.
    fn start_new(&mut self, kind: ItemKind, pos: usize) {
        self.page = Page::Items;
        self.search.clear();
        let item = items::new_item(kind);
        if matches!(
            kind,
            ItemKind::Web | ItemKind::Command | ItemKind::Keys | ItemKind::Widget | ItemKind::Shortcut
        ) {
            self.draft = Some(Draft::new(item, pos, None));
        } else {
            self.selected = Some(self.cfg.insert_into_deck(&self.deck, pos, vec![item]));
            self.selected_child = None;
        }
    }

    pub(crate) fn set_status(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }

    /// Looks for new or removed skins (a folder dropped into `skins`, say).
    fn refresh_skins(&mut self, force: bool) {
        if !force && self.skins_checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.skins_checked = Instant::now();
        let now = crate::paths::list_skins();
        if now != self.skins {
            self.skins = now;
        }
    }

    /// Path and friendly name of the program of a fullscreen exclusion rule (cached).
    pub(crate) fn program_info(&mut self, rule: &str) -> (Option<String>, Option<String>) {
        if let Some(v) = self.programs.get(rule) {
            return v.clone();
        }
        let path = if rule.contains('\\') || rule.contains('/') {
            Some(rule.to_string())
        } else {
            crate::resolve::find_program(rule)
        };
        let name = path
            .as_deref()
            .map(crate::apps::file_description)
            .filter(|s| !s.is_empty());
        let v = (path, name);
        self.programs.insert(rule.to_string(), v.clone());
        v
    }

    fn mark_saved(&mut self) {
        self.saved = self.cfg.clone();
        self.previewed = self.cfg.clone();
        self.changed_at = None;
        if matches!(self.confirm, Some(Confirm::Discard | Confirm::Conflict)) {
            self.confirm = None;
            self.replacement = None;
        }
        if !self.isolated {
            self.dock_running = crate::ipc::notify_dock_reload();
        }
    }

    fn accept_file(&mut self, cfg: Config) {
        if self.history.take().is_some() {
            self.set_status(crate::i18n::tr(
                "Settings changed. Open history again.",
                "設定が変更されました。履歴を開き直してください。",
            ));
        }
        // Also a deck that is chosen for a widget can be gone.
        let decks_changed = self.cfg.decks.list != cfg.decks.list;
        if self.cfg.items != cfg.items || decks_changed {
            self.path_hint = None;
            // An explicit reload can replace the list even during a draft.
            // Never reuse its old group/slot index for the replacement list.
            let had_input = self.draft.is_some() || self.target_edit.is_some();
            self.draft = None;
            self.target_edit = None;
            if had_input {
                self.set_status(crate::i18n::tr(
                    "Item list replaced. Please choose the destination and enter the item again.",
                    "一覧が置き換わりました。追加先を確認し、アイテムを再入力してください。",
                ));
            }
            self.selected_child = None;
            self.icon_picker = None;
        }
        let place = self.selected_place();
        let before = std::mem::replace(&mut self.cfg, cfg);
        self.settle_deck(&before, place);
        self.mark_saved();
    }

    fn save_pending(&mut self) -> Result<(), SaveError> {
        let edit = self.cfg.clone().sanitized();
        let base = self.saved.clone().sanitized();
        let saved = if self.draft.is_some() || self.target_edit.is_some() {
            let mut saved = self.config_file.save_with_pinned_items(&base, &edit)?;
            // The writer verified the sanitized list. A merge of unrelated
            // sections must not replace partially edited fields in the UI.
            saved.items.clone_from(&self.cfg.items);
            saved
        } else {
            self.config_file.save(&base, &edit)?
        };
        if saved == edit {
            // Keep partially edited fields (e.g. a stack with no folder yet) intact.
            self.mark_saved();
        } else {
            self.accept_file(saved);
        }
        Ok(())
    }

    /// Live preview in the dock (at most ~30 times a second), saving a moment after the
    /// last change, and picking up changes made elsewhere (drag & drop in the dock).
    fn sync(&mut self, ctx: &egui::Context) {
        let closing = !self.isolated && ctx.input(|i| i.viewport().close_requested());
        if self.confirm == Some(Confirm::Conflict) {
            if closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        if self.cfg != self.previewed && !self.config_file.blocked() {
            if self.preview_at.elapsed() >= Duration::from_millis(30)
                && (self.isolated || self.hwnd != 0)
            {
                if !self.isolated {
                    self.dock_running = crate::ipc::send_preview(&self.cfg.clone().sanitized());
                }
                self.previewed = self.cfg.clone();
                self.preview_at = Instant::now();
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        if self.cfg != self.saved {
            let t = *self.changed_at.get_or_insert_with(Instant::now);
            let was_blocked = self.config_file.blocked();
            let delay = Duration::from_millis(if was_blocked { 1000 } else { 300 });
            if closing || t.elapsed() >= delay {
                match self.save_pending() {
                    Ok(()) => {
                        if was_blocked {
                            self.set_status(crate::i18n::tr(
                                "Settings saved.",
                                "設定を保存しました。",
                            ));
                        }
                    }
                    Err(SaveError::Conflict) => {
                        if closing {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        }
                        self.confirm = Some(Confirm::Conflict);
                    }
                    Err(SaveError::Io(e)) => {
                        if !self.config_file.blocked() {
                            self.set_status(format!(
                                "{}: {e}",
                                crate::i18n::tr("Could not save settings", "保存できませんでした")
                            ));
                        }
                        if closing {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            self.confirm = Some(Confirm::Discard);
                        }
                    }
                }
                self.changed_at = None;
            } else {
                ctx.request_repaint_after(delay.saturating_sub(t.elapsed()));
            }
        } else if self.last_file_check.elapsed() >= Duration::from_secs(1) {
            self.changed_at = None;
            self.last_file_check = Instant::now();
            self.dock_running = !self.isolated && crate::ipc::dock_running();
            // A draft or buffered path still refers to the positions the user
            // saw. Let save_pending merge/check disk changes when it commits.
            if self.target_edit.is_none()
                && self.draft.is_none()
                && let Ok(Some(c)) = self.config_file.load(true)
            {
                self.accept_file(c);
            }
            self.refresh_skins(false);
            if self.shortcut_job.is_none()
                && self.draft.is_none()
                && self.target_edit.is_none()
                && let Some(start) = take_request()
            {
                self.go_to(start);
            }
        }
        ctx.request_repaint_after(Duration::from_millis(1000));
    }

    /// Applies the selected UI language and updates the window title when it changes.
    fn update_language(&mut self, ctx: &egui::Context) {
        let lang = crate::i18n::apply(self.cfg.settings.language);
        if self.lang_applied != Some(lang) {
            self.lang_applied = Some(lang);
            let title = if self.isolated {
                format!("{} (test)", crate::ipc::settings_title())
            } else {
                crate::ipc::settings_title().to_string()
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    /// Follows the chosen theme (and the Windows setting when it is "auto").
    fn update_theme(&mut self, ctx: &egui::Context) {
        let wanted = (self.cfg.settings.theme, self.cfg.settings.glass);
        if self.dark.is_some()
            && self.theme_seen == Some(wanted)
            && self.theme_checked.elapsed() < Duration::from_secs(2)
        {
            return;
        }
        self.theme_checked = Instant::now();
        self.theme_seen = Some(wanted);
        let dark = crate::dock::glass::is_dark(wanted.0);
        if self.dark != Some(dark) {
            self.dark = Some(dark);
            ui::apply_theme(ctx, dark);
            // Previews drawn for the other theme (group plates) are made again.
            self.thumbs.clear();
        }
        // The blurred desktop behind the window (the kind depends on the Windows
        // transparency switch, so it is applied again when that changes).
        let glass = wanted.1 && self.transparent_window;
        let state = (dark, glass, backdrop::transparency_enabled());
        if self.backdrop_state != Some(state) {
            self.backdrop_state = Some(state);
            self.backdrop_on = backdrop::apply(self.hwnd, glass, dark);
        }
    }

    // -------------------------------------------------------------------------

    /// The bar at the top: the tabs, and the search box on the right.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // In a narrow window the icons make room for the search box.
            let all: f32 = Page::ALL.iter().map(|p| ui::tab_width(ui, true, p.label()) + 4.0).sum();
            let icons = all + 130.0 <= ui.available_width();
            for p in Page::ALL {
                let sel = self.page == p && self.search.trim().is_empty();
                if ui::tab(ui, sel, icons.then(|| p.glyph()), p.label()).clicked() {
                    self.page = p;
                    self.search.clear();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let icons = has_icons(ui.ctx());
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(crate::i18n::tr("Search settings", "設定を検索"))
                        .desired_width(ui.available_width().clamp(110.0, 240.0))
                        .margin(egui::Margin {
                            left: if icons { 30 } else { 10 },
                            right: 10,
                            top: 6,
                            bottom: 6,
                        }),
                );
                if icons {
                    let p = egui::pos2(r.rect.left() + 16.0, r.rect.center().y);
                    ui.painter().text(
                        p,
                        egui::Align2::CENTER_CENTER,
                        glyph::SEARCH,
                        egui::FontId::new(13.0, egui::FontFamily::Name("icons".into())),
                        ui.visuals().weak_text_color(),
                    );
                }
                if r.changed() && !self.search.is_empty() {
                    ui.ctx().request_repaint();
                }
            });
        });
    }

    fn search_results(&mut self, ui: &mut egui::Ui) {
        let q = self.search.trim().to_string();
        let found = pages::search(&q);
        let mut go: Option<(Page, &'static str)> = None;
        let heading = if crate::i18n::is_ja() {
            format!("「{q}」の検索結果")
        } else {
            format!("Search results for \"{q}\"")
        };
        ui::card(ui, &heading, |ui| {
            if found.is_empty() {
                ui.label(
                    RichText::new(crate::i18n::tr(
                        "No matching settings found.",
                        "見つかりませんでした。",
                    ))
                    .weak(),
                );
                return;
            }
            for p in Page::ALL {
                let here: Vec<&(Page, &str)> = found.iter().filter(|(pg, _)| *pg == p).collect();
                if here.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                let tab_title = if crate::i18n::is_ja() {
                    format!("{} タブ", p.label())
                } else {
                    format!("{} tab", p.label())
                };
                ui.label(RichText::new(tab_title).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (pg, label) in here {
                        if ui.link(*label).clicked() {
                            go = Some((*pg, label));
                        }
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some((p, label)) = go {
            self.page = p;
            if p == Page::Widgets {
                self.widget_view = pages::WidgetView::of_row(label);
            }
            self.search.clear();
            ui::set_highlight(ui.ctx(), label);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        if self.config_file.blocked() && self.confirm != Some(Confirm::Conflict) {
            ui.colored_label(ui.visuals().warn_fg_color, crate::i18n::tr(
                "Saving paused: cannot read config.toml. Repair or move the file.",
                "config.toml を読み込めないため保存を停止中です。ファイルを修復するか移動してください。",
            ));
        }
        ui.horizontal(|ui| {
            let msg = match &self.status {
                _ if !self.config_file.blocked()
                    && ui.input(|i| !i.raw.hovered_files.is_empty()) =>
                {
                    self.file_drop_hint().into()
                }
                Some((s, t)) if t.elapsed() < Duration::from_secs(8) => s.clone(),
                _ if self.config_file.blocked() => return,
                _ => crate::i18n::tr(
                    "Changes apply to the dock immediately and are saved automatically.",
                    "変更はすぐにドックに反映され、自動で保存されます。",
                )
                .into(),
            };
            ui.label(RichText::new(msg).small());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.dock_running {
                    let dark = ui::look(ui.ctx()).dark;
                    ui.label(
                        RichText::new(crate::i18n::tr("Dock not running", "ドック停止中"))
                            .small()
                            .color(ui::warn_text_color(dark)),
                    );
                }
            });
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.confirm else { return };
        if matches!(kind, Confirm::Conflict | Confirm::Import) && self.replacement.is_none() {
            match self.config_file.before_replacement() {
                Ok(snapshot) => self.replacement = Some(snapshot),
                Err(e) => {
                    self.confirm = None;
                    self.set_status(format!(
                        "{}: {e}",
                        crate::i18n::tr(
                            "Cannot verify the current file. Replacement cancelled",
                            "現在のファイルを確認できないため上書きを中止しました",
                        )
                    ));
                    return;
                }
            }
        }
        let (title, mut body) = match kind {
            Confirm::Conflict => (
                crate::i18n::tr("Configuration changed", "設定ファイルが変更されました"),
                crate::i18n::tr(
                    "Could not safely combine the changes. Reload config.toml and discard your unsaved changes, or back up the current file to .bak and replace it with the settings shown here?",
                    "変更を自動で統合できません。未保存の変更を破棄して config.toml を読み込むか、現在のファイルを .bak に退避して画面の設定で上書きしてください。",
                ).to_string(),
            ),
            Confirm::Import => (
                crate::i18n::tr("Import RocketDock Settings", "RocketDock の設定を取り込む"),
                crate::i18n::tr(
                    "The current config.toml will be backed up to a .bak file and replaced with RocketDock settings. Continue?",
                    "現在の config.toml を .bak ファイルに退避してから、RocketDock の設定に置き換えます。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::Discard => (
                crate::i18n::tr("Unsaved changes", "未保存の変更"),
                crate::i18n::tr(
                    "Could not save settings. Discard changes and close? Cancel to keep editing and retry saving.",
                    "設定を保存できませんでした。変更を破棄して閉じますか？ キャンセルすると編集を続け、保存を再試行します。",
                )
                .to_string(),
            ),
            Confirm::ResetAll => (
                crate::i18n::tr("Reset All Settings", "すべて初期設定に戻す"),
                crate::i18n::tr(
                    "All settings, including your dock items, will be restored to defaults. Continue?",
                    "アイテムを含むすべての設定が初期状態に戻ります。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::RemoveDeck => (
                crate::i18n::tr("Delete Deck", "デッキを削除"),
                self.removal_notice(),
            ),
            Confirm::ResetPage(Page::Widgets) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                crate::i18n::tr(
                    "Reset the tile style and the panel opacity to their defaults. The widgets and their own settings stay as they are. Continue?",
                    "タイルの見た目と操作パネルの濃さを初期値に戻します。ウィジェットとそれぞれの設定はそのまま残ります。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::ResetPage(Page::Decks) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                crate::i18n::tr(
                    "Reset motions, wheel switching, the name display and all deck hotkeys to their defaults. The decks and their items stay as they are. Continue?",
                    "切り替えモーション・ホイール操作・デッキ名の表示・デッキ用のショートカットキーを初期値に戻します。デッキとアイテムはそのまま残ります。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::ResetPage(Page::Icons) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                crate::i18n::tr(
                    "Reset icon size, zoom, glow, labels, shared look, click effects, and animations to their defaults (per-item custom styles are kept). Continue?",
                    "アイコンの大きさ・ズーム・グロー・ラベル・共通の見た目・クリックやアニメーションの動きを初期値に戻します（アイテムごとの見た目はそのまま残ります）。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::ResetPage(Page::Running) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                crate::i18n::tr(
                    "Reset running indicators and window management to their defaults. Dock items and other tabs stay as they are. Continue?",
                    "起動中の印とウィンドウ操作を初期値に戻します。ドックのアイテムとほかのタブはそのまま残ります。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::ResetPage(Page::Dock) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                crate::i18n::tr(
                    "Reset dock position, scrolling, show/hide, fullscreen, and background settings to their defaults (items and scroll boundaries are kept). Continue?",
                    "ドックの位置・スクロール・表示と非表示・フルスクリーン・背景を初期値に戻します（アイテムとスクロール境界の位置はそのまま残ります）。よろしいですか？",
                )
                .to_string(),
            ),
            Confirm::ResetPage(p) => (
                crate::i18n::tr("Reset to Defaults", "初期値に戻す"),
                if crate::i18n::is_ja() {
                    format!("「{}」タブの設定を初期値に戻します。よろしいですか？", p.label())
                } else {
                    format!("Reset settings on the \"{}\" tab to defaults. Continue?", p.label())
                },
            ),
        };
        if self.cfg.deck_count() > 1 && matches!(kind, Confirm::Import | Confirm::ResetAll) {
            body += crate::i18n::tr(" This includes all decks.", "すべてのデッキが対象です。");
        }
        let mut reload = false;
        let mut close = false;
        let mut ok = false;
        let resp = egui::Modal::new(egui::Id::unique("golideck-confirm"))
            .frame(ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(RichText::new(title).size(17.0).strong());
                ui.add_space(6.0);
                ui.label(body);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if kind == Confirm::Conflict {
                        reload = ui
                            .button(crate::i18n::tr("Reload file", "ファイルを読み込む"))
                            .clicked();
                        ok = ui
                            .button(crate::i18n::tr("Back up and overwrite", "退避して上書き"))
                            .clicked();
                        return;
                    }
                    let yes = match kind {
                        Confirm::RemoveDeck => crate::i18n::tr("Delete", "削除"),
                        _ => crate::i18n::tr("Yes", "はい"),
                    };
                    if ui
                        .add(egui::Button::new(yes).min_size(Vec2::new(80.0, 26.0)))
                        .clicked()
                    {
                        ok = true;
                        close = true;
                    }
                    if ui.button(crate::i18n::tr("Cancel", "キャンセル")).clicked() {
                        close = true;
                    }
                });
            });
        if reload {
            self.replacement = None;
            match self.config_file.load(false) {
                Ok(Some(c)) => self.accept_file(c),
                Ok(None) | Err(_) => {
                    self.confirm = None;
                    self.set_status(crate::i18n::tr(
                        "Could not reload config.toml. Your edits are still pending.",
                        "config.toml を読み込めませんでした。未保存の変更は保持しています。",
                    ));
                }
            }
        } else if ok {
            match kind {
                Confirm::Conflict => {
                    let Some(original) = self.replacement.take() else {
                        return;
                    };
                    match self
                        .config_file
                        .replace_confirmed(&self.cfg.clone().sanitized(), &original)
                    {
                        Ok(_) => self.mark_saved(),
                        Err(e) => {
                            self.set_status(format!(
                                "{}: {e}",
                                crate::i18n::tr(
                                    "File changed or save failed. Edits still pending",
                                    "ファイルが変わったか、保存に失敗しました。変更は未保存です",
                                )
                            ));
                            self.confirm = None;
                        }
                    }
                }
                Confirm::Discard => {
                    self.cfg = self.saved.clone();
                    if !self.isolated {
                        crate::ipc::notify_dock_reload();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Confirm::Import => {
                    if let Some(original) = self.replacement.take() {
                        self.start_import(original);
                    }
                }
                Confirm::ResetAll => {
                    let theme = self.cfg.settings.theme;
                    let lang = self.cfg.settings.language;
                    self.cfg = Config::default();
                    self.cfg.settings.theme = theme;
                    self.cfg.settings.language = lang;
                    self.thumbs.clear();
                    self.deck = self.cfg.deck_id(0).to_string();
                    self.select_first();
                    self.set_status(crate::i18n::tr(
                        "Restored all settings to defaults.",
                        "初期設定に戻しました。",
                    ));
                }
                Confirm::ResetPage(p) => self.reset_page(p),
                Confirm::RemoveDeck => {
                    let id = std::mem::take(&mut self.doomed);
                    self.remove_deck(&id);
                }
            }
        }
        if close || (kind != Confirm::Conflict && resp.should_close()) {
            self.confirm = None;
            self.replacement = None;
        }
    }
}

impl eframe::App for SettingsApp {
    /// Saving is debounced: keep a change made just before the window was closed (also
    /// when the installer closes it for an update), and let the dock hide again.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.cfg != self.saved && self.confirm != Some(Confirm::Conflict) {
            let _ = self.save_pending();
        }
        if !self.isolated {
            crate::ipc::notify_dock_reload();
            crate::ipc::notify_settings_open(false);
        }
    }

    /// The whole window is painted by `ui::paint_background`; a transparent window
    /// starts clear so the blurred desktop can show through.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.transparent_window {
            [0.0; 4]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    }

    #[cfg(debug_assertions)]
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(s) = &self.script {
            s.keep_alive(ctx);
        }
    }

    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(s) = &mut self.script {
            s.feed(ctx, raw_input);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        if let Some(s) = &mut self.script {
            s.keep_alive(ui.ctx());
        }
        let ctx = ui.ctx().clone();
        self.update_language(&ctx);
        self.update_theme(&ctx);
        self.finish_target_edit(&ctx);
        self.sync(&ctx);

        #[cfg(debug_assertions)]
        let script_backdrop = self.script.as_mut().is_some_and(|s| s.paint_backdrop(&ctx));
        #[cfg(not(debug_assertions))]
        let script_backdrop = false;
        let look = ui::Look {
            dark: self.dark.unwrap_or(false),
            translucent: self.backdrop_on || script_backdrop,
        };
        ui::set_look(&ctx, look);
        ui::paint_background(&ctx, look);

        // The content is one column centered in the window: up to ONE_COLUMN_MAX wide, or,
        // in a wide window, two columns of cards side by side. The tab bar, the item strip
        // and the status bar line up with it. (12 px around the window, 10 px around the
        // cards for their shadows.)
        let avail = (ctx.content_rect().width() - 44.0).max(200.0);
        self.wide = avail >= TWO_COLUMNS_FROM;
        self.col_w = avail.min(if self.wide {
            TWO_COLUMNS_MAX
        } else {
            ONE_COLUMN_MAX
        });
        let col_w = self.col_w;

        // The dock's items stay on top whatever the tab, with the tabs below them.
        egui::Panel::top("tabs")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 22,
                right: 22,
                top: 10,
                bottom: 2,
            }))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui::centered(ui, col_w, |ui| {
                    self.item_strip(ui);
                    ui.add_space(4.0);
                    ui::surface(ui, 24.0, egui::Margin::symmetric(8, 6), true, |ui| {
                        ui.set_width(ui.available_width());
                        self.tab_bar(ui);
                    });
                });
            });
        egui::Panel::bottom("status")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 22,
                right: 22,
                top: 2,
                bottom: 8,
            }))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui::centered(ui, col_w, |ui| {
                    ui::surface(ui, 14.0, egui::Margin::symmetric(12, 4), true, |ui| {
                        ui.set_width(ui.available_width());
                        self.status_bar(ui);
                    });
                });
            });
        let _page_scroll_y = egui::CentralPanel::no_frame()
            .show(ui, |ui| {
                let searching = !self.search.trim().is_empty();
                let margin = egui::Margin {
                    left: 22,
                    right: 22,
                    top: 12,
                    bottom: 16,
                };
                // Each tab keeps its own scroll position (one opened for the first time starts at the top).
                let view = (self.page == Page::Widgets).then_some(self.widget_view);
                let salt = if searching { None } else { Some((self.page, view)) };
                egui::ScrollArea::vertical()
                    .id_salt(("page-scroll", salt))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                            ui::centered(ui, col_w, |ui| {
                                if searching {
                                    self.search_results(ui);
                                    return;
                                }
                                match self.page {
                                    Page::Items => self.item_editor_area(ui),
                                    Page::Widgets => self.widgets_page(ui),
                                    Page::Decks => self.decks_page(ui),
                                    Page::Icons => self.icons_page(ui),
                                    Page::Running => self.running_page(ui),
                                    Page::Dock => self.dock_page(ui),
                                    Page::General => self.general_page(ui),
                                }
                            });
                        });
                    })
                    .state
                    .clamped_offset()
                    .y
            })
            .inner;
        self.drag_ghost(&ctx);
        self.settings_file_drop(&ctx);
        self.shortcut_dialog(&ctx);
        self.draft_dialog(&ctx);
        self.icon_picker_dialog(&ctx);
        self.app_picker_dialog(&ctx);
        self.history_dialog(&ctx);
        self.confirm_dialog(&ctx);
        #[cfg(debug_assertions)]
        if let Some(s) = &mut self.script {
            s.after_pass(&ctx, _page_scroll_y);
        }
    }
}

fn window_hwnd(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Gives the window the exe's icon (resource 1) at the sizes Windows uses, so the small
/// title bar icon comes from the simplified 16-32 px drawing instead of a scaled one.
fn set_window_icon(cc: &eframe::CreationContext<'_>) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON,
        SM_CXSMICON, SendMessageW, WM_SETICON,
    };
    let hwnd = HWND(window_hwnd(cc) as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let px = GetSystemMetrics(metric);
            // MAKEINTRESOURCE(1)
            let name = windows::core::PCWSTR(std::ptr::dangling::<u16>());
            if let Ok(icon) = LoadImageW(
                Some(module.into()),
                name,
                IMAGE_ICON,
                px,
                px,
                LR_DEFAULTCOLOR,
            ) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(which as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
    }
}

/// Brings an already open settings window to the front. Returns true if one exists.
fn focus_existing() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    unsafe {
        for name in [crate::ipc::SETTINGS_TITLE_EN, crate::ipc::SETTINGS_TITLE_JA] {
            let title = windows::core::HSTRING::from(name);
            if let Ok(h) = FindWindowW(windows::core::PCWSTR::null(), &title)
                && !h.is_invalid()
            {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
                return true;
            }
        }
        false
    }
}

/// Item kind of the `--new` argument.
pub fn kind_from_arg(s: &str) -> ItemKind {
    match s {
        "web" => ItemKind::Web,
        "command" => ItemKind::Command,
        "keys" => ItemKind::Keys,
        "widget" => ItemKind::Widget,
        "group" => ItemKind::Group,
        _ => ItemKind::Shortcut,
    }
}

fn kind_to_arg(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Web => "web",
        ItemKind::Command => "command",
        ItemKind::Keys => "keys",
        ItemKind::Widget => "widget",
        ItemKind::Group => "group",
        _ => "shortcut",
    }
}

/// What a second start wants, left for the settings window that is already open.
fn request_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("settings-new.request")
}

impl Start {
    /// One line for each thing. None if there is nothing to do but show the window.
    fn request(&self) -> Option<String> {
        let mut lines = Vec::new();
        if let Some((kind, pos)) = self.new {
            lines.push(format!("new {} {pos}", kind_to_arg(kind)));
        }
        if let Some(item) = self.item {
            lines.push(format!("item {item}"));
        }
        match self.page {
            Some(Page::Decks) => lines.push("page decks".into()),
            Some(Page::Widgets) => lines.push("page widgets".into()),
            _ => {}
        }
        if lines.is_empty() {
            return None;
        }
        if let Some(deck) = &self.deck {
            lines.push(format!("deck {deck}"));
        }
        Some(lines.join("\n"))
    }

    fn from_request(text: &str) -> Start {
        let mut start = Start::default();
        for (what, rest) in text.lines().filter_map(|line| line.split_once(' ')) {
            match what {
                "new" => {
                    let (kind, pos) = rest.split_once(' ').unwrap_or((rest, ""));
                    start.new = Some((kind_from_arg(kind), pos.parse().unwrap_or(usize::MAX)));
                }
                "item" => start.item = rest.parse().ok(),
                "page" => start.page = Page::from_arg(rest),
                "deck" => start.deck = Some(rest.into()),
                _ => {}
            }
        }
        start
    }
}

fn take_request() -> Option<Start> {
    let path = request_path();
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    Some(Start::from_request(&text))
}

/// Opens the settings window.
pub fn run(start: Start, ui_script: Option<&str>) {
    // A window driven by a test script (debug builds) stays out of the way: it opens in
    // the background, under another title, and talks to no dock.
    #[cfg(debug_assertions)]
    let script = ui_script.and_then(script::Script::load);
    #[cfg(not(debug_assertions))]
    let script: Option<()> = {
        let _ = ui_script;
        None
    };
    let isolated = script.is_some();
    if !isolated {
        if focus_existing() {
            if let Some(request) = start.request() {
                let _ = std::fs::write(request_path(), request);
            }
            return;
        }
        let _ = std::fs::remove_file(request_path());
    }
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    let mut file = ConfigFile::new();
    let cfg = crate::dock::load_or_create_config(&mut file);
    let base_title = crate::ipc::settings_title();
    let title = if isolated {
        format!("{base_title} (test)")
    } else {
        base_title.to_string()
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_drag_and_drop(true)
        .with_inner_size([1140.0, 760.0])
        .with_min_inner_size([720.0, 520.0])
        // No eframe icon: the window gets the exe's own icon below.
        .with_icon(egui::IconData::default());
    if isolated {
        viewport = viewport
            .with_active(false)
            .with_position([-24000.0, -24000.0]);
    }
    // Windows 11: a transparent window, so the system backdrop (blurred desktop) can show
    // through the glass. A test window stays opaque, so its screenshots show the colors.
    let transparent = !isolated && backdrop::supported();
    if transparent {
        viewport = viewport.with_transparent(true);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let mut app = SettingsApp::new(cfg, file, start, isolated);
    app.transparent_window = transparent;
    #[cfg(debug_assertions)]
    {
        app.script = script;
    }
    let result = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            app.hwnd = window_hwnd(cc);
            set_window_icon(cc);
            ui::setup_fonts(&cc.egui_ctx);
            // The window exists now: the dock stays shown while it is open.
            if !isolated {
                crate::ipc::notify_settings_open(true);
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        crate::util::log(&format!("settings window failed: {e}"));
    }
    if !isolated {
        crate::ipc::notify_settings_open(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_to_the_open_window_keeps_all_it_asks_for() {
        for start in [
            Start { new: Some((ItemKind::Widget, 3)), deck: Some("d1f".into()), ..Default::default() },
            Start { page: Some(Page::Decks), deck: Some("a b".into()), ..Default::default() },
            Start { page: Some(Page::Widgets), deck: Some("a b".into()), ..Default::default() },
            Start { item: Some(4), deck: Some(MAIN_DECK.into()), ..Default::default() },
        ] {
            assert_eq!(Start::from_request(&start.request().unwrap()), start);
        }
        // Just showing the window does not change what is edited in it.
        let plain = Start { deck: Some("d1f".into()), ..Default::default() };
        assert_eq!(plain.request(), None);
        assert_eq!(Start::from_request("new\nnew bogus x\nitem x\nwhat 1").item, None);
    }
}
