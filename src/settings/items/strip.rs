//! Dock item strip (horizontal drag-and-drop tiles), vertical list rows for group children,
//! and drag ghost overlay.

use eframe::egui;
use egui::{Color32, RichText, Sense, Vec2};

use super::{RowDrag, short_tile_label};
use crate::config::{Item, ItemKind, SharedPlace, scroll_bounds};
use crate::i18n::tr;
use crate::settings::ui::{self, glyph, glyph_button, icon_button};
use crate::settings::{Page, SettingsApp};

/// Height of a picture in the strip, and what is seen of the desktop around a widget.
const PICTURE: f32 = 40.0;
const STAGE: Vec2 = Vec2::splat(4.0);

impl SettingsApp {
    /// One row of an item list; drag it to move the item.
    pub(super) fn list_row(
        &mut self,
        ui: &mut egui::Ui,
        item: &Item,
        selected: bool,
        drag: RowDrag,
        w: f32,
    ) -> egui::Response {
        let ctx = ui.ctx().clone();
        let h = 36.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
        let v = ui.visuals().clone();
        let r = 12.0;
        if selected {
            ui.painter().rect_filled(
                rect,
                r,
                ui::ACCENT.gamma_multiply(if v.dark_mode { 0.40 } else { 0.16 }),
            );
            ui.painter().rect_stroke(
                rect,
                r,
                egui::Stroke::new(
                    1.0,
                    ui::ACCENT.gamma_multiply(if v.dark_mode { 0.6 } else { 0.35 }),
                ),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                r,
                if v.dark_mode {
                    Color32::from_white_alpha(18)
                } else {
                    Color32::from_white_alpha(170)
                },
            );
        }
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 20.0, rect.center().y),
            Vec2::splat(26.0),
        );
        if let Some(t) = self.thumbs.item(&ctx, item, &self.cfg.icon_style, 64) {
            ui.painter().image(
                t.id(),
                icon_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let color = if item.kind.is_divider() {
            v.weak_text_color()
        } else {
            v.text_color()
        };
        let text = self.label_of(item);
        let galley = ui
            .painter()
            .layout(text, egui::FontId::proportional(14.0), color, w - 46.0);
        let pos = egui::pos2(rect.left() + 40.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, color);
        if resp.drag_started() {
            resp.dnd_set_drag_payload(drag);
        }
        resp
    }

    /// One tile of the horizontal dock item strip; drag horizontally to reorder.
    fn horizontal_tile(
        &mut self,
        ui: &mut egui::Ui,
        item: &Item,
        selected: bool,
        drag: RowDrag,
        in_scroll_zone: bool,
        show_zone: bool,
    ) -> egui::Response {
        let ctx = ui.ctx().clone();
        let h = 78.0;
        // Widgets are shown as they stand on the dock, as wide as they are there.
        let tile = self.widget_previews.tile(&ctx, &self.cfg, item, PICTURE).map(|(_, size)| size + STAGE * 2.0);
        let w = match item.kind {
            ItemKind::Separator => 24.0,
            ItemKind::ScrollBoundary => 30.0,
            _ => tile.map_or(72.0, |size| (size.x + 12.0).max(72.0)),
        };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
        let v = ui.visuals().clone();
        let r = 12.0;

        if show_zone && in_scroll_zone && item.kind != ItemKind::ScrollBoundary {
            let tint = ui::ACCENT.gamma_multiply(if v.dark_mode { 0.14 } else { 0.08 });
            ui.painter().rect_filled(rect, r, tint);
            let bar = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 4.0, rect.bottom() - 3.0),
                egui::pos2(rect.right() - 4.0, rect.bottom() - 0.5),
            );
            ui.painter().rect_filled(
                bar,
                1.5,
                ui::ACCENT.gamma_multiply(if v.dark_mode { 0.55 } else { 0.45 }),
            );
        }

        if selected {
            ui.painter().rect_filled(
                rect,
                r,
                ui::ACCENT.gamma_multiply(if v.dark_mode { 0.36 } else { 0.16 }),
            );
            ui.painter().rect_stroke(
                rect,
                r,
                egui::Stroke::new(
                    1.5,
                    ui::ACCENT.gamma_multiply(if v.dark_mode { 0.85 } else { 0.65 }),
                ),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                r,
                if v.dark_mode {
                    Color32::from_white_alpha(20)
                } else {
                    Color32::from_white_alpha(175)
                },
            );
        }

        match item.kind {
            ItemKind::Separator => {
                let cx = rect.center().x;
                let col = if v.dark_mode {
                    Color32::from_white_alpha(95)
                } else {
                    Color32::from_black_alpha(80)
                };
                ui.painter().vline(
                    cx,
                    (rect.top() + 14.0)..=(rect.bottom() - 14.0),
                    egui::Stroke::new(1.5, col),
                );
            }
            ItemKind::ScrollBoundary => {
                let cx = rect.center().x;
                let top = rect.top() + 10.0;
                let bot = rect.bottom() - 10.0;
                ui.painter()
                    .vline(cx, top..=bot, egui::Stroke::new(2.5, ui::ACCENT));
                ui.painter()
                    .circle_filled(egui::pos2(cx, top), 3.5, ui::ACCENT);
                ui.painter()
                    .circle_filled(egui::pos2(cx, bot), 3.5, ui::ACCENT);
                let pill = egui::Rect::from_center_size(rect.center(), Vec2::new(22.0, 18.0));
                ui.painter().rect_filled(pill, 9.0, ui::ACCENT);
                ui.painter().text(
                    pill.center(),
                    egui::Align2::CENTER_CENTER,
                    "↔",
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
            _ => {
                let icon_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.top() + 28.0),
                    tile.unwrap_or(Vec2::splat(PICTURE)),
                );
                if tile.is_some() {
                    self.paint_tile(ui, item, icon_rect, 13.0);
                } else if let Some(t) = self.thumbs.item(&ctx, item, &self.cfg.icon_style, 96) {
                    ui.painter().image(
                        t.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if item.kind == ItemKind::Group {
                    let badge_pos = egui::pos2(icon_rect.right() - 2.0, icon_rect.top() + 4.0);
                    let badge = egui::Rect::from_center_size(badge_pos, Vec2::new(18.0, 14.0));
                    ui.painter().rect_filled(badge, 7.0, ui::ACCENT);
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        item.children.len().to_string(),
                        egui::FontId::proportional(9.5),
                        Color32::WHITE,
                    );
                }
                if !self.cfg.widget_ready(item) {
                    // It has to be looked at: what it goes to is gone.
                    let at = egui::pos2(icon_rect.right() - 2.0, icon_rect.top() + 4.0);
                    let color = Color32::from_rgb(214, 108, 20);
                    ui.painter().circle_filled(at, 8.0, color);
                    let font = egui::FontId::proportional(12.0);
                    let center = egui::Align2::CENTER_CENTER;
                    ui.painter().text(at, center, "!", font, Color32::WHITE);
                }
                let room = ((w - 72.0) / 12.0) as usize;
                let title = short_tile_label(&self.cfg.item_title(item), 9 + room);
                let color = v.text_color();
                let galley =
                    ui.painter()
                        .layout_no_wrap(title, egui::FontId::proportional(11.5), color);
                let tx = (rect.center().x - galley.size().x * 0.5).max(rect.left() + 3.0);
                let ty = rect.bottom() - 21.0;
                ui.painter()
                    .with_clip_rect(rect.shrink2(Vec2::new(3.0, 0.0)))
                    .galley(egui::pos2(tx, ty), galley, color);
            }
        }

        if resp.drag_started() {
            resp.dnd_set_drag_payload(drag);
        }

        let tip = match item.kind {
            ItemKind::Separator => {
                tr("Separator (drag left or right to move)", "区切り線（左右にドラッグで移動）").to_string()
            }
            ItemKind::ScrollBoundary => tr(
                "Scroll Boundary (drag left or right to adjust pinned vs. scrolling range)",
                "スクロール境界（左右にドラッグして固定範囲と可動範囲を調整）",
            )
            .to_string(),
            _ => {
                let mut base = self.label_of(item);
                if item.shared != SharedPlace::No {
                    base = format!("{base} - {}", item.shared.label());
                }
                if show_zone {
                    if in_scroll_zone {
                        if crate::i18n::is_ja() {
                            format!("{base}（スクロール可動範囲）")
                        } else {
                            format!("{base} (scrolling range)")
                        }
                    } else if crate::i18n::is_ja() {
                        format!("{base}（固定範囲）")
                    } else {
                        format!("{base} (pinned)")
                    }
                } else {
                    base
                }
            }
        };
        resp.on_hover_text(tip)
    }

    /// Where a row dragged over `resp` would go in a vertical list: before (false) or after (true).
    pub(super) fn drop_after(ui: &egui::Ui, resp: &egui::Response) -> Option<bool> {
        let pointer = ui.ctx().pointer_interact_pos()?;
        Some(pointer.y > resp.rect.center().y)
    }

    pub(super) fn draw_drop_line(ui: &egui::Ui, resp: &egui::Response, after: bool) {
        let y = if after {
            resp.rect.bottom() + 1.0
        } else {
            resp.rect.top() - 1.0
        };
        ui.painter()
            .hline(resp.rect.x_range(), y, egui::Stroke::new(2.5, ui::ACCENT));
    }

    /// Where a tile dragged over `resp` would go in the horizontal strip: before (false) or after (true).
    fn drop_after_x(ui: &egui::Ui, resp: &egui::Response) -> Option<bool> {
        let pointer = ui.ctx().pointer_interact_pos()?;
        Some(pointer.x > resp.rect.center().x)
    }

    fn draw_drop_vline(ui: &egui::Ui, resp: &egui::Response, after: bool) {
        let x = if after {
            resp.rect.right() + 2.0
        } else {
            resp.rect.left() - 2.0
        };
        ui.painter()
            .vline(x, resp.rect.y_range(), egui::Stroke::new(2.5, ui::ACCENT));
    }

    /// Label of the row being dragged, under the cursor.
    pub(crate) fn drag_ghost(&self, ctx: &egui::Context) {
        let Some(d) = egui::DragAndDrop::payload::<RowDrag>(ctx) else {
            return;
        };
        let Some(pos) = ctx.pointer_interact_pos() else {
            return;
        };
        let item = match d.group {
            None => self.cfg.items.get(d.index),
            Some(g) => self.cfg.items.get(g).and_then(|it| it.children.get(d.index)),
        };
        let Some(item) = item else { return };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("golideck-drag-ghost"),
        ));
        let text = self.label_of(item);
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), Color32::WHITE);
        let r = egui::Rect::from_min_size(
            pos + Vec2::new(14.0, 6.0),
            galley.size() + Vec2::new(16.0, 8.0),
        );
        painter.rect_filled(r, 6.0, ui::ACCENT.gamma_multiply(0.92));
        painter.galley(r.min + Vec2::new(8.0, 4.0), galley, Color32::WHITE);
    }

    /// "Items" tab, top part (stays in place): the dock's items in a row, drag to
    /// reorder, and the buttons that work on them.
    pub(crate) fn item_strip(&mut self, ui: &mut egui::Ui) {
        self.poll_web();
        let mut chosen = None;
        let boundaries = self.boundaries();
        let scrolling = self.cfg.icons.max_visible > 0;

        ui::surface(ui, 18.0, egui::Margin::symmetric(10, 8), false, |ui| {
            ui.set_width(ui.available_width());
            if self.cfg.deck_count() > 1 {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Editing deck", "編集中のデッキ")).small().weak());
                    egui::ComboBox::from_id_salt("edited-deck")
                        .width(180.0)
                        .selected_text(RichText::new(self.deck_name()).strong())
                        .show_ui(ui, |ui| {
                            for i in 0..self.cfg.deck_count() {
                                let id = self.cfg.deck_id(i);
                                let title = self.cfg.deck_title(i);
                                if ui.selectable_label(id == self.deck, title).clicked() {
                                    chosen = Some(id.to_string());
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr(
                            "Only what is edited here changes. The dock keeps showing its deck.",
                            "この画面で編集するデッキだけが変わります。ドックの表示は変わりません。",
                        ));
                    for (icon, name, forward) in [
                        (glyph::LEFT, tr("Previous deck", "前のデッキ"), false),
                        (glyph::RIGHT, tr("Next deck", "次のデッキ"), true),
                    ] {
                        if glyph_button(ui, icon, name).clicked() {
                            chosen = Some(self.cfg.deck_beside(&self.deck, forward).to_string());
                        }
                    }
                    if ui
                        .button(tr("Show on dock", "ドックに表示"))
                        .on_hover_text(tr("Shows this deck in the dock", "このデッキをドックに表示します"))
                        .clicked()
                        && !self.isolated
                    {
                        crate::ipc::show_deck(&self.deck);
                    }
                });
                ui.add_space(2.0);
            }
            let view = self.view();
            let items: Vec<Item> = view.items.iter().map(|&i| self.cfg.items[i].clone()).collect();
            let (mid_start, mid_end) = scroll_bounds(&items, |it| it.kind == ItemKind::ScrollBoundary);
            // The wheel moves it sideways: with widgets it is often wider than the window.
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal()
                .id_salt("items-h-strip")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if items.is_empty() {
                        ui.allocate_ui(Vec2::new(ui.available_width(), 78.0), |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    RichText::new(tr(
                                        "No items yet. Click \"+ Add\" to add one.",
                                        "まだアイテムがありません。「＋ 追加」で追加してください。",
                                    ))
                                    .weak(),
                                );
                            });
                        });
                        return;
                    }
                    let mut dropped: Option<(RowDrag, usize)> = None;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (i, item) in items.iter().enumerate() {
                            if (i == view.head && i > 0) || (i == view.tail && i > view.head) {
                                shared_edge(ui);
                            }
                            let in_scroll = i >= mid_start && i < mid_end;
                            let index = view.items[i];
                            let resp = self.horizontal_tile(
                                ui,
                                item,
                                self.selected == Some(index),
                                RowDrag { group: None, index },
                                in_scroll,
                                scrolling,
                            );
                            if resp.clicked() {
                                self.search.clear();
                                if self.page == Page::Widgets && item.kind == ItemKind::Widget {
                                    // Its settings are here, too.
                                    self.select_widget(index);
                                } else {
                                    self.selected = Some(index);
                                    self.selected_child = None;
                                    self.page = Page::Items;
                                }
                            }
                            if self.show_selected && self.selected == Some(index) {
                                self.show_selected = false;
                                resp.scroll_to_me(None);
                            }
                            if resp.dnd_hover_payload::<RowDrag>().is_some()
                                && let Some(after) = Self::drop_after_x(ui, &resp) {
                                    Self::draw_drop_vline(ui, &resp, after);
                                }
                            if let Some(d) = resp.dnd_release_payload::<RowDrag>() {
                                let after = Self::drop_after_x(ui, &resp).unwrap_or(false);
                                dropped = Some((*d, if after { i + 1 } else { i }));
                            }
                        }
                    });
                    if let Some((d, to)) = dropped {
                        self.move_row(d, None, to);
                    }
                });

            ui.add_space(4.0);
            ui::divider(ui);
            ui.horizontal_wrapped(|ui| {
                let n = self.cfg.items.len();
                let place = self.selected_place();
                let pos = place.map_or(usize::MAX, |p| p + 1);
                ui.menu_button(tr("+ Add", "＋ 追加"), |ui| self.add_menu(ui, None, pos));
                if let Some((i, place)) = self.selected.filter(|&i| i < n).zip(place) {
                    if icon_button(ui, glyph::LEFT, "")
                        .on_hover_text(tr("Move left", "左へ移動"))
                        .clicked()
                        && place > 0
                    {
                        self.move_place(place, place - 1);
                    }
                    if icon_button(ui, glyph::RIGHT, "")
                        .on_hover_text(tr("Move right", "右へ移動"))
                        .clicked()
                    {
                        self.move_place(place, place + 2);
                    }
                    // A click on one of these two has moved the item already.
                    let i = self.selected.unwrap_or(i);
                    let can_copy =
                        self.cfg.items[i].kind != ItemKind::ScrollBoundary || boundaries < 2;
                    if ui
                        .add_enabled_ui(can_copy, |ui| {
                            icon_button(ui, glyph::COPY, "").on_hover_text(tr("Duplicate", "複製"))
                        })
                        .inner
                        .clicked()
                    {
                        let copy = self.cfg.items[i].clone();
                        self.cfg.items.insert(i + 1, copy);
                        self.selected = Some(i + 1);
                    }
                    if icon_button(ui, glyph::DELETE, "")
                        .on_hover_text(tr("Remove", "削除"))
                        .clicked()
                    {
                        self.cfg.items.remove(i);
                        let shown = self.view().items;
                        self.selected = shown.get(place).or(shown.last()).copied();
                        self.selected_child = None;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut self.cfg.behavior.lock_items, tr("Lock on dock", "ドック上でロック"))
                        .on_hover_text(tr(
                            "Prevents accidental drag-reordering or removal on the dock (hold Ctrl to bypass). Editing here still works while locked.",
                            "ドック上で誤って移動・削除しないようにします（Ctrl を押しながらなら操作できます）。この画面での編集はロック中もできます。",
                        ));
                    if scrolling {
                        ui.separator();
                        ui.label(
                            RichText::new(tr("Blue bar = scrolling range", "青い帯 = スクロールする範囲"))
                                .small()
                                .color(ui::ACCENT),
                        )
                        .on_hover_text(tr(
                            "Icons without the blue bar stay pinned to the ends. Configure under Dock -> Visible Items & Scrolling.",
                            "帯のないアイコンは端に固定され、スクロールしません。「ドック」タブの「表示する数とスクロール」で設定します。",
                        ));
                    }
                });
            });
        });
        if let Some(id) = chosen {
            self.edit_deck(&id);
        }
    }
}

/// The line between a deck's own items and those that all decks share.
fn shared_edge(ui: &mut egui::Ui) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(13.0, 78.0), Sense::hover());
    let line = egui::Stroke::new(1.0, ui.visuals().weak_text_color().gamma_multiply(0.6));
    let from = egui::pos2(rect.center().x, rect.top() + 8.0);
    let to = egui::pos2(rect.center().x, rect.bottom() - 8.0);
    ui.painter().extend(egui::Shape::dashed_line(&[from, to], line, 4.0, 4.0));
    resp.on_hover_text(tr(
        "Items beyond this line are shared by all decks",
        "この線の外側は、全デッキ共通のアイテムです",
    ));
}
