//! Dialog that lists running applications (name, icon, process name, path) to add one to
//! the applications that never count as fullscreen.

use eframe::egui;
use egui::{Color32, RichText, Vec2};

use super::SettingsApp;
use super::ui::{glyph, icon_button};
use crate::apps::RunningApp;
use crate::i18n::tr;

pub struct Picker {
    apps: Vec<RunningApp>,
    query: String,
    background: bool,
}

impl Picker {
    pub fn new() -> Self {
        Picker {
            apps: crate::apps::running(false),
            query: String::new(),
            background: false,
        }
    }

    fn refresh(&mut self) {
        self.apps = crate::apps::running(self.background);
    }

    fn matches(&self, a: &RunningApp) -> bool {
        let q = self.query.trim().to_lowercase();
        q.is_empty()
            || [&a.name, &a.title, &a.exe, &a.path]
                .iter()
                .any(|s| s.to_lowercase().contains(&q))
    }
}

impl SettingsApp {
    /// Shows the dialog while it is open.
    pub(super) fn app_picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.app_picker.take() else { return };
        let mut close = false;
        let mut chosen: Option<String> = None;
        let resp = egui::Modal::new(egui::Id::unique("golideck-app-picker"))
            .frame(super::ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(
                    RichText::new(tr("Pick Running Application", "実行中のアプリから選ぶ"))
                        .size(18.0)
                        .strong(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut picker.query)
                            .hint_text(tr(
                                "Search by name, process, or path",
                                "名前・プロセス名・パスで検索",
                            ))
                            .desired_width(300.0),
                    );
                    if ui
                        .checkbox(
                            &mut picker.background,
                            tr("Show background processes", "バックグラウンドのプロセスも表示"),
                        )
                        .changed()
                    {
                        picker.refresh();
                    }
                    if icon_button(ui, glyph::REFRESH, tr("Refresh", "更新")).clicked() {
                        picker.refresh();
                    }
                });
                ui.add_space(6.0);
                let shown: Vec<RunningApp> = picker
                    .apps
                    .iter()
                    .filter(|a| picker.matches(a))
                    .cloned()
                    .collect();
                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if shown.is_empty() {
                            ui.label(
                                RichText::new(tr("No matching processes found.", "見つかりません。"))
                                    .weak(),
                            );
                        }
                        let already = &self.cfg.behavior.fullscreen_ignore;
                        for a in &shown {
                            let added = already.iter().any(|r| {
                                r.eq_ignore_ascii_case(&a.rule())
                                    || r.eq_ignore_ascii_case(&a.exe)
                            });
                            ui.horizontal(|ui| {
                                let tex = if a.path.is_empty() {
                                    None
                                } else {
                                    self.thumbs.file(ctx, &a.path, 32)
                                };
                                match tex {
                                    Some(t) => {
                                        ui.add(
                                            egui::Image::new(
                                                egui::load::SizedTexture::from_handle(&t),
                                            )
                                            .fit_to_exact_size(Vec2::splat(28.0)),
                                        );
                                    }
                                    None => {
                                        ui.add_space(36.0);
                                    }
                                }
                                ui.vertical(|ui| {
                                    ui.set_width(380.0);
                                    let mut head = RichText::new(&a.name).strong();
                                    if !a.windowed {
                                        head = head.color(ui.visuals().weak_text_color());
                                    }
                                    ui.label(head);
                                    if !a.title.is_empty() && a.title != a.name {
                                        ui.label(RichText::new(&a.title).small());
                                    }
                                    let place = if a.path.is_empty() {
                                        a.exe.clone()
                                    } else {
                                        format!("{}  —  {}", a.exe, a.path)
                                    };
                                    ui.label(RichText::new(place).small().weak());
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if added {
                                            ui.label(
                                                RichText::new(tr("Added", "登録済み"))
                                                    .color(Color32::from_rgb(80, 170, 90)),
                                            );
                                        } else if ui.button(tr("Add", "追加")).clicked() {
                                            chosen = Some(a.rule());
                                        }
                                    },
                                );
                            });
                            ui.separator();
                        }
                    });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr(
                        "Apps with a known path are added by full path to distinguish them from other executables with the same name.",
                        "パスが分かるアプリはパスで登録されます（同じ名前の別のアプリと区別できます）。",
                    ))
                    .small()
                    .weak(),
                );
                ui.horizontal(|ui| {
                    if ui.button(tr("Close", "閉じる")).clicked() {
                        close = true;
                    }
                });
            });
        if let Some(rule) = chosen {
            self.add_fullscreen_rule(&rule);
        }
        if close || resp.should_close() {
            return;
        }
        self.app_picker = Some(picker);
    }

    /// Adds an application to the fullscreen exclusions (no duplicates).
    pub(super) fn add_fullscreen_rule(&mut self, rule: &str) {
        let rule = rule.trim();
        if rule.is_empty() {
            return;
        }
        let list = &mut self.cfg.behavior.fullscreen_ignore;
        if !list.iter().any(|r| r.eq_ignore_ascii_case(rule)) {
            list.push(rule.to_string());
            let msg = if crate::i18n::is_ja() {
                format!("「{rule}」を追加しました。")
            } else {
                format!("Added \"{rule}\".")
            };
            self.set_status(msg);
        }
    }
}
