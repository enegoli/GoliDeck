//! File registration and opt-in conversion of existing shortcuts. Workers never
//! mutate the editor or advance the settings window's on-disk snapshot.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

use eframe::egui;

use super::{Page, SettingsApp, ui};
use crate::config::{
    Config, ConfigFile, DeckView, Item, ItemKind, Replacement, SaveError, ShortcutMode,
};
use crate::dock::{dragdrop::Dropped, item_from_dropped};
use crate::i18n::tr;
use crate::rdimport::{self, ImportReport};
use crate::shortcuts::{self, Preview};

#[cfg(test)]
mod tests;

pub(super) struct ShortcutJob {
    base: Config,
    stage: Stage,
}

enum Stage {
    Import {
        worker: JoinHandle<Result<(Config, ImportReport), String>>,
        original: Replacement,
    },
    Register {
        worker: JoinHandle<Result<Vec<Item>, String>>,
        // Dropping the dialog stops the worker before the next file.
        _active: Arc<()>,
        group: Option<usize>,
        pos: usize,
    },
    Scan(JoinHandle<Preview>),
    Review(Preview),
}

fn register_files(
    files: impl IntoIterator<Item = PathBuf>,
    mode: ShortcutMode,
) -> Result<Vec<Item>, String> {
    files
        .into_iter()
        .map(|file| {
            let raw = item_from_dropped(&Dropped::file(&file.to_string_lossy()));
            shortcuts::register(raw, mode)
        })
        .collect()
}

/// A group and the place in it, or the place in the edited deck.
fn drop_destination(items: &[Item], view: &DeckView, selection: Option<usize>) -> (Option<usize>, usize) {
    let Some((i, place)) = selection.and_then(|i| Some((i, view.place_of(i)?))) else {
        return (None, view.tail);
    };
    if items[i].kind == ItemKind::Group {
        (Some(i), items[i].children.len())
    } else {
        (None, place + 1)
    }
}

// Do not put proposed items in cfg, even temporarily: sync() and on_exit()
// would otherwise be able to publish them after a failed backup or save.
fn commit_conversion(
    file: &mut ConfigFile,
    base: &Config,
    current: &Config,
    items: Vec<Item>,
) -> Result<(Config, PathBuf), SaveError> {
    if base != current || file.blocked() {
        return Err(SaveError::Conflict);
    }
    let mut edit = base.clone();
    edit.items = items;
    let backup = file.backup()?;
    shortcuts::preserve_preview_icons(&base.items, &mut edit.items);
    let saved = file.save(&base.clone().sanitized(), &edit.sanitized())?;
    Ok((saved, backup))
}

impl SettingsApp {
    pub(super) fn start_import(&mut self, original: Replacement) {
        let mode = self.cfg.settings.shortcut_mode;
        match Builder::new().spawn(move || rdimport::import(mode)) {
            Ok(worker) => {
                self.shortcut_job = Some(ShortcutJob {
                    base: self.cfg.clone(),
                    stage: Stage::Import { worker, original },
                })
            }
            Err(e) => self.set_status(format!("RocketDock: {e}")),
        }
    }

    fn finish_import(&mut self, original: Replacement, mut cfg: Config, report: ImportReport) {
        cfg.settings.language = self.cfg.settings.language;
        // Recheck the exact bytes from before the confirmation dialog. Publish
        // neither the preview nor the autosave candidate until replacement succeeds.
        if let Err(e) = self.config_file.replace_confirmed(&cfg, &original) {
            self.set_status(format!(
                "{}: {e}",
                tr(
                    "Backup or save failed. Import cancelled",
                    "退避または保存に失敗したため、取り込みを中止しました",
                )
            ));
            return;
        }
        self.accept_file(cfg);
        self.refresh_skins(true);
        self.thumbs.clear();
        self.select_first();
        let ImportReport {
            items,
            skins,
            skipped_docklets,
        } = report;
        let message = if crate::i18n::is_ja() {
            format!(
                "{items} 個のアイテムと {skins} 個のスキンを取り込みました。対象外のドックレット: {skipped_docklets} 個。"
            )
        } else {
            format!(
                "Imported {items} item(s) and {skins} skin(s). Skipped {skipped_docklets} docklet(s)."
            )
        };
        self.set_status(message);
    }

    pub(super) fn register_files(&mut self, files: Vec<PathBuf>, group: Option<usize>, pos: usize) {
        if files.is_empty() || self.shortcut_job.is_some() || self.config_file.blocked() {
            return;
        }
        let mode = self.cfg.settings.shortcut_mode;
        let active = Arc::new(());
        let dialog = Arc::downgrade(&active);
        match Builder::new().spawn(move || {
            register_files(
                files.into_iter().take_while(|_| dialog.strong_count() > 0),
                mode,
            )
        }) {
            Ok(worker) => {
                self.shortcut_job = Some(ShortcutJob {
                    base: self.cfg.clone(),
                    stage: Stage::Register {
                        worker,
                        _active: active,
                        group,
                        pos,
                    },
                });
            }
            Err(e) => self.set_status(format!(
                "{}: {e}",
                tr("Cannot add files", "ファイルを追加できません")
            )),
        }
    }

    fn file_destination(&self) -> Option<(Option<usize>, usize)> {
        if self.draft.is_some()
            || self.icon_picker.is_some()
            || self.app_picker.is_some()
            || self.confirm.is_some()
            || self.history.is_some()
            || self.shortcut_job.is_some()
        {
            return None;
        }
        let selection = self
            .selected
            .filter(|_| self.page == Page::Items && self.search.trim().is_empty());
        Some(drop_destination(&self.cfg.items, &self.view(), selection))
    }

    pub(super) fn file_drop_hint(&self) -> &'static str {
        match self.file_destination() {
            None => tr(
                "Close the dialog before dropping files.",
                "ダイアログを閉じてからドロップしてください。",
            ),
            Some((Some(_), _)) => tr(
                "Drop to add to the selected group.",
                "ドロップすると選択中のグループに追加します。",
            ),
            Some((None, _)) => tr(
                "Drop to add to the dock.",
                "ドロップするとドックに追加します。",
            ),
        }
    }

    pub(super) fn settings_file_drop(&mut self, ctx: &egui::Context) {
        let files = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        if files.is_empty() {
            return;
        }
        let Some((group, pos)) = self.file_destination() else {
            self.set_status(self.file_drop_hint());
            return;
        };
        self.register_files(
            files.iter().map(|f| f.path().to_owned()).collect(),
            group,
            pos,
        );
    }

    pub(super) fn start_shortcut_preview(&mut self) {
        let items = self.cfg.items.clone();
        match Builder::new().spawn(move || shortcuts::preview(items)) {
            Ok(worker) => {
                self.shortcut_job = Some(ShortcutJob {
                    base: self.cfg.clone(),
                    stage: Stage::Scan(worker),
                });
            }
            Err(e) => self.set_status(format!(
                "{}: {e}",
                tr("Cannot preview shortcuts", "プレビューを開始できません")
            )),
        }
    }

    pub(super) fn shortcut_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut job) = self.shortcut_job.take() else {
            return;
        };
        if job.base != self.cfg || self.confirm.is_some() || self.config_file.blocked() {
            self.set_status(tr(
                "Settings changed or are unavailable. Please try again.",
                "設定が変更されたか読み込めません。もう一度お試しください。",
            ));
            return;
        }
        let failed = tr(
            "Shortcut processing failed.",
            "ショートカットを処理できませんでした。",
        );
        match job.stage {
            Stage::Import { worker, original } if worker.is_finished() => {
                match worker.join() {
                    Ok(Ok((cfg, report))) => self.finish_import(original, cfg, report),
                    Ok(Err(e)) => self.set_status(e),
                    Err(_) => self.set_status(failed),
                }
                ctx.request_repaint();
                return;
            }
            Stage::Register {
                worker, group, pos, ..
            } if worker.is_finished() => {
                match worker.join() {
                    Ok(Ok(items)) => self.add_items(items, group, pos),
                    Ok(Err(e)) => self.set_status(format!("{failed} {e}")),
                    Err(_) => self.set_status(failed),
                }
                ctx.request_repaint();
                return;
            }
            Stage::Scan(worker) if worker.is_finished() => {
                let Ok(preview) = worker.join() else {
                    self.set_status(failed);
                    return;
                };
                job.stage = Stage::Review(preview);
            }
            _ => {}
        }
        let mut convert = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("shortcut-job"))
            .frame(ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                if let Stage::Review(preview) = &job.stage {
                    ui.set_width((ctx.content_rect().width() - 72.0).clamp(240.0, 740.0));
                    ui.heading(tr("Shortcut conversion preview", "ショートカット一括変換のプレビュー"));
                    ui.label(format!(
                        "{} {}   ·   {} {}   ·   {} {}   ·   {} {}",
                        tr("Total (including groups):", "対象（グループ内含む）:"), preview.total,
                        tr("Convert:", "変換:"), preview.converted,
                        tr("Special:", "特殊:"), preview.special,
                        tr("Broken:", "リンク切れ:"), preview.broken,
                    ));
                    ui.label(tr(
                        "Check targets and arguments before converting. A .bak copy of config.toml will be saved first.",
                        "変換前に参照先と引数をご確認ください。実行時は最初に config.toml を .bak に退避します。",
                    ));
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.5).show(ui, |ui| {
                        for line in &preview.lines {
                            ui.separator();
                            ui.add(egui::Label::new(egui::RichText::new(line).monospace()).wrap());
                        }
                    });
                    convert = ui.add_enabled(
                        preview.converted > 0 && self.saved == job.base,
                        egui::Button::new(tr("Back up and convert", "退避して一括変換")),
                    ).clicked();
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if matches!(job.stage, Stage::Import { .. }) {
                            tr("Importing RocketDock settings...", "RocketDock の設定を取り込んでいます...")
                        } else if matches!(job.stage, Stage::Scan(_)) {
                            tr("Checking shortcuts...", "ショートカットを確認しています...")
                        } else {
                            tr("Adding files...", "ファイルを追加しています...")
                        });
                    });
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
                if !matches!(job.stage, Stage::Import { .. }) {
                    cancel = ui.button(tr("Cancel", "キャンセル")).clicked();
                }
            });
        if cancel || (modal.should_close() && !matches!(job.stage, Stage::Import { .. })) {
            return;
        }
        if convert && let Stage::Review(preview) = job.stage {
            match commit_conversion(&mut self.config_file, &job.base, &self.cfg, preview.items) {
                Ok((saved, backup)) => {
                    self.accept_file(saved);
                    self.thumbs.clear();
                    self.set_status(format!(
                        "{} {}",
                        tr("Converted. Backup:", "変換しました。退避先:"),
                        backup.display()
                    ));
                }
                Err(SaveError::Conflict) => self.set_status(tr(
                    "Settings changed. Conversion cancelled. Preview again.",
                    "設定が変更されたため変換を中止しました。再度プレビューしてください。",
                )),
                Err(SaveError::Io(e)) => self.set_status(format!(
                    "{}: {e}",
                    tr(
                        "Backup or save failed. Conversion cancelled",
                        "退避または保存に失敗したため、変換を中止しました",
                    )
                )),
            }
        } else {
            self.shortcut_job = Some(job);
        }
    }
}
