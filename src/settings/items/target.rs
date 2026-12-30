//! Editing an existing path is a registration only when the user changes it.
//! Keep partial input out of autosave; never resolve a link just for focusing it.

use eframe::egui;

use super::Place;
use crate::config::{Item, ItemKind, ShortcutMode};
use crate::i18n::tr;
use crate::settings::{SettingsApp, ui};
use crate::shortcuts;

pub(crate) struct TargetEdit {
    place: Place,
    original: Item,
    text: String,
    id: egui::Id,
}

fn replace_target(
    item: &mut Item,
    target: String,
    title: Option<String>,
    mode: ShortcutMode,
) -> Result<(), String> {
    // Only a picker supplies a suggested title. A typed path may contain a
    // variable even when the same spelling was previously picked literally.
    let literal = title.is_some() && target.contains('%');
    if item.target == target && item.literal_target == literal {
        return Ok(());
    }
    let mut candidate = item.clone();
    candidate.target = target;
    candidate.literal_target = literal;
    candidate.shortcut_note.clear();
    if let Some(title) = title
        && (candidate.title.trim().is_empty()
            || crate::i18n::is_text(candidate.title.trim(), "New Item", "新しいアイテム"))
    {
        candidate.title = title;
    }
    *item = shortcuts::register(candidate, mode)?;
    Ok(())
}

impl SettingsApp {
    pub(crate) fn finish_target_edit(&mut self, ctx: &egui::Context) {
        let Some(edit) = &self.target_edit else {
            return;
        };
        let closing = ctx.input(|i| i.viewport().close_requested());
        if !closing && ctx.memory(|mem| mem.has_focus(edit.id)) {
            return;
        }
        let Some(edit) = self.target_edit.take() else {
            return;
        };
        let slot = match edit.place {
            Place::Dock(i) => self.cfg.items.get_mut(i),
            Place::Child(i, k) => self
                .cfg
                .items
                .get_mut(i)
                .and_then(|g| g.children.get_mut(k)),
            Place::Draft => None,
        };
        let Some(item) = slot.filter(|it| **it == edit.original) else {
            self.set_status(tr(
                "Item changed. Edit the target again.",
                "アイテムが変更されました。リンク先を再入力してください。",
            ));
            return;
        };
        if let Err(reason) = replace_target(item, edit.text, None, self.cfg.settings.shortcut_mode)
        {
            self.set_status(reason);
            if closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
    }

    pub(super) fn target_input(&mut self, ui: &mut egui::Ui, item: &mut Item, place: Place) {
        let mut text = self
            .target_edit
            .as_ref()
            .filter(|edit| edit.place == place && edit.original == *item)
            .map_or_else(|| item.target.clone(), |edit| edit.text.clone());
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id_salt(("shortcut-target", place.salt()))
                .font(egui::TextStyle::Monospace)
                .desired_width(ui::fit(ui, 340.0, 0.0))
                .hint_text(egui::RichText::new("C:\\Program Files\\...").monospace()),
        );
        if response.changed() {
            if place == Place::Draft {
                item.target = text;
                item.literal_target = false;
                item.shortcut_note.clear();
            } else {
                self.target_edit = Some(TargetEdit {
                    place,
                    original: item.clone(),
                    text,
                    id: response.id,
                });
            }
        }
        if response.lost_focus()
            && let Some(edit) = self.target_edit.take_if(|edit| edit.id == response.id)
            && edit.original == *item
            && let Err(reason) =
                replace_target(item, edit.text, None, self.cfg.settings.shortcut_mode)
        {
            self.set_status(reason);
        }
    }

    pub(super) fn choose_target(&mut self, item: &mut Item, place: Place, picked: Item) {
        let mode = if place == Place::Draft {
            // The draft registers the completed item when the user presses Add.
            ShortcutMode::Reference
        } else {
            self.cfg.settings.shortcut_mode
        };
        if let Err(reason) = replace_target(item, picked.target, Some(picked.title), mode) {
            self.set_status(reason);
        }
    }

    pub(super) fn shortcut_details(&mut self, ui: &mut egui::Ui, item: &mut Item) {
        if shortcuts::is_shortcut(item) {
            let label = tr(
                "Resolve Shortcut Target",
                "ショートカットの参照先を直接登録",
            );
            ui::row(ui, label, "", |ui| {
                if ui.button(tr("Resolve now", "直接登録する")).clicked() {
                    match shortcuts::register(item.clone(), ShortcutMode::Resolve) {
                        Ok(resolved) => *item = resolved,
                        Err(reason) => self.set_status(reason),
                    }
                }
                if !item.shortcut_note.is_empty() {
                    ui.add(egui::Label::new(&item.shortcut_note).wrap());
                }
            });
        }
        if item.kind == ItemKind::Shortcut {
            ui::row(ui, tr("Description", "説明"), "", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut item.description)
                        .desired_width(ui::fit(ui, 340.0, 0.0)),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_and_manual_entry_distinguish_the_same_percent_path() {
        let mut item = Item::shortcut("custom", "old.lnk");
        let path = r"C:\Tools\%OS%.lnk";
        replace_target(
            &mut item,
            path.into(),
            Some("picked".into()),
            ShortcutMode::Reference,
        )
        .unwrap();
        assert!(item.literal_target);
        assert_eq!(crate::util::item_target(&item), path);
        replace_target(&mut item, path.into(), None, ShortcutMode::Reference).unwrap();
        assert!(!item.literal_target);
        assert_eq!(
            crate::util::item_target(&item),
            crate::util::expand_env(path)
        );
    }

    #[test]
    fn unchanged_target_and_failed_resolution_keep_the_original_item() {
        let mut item = Item::shortcut("Custom", "old.lnk");
        item.shortcut_note = "Managed copy".into();
        item.args = "saved".into();
        let original = item.clone();
        replace_target(&mut item, "old.lnk".into(), None, ShortcutMode::Resolve).unwrap();
        assert_eq!(item, original);
        let missing = std::env::temp_dir().join(format!("gd-missing-{}.lnk", std::process::id()));
        assert!(
            replace_target(
                &mut item,
                missing.to_string_lossy().into_owned(),
                Some("New".into()),
                ShortcutMode::Resolve
            )
            .is_err()
        );
        assert_eq!(item, original);
        replace_target(
            &mut item,
            "next.lnk".into(),
            Some("New".into()),
            ShortcutMode::Reference,
        )
        .unwrap();
        assert_eq!(item.target, "next.lnk");
        assert_eq!(item.title, original.title);
        assert_eq!(item.args, original.args);
        assert!(item.shortcut_note.is_empty());
    }
}
