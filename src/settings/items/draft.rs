//! Async web-page metadata fetcher, place storeback, and the new-item modal dialog.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use egui::{RichText, Vec2};

use super::Place;
use crate::config::{Item, ItemKind, is_web_url};
use crate::settings::ui::dialog_frame;
use crate::settings::{Draft, SettingsApp};
use crate::web::PageInfo;

/// Fetches page titles and site icons for web items on a worker thread.
pub struct WebFetcher {
    tx: Sender<PageInfo>,
    rx: Receiver<PageInfo>,
    pending: HashSet<String>,
}

impl WebFetcher {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        WebFetcher {
            tx,
            rx,
            pending: HashSet::new(),
        }
    }

    pub fn busy(&self, url: &str) -> bool {
        self.pending.contains(url.trim())
    }

    pub fn request(&mut self, ctx: &egui::Context, url: &str) {
        let url = url.trim().to_string();
        if url.is_empty() || !self.pending.insert(url.clone()) {
            return;
        }
        crate::web::forget(&url);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        crate::web::spawn_fetch(vec![url], move |info| {
            let _ = tx.send(info);
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) -> Vec<PageInfo> {
        let mut out = Vec::new();
        while let Ok(info) = self.rx.try_recv() {
            self.pending.remove(&info.url);
            out.push(info);
        }
        out
    }
}

impl SettingsApp {
    /// Takes in finished page fetches: titles of new web items and their site icons.
    pub(super) fn poll_web(&mut self) {
        for info in self.web.poll() {
            self.thumbs.forget(&info.url);
            let apply = |it: &mut Item| {
                if it.kind == ItemKind::Web && it.target.trim() == info.url
                    && let Some(t) = &info.title {
                        it.title = t.clone();
                    }
            };
            if let Some(d) = &mut self.draft {
                apply(&mut d.item);
            }
            for it in &mut self.cfg.items {
                apply(it);
                it.children.iter_mut().for_each(apply);
            }
            if info.title.is_none() && info.icon.is_none() {
                self.set_status(crate::i18n::tr(
                    "Could not fetch page title or icon.",
                    "ページの情報を取得できませんでした。",
                ));
            }
        }
    }

    /// Writes the edited copy of an item back to where it lives.
    pub(super) fn store_place(&mut self, place: Place, item: &Item) {
        match place {
            Place::Dock(i) => {
                if let Some(slot) = self.cfg.items.get_mut(i) {
                    *slot = item.clone();
                }
            }
            Place::Child(i, k) => {
                if let Some(slot) = self
                    .cfg
                    .items
                    .get_mut(i)
                    .and_then(|it| it.children.get_mut(k))
                {
                    *slot = item.clone();
                }
            }
            Place::Draft => {
                if let Some(d) = &mut self.draft {
                    d.item = item.clone();
                }
            }
        }
    }

    pub(crate) fn draft_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.draft.take() else {
            return;
        };
        let mut add = false;
        let mut cancel = false;
        let resp = egui::Modal::new(egui::Id::unique("golideck-new-item"))
            .frame(dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(620.0);
                let what = match draft.item.kind {
                    ItemKind::Web => crate::i18n::tr("Add Web Page", "Web ページを追加"),
                    ItemKind::Command => crate::i18n::tr("Add Command", "コマンドを追加"),
                    _ => crate::i18n::tr("Add Item", "アイテムを追加"),
                };
                ui.label(RichText::new(what).size(18.0).strong());
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .show(ui, |ui| {
                        let kinds: &[ItemKind] = if draft.group.is_some() {
                            &ItemKind::IN_GROUP
                        } else {
                            &ItemKind::ALL
                        };
                        let mut item = draft.item.clone();
                        self.item_editor(ui, ctx, &mut item, Place::Draft, kinds, false);
                        draft.item = item;
                    });
                ui.add_space(6.0);
                let ready = match draft.item.kind {
                    ItemKind::Web => is_web_url(draft.item.target.trim()),
                    ItemKind::Command | ItemKind::Shortcut => !draft.item.target.trim().is_empty(),
                    _ => true,
                };
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new(RichText::new(crate::i18n::tr("Add", "追加")).strong())
                                .min_size(Vec2::new(90.0, 28.0)),
                        )
                        .clicked()
                    {
                        add = true;
                    }
                    if ui.button(crate::i18n::tr("Cancel", "キャンセル")).clicked() {
                        cancel = true;
                    }
                });
            });
        if add {
            let url = draft.item.target.trim().to_string();
            if draft.item.kind == ItemKind::Web {
                draft.item.target = url.clone();
                if draft.item.title.trim().is_empty() && !self.web.busy(&url) {
                    self.web.request(ctx, &url);
                }
            }
            if draft.item.kind == ItemKind::Command && draft.item.title.trim().is_empty() {
                draft.item.title = draft.item.target.trim().to_string();
            }
            let Draft { item, pos, group } = draft;
            self.add_items(vec![item], group, pos);
            return;
        }
        if cancel || (resp.should_close() && self.icon_picker.is_none()) {
            return;
        }
        if self.draft.is_none() {
            self.draft = Some(draft);
        }
    }
}
