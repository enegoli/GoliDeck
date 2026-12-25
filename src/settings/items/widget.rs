//! The list of widgets, for adding one and for changing what one does, and the few things
//! that can be set about them. Nothing here runs a widget.

use eframe::egui;
use egui::{Color32, RichText, Sense, Vec2};

use super::{Place, image};
use crate::config::{IconStyle, Item, ItemKind, Widget, WidgetAction, WidgetCategory};
use crate::i18n::tr;
use golideck_core::places::PLACES;
use crate::settings::ui::{self, combo, dialog_frame, glyph, hint, icon_button, row};
use crate::settings::{Draft, SettingsApp};
use crate::widget_os;

/// What the list is narrowed down to.
#[derive(Default)]
pub struct WidgetSearch {
    pub(in crate::settings) text: String,
    pub(in crate::settings) category: Option<WidgetCategory>,
}

impl WidgetSearch {
    pub(in crate::settings) fn shows(&self, action: WidgetAction) -> bool {
        self.category.is_none_or(|c| c == action.category()) && action.matches(&self.text)
    }
}

const ROW_H: f32 = 48.0;

impl SettingsApp {
    /// Why a widget would do nothing, if it would.
    fn widget_problem(&self, widget: &Widget) -> Option<&'static str> {
        let Some(action) = widget.action() else {
            return Some(if widget.action.is_empty() {
                tr("No widget chosen.", "ウィジェットが選ばれていません。")
            } else {
                tr("This version does not know this widget.", "このバージョンにはないウィジェットです。")
            });
        };
        if action == WidgetAction::DeckGo && self.cfg.deck_index(&widget.deck).is_none() {
            return Some(if widget.deck.is_empty() {
                tr("Choose a deck.", "移動先のデッキを選んでください。")
            } else {
                tr(
                    "Its deck was deleted. Choose another one.",
                    "指定していたデッキは削除されました。選び直してください。",
                )
            });
        }
        if action.has_place() && widget.place().is_none() {
            return Some(tr("Choose a city.", "都市を選んでください。"));
        }
        widget_os::unavailable(action)
    }

    /// Whether it works here, as one line.
    pub(in crate::settings) fn availability(&self, ui: &mut egui::Ui, widget: &Widget) {
        if let Some(problem) = self.widget_problem(widget) {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
            return;
        }
        let note = match widget.action() {
            Some(a) if a.category() == WidgetCategory::Deck && self.cfg.deck_count() < 2 => tr(
                "Available. It has an effect once there are two decks.",
                "利用できます。デッキが 2 つ以上になると働きます。",
            ),
            Some(a) if a.category() == WidgetCategory::Media => tr(
                "Available with apps that report their media to Windows.",
                "利用できます（再生状況を Windows に通知するアプリが対象）。",
            ),
            Some(a) if a.needs_window() => tr(
                "Available, except for windows of apps that run as administrator.",
                "利用できます（管理者として実行中のアプリのウィンドウは対象外）。",
            ),
            _ => tr("Available on this computer.", "この PC で利用できます。"),
        };
        ui.label(RichText::new(format!("✔ {note}")).color(Color32::from_rgb(80, 180, 90)));
    }

    /// Only what the chosen action needs.
    pub(in crate::settings) fn widget_parameters(&self, ui: &mut egui::Ui, widget: &mut Widget, salt: &str) {
        let Some(action) = widget.action() else { return };
        if action == WidgetAction::DeckGo {
            row(ui, tr("Deck", "移動先のデッキ"), "", |ui| {
                let now = self.cfg.deck_index(&widget.deck).map(|i| self.cfg.deck_title(i));
                egui::ComboBox::from_id_salt(("widget-deck", salt))
                    .width(ui::fit(ui, 220.0, 0.0))
                    .selected_text(now.unwrap_or_else(|| tr("Choose...", "選択してください").into()))
                    .show_ui(ui, |ui| {
                        for i in 0..self.cfg.deck_count() {
                            let id = self.cfg.deck_id(i);
                            let chosen = widget.deck == id;
                            if ui.selectable_label(chosen, self.cfg.deck_title(i)).clicked() {
                                widget.deck = id.to_string();
                            }
                        }
                    });
            });
        }
        if action.has_place() {
            row(ui, tr("City", "都市"), "", |ui| {
                egui::ComboBox::from_id_salt(("widget-place", salt))
                    .width(ui::fit(ui, 220.0, 0.0))
                    .selected_text(widget.place().map_or(tr("Choose...", "選択してください"), |p| p.label()))
                    .show_ui(ui, |ui| {
                        for place in &PLACES {
                            let chosen = widget.place().is_some_and(|p| p.key == place.key);
                            if ui.selectable_label(chosen, place.label()).clicked() {
                                widget.place = place.key.into();
                            }
                        }
                    });
                if action == WidgetAction::Weather {
                    hint(ui, tr(
                        "The forecast comes from Open-Meteo.com. Only the position of the chosen city is sent there.",
                        "予報は Open-Meteo.com から取得します。送信するのは選んだ都市の位置だけです。",
                    ));
                }
            });
        }
        if action.has_minutes() {
            row(ui, tr("Time", "時間"), "", |ui| {
                ui.spacing_mut().slider_width = ui::fit(ui, 200.0, 80.0);
                let mut minutes = widget.timer_minutes();
                let unit = tr(" min", " 分");
                if ui.add(egui::Slider::new(&mut minutes, Widget::MINUTES).logarithmic(true).suffix(unit)).changed() {
                    widget.minutes = if minutes == Widget::DEFAULT_MINUTES { 0 } else { minutes };
                }
            });
        }
        if action.is_wide() {
            let explain = tr("As large as an icon.", "アイコンと同じ大きさ");
            ui::toggle_row(ui, tr("Small Tile", "小さいタイル"), explain, &mut widget.compact);
        }
        if action.has_step() {
            row(ui, tr("Step", "1 回の変化量"), "", |ui| {
                ui.spacing_mut().slider_width = ui::fit(ui, 200.0, 80.0);
                let mut step = widget.volume_step();
                if ui.add(egui::Slider::new(&mut step, Widget::STEPS).suffix(" %")).changed() {
                    // The default stays unwritten.
                    widget.step = if step == Widget::DEFAULT_STEP { 0 } else { step };
                }
            });
        }
    }

    /// The part of the item editor that is about widgets.
    pub(super) fn widget_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, place: Place, salt: &str) {
        let action = item.widget.action();
        row(ui, tr("Widget", "ウィジェット"), action.map_or("", WidgetAction::hint), |ui| {
            ui.label(RichText::new(item.widget.label()).strong());
            self.availability(ui, &item.widget);
            if icon_button(ui, glyph::EDIT, tr("Edit Widget...", "ウィジェットを編集...")).clicked() {
                self.store_place(place, item);
                self.draft = Some(Draft { edit: Some(place), ..Draft::new(item.clone(), 0, None) });
            }
        });
        self.widget_parameters(ui, &mut item.widget, salt);
    }

    /// One line of the list. Returns true when it was chosen.
    fn widget_row(&mut self, ui: &mut egui::Ui, action: WidgetAction, chosen: bool) -> bool {
        let missing = widget_os::unavailable(action);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
        resp.widget_info(|| {
            let text = format!("{}. {}", action.label(), action.hint());
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, text)
        });
        if resp.gained_focus() {
            resp.scroll_to_me(None);
        }
        if ui.is_rect_visible(rect) {
            let v = ui.visuals().clone();
            let back = if chosen {
                ui::ACCENT.gamma_multiply(if v.dark_mode { 0.40 } else { 0.16 })
            } else if resp.hovered() {
                if v.dark_mode { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(12) }
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, 10.0, back);
            if resp.has_focus() {
                let line = egui::Stroke::new(1.5, ui::ACCENT);
                ui.painter().rect_stroke(rect, 10.0, line, egui::StrokeKind::Inside);
            }
            let spot = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 26.0, rect.center().y),
                Vec2::splat(32.0),
            );
            let item = Item::widget(action.into());
            if let Some(t) = self.thumbs.item(ui.ctx(), &item, &IconStyle::default(), 32) {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                let tint = if missing.is_some() { Color32::from_white_alpha(110) } else { Color32::WHITE };
                ui.painter().image(t.id(), spot, uv, tint);
            }
            let line = |text: &str, size: f32, color: Color32| {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.into(),
                    egui::FontId::proportional(size),
                    color,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 58.0);
                ui.painter().layout_job(job)
            };
            let name = line(action.label(), 14.0, v.text_color());
            let about = line(missing.unwrap_or(action.hint()), 11.5, v.weak_text_color());
            let x = rect.left() + 50.0;
            let top = rect.center().y - (name.size().y + about.size().y) * 0.5;
            let below = top + name.size().y;
            ui.painter().galley(egui::pos2(x, top), name, v.text_color());
            ui.painter().galley(egui::pos2(x, below), about, v.weak_text_color());
        }
        resp.clicked()
    }

    fn widget_list(&mut self, ui: &mut egui::Ui, draft: &mut Draft, height: f32) {
        ui.label(RichText::new(tr("Widgets", "ウィジェット一覧")).strong());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("widget-category")
                .width(120.0)
                .selected_text(
                    draft.search.category.map_or(tr("All", "すべて"), WidgetCategory::label),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.search.category, None, tr("All", "すべて"));
                    for c in WidgetCategory::ALL {
                        ui.selectable_value(&mut draft.search.category, Some(c), c.label());
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut draft.search.text)
                    .hint_text(tr("Search widgets", "ウィジェットを検索"))
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("widget-list")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut any = false;
                for category in WidgetCategory::ALL {
                    let of = |a: &WidgetAction| a.category() == category && draft.search.shows(*a);
                    let actions: Vec<WidgetAction> = WidgetAction::ALL.into_iter().filter(of).collect();
                    if actions.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.label(RichText::new(category.label()).small().weak());
                    for action in actions {
                        let chosen = draft.item.widget.action() == Some(action);
                        if self.widget_row(ui, action, chosen) && !chosen {
                            // What was entered for another one stays for coming back.
                            draft.item.widget.action = action.key().into();
                        }
                    }
                }
                if !any {
                    let text = tr("No matching widgets.", "該当するウィジェットがありません。");
                    ui.label(RichText::new(text).weak());
                }
            });
    }

    fn widget_details(&mut self, ui: &mut egui::Ui, draft: &mut Draft) {
        let Some(action) = draft.item.widget.action() else {
            ui.label(
                RichText::new(tr(
                    "Choose a widget from the list to see what it does.",
                    "一覧からウィジェットを選ぶと、動作と設定を確認できます。",
                ))
                .weak(),
            );
            return;
        };
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if let Some((_, size)) = self.widget_previews.tile(&ctx, &self.cfg, &draft.item, 40.0) {
                let width = (size.x + 8.0).min(ui.available_width() * 0.6);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
                self.paint_tile(ui, &draft.item, rect, 13.0);
            } else if let Some(t) = self.thumbs.item(&ctx, &draft.item, &self.cfg.icon_style, 48) {
                image(ui, &t, 48.0);
            }
            ui.vertical(|ui| {
                ui.label(RichText::new(action.label()).strong().size(16.0));
                ui.label(RichText::new(action.category().label()).small().weak());
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new(tr("When clicked", "クリックしたときの動作")).small().strong());
        ui.label(action.hint());
        self.availability(ui, &draft.item.widget);
        ui.add_space(4.0);
        self.widget_parameters(ui, &mut draft.item.widget, "dialog");
        row(ui, tr("Name", "名前"), "", |ui| {
            let blank = self.cfg.item_title(&Item::widget(draft.item.widget.clone())).into_owned();
            ui.add(
                egui::TextEdit::singleline(&mut draft.item.title)
                    .desired_width(ui::fit(ui, 220.0, 0.0))
                    .hint_text(blank),
            );
        });
        hint(ui, tr(
            "Adding it does not run it. Icon and look can be changed afterwards.",
            "登録しただけでは実行されません。アイコンや見た目は登録後に変更できます。",
        ));
    }

    /// "Add Widget" and "Edit Widget".
    pub(super) fn widget_dialog(&mut self, ctx: &egui::Context, mut draft: Draft) {
        let editing = draft.edit.is_some();
        let (mut done, mut cancel) = (false, false);
        let screen = ctx.content_rect().size();
        let resp = egui::Modal::new(egui::Id::unique("golideck-widget"))
            .frame(dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((screen.x - 70.0).clamp(300.0, 760.0));
                let title = if editing {
                    tr("Edit Widget", "ウィジェットを編集")
                } else {
                    tr("Add Widget", "ウィジェットを追加")
                };
                ui.label(RichText::new(title).size(18.0).strong());
                ui.add_space(6.0);
                let height = (screen.y - 250.0).clamp(140.0, 430.0);
                ui.columns(2, |columns| {
                    self.widget_list(&mut columns[0], &mut draft, height);
                    egui::ScrollArea::vertical()
                        .id_salt("widget-details")
                        .max_height(height + 50.0)
                        .show(&mut columns[1], |ui| self.widget_details(ui, &mut draft));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = self.widget_problem(&draft.item.widget).is_none();
                    let text = if editing { tr("Change", "変更") } else { tr("Add", "追加") };
                    ui.add_enabled_ui(ready, |ui| done = ui::primary_button(ui, text).clicked());
                    cancel = ui.button(tr("Cancel", "キャンセル")).clicked();
                });
            });
        if done {
            if draft.item.widget.action() != Some(WidgetAction::DeckGo) {
                draft.item.widget.deck.clear();
            }
            if !draft.item.widget.action().is_some_and(WidgetAction::has_step) {
                draft.item.widget.step = 0;
            }
            if !draft.item.widget.action().is_some_and(WidgetAction::has_place) {
                draft.item.widget.place.clear();
            }
            if !draft.item.widget.action().is_some_and(WidgetAction::has_minutes) {
                draft.item.widget.minutes = 0;
            }
            match draft.edit {
                Some(place) => self.store_place(place, &draft.item),
                None => self.add_items(vec![draft.item], draft.group, draft.pos),
            }
        } else if !cancel && !resp.should_close() {
            self.draft = Some(draft);
        }
    }

    /// Where an item is shown: in one deck, or in all of them.
    pub(super) fn deck_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, i: usize) {
        use crate::config::SharedPlace;
        let deck = self.deck.clone();
        let name = self.deck_name();
        let divides = item.kind == ItemKind::ScrollBoundary;
        let own = item.shared == SharedPlace::No;
        let mut place = item.shared;
        // (true = copy, the deck)
        let mut to: Option<(bool, String)> = None;
        row(
            ui,
            tr("Shown On", "表示するデッキ"),
            tr(
                "A shared item is registered once and stays in place on every deck.",
                "共通のアイテムは 1 つの登録で、どのデッキでも同じ位置に表示されます。",
            ),
            |ui| {
                ui.add_enabled_ui(!divides, |ui| {
                    combo(ui, ("shared", i), &mut place, &SharedPlace::ALL, SharedPlace::label);
                });
                if own {
                    ui.label(RichText::new(&name).strong());
                } else {
                    hint(ui, &if crate::i18n::is_ja() {
                        format!("「このデッキのみ」に戻すと「{name}」に入ります。")
                    } else {
                        format!("\"This deck only\" puts it into \"{name}\".")
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    for (copy, text) in [
                        (false, tr("Move to Deck", "別のデッキへ移動")),
                        (true, tr("Copy to Deck", "デッキへコピー")),
                    ] {
                        ui.menu_button(text, |ui| {
                            for k in 0..self.cfg.deck_count() {
                                let id = self.cfg.deck_id(k);
                                if !copy && own && id == deck {
                                    continue;
                                }
                                if ui.button(self.cfg.deck_title(k)).clicked() {
                                    to = Some((copy, id.to_string()));
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            },
        );
        let title = crate::settings::decks::quoted(&self.cfg.item_title(item));
        if place != item.shared {
            self.cfg.items[i] = item.clone();
            let what = format!("{title} → {}", place.label());
            let mut now = i;
            self.change_decks(what, |cfg| now = cfg.place_item(i, place, &deck));
            self.selected = Some(now);
            self.structure_changed = true;
        } else if let Some((copy, id)) = to {
            self.cfg.items[i] = item.clone();
            let name = self.cfg.deck_index(&id).map(|k| self.cfg.deck_title(k)).unwrap_or_default();
            let what = format!("{title} → {}", crate::settings::decks::quoted(&name));
            self.change_decks(what.clone(), |cfg| {
                if copy {
                    cfg.copy_item(i, &id);
                } else {
                    cfg.place_item(i, SharedPlace::No, &id);
                }
            });
            let done = if copy { tr("Copied", "コピーしました") } else { tr("Moved", "移動しました") };
            self.set_status(format!("{done}: {what}"));
            self.structure_changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_narrowed_down_by_category_and_words() {
        let count = |s: &WidgetSearch| WidgetAction::ALL.into_iter().filter(|a| s.shows(*a)).count();
        let mut search = WidgetSearch::default();
        assert_eq!(count(&search), WidgetAction::ALL.len());
        search.category = Some(WidgetCategory::Sound);
        let sound = WidgetAction::ALL.into_iter().filter(|a| a.category() == WidgetCategory::Sound).count();
        assert!(sound >= 3 && count(&search) == sound);
        search.text = "mute".into();
        assert!(count(&search) >= 1);
        search.category = None;
        assert!(count(&search) >= 2, "sound and microphone");
        search.text = "no such thing".into();
        assert_eq!(count(&search), 0);
    }
}
