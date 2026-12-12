//! The "Icons" tab: icon sizing, hover magnification/glow, labels, common plate style,
//! click/stack animations, and add/remove/reorder motion.

use eframe::egui;
use egui::TextureHandle;

use super::{lightweight_note, split_preview};
use crate::config::{ClickEffect, StackEffect, ZoomEffect};
use crate::i18n::tr;
use crate::settings::anim_preview;
use crate::settings::items::style_editor;
use crate::settings::ui::{self, card, hint, row, segments, slider_row, toggle, toggle_row};
use crate::settings::{FONT_SUGGESTIONS, Page, SettingsApp};

impl SettingsApp {
    pub(crate) fn icons_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;
        let sample = self.sample_icons(&ctx, 6);
        ui::columns(ui, self.wide, |ui, col| {
            if col == 0 {
                self.icon_size_card(ui);
                self.hover_card(ui, &sample, dark);
                self.labels_card(ui, dark);
            } else {
                self.common_look_card(ui, &sample, dark);
                self.click_card(ui, &sample, dark);
                self.motion_card(ui, dark);
            }
        });
        self.reset_footer(ui, Page::Icons);
    }

    fn icon_size_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Size & Opacity", "大きさ"), |ui| {
            let c = &mut self.cfg.icons;
            slider_row(ui, tr("Icon size", "アイコンのサイズ"), "", &mut c.size, 16..=256, " px");
            if c.zoom_size < c.size {
                c.zoom_size = c.size;
            }
            slider_row(ui, tr("Icon spacing", "アイコンの間隔"), "", &mut c.spacing, 0..=32, " px");
            slider_row(
                ui,
                tr("Base opacity", "基本の不透明度"),
                tr("Default opacity of icons at rest.", "通常時のアイコン全体の不透明度。"),
                &mut c.opacity,
                0..=100,
                " %",
            );
            if c.opacity < 100 {
                toggle_row(
                    ui,
                    tr("Opaque while zoomed", "ズーム中は不透明にする"),
                    tr(
                        "Makes icons fully opaque while magnified on hover.",
                        "マウスを乗せて拡大している間だけ不透明にします。",
                    ),
                    &mut c.zoom_opaque,
                );
            }
        });
    }

    fn hover_card(&mut self, ui: &mut egui::Ui, sample: &[Option<TextureHandle>], dark: bool) {
        card(ui, tr("On Hover", "マウスを乗せたとき"), |ui| {
            let snap = self.cfg.clone();
            split_preview(
                ui,
                300.0,
                |ui| {
                    let c = &mut self.cfg.icons;
                    row(
                        ui,
                        tr("Zoom effect", "ズーム効果"),
                        tr("Magnifies icons under the pointer.", "マウスを乗せたアイコンを拡大します。"),
                        |ui| {
                            segments(ui, &mut c.zoom_effect, &ZoomEffect::ALL, ZoomEffect::label);
                        },
                    );
                    if c.zoom_effect != ZoomEffect::None {
                        let min = c.size;
                        slider_row(
                            ui,
                            tr("Zoomed size", "ズーム時のサイズ"),
                            tr(
                                "Cannot be smaller than \"Icon size\".",
                                "「アイコンのサイズ」より小さくはできません。",
                            ),
                            &mut c.zoom_size,
                            min..=320,
                            " px",
                        );
                        slider_row(
                            ui,
                            tr("Zoom span", "ズームの幅"),
                            tr("Number of neighboring icons affected.", "拡大されるアイコンの数。"),
                            &mut c.zoom_width,
                            1.0..=12.0,
                            tr(" icons", " 個"),
                        );
                        slider_row(
                            ui,
                            tr("Zoom duration", "ズームの速さ"),
                            "",
                            &mut c.zoom_duration_ms,
                            0..=1000,
                            " ms",
                        );
                    }
                    if c.zoom_size < c.size {
                        c.zoom_size = c.size;
                    }
                    ui::divider(ui);
                    let e = &mut self.cfg.effects;
                    lightweight_note(ui, &mut e.lightweight, tr("Glow is", "グロー"));
                    ui.add_enabled_ui(!e.lightweight, |ui| {
                        row(
                            ui,
                            tr("Glow", "グロー"),
                            tr(
                                "Adds a soft glow behind the hovered icon.",
                                "マウスを乗せたアイコンの後ろを光らせます。",
                            ),
                            |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    toggle(ui, &mut e.glow);
                                    if e.glow {
                                        ui::color_field(ui, &mut e.glow_color);
                                        ui.add(
                                            egui::Slider::new(&mut e.glow_strength, 0..=100)
                                                .suffix(" %"),
                                        );
                                    }
                                });
                            },
                        );
                    });
                },
                |ui| anim_preview::zoom_preview(ui, &snap, sample, dark),
            );
        });
    }

    fn labels_card(&mut self, ui: &mut egui::Ui, dark: bool) {
        card(ui, tr("Item Labels", "名前のラベル"), |ui| {
            let s = &mut self.cfg.style;
            toggle_row(
                ui,
                tr("Show labels", "名前を表示"),
                tr(
                    "Displays the item's name when hovering over an icon.",
                    "マウスを乗せたアイコンの名前を表示します。",
                ),
                &mut s.show_labels,
            );
            if !s.show_labels {
                return;
            }
            ui.add_space(6.0);
            anim_preview::label_preview(ui, s, dark);
            ui.add_space(6.0);
            row(ui, tr("Font", "フォント"), "", |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut s.font_family)
                            .desired_width(ui::fit(ui, 180.0, 70.0)),
                    );
                    egui::ComboBox::from_id_salt("fonts")
                        .selected_text(tr("Presets", "候補"))
                        .show_ui(ui, |ui| {
                            for f in FONT_SUGGESTIONS {
                                ui.selectable_value(&mut s.font_family, f.to_string(), f);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.font_bold, tr("Bold", "太字"));
                    ui.checkbox(&mut s.font_italic, tr("Italic", "斜体"));
                });
            });
            slider_row(ui, tr("Font size", "文字の大きさ"), "", &mut s.font_size, 6.0..=48.0, " px");
            row(ui, tr("Text color", "文字の色"), "", |ui| {
                ui::color_field(ui, &mut s.font_color);
            });
            row(ui, tr("Outline", "縁取り"), "", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui::color_field(ui, &mut s.outline_color);
                    ui.add(egui::Slider::new(&mut s.outline_opacity, 0..=100).suffix(" %"));
                });
            });
            row(ui, tr("Text shadow", "文字の影"), "", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui::color_field(ui, &mut s.shadow_color);
                    ui.add(egui::Slider::new(&mut s.shadow_opacity, 0..=100).suffix(" %"));
                });
            });
        });
    }

    fn common_look_card(&mut self, ui: &mut egui::Ui, sample: &[Option<TextureHandle>], dark: bool) {
        card(ui, tr("Shared Icon Look", "共通の見た目"), |ui| {
            hint(
                ui,
                tr(
                    "Applied to all icons by default. To customize an individual item, configure its \"Appearance\" on the \"Items\" tab.",
                    "すべてのアイコンに使われます。アイテムごとに変えたいときは「アイテム」タブで、そのアイテムの「見た目」を設定します。",
                ),
            );
            ui.add_space(6.0);
            anim_preview::icons_preview(ui, sample, dark);
            ui.add_space(8.0);
            style_editor(ui, &mut self.cfg.icon_style, "common");
        });
    }

    fn click_card(&mut self, ui: &mut egui::Ui, sample: &[Option<TextureHandle>], dark: bool) {
        card(ui, tr("On Click", "クリックしたとき"), |ui| {
            let snap = self.cfg.clone();
            split_preview(
                ui,
                300.0,
                |ui| {
                    row(
                        ui,
                        tr("Click effect", "クリック時の効果"),
                        tr("Animation played when launching an icon.", "アイコンをクリックして起動したときの動き。"),
                        |ui| {
                            segments(
                                ui,
                                &mut self.cfg.behavior.click_effect,
                                &ClickEffect::ALL,
                                ClickEffect::label,
                            );
                        },
                    );
                    let effect = self.cfg.behavior.click_effect;
                    if effect != ClickEffect::None {
                        let e = &mut self.cfg.effects;
                        slider_row(ui, tr("Effect strength", "効果の強さ"), "", &mut e.launch_strength, 10..=200, " %");
                        slider_row(
                            ui,
                            tr("Effect duration", "効果の速さ"),
                            tr("Length of one animation cycle.", "1 回の動きの長さ。"),
                            &mut e.launch_ms,
                            100..=2000,
                            " ms",
                        );
                        if effect == ClickEffect::Bounce {
                            slider_row(
                                ui,
                                tr("Bounce count", "跳ねる回数"),
                                "",
                                &mut e.launch_repeat,
                                1..=6,
                                tr("x", " 回"),
                            );
                        }
                    }
                },
                |ui| anim_preview::click_preview(ui, &snap, sample, dark),
            );
            ui::divider(ui);
            split_preview(
                ui,
                300.0,
                |ui| {
                    let e = &mut self.cfg.effects;
                    row(
                        ui,
                        tr("Stack / group open effect", "スタック・グループを開く効果"),
                        tr(
                            "Animation when opening a group or folder stack.",
                            "グループやフォルダの中身を開くときの動き。",
                        ),
                        |ui| {
                            segments(
                                ui,
                                &mut e.stack_effect,
                                &StackEffect::ALL,
                                StackEffect::label,
                            );
                        },
                    );
                    if e.stack_effect != StackEffect::None {
                        slider_row(
                            ui,
                            tr("Stack / group open duration", "スタック・グループを開く速さ"),
                            "",
                            &mut e.stack_ms,
                            50..=1000,
                            " ms",
                        );
                    }
                },
                |ui| anim_preview::stack_preview(ui, &snap, sample, dark),
            );
        });
    }

    fn motion_card(&mut self, ui: &mut egui::Ui, dark: bool) {
        card(ui, tr("Add, Remove & Reorder", "追加・削除・並べ替え"), |ui| {
            lightweight_note(
                ui,
                &mut self.cfg.effects.lightweight,
                tr("These animations are", "これらのアニメーション"),
            );
            let light = self.cfg.effects.lightweight;
            let snap = self.cfg.clone();
            split_preview(
                ui,
                300.0,
                |ui| {
                    ui.add_enabled_ui(!light, |ui| {
                        let e = &mut self.cfg.effects;
                        row(
                            ui,
                            tr("Add / remove animation", "追加・削除のアニメーション"),
                            tr(
                                "Icons grow in when added and shrink away when removed.",
                                "アイコンが大きくなって現れ、小さくなって消えます。",
                            ),
                            |ui| {
                                ui.horizontal(|ui| {
                                    toggle(ui, &mut e.add_remove);
                                    if e.add_remove {
                                        ui.spacing_mut().slider_width = 140.0;
                                        ui.add(
                                            egui::Slider::new(&mut e.add_remove_ms, 50..=1000)
                                                .suffix(" ms"),
                                        );
                                    }
                                });
                            },
                        );
                    });
                },
                |ui| anim_preview::add_remove_preview(ui, &snap, dark),
            );
            ui::divider(ui);
            split_preview(
                ui,
                300.0,
                |ui| {
                    ui.add_enabled_ui(!light, |ui| {
                        let e = &mut self.cfg.effects;
                        row(
                            ui,
                            tr("Reorder animation", "並べ替えのアニメーション"),
                            tr(
                                "Icons smoothly glide to their new slots when reordered.",
                                "並び順が変わると、アイコンが新しい場所へ滑らかに移動します。",
                            ),
                            |ui| {
                                ui.horizontal(|ui| {
                                    toggle(ui, &mut e.reorder);
                                    if e.reorder {
                                        ui.spacing_mut().slider_width = 140.0;
                                        ui.add(
                                            egui::Slider::new(&mut e.reorder_ms, 50..=1000)
                                                .suffix(" ms"),
                                        );
                                    }
                                });
                            },
                        );
                    });
                },
                |ui| anim_preview::reorder_preview(ui, &snap, dark),
            );
        });
    }
}
