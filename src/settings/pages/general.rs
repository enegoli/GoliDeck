//! The "General" tab: settings-window appearance, language, autostart, performance,
//! files/import, and licenses.

use std::path::PathBuf;
use std::sync::OnceLock;

use eframe::egui;
use egui::{Color32, RichText};

use crate::config::{LanguageMode, ShortcutMode, ThemeMode};
use crate::i18n::tr;
use crate::settings::ui::{self, card, glyph, hint, icon_button, row, segments, toggle_row};
use crate::settings::{Confirm, SettingsApp};

fn bundled_license_files() -> &'static (Option<PathBuf>, Option<PathBuf>) {
    static FILES: OnceLock<(Option<PathBuf>, Option<PathBuf>)> = OnceLock::new();
    FILES.get_or_init(|| {
        let dir = crate::paths::exe_dir();
        let license = ["LICENSE.txt", "LICENSE"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|p| p.is_file());
        let third_party = Some(dir.join("THIRD-PARTY-LICENSES.txt")).filter(|p| p.is_file());
        (license, third_party)
    })
}

impl SettingsApp {
    pub(crate) fn general_page(&mut self, ui: &mut egui::Ui) {
        ui::columns(ui, self.wide, |ui, col| {
            if col == 0 {
                self.settings_window_card(ui);
                self.startup_card(ui);
                card(ui, tr("Performance", "パフォーマンス"), |ui| {
                    toggle_row(
                        ui,
                        tr("Lightweight Mode", "軽量モード"),
                        tr(
                            "Disables glow, reflections, background blur, shadows, and add/reorder animations to reduce resource usage.",
                            "グロー・反射・背景のぼかし・影・追加や並べ替えのアニメーションを止めて、負荷を下げます。",
                        ),
                        &mut self.cfg.effects.lightweight,
                    );
                });
            } else {
                self.shortcuts_card(ui);
                self.files_card(ui);
                self.license_card(ui);
            }
        });
    }

    fn settings_window_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Settings Window", "設定画面"), |ui| {
            row(
                ui,
                tr("Language", "言語"),
                tr(
                    "\"Match Windows\" uses Japanese on Japanese Windows and English otherwise.",
                    "「Windows に合わせる」は Windows の表示言語に合わせて英語／日本語を切り替えます。",
                ),
                |ui| {
                    segments(
                        ui,
                        &mut self.cfg.settings.language,
                        &LanguageMode::ALL,
                        LanguageMode::label,
                    );
                },
            );
            row(ui, tr("Settings theme", "設定画面のテーマ"), "", |ui| {
                segments(
                    ui,
                    &mut self.cfg.settings.theme,
                    &ThemeMode::ALL,
                    ThemeMode::label,
                );
            });
            let can = self.transparent_window;
            let why = if can {
                tr(
                    "Makes the settings window translucent with a blurred desktop backdrop behind it.",
                    "設定画面のウィンドウを半透明にして、後ろのデスクトップをぼかして透かします。",
                )
            } else {
                tr("Available on Windows 11 (22H2 or later).", "Windows 11（22H2 以降）で使えます。")
            };
            ui.add_enabled_ui(can, |ui| {
                toggle_row(
                    ui,
                    tr("Translucent window (glass effect)", "背景を透過する（ガラス効果）"),
                    why,
                    &mut self.cfg.settings.glass,
                );
            });
        });
    }

    fn startup_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Startup", "起動"), |ui| {
            let mut auto = self.autostart;
            if toggle_row(
                ui,
                tr("Start with Windows", "Windows の起動時に起動"),
                "",
                &mut auto,
            ) {
                match crate::autostart::set_enabled(auto) {
                    Ok(()) => self.autostart = crate::autostart::is_enabled(),
                    Err(e) => self.set_status(e),
                }
            }
            if self.rocketdock_autostart {
                ui.label(
                    RichText::new(tr(
                        "RocketDock is also set to run at startup. Consider disabling RocketDock's startup entry so both docks do not appear together.",
                        "RocketDock もスタートアップに登録されています。二重に表示されないよう、RocketDock 側の自動起動は止めておくことをおすすめします。",
                    ))
                    .color(Color32::from_rgb(220, 160, 60)),
                );
            }
            row(ui, tr("Dock", "ドック"), "", |ui| {
                if self.dock_running {
                    ui.label(tr("Running", "起動中"));
                } else {
                    ui.horizontal(|ui| {
                        ui.label(tr("Stopped", "停止中"));
                        if ui.button(tr("Start Dock", "ドックを起動")).clicked() {
                            crate::ipc::start_dock();
                            self.set_status(tr("Started the dock.", "ドックを起動しました。"));
                        }
                    });
                }
            });
        });
    }

    fn shortcuts_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Shortcuts (.lnk, .url)", "ショートカット（.lnk、.url）"), |ui| {
            row(
                ui,
                tr("Automatic Shortcut Resolution", "ショートカットの自動解決"),
                tr("New registrations only.", "新規登録時のみ適用します。"),
                |ui| {
                    ui::combo(
                        ui,
                        "shortcut-mode",
                        &mut self.cfg.settings.shortcut_mode,
                        &ShortcutMode::ALL,
                        ShortcutMode::label,
                    );
                    hint(ui, tr(
                        "Automatic registers the target directly when possible. For special shortcuts it tries to save a copy, then falls back to the original. Existing items stay unchanged.",
                        "自動判定では参照先を直接登録します。特殊なショートカットはコピーし、コピーできない場合は元のファイルを参照します。既存の登録は変わりません。",
                    ));
                },
            );
            row(
                ui,
                tr("Convert existing shortcuts", "既存ショートカットの一括変換"),
                tr("Includes group items.", "グループ内も対象です。"),
                |ui| {
                    let ready = self.cfg == self.saved && !self.config_file.blocked() && self.shortcut_job.is_none();
                    if ui.add_enabled(ready, egui::Button::new(tr(
                        "Preview conversion...", "変換内容をプレビュー...",
                    ))).clicked() {
                        self.start_shortcut_preview();
                    }
                },
            );
        });
    }

    fn files_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Migration & Config Files", "移行と設定ファイル"), |ui| {
            row(
                ui,
                tr("Import from RocketDock", "RocketDock から移行"),
                tr(
                    "Imports items, icons, skins, and settings from RocketDock (replaces current settings).",
                    "アイテム・アイコン・スキン・各種設定を取り込みます（現在の設定は置き換えられます）。",
                ),
                |ui| {
                    ui.add_enabled_ui(self.cfg == self.saved && crate::rdimport::available(), |ui| {
                        if ui
                            .button(tr("Import RocketDock Settings...", "RocketDock の設定を取り込む..."))
                            .clicked()
                        {
                            self.confirm = Some(Confirm::Import);
                        }
                    });
                    if !crate::rdimport::available() {
                        ui.label(
                            RichText::new(tr(
                                "No RocketDock settings found.",
                                "RocketDock の設定が見つかりません。",
                            ))
                            .small()
                            .weak(),
                        );
                    }
                },
            );
            ui::divider(ui);
            let location = if crate::i18n::is_ja() {
                format!("場所: {}", crate::paths::config_path().display())
            } else {
                format!("Location: {}", crate::paths::config_path().display())
            };
            row(ui, tr("Config file", "設定ファイル"), &location, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if icon_button(
                        ui,
                        glyph::FOLDER,
                        tr("Open Config Folder", "設定フォルダを開く"),
                    )
                    .clicked()
                    {
                        crate::dock::launch::open_path(
                            &crate::paths::data_dir().to_string_lossy(),
                        );
                    }
                    if icon_button(
                        ui,
                        glyph::RESET,
                        tr("Reset All to Defaults...", "すべて初期設定に戻す..."),
                    )
                    .clicked()
                    {
                        self.confirm = Some(Confirm::ResetAll);
                    }
                });
            });
            ui.add_enabled_ui(self.cfg == self.saved, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Back up saved settings", "保存済みの設定を退避")).clicked() {
                        match self.config_file.backup() {
                            Ok(path) => self.set_status(format!("{} {}", tr("Backup:", "退避先:"), path.display())),
                            Err(e) => self.set_status(format!("{}: {e}", tr("Backup failed", "退避できませんでした"))),
                        }
                    }
                    if ui.button(tr("Restore previous settings...", "直前の設定を復元...")).clicked() {
                        match crate::dock::offer_restore(&mut self.config_file) {
                            Ok(Some(cfg)) => {
                                self.accept_file(cfg);
                                self.set_status(tr("Settings restored.", "設定を復元しました。"));
                            }
                            Ok(None) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.set_status(tr(
                                "No previous settings available. Browse automatic backups to check older copies.",
                                "直前の設定を特定できません。「自動履歴から選ぶ」で過去の履歴を確認してください。",
                            )),
                            Err(e) => self.set_status(format!("{}: {e}", tr("Restore cancelled", "復元を中止しました"))),
                        }
                    }
                    if ui.button(tr("Browse automatic backups...", "自動履歴から選ぶ...")).clicked() {
                        match self.config_file.history() {
                            Ok(rows) => self.history = Some(rows),
                            Err(e) => self.set_status(format!("{}: {e}", tr(
                                "Cannot open history. Check the current file",
                                "履歴を開けません。現在の設定ファイルを確認してください",
                            ))),
                        }
                    }
                });
            });
        });
    }

    fn license_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Licenses", "ライセンス"), |ui| {
            ui.label(format!(
                "GoliDeck {} — MIT License",
                env!("CARGO_PKG_VERSION")
            ));
            if ui.button(tr("View official releases", "公式のリリース一覧を開く")).clicked() {
                crate::dock::launch::open_path("https://github.com/enegoli/GoliDeck/releases");
            }
            self.diagnostic_controls(ui);
            hint(ui, "Copyright (c) 2026 enegolin");
            let (license_file, third_party_file) = bundled_license_files();
            if license_file.is_some() || third_party_file.is_some() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(path) = license_file
                        && icon_button(
                            ui,
                            glyph::DOCUMENT,
                            tr("License (MIT)", "ライセンス (MIT)"),
                        )
                        .clicked()
                    {
                        crate::dock::launch::open_path(&path.to_string_lossy());
                    }
                    if let Some(path) = third_party_file
                        && icon_button(
                            ui,
                            glyph::DOCUMENT,
                            tr("Third-Party Licenses", "サードパーティライセンス"),
                        )
                        .clicked()
                    {
                        crate::dock::launch::open_path(&path.to_string_lossy());
                    }
                });
            }
            ui::divider(ui);
            ui.label(tr(
                "Icons from the icon library are fetched via the Iconify API and used under each icon set's license:",
                "アイコンライブラリのアイコンは Iconify API から取得し、各アイコンセットのライセンスに従って使用します。",
            ));
            for c in &crate::iconlib::COLLECTIONS {
                let bullet = tr("• ", "・");
                ui.label(format!("{bullet}{}: {}", c.display_name(), c.license));
            }
            hint(
                ui,
                tr(
                    "Brand logos in Simple Icons are trademarks of their respective owners. Please follow their brand guidelines.",
                    "Simple Icons のロゴは各社の商標です。使用は各社のガイドラインに従ってください。",
                ),
            );
        });
    }
}
