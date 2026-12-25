//! "Widgets" tab: the widgets of the edited deck, how all of them look, and a gallery to
//! add more from. Nothing here runs a widget.

use eframe::egui;
use egui::{Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};

use crate::config::{Item, ItemKind, Widget, WidgetAction, WidgetCategory, WidgetLook};
use crate::i18n::{is_ja, tr};
use crate::settings::decks::quoted;
use crate::settings::ui::{self, card, columns, glyph, hint, icon_button, row, segments, slider_row, stage};
use crate::settings::widget_preview::dock_is_dark;
use crate::settings::{Draft, Page, SettingsApp};
use crate::widget_os;

/// Height of a widget in the pictures, about as on the dock.
const TILE: f32 = 44.0;
const CARD_W: f32 = 206.0;
const CARD_H: f32 = 164.0;
const GAP: f32 = 10.0;
/// The list and the gallery stand side by side from this width on, sooner than the cards of
/// other tabs: what is added should be seen to appear.
const SIDE_BY_SIDE: f32 = 880.0;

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

/// What was clicked in the list of the deck.
enum Ask {
    Select(usize),
    Edit,
    Remove(usize),
}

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
        let wide = ui.available_width() >= SIDE_BY_SIDE;
        columns(ui, wide, |ui, col| {
            if col == 0 {
                self.deck_widgets_card(ui);
            } else {
                self.gallery_card(ui);
            }
        });
        self.reset_footer(ui, Page::Widgets);
    }

    /// The widgets that the edited deck shows, as indices into `cfg.items`.
    fn deck_widgets(&self) -> Vec<usize> {
        let items = self.view().items;
        items.into_iter().filter(|&i| self.cfg.items[i].kind == ItemKind::Widget).collect()
    }

    /// The picture of an item that is a widget, as the dock shows it.
    fn widget_picture(&mut self, ctx: &egui::Context, item: &Item) -> Option<(egui::TextureHandle, Vec2)> {
        // An own icon or look replaces the tile.
        if let Some(widget) = crate::dock::tile_widget(item, self.cfg.position.edge.is_horizontal())
            && let Some(tile) = self.widget_previews.tile(ctx, &self.cfg, &widget, TILE)
        {
            return Some(tile);
        }
        let icon = self.thumbs.item(ctx, item, &self.cfg.icon_style, TILE as u32)?;
        Some((icon, Vec2::splat(TILE)))
    }

    fn deck_widgets_card(&mut self, ui: &mut egui::Ui) {
        let title = if self.cfg.deck_count() < 2 {
            tr("Widgets on the Dock", "ドックのウィジェット").to_string()
        } else if is_ja() {
            format!("{}のウィジェット", quoted(&self.deck_name()))
        } else {
            format!("Widgets on {}", quoted(&self.deck_name()))
        };
        let mut ask = None;
        card(ui, &title, |ui| {
            let shown = self.deck_widgets();
            if shown.is_empty() {
                hint(ui, tr(
                    "None yet. Add one from the list: it appears on the dock at once.",
                    "まだありません。一覧から追加すると、すぐにドックに表示されます。",
                ));
            } else {
                self.deck_widget_strip(ui, &shown, &mut ask);
            }
            match self.selected.filter(|i| shown.contains(i)) {
                Some(i) => self.deck_widget_options(ui, i, &mut ask),
                None if !shown.is_empty() => hint(ui, tr(
                    "Click a widget to change its settings.",
                    "クリックすると、そのウィジェットの設定を変更できます。",
                )),
                None => {}
            }
            ui::divider(ui);
            row(ui, tr("Tile Style", "タイルの見た目"), "", |ui| {
                segments(ui, &mut self.cfg.widgets.look, &WidgetLook::ALL, WidgetLook::label);
            });
            slider_row(
                ui,
                tr("Panel Opacity", "操作パネルの濃さ"),
                "",
                &mut self.cfg.widgets.panel_opacity,
                0..=100,
                " %",
            );
            if !crate::dock::glass::transparency_enabled() {
                hint(ui, tr(
                    "Transparency effects are turned off in Windows. Without blur, tiles and panels are nearly opaque so that they stay readable.",
                    "Windows の「透明効果」がオフのため、背後をぼかせません。読みやすいように、タイルとパネルは濃いめに表示します。",
                ));
            }
        });
        match ask {
            Some(Ask::Select(i)) => {
                self.selected = Some(i);
                self.selected_child = None;
            }
            Some(Ask::Edit) => self.page = Page::Items,
            Some(Ask::Remove(i)) => {
                let name = self.cfg.item_title(&self.cfg.items[i]).into_owned();
                self.cfg.items.remove(i);
                self.selected = None;
                self.structure_changed = true;
                self.set_status(format!("{}: {name}", tr("Removed", "削除しました")));
            }
            None => {}
        }
    }

    /// The widgets in a row, as they stand on the dock.
    fn deck_widget_strip(&mut self, ui: &mut egui::Ui, shown: &[usize], ask: &mut Option<Ask>) {
        let dark = dock_is_dark(&self.cfg);
        let back = ui.painter().add(egui::Shape::Noop);
        let frame = egui::Frame::new().inner_margin(egui::Margin::same(9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 6.0);
                for &i in shown {
                    let item = self.cfg.items[i].clone();
                    let picture = self.widget_picture(ui.ctx(), &item);
                    let size = picture.as_ref().map_or(Vec2::splat(TILE), |(_, size)| *size);
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    let chosen = self.selected == Some(i);
                    let name = self.cfg.item_title(&item).into_owned();
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, &name));
                    if let Some((picture, _)) = &picture {
                        paint(ui, picture, rect, 1.0);
                    }
                    if chosen || resp.hovered() || resp.has_focus() {
                        let line = Stroke::new(2.0, if chosen { ui::ACCENT } else { ui::ACCENT.gamma_multiply(0.5) });
                        ui.painter().rect_stroke(rect.expand(1.0), 12.0, line, StrokeKind::Outside);
                    }
                    if resp.on_hover_text(name).clicked() {
                        *ask = Some(Ask::Select(i));
                    }
                }
            });
        });
        ui.painter().set(back, stage(frame.response.rect, 14.0, dark));
        ui.add_space(4.0);
    }

    fn deck_widget_options(&mut self, ui: &mut egui::Ui, i: usize, ask: &mut Option<Ask>) {
        let mut item = self.cfg.items[i].clone();
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.cfg.item_title(&item)).strong().size(15.0));
            let clicks = item.widget.action().map_or("", WidgetAction::hint);
            ui.label(RichText::new(clicks).small().weak());
        });
        self.availability(ui, &item.widget);
        self.widget_parameters(ui, &mut item.widget, "tab");
        ui.horizontal_wrapped(|ui| {
            let edit = tr("Name, Icon and Deck...", "名前・アイコン・表示先...");
            if icon_button(ui, glyph::EDIT, edit).clicked() {
                *ask = Some(Ask::Edit);
            }
            if icon_button(ui, glyph::DELETE, tr("Remove", "削除")).clicked() {
                *ask = Some(Ask::Remove(i));
            }
        });
        if item != self.cfg.items[i] {
            self.cfg.items[i] = item;
        }
    }

    fn gallery_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Add Widgets", "ウィジェットを追加"), |ui| {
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
    fn every_widget_is_in_one_category() {
        assert_eq!(CATEGORIES[0], None);
        for action in WidgetAction::ALL {
            assert_eq!(CATEGORIES.iter().filter(|c| **c == Some(action.category())).count(), 1);
        }
    }
}
