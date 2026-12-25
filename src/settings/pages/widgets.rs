//! "Widgets" tab: a gallery to add widgets from, the look of all of them, and the settings of
//! the one that is selected in the list above the tabs. Each has the whole width: beside the
//! long gallery there would be nothing for most of its length. Nothing here runs a widget.

use eframe::egui;
use egui::{Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};

use crate::config::{Item, ItemKind, Widget, WidgetAction, WidgetCategory, WidgetLook};
use crate::dock::glass::transparency_enabled;
use crate::dock::{common_tile, tile_widget, tiles_blurred};
use crate::i18n::{is_ja, tr};
use crate::settings::items::{shade_field, widget_look_editor};
use crate::settings::ui::{self, card, columns, glyph, hint, icon_button, row, segments, slider_row, stage};
use crate::settings::widget_preview::dock_is_dark;
use crate::settings::{Draft, Page, SettingsApp};
use crate::widget_os;

/// The parts of the tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(in crate::settings) enum WidgetView {
    #[default]
    Add,
    /// The look of all widgets.
    Look,
    /// The selected widget.
    One,
}

impl WidgetView {
    const ALL: [WidgetView; 3] = [WidgetView::Add, WidgetView::Look, WidgetView::One];

    fn label(self) -> &'static str {
        match self {
            WidgetView::Add => tr("Add Widgets", "ウィジェットを追加"),
            WidgetView::Look => tr("Look of All Widgets", "全体の見た目"),
            WidgetView::One => tr("Selected Widget", "選択中のウィジェット"),
        }
    }

    /// Where a setting is that was found by the search.
    pub(in crate::settings) fn of_row(label: &str) -> WidgetView {
        let is = |rows: &[(&str, &str)]| rows.iter().any(|(en, ja)| [*en, *ja].contains(&label));
        if is(&LOOK_ROWS) {
            WidgetView::Look
        } else if is(&[CITY, OWN_LOOK]) {
            WidgetView::One
        } else {
            WidgetView::Add
        }
    }
}

const STYLE: (&str, &str) = ("Tile Style", "タイルの見た目");
const COLOR: (&str, &str) = ("Glass Color", "ガラスの色");
const OPACITY: (&str, &str) = ("Tile Opacity", "タイルの不透明度");
const CORNERS: (&str, &str) = ("Tile Corners", "タイルの角の丸み");
const TEXT: (&str, &str) = ("Text and Signs", "文字とアイコンの色");
const BEND: (&str, &str) = ("Bend the Desktop", "背後をぼかして屈折");
const PANEL: (&str, &str) = ("Panel Opacity", "操作パネルの濃さ");
/// Rows of the common look, as the search knows them.
const LOOK_ROWS: [(&str, &str); 7] = [STYLE, COLOR, OPACITY, CORNERS, TEXT, BEND, PANEL];
const CITY: (&str, &str) = ("City", "都市");
const OWN_LOOK: (&str, &str) = ("Own look for this widget", "このウィジェットだけ見た目を変える");

fn name((en, ja): (&'static str, &'static str)) -> &'static str {
    tr(en, ja)
}

/// Height of a widget in the pictures, about as on the dock.
const TILE: f32 = 44.0;
const CARD_W: f32 = 206.0;
const CARD_H: f32 = 164.0;
const GAP: f32 = 10.0;

/// None = all of them.
const CATEGORIES: [Option<WidgetCategory>; WidgetCategory::ALL.len() + 1] = {
    let mut all = [None; WidgetCategory::ALL.len() + 1];
    let mut i = 0;
    while i < WidgetCategory::ALL.len() {
        all[i + 1] = Some(WidgetCategory::ALL[i]);
        i += 1;
    }
    all
};

/// As many cards as fit side by side, and how wide they are then.
fn grid(width: f32) -> (usize, f32) {
    let count = (((width + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
    (count, ((width + GAP) / count as f32 - GAP).floor())
}

/// Text in at most `rows` lines.
fn lines(ui: &egui::Ui, text: &str, size: f32, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.into(), FontId::proportional(size), color, width);
    job.wrap.max_rows = rows;
    ui.painter().layout_job(job)
}

impl SettingsApp {
    pub(in crate::settings) fn widgets_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| segments(ui, &mut self.widget_view, &WidgetView::ALL, WidgetView::label));
        ui.add_space(10.0);
        match self.widget_view {
            WidgetView::Add => self.gallery_card(ui),
            WidgetView::Look => {
                self.common_look(ui);
                self.reset_footer(ui, Page::Widgets);
            }
            WidgetView::One => self.selected_widget(ui),
        }
    }

    /// The widgets that the edited deck shows, as indices into `cfg.items`.
    fn deck_widgets(&self) -> Vec<usize> {
        let items = self.view().items;
        items.into_iter().filter(|&i| self.cfg.items[i].kind == ItemKind::Widget).collect()
    }

    /// The picture of an item that is a widget, as the dock shows it.
    fn widget_picture(&mut self, ctx: &egui::Context, item: &Item) -> Option<(egui::TextureHandle, Vec2)> {
        if let Some(tile) = self.widget_previews.tile(ctx, &self.cfg, item, TILE) {
            return Some(tile);
        }
        let icon = self.thumbs.item(ctx, item, &self.cfg.icon_style, TILE as u32)?;
        Some((icon, Vec2::splat(TILE)))
    }

    /// Draws a widget as it stands on the dock, on a piece of a desktop. False if the dock
    /// shows an icon.
    pub(in crate::settings) fn paint_tile(&mut self, ui: &egui::Ui, item: &Item, rect: egui::Rect, radius: f32) -> bool {
        let height = (rect.height() - 8.0).min(TILE);
        let Some((picture, size)) = self.widget_previews.tile(ui.ctx(), &self.cfg, item, height) else { return false };
        ui.painter().add(stage(rect, radius, dock_is_dark(&self.cfg)));
        let size = size * ((rect.width() - 8.0) / size.x).min(1.0);
        paint(ui, &picture, egui::Rect::from_center_size(rect.center(), size), 1.0);
        true
    }

    /// The switch for a look of its own, and that look.
    pub(in crate::settings) fn widget_look(&mut self, ui: &mut egui::Ui, item: &mut Item) {
        let common = common_tile(&self.cfg, &item.widget, transparency_enabled());
        widget_look_editor(ui, item, &common, self.cfg.effects.lightweight);
    }

    fn selected_widget(&mut self, ui: &mut egui::Ui) {
        let shown = self.deck_widgets();
        let Some(i) = self.selected.filter(|i| shown.contains(i)) else {
            card(ui, "", |ui| {
                hint(ui, if shown.is_empty() {
                    tr("This deck has no widgets yet.", "このデッキには、まだウィジェットがありません。")
                } else {
                    tr("Click a widget in the list at the top.", "いちばん上の一覧で、設定するウィジェットをクリックしてください。")
                });
            });
            return;
        };
        let mut item = self.cfg.items[i].clone();
        let (mut edit, mut remove) = (false, false);
        let title = self.cfg.item_title(&item).into_owned();
        card(ui, &title, |ui| {
            let wide = ui.available_width() >= ui::SIDE_BY_SIDE;
            columns(ui, wide, |ui, col| {
                if col == 1 {
                    self.widget_parameters(ui, &mut item.widget, "tab");
                    return;
                }
                let clicks = item.widget.action().map_or("", WidgetAction::hint);
                ui.label(RichText::new(clicks).weak());
                self.availability(ui, &item.widget);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let text = tr("Name, Icon and Deck...", "名前・アイコン・表示先...");
                    edit = icon_button(ui, glyph::EDIT, text).clicked();
                    remove = icon_button(ui, glyph::DELETE, tr("Remove", "削除")).clicked();
                });
                ui.add_space(4.0);
            });
        });
        if item.widget.action().is_some() {
            card(ui, tr("Appearance", "見た目"), |ui| {
                if tile_widget(&item, true).is_some() {
                    self.widget_look(ui, &mut item);
                } else {
                    hint(ui, tr(
                        "It shows an icon of its own, so its look is set on the Items tab.",
                        "独自のアイコンを表示しているため、見た目は「アイテム」タブで設定します。",
                    ));
                }
            });
        }
        if item != self.cfg.items[i] {
            self.cfg.items[i] = item;
        }
        if edit {
            self.page = Page::Items;
        }
        if remove {
            self.cfg.items.remove(i);
            // The one beside it, so that several can be removed in a row.
            let place = shown.iter().position(|&w| w == i).unwrap_or(0);
            let left = self.deck_widgets();
            self.selected = left.get(place).or(left.last()).copied();
            self.structure_changed = true;
            self.set_status(format!("{}: {title}", tr("Removed", "削除しました")));
        }
    }

    fn common_look(&mut self, ui: &mut egui::Ui) {
        let transparency = transparency_enabled();
        card(ui, "", |ui| {
            let wide = ui.available_width() >= ui::SIDE_BY_SIDE;
            columns(ui, wide, |ui, col| {
                let look = &mut self.cfg.widgets;
                let tiles = look.look != WidgetLook::Plain;
                if col == 0 {
                    row(ui, name(STYLE), "", |ui| segments(ui, &mut look.look, &WidgetLook::ALL, WidgetLook::label));
                    if look.look == WidgetLook::Glass {
                        let explain = tr("Of tiles and panels", "タイルと操作パネルの色");
                        row(ui, name(COLOR), explain, |ui| shade_field(ui, &mut look.color));
                    }
                    if tiles {
                        let blurred = tiles_blurred(&self.cfg, transparency);
                        let look = &mut self.cfg.widgets;
                        let mut opacity = look.tile_opacity(blurred);
                        let explain = tr("0 % is clear glass.", "0 % で完全に透明です。");
                        row(ui, name(OPACITY), explain, |ui| {
                            ui.horizontal(|ui| {
                                if ui.add(egui::Slider::new(&mut opacity, 0..=100).suffix(" %")).changed() {
                                    look.opacity = Some(opacity);
                                }
                                if look.opacity.is_some() && ui.button(tr("Auto", "自動")).clicked() {
                                    look.opacity = None;
                                }
                            });
                        });
                        slider_row(ui, name(CORNERS), "", &mut look.corner, 0..=50, " %");
                    }
                    return;
                }
                row(ui, name(TEXT), "", |ui| shade_field(ui, &mut look.text_color));
                if tiles {
                    let explain = tr(
                        "Real glass, live. Uses more CPU.",
                        "背後の画面をリアルタイムに映します。CPU 負荷が増えます。",
                    );
                    row(ui, name(BEND), explain, |ui| {
                        let can = !self.cfg.effects.lightweight;
                        let on = &mut self.cfg.widgets.live_refraction;
                        ui.add_enabled_ui(can || *on, |ui| ui::toggle(ui, on));
                        if !can {
                            hint(ui, tr("Disabled in Lightweight Mode.", "軽量モードでは停止します。"));
                        }
                    });
                }
                slider_row(ui, name(PANEL), "", &mut self.cfg.widgets.panel_opacity, 0..=100, " %");
            });
            if self.cfg.widgets.live_refraction && tiles_blurred(&self.cfg, transparency) {
                hint(ui, tr(
                    "Reads the dock area into memory only. No saving or uploading. The dock is omitted from supported screenshots and screen sharing while active.",
                    "ドックの範囲だけをメモリに読み込み、保存・送信はしません。動作中は対応するスクリーンショットや画面共有にドックが写りません。",
                ));
            } else if !transparency && self.cfg.widgets.look == WidgetLook::Plain {
                hint(ui, tr(
                    "Transparency effects are turned off in Windows, so nothing is blurred behind panels.",
                    "Windows の「透明効果」がオフのため、操作パネルの背後はぼけません。",
                ));
            } else if !transparency {
                hint(ui, tr(
                    "Transparency effects are turned off in Windows, so nothing is blurred behind tiles and panels and the automatic opacity is higher. \"Bend the Desktop\" blurs what is behind the tiles without them.",
                    "Windows の「透明効果」がオフのため、タイルやパネルの背後はぼけません（自動の不透明度は高めになります）。「背後をぼかして屈折」をオンにすると、オフのままでもタイルの背後がぼけます。",
                ));
            }
        });
        self.own_looks(ui);
    }

    /// Which widgets do not follow the common look.
    fn own_looks(&mut self, ui: &mut egui::Ui) {
        let own: Vec<usize> = self.deck_widgets().into_iter().filter(|&i| {
            let item = &self.cfg.items[i];
            item.style.is_some() && tile_widget(item, true).is_some()
        }).collect();
        if own.is_empty() {
            hint(ui, tr(
                "To change a single one, click it in the list at the top.",
                "1 つだけ変えるときは、いちばん上の一覧でそのウィジェットをクリックしてください。",
            ));
            return;
        }
        let (mut open, mut reset) = (None, false);
        card(ui, tr("Widgets With a Look of Their Own", "個別に見た目を変えたウィジェット"), |ui| {
            ui.horizontal_wrapped(|ui| {
                for &i in &own {
                    if ui.button(self.cfg.item_title(&self.cfg.items[i])).clicked() {
                        open = Some(i);
                    }
                }
                ui.separator();
                reset = icon_button(ui, glyph::RESET, tr("Use the common look for all", "すべて共通の見た目に戻す")).clicked();
            });
        });
        if let Some(i) = open {
            self.select_widget(i);
        }
        if reset {
            for i in own {
                self.cfg.items[i].set_style_overrides(&Default::default(), false, false);
            }
        }
    }

    /// Shows the settings of a widget.
    pub(in crate::settings) fn select_widget(&mut self, i: usize) {
        self.selected = Some(i);
        self.selected_child = None;
        self.widget_view = WidgetView::One;
    }

    fn gallery_card(&mut self, ui: &mut egui::Ui) {
        card(ui, "", |ui| {
            let mut search = std::mem::take(&mut self.widget_search);
            ui.add(
                egui::TextEdit::singleline(&mut search.text)
                    .hint_text(tr("Search widgets", "ウィジェットを検索"))
                    .desired_width(ui::fit(ui, 280.0, 0.0)),
            );
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for category in CATEGORIES {
                    let label = category.map_or(tr("All", "すべて"), WidgetCategory::label);
                    if ui.add(egui::Button::selectable(search.category == category, label)).clicked() {
                        search.category = category;
                    }
                }
            });
            ui.add_space(6.0);
            let found: Vec<WidgetAction> = WidgetAction::ALL.into_iter().filter(|a| search.shows(*a)).collect();
            self.widget_search = search;
            if found.is_empty() {
                ui.label(RichText::new(tr("No matching widgets.", "該当するウィジェットがありません。")).weak());
                return;
            }
            let there: Vec<Option<WidgetAction>> =
                self.deck_widgets().into_iter().map(|i| self.cfg.items[i].widget.action()).collect();
            let mut add = None;
            for category in WidgetCategory::ALL {
                let of: Vec<WidgetAction> = found.iter().copied().filter(|a| a.category() == category).collect();
                if of.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.label(RichText::new(category.label()).strong());
                ui.add_space(2.0);
                let (count, width) = grid(ui.available_width());
                for actions in of.chunks(count) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for &action in actions {
                            if self.gallery_entry(ui, action, width, there.contains(&Some(action))) {
                                add = Some(action);
                            }
                        }
                    });
                    ui.add_space(GAP - ui.spacing().item_spacing.y);
                }
            }
            ui.add_space(4.0);
            hint(ui, tr("The values in the pictures are samples.", "画像の中の数値は見本です。"));
            if let Some(action) = add {
                self.add_widget(action);
            }
        });
    }

    /// One widget of the gallery. True if its button was clicked.
    fn gallery_entry(&mut self, ui: &mut egui::Ui, action: WidgetAction, width: f32, there: bool) -> bool {
        let (rect, card) = ui.allocate_exact_size(vec2(width, CARD_H), Sense::hover());
        let pill = egui::Rect::from_min_size(pos2(rect.right() - 86.0, rect.bottom() - 36.0), vec2(76.0, 27.0));
        let missing = widget_os::unavailable(action);
        let button = ui.interact(pill, ui.scope_id().with(("add-widget", action.key())), Sense::click());
        button.widget_info(|| {
            let text = format!("{}: {}. {}", tr("Add", "追加"), action.label(), action.hint());
            egui::WidgetInfo::labeled(egui::Role::Button, true, text)
        });
        if button.gained_focus() {
            button.scroll_to_me(None);
        }
        if !ui.is_rect_visible(rect) {
            return button.clicked();
        }
        let look = ui::look(ui.ctx());
        let v = ui.visuals().clone();
        let paper = if look.dark { Color32::from_white_alpha(12) } else { Color32::from_white_alpha(150) };
        let edge = if look.dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(16) };
        ui.painter().rect(rect, 14.0, paper, Stroke::new(1.0, edge), StrokeKind::Inside);
        let top = egui::Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(width - 12.0, 64.0));
        ui.painter().add(stage(top, 10.0, dock_is_dark(&self.cfg)));
        // Without a city the weather would only ask for one.
        let place = if action == WidgetAction::Weather { "tokyo".into() } else { String::new() };
        let item = Item::widget(Widget { place, ..action.into() });
        if let Some((picture, size)) = self.widget_picture(ui.ctx(), &item) {
            // The widest ones are a little smaller here.
            let size = size * ((top.width() - 12.0) / size.x).min(1.0);
            let alpha = if missing.is_some() { 0.45 } else { 1.0 };
            paint(ui, &picture, egui::Rect::from_center_size(top.center(), size), alpha);
        }
        let x = rect.left() + 12.0;
        let name = lines(ui, action.label(), 14.0, v.strong_text_color(), width - 24.0, 1);
        ui.painter().galley(pos2(x, rect.top() + 75.0), name, v.text_color());
        // There is only room for the beginning of a longer text.
        card.on_hover_text(action.hint());
        let color = if missing.is_some() { v.warn_fg_color } else { v.weak_text_color() };
        // The last line shares its height with the button.
        let about = lines(ui, missing.unwrap_or(action.hint()), 11.5, color, width - 24.0, 2);
        ui.painter().galley(pos2(x, rect.top() + 94.0), about, color);
        if there {
            let text = tr("On the dock", "追加済み");
            let at = pos2(x, pill.center().y);
            let green = if look.dark { Color32::from_rgb(110, 210, 130) } else { Color32::from_rgb(20, 120, 60) };
            ui.painter().text(at, Align2::LEFT_CENTER, format!("✔ {text}"), FontId::proportional(11.5), green);
        }
        let fill = if button.hovered() { ui::ACCENT } else { ui::ACCENT.gamma_multiply(if look.dark { 0.42 } else { 0.14 }) };
        let text = if button.hovered() || look.dark { Color32::WHITE } else { ui::ACCENT };
        ui.painter().rect_filled(pill, pill.height() * 0.5, fill);
        if button.has_focus() {
            let line = Stroke::new(1.5, ui::ACCENT);
            ui.painter().rect_stroke(pill.expand(2.0), pill.height() * 0.5, line, StrokeKind::Inside);
        }
        let label = format!("+ {}", tr("Add", "追加"));
        ui.painter().text(pill.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), text);
        button.clicked()
    }

    /// Puts a widget at the end of the edited deck.
    pub(in crate::settings) fn add_widget(&mut self, action: WidgetAction) {
        let item = Item::widget(Widget::from(action));
        if action == WidgetAction::DeckGo {
            // It does nothing without a deck.
            self.draft = Some(Draft::new(item, usize::MAX, None));
            return;
        }
        self.add_items(vec![item], None, usize::MAX);
        if action.has_place() && Widget::from(action).place().is_none() {
            // Nor without a city.
            self.widget_view = WidgetView::One;
        }
        self.set_status(if is_ja() {
            format!("「{}」をドックに追加しました。", action.label())
        } else {
            format!("Added \"{}\" to the dock.", action.label())
        });
    }
}

fn paint(ui: &egui::Ui, picture: &egui::TextureHandle, rect: egui::Rect, alpha: f32) {
    let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(picture.id(), rect, uv, Color32::WHITE.gamma_multiply(alpha));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_fill_any_width() {
        assert_eq!(grid(100.0).0, 1);
        for width in [240.0, 500.0, 640.0, 760.0, 964.0] {
            let (count, card) = grid(width);
            let used = count as f32 * (card + GAP) - GAP;
            assert!(used <= width && used > width - GAP, "{width}: {count} x {card}");
            assert!(card >= CARD_W || count == 1);
        }
    }

    #[test]
    fn the_search_opens_the_part_with_the_setting() {
        for (_, en, ja, _) in super::super::search::INDEX.iter().filter(|entry| entry.0 == Page::Widgets) {
            assert_eq!(WidgetView::of_row(en), WidgetView::of_row(ja), "{en}");
            let known = LOOK_ROWS.contains(&(*en, *ja)) || [CITY, OWN_LOOK].contains(&(*en, *ja)) || *en == "Add Widgets";
            assert!(known, "{en} is on no part of the tab");
        }
        for row in LOOK_ROWS {
            assert_eq!(WidgetView::of_row(row.1), WidgetView::Look);
            let found = super::super::search::INDEX.iter().any(|entry| (entry.1, entry.2) == row && entry.0 == Page::Widgets);
            assert!(found, "{} cannot be found", row.0);
        }
        assert_eq!(WidgetView::of_row("ウィジェットを追加"), WidgetView::Add);
        assert_eq!(WidgetView::of_row(CITY.0), WidgetView::One);
    }

    #[test]
    fn every_widget_is_in_one_category() {
        assert_eq!(CATEGORIES[0], None);
        for action in WidgetAction::ALL {
            assert_eq!(CATEGORIES.iter().filter(|c| **c == Some(action.category())).count(), 1);
        }
    }
}
