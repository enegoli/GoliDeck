//! Opt-in, local and deliberately independent of log text or serialized settings.
use std::fmt::Write;

use eframe::egui;

use super::SettingsApp;
use crate::config::Config;
use crate::i18n::tr;
use crate::monitors::Monitor;

fn report(cfg: &Config, monitors: &[Monitor], blocked: bool, pending: bool, dock: bool) -> String {
    let mut text = format!(
        "GoliDeck {} ({}, {}, debug_assertions={})\n\
         Dock detected: {dock}; saving blocked: {blocked}; unsaved edits: {pending}\n\
         Settings view: edge={:?}; icon={}px; zoom={}px; lightweight={}; auto_hide={}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(debug_assertions),
        cfg.position.edge,
        cfg.icons.size,
        cfg.icons.zoom_size,
        cfg.effects.lightweight,
        cfg.behavior.auto_hide,
    );
    for (i, m) in monitors.iter().enumerate() {
        let _ = writeln!(
            text,
            "Monitor {}: {}x{}, {} DPI, primary={}",
            i + 1,
            m.bounds.right - m.bounds.left,
            m.bounds.bottom - m.bounds.top,
            m.dpi,
            m.primary,
        );
    }
    text
}

impl SettingsApp {
    pub(super) fn diagnostic_controls(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(tr("Preview diagnostics", "診断情報を確認"))
            .clicked()
        {
            self.diagnostics = Some(report(
                &self.cfg,
                &crate::monitors::enumerate(),
                self.config_file.blocked(),
                self.cfg != self.saved,
                self.dock_running,
            ));
        }
        if let Some(text) = &self.diagnostics {
            ui.label(tr(
                "Snapshot only. Review before sharing. Nothing is sent.",
                "取得時点の情報です。共有前に内容を確認してください。自動送信はしません。",
            ));
            ui.monospace(text);
            if ui
                .button(tr("Copy diagnostics", "診断情報をコピー"))
                .clicked()
            {
                ui.ctx().copy_text(text.clone());
            }
            if ui.button(tr("Dismiss", "閉じる")).clicked() {
                self.diagnostics = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Item;

    #[test]
    fn private_fields_do_not_change_diagnostic_output() {
        let mut cfg = Config::default();
        let before = report(&cfg, &[], false, true, true);
        cfg.position.monitor_name = "personal display".into();
        cfg.behavior.fullscreen_monitor = "personal display".into();
        cfg.style.skin = "private skin".into();
        let mut item = Item::web("private", "https://example.org/private");
        item.args = "private args".into();
        item.icon = r"C:\private\icon.png".into();
        cfg.items.push(item);
        assert_eq!(report(&cfg, &[], false, true, true), before);
        assert_ne!(report(&cfg, &[], true, true, true), before);
    }
}
