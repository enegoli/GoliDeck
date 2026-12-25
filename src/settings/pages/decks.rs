//! "Decks" tab: the decks themselves, how one gives way to the next, and what changes them.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, RichText};

use super::lightweight_note;
use crate::config::{DeckScope, DecksConfig, MAX_DECKS, MOTION_MS, WheelKey};
use crate::dock::{HOTKEY_DECK_NEXT, HOTKEY_DECK_PREVIOUS, HOTKEY_DECKS, KeyUse, deck_keys};
use crate::i18n::{is_ja, tr};
use crate::settings::decks::quoted;
use crate::settings::motion_preview::Look;
use crate::settings::ui::{
    self, card, columns, glyph, glyph_button, hint, icon_button, row, segments, slider_row, toggle,
    toggle_row,
};
use crate::settings::{Confirm, Page, SettingsApp};

/// What a button in the list of decks asks for.
enum Ask {
    Edit(String),
    Rename(String, String),
    Move(usize, usize),
    Duplicate(String),
    Remove(String),
}

impl SettingsApp {
    pub(in crate::settings) fn decks_page(&mut self, ui: &mut egui::Ui) {
        self.deck_shortcuts(ui);
        let wide = self.wide;
        columns(ui, wide, |ui, col| {
            if col == 0 {
                self.deck_list_card(ui);
                self.deck_input_card(ui);
            } else {
                self.deck_motion_card(ui);
            }
        });
        self.reset_footer(ui, Page::Decks);
    }

    /// Ctrl+Z and Ctrl+Y, unless they are meant for a text field.
    fn deck_shortcuts(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() || self.confirm.is_some() || self.draft.is_some() {
            return;
        }
        let (ctrl, shift) = (egui::Modifiers::COMMAND, egui::Modifiers::SHIFT);
        let pressed = |m, key| ui.input_mut(|i| i.consume_key(m, key));
        if pressed(ctrl | shift, egui::Key::Z) || pressed(ctrl, egui::Key::Y) {
            self.undo_decks(true);
        } else if pressed(ctrl, egui::Key::Z) {
            self.undo_decks(false);
        }
    }

    fn deck_list_card(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        card(ui, tr("Decks", "デッキ"), |ui| {
            hint(ui, tr(
                "Each deck has its own items. Position, look and behavior of the dock are the same for all.",
                "デッキごとにアイテムを分けられます。ドックの位置・見た目・動作は全デッキ共通です。",
            ));
            ui.add_space(4.0);
            for i in 0..self.cfg.deck_count() {
                self.deck_row(ui, i, &mut ask);
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let full = self.cfg.deck_count() >= MAX_DECKS;
                ui.add_enabled_ui(!full, |ui| {
                    if icon_button(ui, glyph::ADD, tr("New Deck", "デッキを作成")).clicked() {
                        self.add_deck();
                    }
                });
                let (undo, redo) = self.deck_history.offers(&self.cfg);
                let (undo, redo) = (undo.map(str::to_string), redo.map(str::to_string));
                for (what, redo, icon, text) in [
                    (undo, false, glyph::UNDO, tr("Undo", "元に戻す")),
                    (redo, true, glyph::REDO, tr("Redo", "やり直す")),
                ] {
                    let button = ui.add_enabled_ui(what.is_some(), |ui| icon_button(ui, icon, text)).inner;
                    let clicked = button.clicked();
                    if let Some(what) = what {
                        button.on_hover_text(format!("{text}: {what}"));
                    }
                    if clicked {
                        self.undo_decks(redo);
                    }
                }
            });
            if self.cfg.deck_count() == 1 {
                hint(ui, tr(
                    "With one deck the dock looks and works as before.",
                    "デッキが 1 つの間は、ドックの表示も操作も従来どおりです。",
                ));
            } else {
                hint(ui, tr(
                    "The dock starts with the deck that was shown last.",
                    "次回の起動時は、最後に表示していたデッキから始まります。",
                ));
            }
        });
        match ask {
            Some(Ask::Edit(id)) => self.edit_deck(&id),
            Some(Ask::Rename(id, name)) => self.cfg.rename_deck(&id, &name),
            Some(Ask::Move(from, to)) => {
                let what = tr("Change the order of the decks", "デッキの並べ替え").to_string();
                self.change_decks(what, |cfg| cfg.move_deck(from, to));
            }
            Some(Ask::Duplicate(id)) => self.duplicate_deck(&id),
            Some(Ask::Remove(id)) => {
                self.doomed = id;
                self.confirm = Some(Confirm::RemoveDeck);
            }
            None => {}
        }
    }

    fn deck_row(&mut self, ui: &mut egui::Ui, i: usize, ask: &mut Option<Ask>) {
        let id = self.cfg.deck_id(i).to_string();
        let count = self.cfg.deck_count();
        let title = self.cfg.deck_title(i);
        let edited = id == self.deck;
        let back = if edited && count > 1 {
            ui::ACCENT.gamma_multiply(if ui.visuals().dark_mode { 0.30 } else { 0.12 })
        } else {
            Color32::TRANSPARENT
        };
        let frame = egui::Frame::new().fill(back).corner_radius(10).inner_margin(egui::Margin::symmetric(8, 5));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut name = self.cfg.decks.list.get(i).map(|d| d.name.clone()).unwrap_or_default();
                // Six buttons follow in the same line.
                let button = ui.spacing().interact_size.y + ui.spacing().item_spacing.x;
                let width = ui::fit(ui, 240.0, button * 6.0 + 8.0);
                let field = egui::TextEdit::singleline(&mut name)
                    .id_salt(("deck-name", &id))
                    .hint_text(&title)
                    .char_limit(60)
                    .desired_width(width);
                let resp = ui.add(field);
                let label = tr("Deck name", "デッキ名");
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
                if resp.changed() {
                    *ask = Some(Ask::Rename(id.clone(), name));
                }
                let edit = tr("Edit the items of this deck", "このデッキのアイテムを編集");
                if glyph_button(ui, glyph::EDIT, edit).clicked() {
                    self.page = Page::Items;
                    *ask = Some(Ask::Edit(id.clone()));
                }
                ui.add_enabled_ui(count > 1, |ui| {
                    let show = tr("Show on dock", "ドックに表示");
                    if glyph_button(ui, glyph::VIEW, show).clicked() && !self.isolated {
                        crate::ipc::show_deck(&id);
                    }
                });
                ui.add_enabled_ui(i > 0, |ui| {
                    if glyph_button(ui, glyph::UP, tr("Move up", "上へ")).clicked() {
                        *ask = Some(Ask::Move(i, i - 1));
                    }
                });
                ui.add_enabled_ui(i + 1 < count, |ui| {
                    if glyph_button(ui, glyph::DOWN, tr("Move down", "下へ")).clicked() {
                        *ask = Some(Ask::Move(i, i + 1));
                    }
                });
                ui.add_enabled_ui(count < MAX_DECKS, |ui| {
                    let text = tr("Duplicate with its items", "アイテムごと複製");
                    if glyph_button(ui, glyph::COPY, text).clicked() {
                        *ask = Some(Ask::Duplicate(id.clone()));
                    }
                });
                ui.add_enabled_ui(count > 1, |ui| {
                    let text = if count > 1 {
                        tr("Delete...", "削除...")
                    } else {
                        tr("The last deck cannot be deleted", "最後の 1 つは削除できません")
                    };
                    let resp = glyph_button(ui, glyph::DELETE, text);
                    if resp.on_disabled_hover_text(text).clicked() {
                        *ask = Some(Ask::Remove(id.clone()));
                    }
                });
            });
            let items = self.cfg.deck_items(&id);
            let mut about = match (is_ja(), items) {
                (true, n) => format!("アイテム {n} 個"),
                (false, 1) => "1 item".into(),
                (false, n) => format!("{n} items"),
            };
            if edited && count > 1 {
                about += tr(", edited in this window", "・この画面で編集中");
            }
            hint(ui, &about);
            if self.cfg.deck_name_taken(i) {
                let plain = self.cfg.decks.list.get(i).is_some_and(|d| d.name.trim() == title);
                let text = match (is_ja(), plain) {
                    (true, true) => "同じ名前のデッキがほかにもあります。".to_string(),
                    (true, false) => format!("同じ名前のデッキがあるため、「{title}」と表示します。"),
                    (false, true) => "Another deck has the same name.".to_string(),
                    (false, false) => format!("Another deck has the same name. This one is shown as \"{title}\"."),
                };
                ui.colored_label(ui.visuals().warn_fg_color, text);
            }
        });
    }

    /// What is lost with the deck `doomed`.
    pub(in crate::settings) fn removal_notice(&self) -> String {
        let id = &self.doomed;
        let title = quoted(&self.cfg.deck_index(id).map(|i| self.cfg.deck_title(i)).unwrap_or_default());
        let (items, widgets) = (self.cfg.deck_items(id), self.cfg.widgets_to(id));
        let mut text = if is_ja() {
            format!("{title}と、このデッキだけの {items} 個のアイテムを削除します。")
        } else {
            format!("Delete {title} and its {items} own item(s)?")
        };
        if widgets > 0 {
            text += &if is_ja() {
                format!("\n\nこのデッキへ移動するウィジェット {widgets} 個は、移動先を選び直すまで使えなくなります。")
            } else {
                format!("\n\n{widgets} widget(s) that go to this deck will do nothing until they get another one.")
            };
        }
        text += tr(
            "\n\nShared items stay. Files, apps and folders themselves are not deleted.",
            "\n\n全デッキ共通のアイテムは残ります。登録先のファイル・アプリ・フォルダ自体は削除しません。",
        );
        text
    }

    fn deck_motion_card(&mut self, ui: &mut egui::Ui) {
        let before = self.cfg.decks.motion();
        let scope_before = self.cfg.decks.scope;
        let mut play = None;
        card(ui, tr("Transition", "切り替え"), |ui| {
            lightweight_note(
                ui,
                &mut self.cfg.effects.lightweight,
                tr("Deck motions", "デッキの切り替えモーション"),
            );
            if !crate::dock::system_animations() {
                ui.colored_label(ui.visuals().warn_fg_color, tr(
                    "Animation effects are off in Windows. The dock changes decks at once.",
                    "Windows の「アニメーション効果」がオフのため、ドックではすぐに切り替わります。",
                ));
            }
            let decks = &mut self.cfg.decks;
            row(
                ui,
                tr("Transition scope", "切り替え範囲"),
                tr("What moves when the deck changes.", "デッキの切り替えで動く部分です。"),
                |ui| {
                    segments(ui, &mut decks.scope, &DeckScope::ALL, DeckScope::label);
                    hint(ui, match decks.scope {
                        DeckScope::Items => tr(
                            "Shared items and the background stay where they are.",
                            "共通アイテムと背景は動かず、デッキのアイテムだけが入れ替わります。",
                        ),
                        DeckScope::Dock => tr(
                            "The dock moves with its background and everything on it.",
                            "背景も含めてドック全体が入れ替わります。",
                        ),
                    });
                },
            );
            let scope = decks.scope;
            let (motion, ms) = match scope {
                DeckScope::Items => (&mut decks.items_motion, &mut decks.items_ms),
                DeckScope::Dock => (&mut decks.dock_motion, &mut decks.dock_ms),
            };
            row(
                ui,
                tr("Motion", "モーション"),
                tr("Remembered for each scope.", "範囲ごとに記憶します。"),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for &m in scope.motions() {
                            if ui.add(egui::Button::selectable(*motion == m, m.label())).clicked() {
                                *motion = m;
                                play = Some(true);
                            }
                        }
                    });
                },
            );
            let still = *motion == crate::config::DeckMotion::None;
            ui.add_enabled_ui(!still, |ui| {
                slider_row(ui, tr("Transition time", "切り替えの時間"), "", ms, MOTION_MS, " ms");
            });
            if scope == DeckScope::Dock {
                toggle_row(
                    ui,
                    tr("Include shared items", "共通アイコンも表示"),
                    tr(
                        "Off: the dock shows only the deck's own items.",
                        "オフにすると、共通アイテムを表示せずデッキのアイテムだけを並べます。",
                    ),
                    &mut decks.include_shared,
                );
            }
            ui::divider(ui);
            row(
                ui,
                tr("Preview", "プレビュー"),
                tr("Sample icons. The dock does not change.", "見本のアイコンで再生します。ドックは切り替わりません。"),
                |ui| {
                    let look = Look {
                        scope,
                        shared: self.cfg.decks.shows_shared(),
                        edge: self.cfg.position.edge,
                        dark: ui.visuals().dark_mode,
                    };
                    self.motion_preview.show(ui, look);
                    ui.horizontal(|ui| {
                        if icon_button(ui, glyph::LEFT, tr("Previous deck", "前のデッキ")).clicked() {
                            play = Some(false);
                        }
                        if icon_button(ui, glyph::RIGHT, tr("Next deck", "次のデッキ")).clicked() {
                            play = Some(true);
                        }
                    });
                },
            );
        });
        let now = self.cfg.decks.motion();
        if scope_before != self.cfg.decks.scope || before.0 != now.0 {
            play = play.or(Some(true));
        }
        if let Some(forward) = play {
            self.motion_preview.play(now.0, now.1, forward);
            ui.ctx().request_repaint();
        }
    }

    /// Asks the dock now and then which hotkeys Windows has refused.
    fn check_deck_keys(&mut self, ctx: &egui::Context, keys: &[(i32, KeyUse)]) {
        let every = Duration::from_millis(1500);
        if self.isolated || self.refused_keys.as_ref().is_some_and(|(at, _)| at.elapsed() < every) {
            return;
        }
        // The dock knows only what it was already sent.
        if self.cfg != self.previewed {
            return;
        }
        let free = keys.iter().filter(|(_, k)| matches!(k, KeyUse::Free(..))).map(|k| k.0);
        let refused = free.filter(|&id| crate::ipc::hotkey_works(id) == Some(false)).collect();
        self.refused_keys = Some((Instant::now(), refused));
        ctx.request_repaint_after(every);
    }

    fn deck_input_card(&mut self, ui: &mut egui::Ui) {
        let keys = deck_keys(&self.cfg);
        self.check_deck_keys(ui.ctx(), &keys);
        card(ui, tr("Changing Decks", "切り替え操作"), |ui| {
            let decks = &mut self.cfg.decks;
            row(
                ui,
                tr("Wheel over the dock", "ドック上のホイール"),
                tr(
                    "Up: previous deck, down: next deck. Without the key the wheel scrolls as before.",
                    "上で前、下で次のデッキへ移動します。キーを押さないホイールは従来どおりスクロールです。",
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        toggle(ui, &mut decks.wheel);
                        ui.add_enabled_ui(decks.wheel, |ui| {
                            egui::ComboBox::from_id_salt("deck-wheel-key")
                                .width(90.0)
                                .selected_text(format!("{} +", decks.wheel_key.label()))
                                .show_ui(ui, |ui| {
                                    for key in WheelKey::ALL {
                                        ui.selectable_value(&mut decks.wheel_key, key, key.label());
                                    }
                                });
                            ui.label(tr("wheel", "ホイール"));
                        });
                    });
                    ui.add_enabled_ui(decks.wheel, |ui| {
                        ui.checkbox(&mut decks.wheel_reverse, tr("Reverse direction", "方向を逆にする"));
                    });
                },
            );
            toggle_row(
                ui,
                tr("Show the deck name", "デッキ名を表示"),
                tr("Briefly, when the deck changes.", "切り替えたときに短く表示します。"),
                &mut decks.show_name,
            );
            ui::divider(ui);
            row(
                ui,
                tr("Deck hotkeys", "デッキのショートカットキー"),
                tr(
                    "Work everywhere in Windows. Blank = not assigned.",
                    "どのアプリを使っていても働きます。空欄なら割り当てません。",
                ),
                |_| {},
            );
            let titles: Vec<String> = (0..self.cfg.deck_count()).map(|i| self.cfg.deck_title(i)).collect();
            self.key_row(ui, tr("Previous deck", "前のデッキ"), HOTKEY_DECK_PREVIOUS, &keys, &titles);
            self.key_row(ui, tr("Next deck", "次のデッキ"), HOTKEY_DECK_NEXT, &keys, &titles);
            if titles.len() > 1 {
                for (id, title) in (HOTKEY_DECKS..).zip(&titles) {
                    let label = if is_ja() { format!("「{title}」へ") } else { format!("To \"{title}\"") };
                    self.key_row(ui, &label, id, &keys, &titles);
                }
            }
        });
    }

    fn key_field(decks: &mut DecksConfig, id: i32) -> Option<&mut String> {
        match id {
            HOTKEY_DECK_PREVIOUS => Some(&mut decks.previous_hotkey),
            HOTKEY_DECK_NEXT => Some(&mut decks.next_hotkey),
            _ => decks.list.get_mut((id - HOTKEY_DECKS) as usize).map(|d| &mut d.hotkey),
        }
    }

    fn key_row(&mut self, ui: &mut egui::Ui, label: &str, id: i32, keys: &[(i32, KeyUse)], titles: &[String]) {
        let refused = self.refused_keys.as_ref().is_some_and(|(_, ids)| ids.contains(&id));
        let Some(text) = Self::key_field(&mut self.cfg.decks, id) else { return };
        let mut changed = false;
        row(ui, label, "", |ui| {
            ui.horizontal_wrapped(|ui| {
                let field = egui::TextEdit::singleline(text)
                    .id_salt(("deck-key", id))
                    .desired_width(150.0)
                    .hint_text(tr("e.g. Ctrl+Alt+1", "例: Ctrl+Alt+1"));
                changed = ui.add(field).changed();
                let bad = Color32::from_rgb(220, 90, 80);
                match keys.iter().find(|k| k.0 == id).map_or(KeyUse::Unset, |k| k.1) {
                    KeyUse::Unset => {
                        ui.label(RichText::new(tr("Not assigned", "割り当てなし")).weak());
                    }
                    KeyUse::Invalid => {
                        ui.colored_label(bad, tr("Invalid format", "形式が正しくありません"));
                    }
                    KeyUse::Taken(by) => {
                        let by = match by {
                            HOTKEY_DECK_PREVIOUS => tr("Previous deck", "前のデッキ").to_string(),
                            HOTKEY_DECK_NEXT => tr("Next deck", "次のデッキ").to_string(),
                            _ if by >= HOTKEY_DECKS => {
                                titles.get((by - HOTKEY_DECKS) as usize).cloned().unwrap_or_default()
                            }
                            _ => tr("Toggle hotkey", "表示切り替えキー").to_string(),
                        };
                        ui.colored_label(bad, if is_ja() {
                            format!("{}と重複しています", quoted(&by))
                        } else {
                            format!("Already used for {}", quoted(&by))
                        });
                    }
                    KeyUse::Free(..) if refused => {
                        ui.colored_label(bad, tr(
                            "Windows or another app uses it",
                            "Windows か別のアプリが使用中です",
                        ));
                    }
                    KeyUse::Free(..) => {
                        ui.label(RichText::new("✔").color(Color32::from_rgb(80, 180, 90)));
                    }
                }
            });
        });
        if changed {
            // What the dock said was about the former one.
            self.refused_keys = None;
        }
    }

    /// Everything of this tab but the decks themselves.
    pub(super) fn reset_decks_page(&mut self) {
        let mut list = std::mem::take(&mut self.cfg.decks.list);
        list.iter_mut().for_each(|d| d.hotkey.clear());
        self.cfg.decks = DecksConfig { list, ..DecksConfig::default() };
        self.cfg.sanitize_decks();
        self.refused_keys = None;
    }
}
