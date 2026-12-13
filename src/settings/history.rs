//! A one-shot view of the five existing rotation slots. No directory watcher.
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use super::{SettingsApp, ui};
use crate::i18n::tr;

// ISO dates keep the time zone explicit and match the UTC rotation boundary.
fn utc(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let mut days = seconds / 86400;
    for year in 1970..=9999 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let year_days = if leap { 366 } else { 365 };
        if days >= year_days {
            days -= year_days;
            continue;
        }
        let feb = if leap { 29 } else { 28 };
        for (i, count) in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
            .into_iter()
            .enumerate()
        {
            if days < count {
                return Some(format!(
                    "{year}-{:02}-{:02} {:02}:{:02} UTC",
                    i + 1,
                    days + 1,
                    seconds / 3600 % 24,
                    seconds / 60 % 60
                ));
            }
            days -= count;
        }
    }
    None
}

impl SettingsApp {
    pub(super) fn history_dialog(&mut self, ctx: &egui::Context) {
        let Some(rows) = &self.history else { return };
        let mut restore = None;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::unique("backup-history"))
            .frame(ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 60.0).clamp(240.0, 530.0));
                ui.heading(tr("Automatic backups", "自動履歴"));
                ui.label(tr(
                    "Restore replaces all settings and saves the current file as .bak. Only restore trusted backups: they may contain commands and URLs.",
                    "復元すると現在のファイルを .bak に退避し、設定全体を置き換えます。コマンドや URL を含むため、信頼できる履歴だけを復元してください。",
                ));
                if rows.is_empty() {
                    ui.label(tr("No automatic backups.", "自動履歴がありません。"));
                }
                egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.5).show(ui, |ui| {
                    for (i, row) in rows.iter().enumerate() {
                        ui.separator();
                        let name = row.source.file_name().unwrap_or_default().to_string_lossy();
                        let kind = match row.source.extension().and_then(|e| e.to_str()) {
                            Some("pending") => tr("Staged", "確定待ち"),
                            Some("previous") => tr("Previous", "直前"),
                            _ => tr("Daily", "日次"),
                        };
                        ui.strong(format!("{kind}  ·  {name}"));
                        let modified = row.modified.and_then(utc).unwrap_or_default();
                        ui.small(format!("{modified}  ·  {} B", row.bytes));
                        let Some((count, size)) = row.summary else {
                            ui.label(tr("Unreadable or invalid", "読み込み不可または形式不正"));
                            continue;
                        };
                        ui.horizontal_wrapped(|ui| {
                            if row.candidate.is_none() {
                                ui.label(tr("Identical to current file", "現在のファイルと同一"));
                                return;
                            }
                            ui.label(format!(
                                "{} {} → {count}   /   {} {} → {size} px",
                                tr("Dock items", "ドック登録数"), self.saved.items.len(),
                                tr("Icon size", "アイコンサイズ"), self.saved.icons.size,
                            ));
                            if ui.add_enabled(self.cfg == self.saved, egui::Button::new(tr(
                                "Back up and restore", "退避して復元",
                            ))).clicked() {
                                restore = Some(i);
                            }
                        });
                    }
                });
                cancel = ui.button(tr("Cancel", "キャンセル")).clicked();
            });
        if cancel || response.should_close() {
            self.history = None;
        } else if let Some(index) = restore
            && let Some(candidate) = self
                .history
                .take()
                .and_then(|mut rows| rows[index].candidate.take())
        {
            match self.config_file.restore(candidate) {
                Ok(cfg) => {
                    self.accept_file(cfg);
                    self.set_status(tr("Settings restored.", "設定を復元しました。"));
                }
                Err(e) => self.set_status(format!(
                    "{}: {e}",
                    tr(
                        "Restore cancelled. Reopen history",
                        "復元を中止しました。履歴を開き直してください",
                    )
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn history_dates_use_utc_including_leap_days() {
        for (seconds, expected) in [
            (0, "1970-01-01 00:00 UTC"),
            (951782400, "2000-02-29 00:00 UTC"),
            (4107542400, "2100-03-01 00:00 UTC"),
        ] {
            assert_eq!(
                utc(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap(),
                expected
            );
        }
    }
}
