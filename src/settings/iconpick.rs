//! Icon library dialog: browse the icon sets by category, search them (also in
//! Japanese for common words), recently used and favorite icons, a large preview and
//! the license of each set. Network work runs on worker threads; icons are drawn from
//! the local cache once downloaded.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, RichText, Sense, Vec2};

use super::SettingsApp;
use super::ui::{glyph, has_icons, icon_button};
use crate::config::parse_color;
use crate::i18n::tr;
use crate::iconlib::{self, COLLECTIONS, Index, Prefs};

/// Which item gets the chosen icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconTarget {
    Item(usize),
    Child(usize, usize),
    Draft,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum View {
    Library,
    Recent,
    Favorites,
}
impl View {
    fn label(self) -> &'static str {
        match self {
            View::Library => tr("Library", "ライブラリ"),
            View::Recent => tr("Recent", "最近使った"),
            View::Favorites => tr("Favorites", "お気に入り"),
        }
    }
}

enum Msg {
    Index(&'static str, Result<Index, String>),
    Search(u64, Result<Vec<String>, String>),
    Fetched(Vec<String>, Result<usize, String>),
}

pub struct Picker {
    pub target: IconTarget,
    view: View,
    /// Icon set being browsed; None = search across all sets.
    set: Option<&'static str>,
    category: Option<String>,
    query: String,
    typed_at: Option<Instant>,
    searched: String,
    search_gen: u64,
    results: Vec<String>,
    searching: bool,
    error: Option<String>,
    indexes: HashMap<&'static str, Index>,
    loading: HashSet<&'static str>,
    failed_indexes: HashSet<&'static str>,
    selected: Option<String>,
    /// Icon chosen before its SVG finished downloading; applied once cached.
    pending_apply: Option<String>,
    focus_search: bool,
    prefs: Prefs,
    requested: HashSet<String>,
    failed_fetch: HashSet<String>,
    missing: HashSet<String>,
    queue: Vec<String>,
    downloads: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

const CELL: f32 = 50.0;
const ICON_PX: u32 = 32;

fn spawn(ctx: &egui::Context, tx: &Sender<Msg>, work: impl FnOnce() -> Msg + Send + 'static) {
    let tx = tx.clone();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("golideck-iconlib".into()).spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
}

impl Picker {
    pub fn new(target: IconTarget, current: &str) -> Self {
        let (tx, rx) = channel();
        let current_id = current.trim().strip_prefix("lib:").map(str::to_string);
        let set = current_id
            .as_deref()
            .and_then(iconlib::id_parts)
            .and_then(|(p, _)| COLLECTIONS.iter().find(|c| c.prefix == p))
            .map(|c| c.prefix)
            .or(Some(COLLECTIONS[0].prefix));
        Picker {
            target,
            view: View::Library,
            set,
            category: None,
            query: String::new(),
            typed_at: None,
            searched: String::new(),
            search_gen: 0,
            results: Vec::new(),
            searching: false,
            error: None,
            indexes: HashMap::new(),
            loading: HashSet::new(),
            failed_indexes: HashSet::new(),
            selected: current_id,
            pending_apply: None,
            focus_search: false,
            prefs: Prefs::load(),
            requested: HashSet::new(),
            failed_fetch: HashSet::new(),
            missing: HashSet::new(),
            queue: Vec::new(),
            downloads: 0,
            tx,
            rx,
        }
    }

    fn clear_queue(&mut self) {
        for id in self.queue.drain(..) {
            self.requested.remove(&id);
        }
    }

    fn enqueue(&mut self, id: &str) {
        if self.missing.contains(id) || self.failed_fetch.contains(id) {
            return;
        }
        if self.requested.insert(id.to_string()) {
            self.queue.push(id.to_string());
        }
    }

    fn enqueue_urgent(&mut self, id: &str) {
        if self.missing.contains(id) {
            return;
        }
        self.failed_fetch.remove(id);
        if let Some(pos) = self.queue.iter().position(|x| x == id) {
            let item = self.queue.remove(pos);
            self.queue.push(item);
        } else if self.requested.insert(id.to_string()) {
            self.queue.push(id.to_string());
        }
    }

    fn retry(&mut self) {
        self.error = None;
        self.failed_indexes.clear();
        self.failed_fetch.clear();
        if !self.query.trim().is_empty() {
            self.searched.clear();
            self.typed_at = None;
        }
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Index(prefix, r) => {
                    self.loading.remove(prefix);
                    match r {
                        Ok(ix) => {
                            self.failed_indexes.remove(prefix);
                            self.indexes.insert(prefix, ix);
                            self.error = None;
                        }
                        Err(e) => {
                            self.failed_indexes.insert(prefix);
                            self.error = Some(format!(
                                "{}: {e}",
                                tr("Failed to load icon list", "アイコンの一覧を取得できませんでした")
                            ));
                        }
                    }
                }
                Msg::Search(generation, r) => {
                    if generation == self.search_gen {
                        self.searching = false;
                        match r {
                            Ok(ids) => {
                                self.results = ids;
                                self.error = None;
                            }
                            Err(e) => {
                                self.error = Some(format!(
                                    "{}: {e}",
                                    tr("Search failed", "検索できませんでした")
                                ));
                            }
                        }
                    }
                }
                Msg::Fetched(batch, r) => {
                    self.downloads = self.downloads.saturating_sub(1);
                    match r {
                        Ok(_) => {
                            self.error = None;
                            for id in batch {
                                self.requested.remove(&id);
                                if !iconlib::is_cached(&id) {
                                    self.missing.insert(id);
                                }
                            }
                        }
                        Err(e) => {
                            for id in batch {
                                self.requested.remove(&id);
                                self.failed_fetch.insert(id);
                            }
                            if self.pending_apply.as_ref().is_some_and(|id| !iconlib::is_cached(id)) {
                                self.pending_apply = None;
                            }
                            self.error = Some(format!(
                                "{}: {e}",
                                tr("Failed to download icons", "アイコンを取得できませんでした")
                            ));
                        }
                    }
                }
            }
        }
    }

    fn ensure_index(&mut self, ctx: &egui::Context, prefix: &'static str) {
        if self.indexes.contains_key(prefix) || self.loading.contains(prefix) || self.failed_indexes.contains(prefix) {
            return;
        }
        self.loading.insert(prefix);
        spawn(ctx, &self.tx, move || Msg::Index(prefix, iconlib::index(prefix)));
    }

    /// Runs the search once typing has paused.
    fn maybe_search(&mut self, ctx: &egui::Context) {
        let q = self.query.trim().to_string();
        if q == self.searched {
            return;
        }
        match self.typed_at {
            Some(t) if t.elapsed() < Duration::from_millis(350) => {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            _ => {
                self.searched = q.clone();
                self.search_gen += 1;
                self.results.clear();
                self.clear_queue();
                if q.is_empty() {
                    self.searching = false;
                    return;
                }
                self.searching = true;
                self.error = None;
                let generation = self.search_gen;
                let prefixes: Vec<&'static str> = match self.set {
                    Some(p) => vec![p],
                    None => COLLECTIONS.iter().map(|c| c.prefix).collect(),
                };
                spawn(ctx, &self.tx, move || Msg::Search(generation, iconlib::search(&q, &prefixes, 240)));
            }
        }
    }

    /// Downloads the icons that were shown but are not stored yet, prioritizing the most
    /// recently visible items (at the end of the queue).
    fn pump_downloads(&mut self, ctx: &egui::Context) {
        while self.downloads < 2 && !self.queue.is_empty() {
            let start = self.queue.len().saturating_sub(48);
            let batch: Vec<String> = self.queue.drain(start..).collect();
            self.downloads += 1;
            let sent = batch.clone();
            spawn(ctx, &self.tx, move || {
                let r = iconlib::fetch_svgs(&batch);
                Msg::Fetched(sent, r)
            });
        }
    }

    /// The icons to show now.
    fn shown(&self) -> Vec<String> {
        match self.view {
            View::Recent => self.prefs.recent.clone(),
            View::Favorites => self.prefs.favorites.clone(),
            View::Library => {
                if !self.query.trim().is_empty() {
                    return self.results.clone();
                }
                let Some(ix) = self.set.and_then(|p| self.indexes.get(p)) else { return Vec::new() };
                match &self.category {
                    Some(c) => ix.categories.iter().find(|(n, _)| n == c).map(|(_, v)| v.clone()).unwrap_or_default(),
                    None => ix.all(),
                }
            }
        }
    }
}

impl SettingsApp {
    pub(super) fn open_icon_picker(&mut self, target: IconTarget, current: &str) {
        self.icon_picker = Some(Picker::new(target, current));
    }

    fn set_icon_target(&mut self, target: IconTarget, spec: String) {
        let slot = match target {
            IconTarget::Item(i) => self.cfg.items.get_mut(i),
            IconTarget::Child(i, k) => self.cfg.items.get_mut(i).and_then(|it| it.children.get_mut(k)),
            IconTarget::Draft => self.draft.as_mut().map(|d| &mut d.item),
        };
        if let Some(item) = slot {
            item.icon = spec;
        }
    }

    /// Color the icons of the library get on the item (its look's color, white if unset).
    fn target_color(&self, target: IconTarget) -> [u8; 3] {
        let common = &self.cfg.icon_style;
        let item = match target {
            IconTarget::Item(i) => self.cfg.items.get(i),
            IconTarget::Child(i, k) => self.cfg.items.get(i).and_then(|it| it.children.get(k)),
            IconTarget::Draft => self.draft.as_ref().map(|d| &d.item),
        };
        let c = item.map(|it| it.custom_image().unwrap_or(common).color.as_str()).unwrap_or_default();
        if c.trim().is_empty() { [255, 255, 255] } else { parse_color(c) }
    }

    pub(super) fn icon_picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.icon_picker.take() else { return };
        p.poll();
        if p.view == View::Library {
            if let Some(prefix) = p.set {
                p.ensure_index(ctx, prefix);
            }
            p.maybe_search(ctx);
        }

        // Complete a deferred apply as soon as the SVG is in the cache.
        if let Some(id) = p.pending_apply.clone() {
            if iconlib::is_cached(&id) {
                p.prefs.use_icon(&id);
                p.prefs.save();
                self.thumbs.forget(&format!("lib:{id}"));
                self.set_icon_target(p.target, format!("lib:{id}"));
                return;
            } else if p.missing.contains(&id) {
                p.pending_apply = None;
                p.error = Some(
                    tr(
                        "The selected icon is unavailable.",
                        "選択したアイコンは利用できませんでした。",
                    )
                    .into(),
                );
            }
        }

        let dark = ctx.theme() == egui::Theme::Dark;
        let grid_rgb = if dark { [225, 228, 235] } else { [45, 48, 56] };
        let item_rgb = self.target_color(p.target);
        let mut close = false;
        let mut chosen: Option<String> = None;

        // Sized from the window with a stable height across views so switching tabs
        // (Library / Recent / Favorites) does not shift the dialog vertically.
        let screen = ctx.content_rect();
        let w = (screen.width() - 80.0).clamp(520.0, 940.0);
        let modal_h = (screen.height() - 96.0).clamp(360.0, 640.0);
        let resp = egui::Modal::new(egui::Id::unique("golideck-icon-picker")).frame(super::ui::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(w);
            ui.set_min_height(modal_h);
            let modal_top = ui.cursor().top();
            let prev_view = p.view;
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Icon Library", "アイコンライブラリ")).size(20.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    super::ui::segments(ui, &mut p.view, &[View::Library, View::Recent, View::Favorites], View::label);
                });
            });
            if p.view != prev_view {
                p.clear_queue();
                p.failed_fetch.clear();
            }
            ui.add_space(6.0);
            if p.view == View::Library {
                ui.horizontal(|ui| {
                    let icons = has_icons(ui.ctx());
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut p.query)
                            .hint_text(tr(
                                "Search keywords (e.g. home, folder, music)",
                                "キーワード（英語、または「設定」「フォルダ」などの日本語）",
                            ))
                            .desired_width(super::ui::fit(ui, 460.0, 72.0))
                            .margin(egui::Margin { left: if icons { 30 } else { 10 }, right: 10, top: 5, bottom: 5 }),
                    );
                    if p.focus_search {
                        r.request_focus();
                        p.focus_search = false;
                    }
                    if icons {
                        let at = egui::pos2(r.rect.left() + 16.0, r.rect.center().y);
                        ui.painter().text(at, egui::Align2::CENTER_CENTER, glyph::SEARCH, egui::FontId::new(13.0, egui::FontFamily::Name("icons".into())), ui.visuals().weak_text_color());
                    }
                    if r.changed() {
                        p.typed_at = Some(Instant::now());
                    }
                    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        p.typed_at = None;
                        p.searched.clear();
                    }
                    if !p.query.is_empty()
                        && ui
                            .small_button("×")
                            .on_hover_text(tr("Clear search", "検索をクリア"))
                            .clicked()
                    {
                        p.query.clear();
                        p.typed_at = None;
                        p.searched.clear();
                        p.results.clear();
                        p.searching = false;
                        p.clear_queue();
                    }
                    if p.searching {
                        ui.spinner();
                    }
                });
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui.add(egui::Button::selectable(p.set.is_none(), tr("All", "すべて"))).clicked() {
                        p.set = None;
                        p.category = None;
                        p.searched.clear();
                        p.results.clear();
                        p.typed_at = None;
                        p.error = None;
                        p.clear_queue();
                        p.failed_fetch.clear();
                        if p.query.trim().is_empty() {
                            p.focus_search = true;
                        }
                    }
                    for c in &COLLECTIONS {
                        let label = if c.brands { tr("Brands", "ブランド") } else { c.name };
                        if ui
                            .add(egui::Button::selectable(p.set == Some(c.prefix), label))
                            .on_hover_text(c.display_name())
                            .clicked()
                        {
                            p.set = Some(c.prefix);
                            p.category = None;
                            p.searched.clear();
                            p.results.clear();
                            p.typed_at = None;
                            p.error = None;
                            p.clear_queue();
                            p.failed_fetch.clear();
                        }
                    }
                });
            }
            ui.add_space(6.0);
            ui.separator();

            let ids = p.shown();
            let browsing = p.view == View::Library && p.query.trim().is_empty();
            // Only show the category column when the set actually has multiple categories.
            let cats: Option<Vec<(String, usize)>> = if browsing {
                p.set
                    .and_then(|s| p.indexes.get(s))
                    .filter(|ix| ix.categories.len() > 1)
                    .map(|ix| ix.categories.iter().map(|(n, v)| (n.clone(), v.len())).collect())
            } else {
                None
            };
            let line = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
            let gap = 12.0;
            let cats_w = if cats.is_some() { 190.0 } else { 0.0 };
            let preview_w = 190.0;
            let grid_w = (w - cats_w - preview_w - gap * if cats.is_some() { 4.0 } else { 2.0 }).max(CELL);
            let footer_h = if p.error.is_some() { 74.0 } else { 44.0 };
            let used_top = ui.cursor().top() - modal_top;
            let body_h = (modal_h - used_top - footer_h).max(160.0);
            let top = ui.cursor().top();
            ui.allocate_ui_with_layout(egui::vec2(w, body_h), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // Categories of the set (when browsing a categorized set).
                if let Some(cats) = cats {
                    ui.allocate_ui_with_layout(egui::vec2(cats_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_min_size(egui::vec2(cats_w, body_h));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        egui::ScrollArea::vertical().id_salt(("cats", p.set)).max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            let all = egui::Button::selectable(p.category.is_none(), (tr("All", "すべて"), egui::Atom::grow()));
                            if ui.add_sized([cats_w - 14.0, 28.0], all).clicked() {
                                p.category = None;
                                p.clear_queue();
                            }
                            for (name, n) in cats {
                                let sel = p.category.as_deref() == Some(name.as_str());
                                let label = if crate::i18n::is_ja() {
                                    format!("{name}（{n}）")
                                } else {
                                    format!("{name} ({n})")
                                };
                                let b = egui::Button::selectable(sel, (label.clone(), egui::Atom::grow()));
                                if ui.add_sized([cats_w - 14.0, 28.0], b).on_hover_text(label).clicked() {
                                    p.category = Some(name);
                                    p.clear_queue();
                                }
                            }
                        });
                    });
                    ui.add_space(gap);
                    ui.painter().vline(ui.cursor().left(), top..=top + body_h, line);
                    ui.add_space(gap);
                }
                // Grid of icons.
                ui.allocate_ui_with_layout(egui::vec2(grid_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_size(egui::vec2(grid_w, body_h));
                    if ids.is_empty() {
                        let msg = match p.view {
                            View::Recent => tr("No recent icons yet.", "まだありません。"),
                            View::Favorites => tr(
                                "No favorites yet. Select an icon and click the star to add one.",
                                "お気に入りはまだありません。アイコンを選んで ☆ を押すと追加されます。",
                            ),
                            View::Library if p.searching => tr("Searching...", "検索しています..."),
                            View::Library if !p.query.trim().is_empty() => tr("No matching icons found.", "見つかりませんでした。"),
                            View::Library if p.set.map(|s| p.loading.contains(s)).unwrap_or(false) => {
                                tr("Loading icon list...", "一覧を読み込んでいます...")
                            }
                            View::Library if p.set.map(|s| p.failed_indexes.contains(s)).unwrap_or(false) => tr(
                                "Could not load the icon list. Click \"Retry\".",
                                "一覧を読み込めませんでした。「再試行」を押してください。",
                            ),
                            View::Library => tr(
                                "Search by keyword or choose an icon set.",
                                "キーワードで検索するか、アイコンセットを選んでください。",
                            ),
                        };
                        ui.add_space(24.0);
                        ui.label(RichText::new(msg).weak());
                        return;
                    }
                    // Reserve space for the vertical scrollbar so it never overlaps the rightmost column.
                    let cols = (((grid_w - 16.0).max(CELL) / CELL).floor() as usize).max(1);
                    let rows = ids.len().div_ceil(cols);
                    let grid_salt = ("grid", p.view, p.set, p.category.clone(), p.searched.clone());
                    egui::ScrollArea::vertical().id_salt(grid_salt).max_height(body_h).auto_shrink([false, false]).show_rows(ui, CELL, rows, |ui, range| {
                        for r in range {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for id in ids.iter().skip(r * cols).take(cols) {
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::click());
                                    let sel = p.selected.as_deref() == Some(id.as_str());
                                    let cell = rect.shrink(3.0);
                                    if sel {
                                        ui.painter().rect_filled(cell, 12.0, super::ui::ACCENT.gamma_multiply(if dark { 0.45 } else { 0.18 }));
                                        ui.painter().rect_stroke(cell, 12.0, egui::Stroke::new(1.0, super::ui::ACCENT.gamma_multiply(0.6)), egui::StrokeKind::Inside);
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(cell, 12.0, if dark { Color32::from_white_alpha(20) } else { Color32::from_white_alpha(200) });
                                    }
                                    match self.thumbs.library(ctx, id, ICON_PX, grid_rgb) {
                                        Some(t) => {
                                            let r = egui::Rect::from_center_size(rect.center(), Vec2::splat(ICON_PX as f32 * 0.85));
                                            ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                        }
                                        None => {
                                            p.enqueue(id);
                                            if p.missing.contains(id) {
                                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(14.0), ui.visuals().weak_text_color());
                                            } else {
                                                ui.painter().circle_filled(rect.center(), 3.0, ui.visuals().weak_text_color());
                                            }
                                        }
                                    }
                                    let name = iconlib::id_parts(id).map(|(_, n)| n.to_string()).unwrap_or_default();
                                    let resp = resp.on_hover_text(name);
                                    if resp.clicked() {
                                        p.selected = Some(id.clone());
                                        if !iconlib::is_cached(id) {
                                            p.enqueue_urgent(id);
                                        }
                                    }
                                    if resp.double_clicked() {
                                        chosen = Some(id.clone());
                                    }
                                }
                            });
                        }
                    });
                });
                ui.add_space(gap);
                ui.painter().vline(ui.cursor().left(), top..=top + body_h, line);
                ui.add_space(gap);
                // Preview of the selected icon.
                ui.allocate_ui_with_layout(egui::vec2(preview_w, body_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.set_min_size(egui::vec2(preview_w, body_h));
                    egui::ScrollArea::vertical().id_salt("preview").max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let Some(id) = p.selected.clone() else {
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new(tr(
                                        "Select an icon to preview it here.",
                                        "アイコンを選ぶと、ここに大きく表示されます。",
                                    ))
                                    .weak(),
                                );
                                return;
                            };
                            ui.add_space(4.0);
                            let box_sz = if body_h < 280.0 { 88.0 } else { 120.0 };
                            let pic_sz = box_sz * (80.0 / 120.0);
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(box_sz), Sense::hover());
                            // As on the dock: a dark plate behind the icon in its color.
                            let corner = box_sz * 0.2;
                            ui.painter().rect_filled(rect, corner, Color32::from_rgb(58, 62, 74));
                            ui.painter().rect_stroke(rect, corner, egui::Stroke::new(1.0, Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
                            match self.thumbs.library(ctx, &id, 96, item_rgb) {
                                Some(t) => {
                                    let r = egui::Rect::from_center_size(rect.center(), Vec2::splat(pic_sz));
                                    ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                }
                                None => {
                                    p.enqueue_urgent(&id);
                                    if p.missing.contains(&id) {
                                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(28.0), Color32::from_white_alpha(160));
                                    } else {
                                        ui.put(rect, egui::Spinner::new());
                                    }
                                }
                            }
                            if let Some((prefix, name)) = iconlib::id_parts(&id) {
                                ui.add(egui::Label::new(RichText::new(name).strong()).wrap());
                                if let Some(c) = iconlib::collection_info(prefix) {
                                    let credit = if crate::i18n::is_ja() {
                                        format!("{}（{}）", c.display_name(), c.license)
                                    } else {
                                        format!("{} ({})", c.display_name(), c.license)
                                    };
                                    ui.label(RichText::new(credit).small());
                                    if c.brands {
                                        ui.label(
                                            RichText::new(tr(
                                                "Logos are trademarks of their owners.",
                                                "ロゴは各社の商標です。",
                                            ))
                                            .small()
                                            .weak(),
                                        );
                                    }
                                }
                            }
                            let fav = p.prefs.is_favorite(&id);
                            let star = if fav { glyph::STAR_FILL } else { glyph::STAR };
                            let label = if fav {
                                tr("Remove Favorite", "お気に入りから外す")
                            } else {
                                tr("Add to Favorites", "お気に入りに追加")
                            };
                            if icon_button(ui, star, label).clicked() {
                                p.prefs.toggle_favorite(&id);
                                p.prefs.save();
                            }
                            let applying = p.pending_apply.as_deref() == Some(id.as_str());
                            if applying {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(RichText::new(tr("Loading...", "読み込み中...")).small());
                                });
                            } else if super::ui::primary_button(ui, tr("Use This Icon", "このアイコンを使う")).clicked() {
                                chosen = Some(id.clone());
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr(
                                        "Change the color under the item's Appearance -> Color (defaults to white).",
                                        "色はアイテムの「見た目」の「色」で変えられます（未設定は白）。",
                                    ))
                                    .small()
                                    .weak(),
                                )
                                .wrap(),
                            );
                        });
                    });
                });
            });
            if let Some(e) = p.error.clone() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).color(Color32::from_rgb(220, 110, 90)));
                    if ui.small_button(tr("Retry", "再試行")).clicked() {
                        p.retry();
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(
                        "Icons are fetched and cached from the Iconify API and used under each icon set's license.",
                        "アイコンは Iconify API から取得して保存し、各アイコンセットのライセンスに従って使用します。",
                    ))
                    .small()
                    .weak(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Close", "閉じる")).clicked() {
                        close = true;
                    }
                });
            });
        });

        if let Some(id) = chosen {
            if iconlib::is_cached(&id) {
                p.prefs.use_icon(&id);
                p.prefs.save();
                self.thumbs.forget(&format!("lib:{id}"));
                self.set_icon_target(p.target, format!("lib:{id}"));
                return;
            } else {
                p.selected = Some(id.clone());
                p.pending_apply = Some(id.clone());
                p.enqueue_urgent(&id);
            }
        }
        p.pump_downloads(ctx);
        if p.downloads > 0 || p.searching || !p.loading.is_empty() || p.pending_apply.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if close || resp.should_close() {
            return;
        }
        self.icon_picker = Some(p);
    }
}
