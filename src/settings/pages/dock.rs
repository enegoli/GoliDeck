//! The "Dock" tab: monitor/edge placement, scrolling & fixed boundaries, auto-hide/visibility,
//! fullscreen suppression, and background/glass/skin styling.

use eframe::egui;
use egui::{Color32, RichText, Sense, TextureHandle, Vec2};

use super::split_preview;
use crate::config::{
    BlurMode, Config, DockBackground, Edge, FullscreenMode, Item, ItemKind, Layering, ShowEffect,
    ThemeMode, scroll_bounds,
};
use crate::i18n::tr;
use crate::settings::anim_preview;
use crate::settings::apppick;
use crate::settings::ui::{
    self, card, glyph, hint, icon_button, row, segments, slider_row, toggle, toggle_row,
};
use crate::settings::{Page, SettingsApp};

fn scroll_mode_label(scroll: bool) -> &'static str {
    if scroll {
        tr("Scroll", "スクロールする")
    } else {
        tr("Show all", "すべて並べる")
    }
}

impl SettingsApp {
    pub(crate) fn dock_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;
        let sample = self.sample_icons(&ctx, 6);
        ui::columns(ui, self.wide, |ui, col| {
            if col == 0 {
                self.position_card(ui);
                self.scroll_card(ui, dark);
                self.background_card(ui, &sample, dark);
            } else {
                self.visibility_card(ui, &sample, dark);
                self.fullscreen_card(ui, &ctx);
            }
        });
        self.reset_footer(ui, Page::Dock);
    }

    fn position_card(&mut self, ui: &mut egui::Ui) {
        let monitors = self.monitors.clone();
        card(ui, tr("Position", "位置"), |ui| {
            let p = &mut self.cfg.position;
            row(ui, tr("Monitor", "モニター"), "", |ui| {
                let cur = crate::monitors::index_of(&monitors, &p.monitor_name).or({
                    if p.monitor_name.is_empty() {
                        Some(p.monitor_index)
                    } else {
                        None
                    }
                });
                let text = cur
                    .and_then(|i| monitors.get(i).map(|m| m.describe(i)))
                    .unwrap_or_else(|| {
                        tr(
                            "(Not found: using primary monitor)",
                            "（見つかりません：メインモニターを使用）",
                        )
                        .into()
                    });
                egui::ComboBox::from_id_salt("mon")
                    .width(ui::fit(ui, 340.0, 0.0))
                    .selected_text(text)
                    .show_ui(ui, |ui| {
                        for (i, m) in monitors.iter().enumerate() {
                            if ui.selectable_label(cur == Some(i), m.describe(i)).clicked() {
                                p.monitor_name = m.name.clone();
                                p.monitor_index = i;
                            }
                        }
                    });
            });
            row(ui, tr("Screen edge", "画面の端"), "", |ui| {
                segments(ui, &mut p.edge, &Edge::ALL, Edge::label);
            });
            slider_row(
                ui,
                tr("Alignment", "配置"),
                tr(
                    "0 centers the dock; negative shifts toward the start, positive toward the end.",
                    "0 で中央。マイナスで始まりの側、プラスで終わりの側に寄ります。",
                ),
                &mut p.centering,
                -100..=100,
                "",
            );
            slider_row(ui, tr("Edge offset", "端からの距離"), "", &mut p.edge_offset, -32..=200, " px");
            toggle_row(
                ui,
                tr("Avoid taskbar", "タスクバーを避ける"),
                tr(
                    "Places the dock at the work-area edge so it does not overlap the taskbar.",
                    "タスクバーと重ならないように、作業領域の端に置きます。",
                ),
                &mut p.avoid_taskbar,
            );
        });
    }

    fn scroll_card(&mut self, ui: &mut egui::Ui, dark: bool) {
        card(ui, tr("Visible Items & Scrolling", "表示する数とスクロール"), |ui| {
            let mut scroll = self.cfg.icons.max_visible > 0;
            row(
                ui,
                tr("When many items", "アイテムが多いとき"),
                tr(
                    "Choose \"Scroll\" to limit the visible icons and scroll through the rest instead of letting the dock grow too wide.",
                    "「スクロールする」にすると、決めた数だけ並べて残りはスクロールで表示し、ドックが長くなりすぎないようにします。",
                ),
                |ui| {
                    if segments(ui, &mut scroll, &[false, true], scroll_mode_label) {
                        self.cfg.icons.max_visible = if scroll { 10 } else { 0 };
                    }
                },
            );
            if !scroll {
                return;
            }
            slider_row(
                ui,
                tr("Max visible items", "一度に表示する数"),
                tr(
                    "Icons shown in the scrollable section (excluding icons pinned to the ends).",
                    "スクロールする部分に並べるアイコンの数（端に固定したアイコンは含みません）。",
                ),
                &mut self.cfg.icons.max_visible,
                3..=60,
                tr(" items", " 個"),
            );

            let (left, right) = self.fixed_counts();
            let total = self.dock_items().iter().filter(|it| !it.kind.is_divider()).count();
            let (start, end) = match self.cfg.position.edge {
                Edge::Left | Edge::Right => (tr("Top", "上端"), tr("Bottom", "下端")),
                _ => (tr("Left", "左端"), tr("Right", "右端")),
            };
            let (mut l, mut r) = (left, right);
            row(
                ui,
                tr("Pinned end icons", "端に固定するアイコン"),
                tr(
                    "Number of icons that stay visible without scrolling (e.g. Recycle Bin or Settings). You can also drag the blue \"Scroll Boundary\" markers in the Items strip.",
                    "スクロールせず、いつも表示しておくアイコンの数です（ごみ箱や設定など）。「アイテム」タブの一覧で、青い「スクロール境界」をドラッグしても変えられます。",
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        let max = total.saturating_sub(1);
                        let suffix = tr(" items", " 個");
                        ui.label(start);
                        ui.add(egui::DragValue::new(&mut l).range(0..=max).suffix(suffix));
                        ui.add_space(14.0);
                        ui.label(end);
                        ui.add(egui::DragValue::new(&mut r).range(0..=max).suffix(suffix));
                    });
                },
            );
            if (l, r) != (left, right) {
                self.set_fixed_counts(l, r);
            }

            let c = &mut self.cfg.icons;
            row(
                ui,
                tr("Scroll controls", "スクロール操作"),
                tr(
                    "Enable at least one method (works even with mice without horizontal tilt).",
                    "使う操作を 1 つ以上選びます（左右チルトのないマウスでも操作できます）。",
                ),
                |ui| {
                    ui.vertical(|ui| {
                        ui.checkbox(
                            &mut c.scroll_buttons,
                            tr(
                                "Buttons (click or hold arrows at the ends of the scroll area)",
                                "ボタン（スクロール部分の両端の矢印をクリック・長押し）",
                            ),
                        );
                        ui.checkbox(
                            &mut c.scroll_wheel,
                            tr(
                                "Mouse wheel (vertical scroll and horizontal tilt)",
                                "マウスホイール（縦回転・左右チルト）",
                            ),
                        );
                        ui.checkbox(
                            &mut c.scroll_cursor,
                            tr(
                                "Pointer edge hover (auto-scroll when hovering near the ends)",
                                "マウスカーソル（スクロール部分の端にカーソルを乗せて連続スクロール）",
                            ),
                        );
                        if !c.scroll_buttons && !c.scroll_wheel && !c.scroll_cursor {
                            ui.label(
                                RichText::new(tr(
                                    "All scroll controls are off. Enable at least one.",
                                    "操作がすべてオフです。いずれか 1 つ以上をオンにしてください。",
                                ))
                                .small()
                                .color(Color32::from_rgb(220, 140, 60)),
                            );
                        }
                    });
                },
            );
            ui::divider(ui);
            let snap = self.cfg.clone();
            split_preview(
                ui,
                300.0,
                |ui| {
                    slider_row(
                        ui,
                        tr("Scroll duration", "スクロールの速さ"),
                        tr("Duration of one scroll step.", "1 回のスクロールにかける時間。"),
                        &mut self.cfg.icons.scroll_ms,
                        0..=1000,
                        " ms",
                    );
                },
                |ui| anim_preview::scroll_preview(ui, &snap, dark),
            );
        });
    }

    fn visibility_card(
        &mut self,
        ui: &mut egui::Ui,
        sample: &[Option<TextureHandle>],
        dark: bool,
    ) {
        card(ui, tr("Show & Hide", "表示・非表示"), |ui| {
            row(
                ui,
                tr("Layering", "重なり順"),
                tr(
                    "In \"Normal\" mode, other windows can cover the dock.",
                    "「通常」にすると、ほかのウィンドウがドックの上に重なります。",
                ),
                |ui| {
                    segments(
                        ui,
                        &mut self.cfg.position.layering,
                        &Layering::ALL,
                        Layering::label,
                    );
                },
            );
            let normal_layer = self.cfg.position.layering == Layering::Normal;
            let bottom_layer = self.cfg.position.layering == Layering::Bottom;
            let b = &mut self.cfg.behavior;
            ui.add_enabled_ui(bottom_layer, |ui| {
                toggle_row(
                    ui,
                    tr("Stay visible on Show desktop", "デスクトップの表示中も表示"),
                    tr(
                        "In \"Always on bottom\" layering, brings the dock to the front while Windows shows the desktop (Win+D or the end of the taskbar).",
                        "重なり順が「常に奥」のとき、Win+D やタスクバーの端でデスクトップを表示している間だけ、ドックを手前に出します。",
                    ),
                    &mut b.visible_on_show_desktop,
                );
            });
            ui.add_enabled_ui(normal_layer && !b.auto_hide, |ui| {
                toggle_row(
                    ui,
                    tr("Pop up on mouseover", "手前に出す"),
                    tr(
                        "In \"Normal\" layering (with auto-hide off), brings the dock to the front when the pointer reaches the screen edge.",
                        "重なり順が「通常」のとき、画面の端にマウスを置くとドックを手前に出します（自動的に隠すがオフのとき）。",
                    ),
                    &mut b.popup_on_mouseover,
                );
            });
            if normal_layer && b.popup_on_mouseover && !b.auto_hide {
                slider_row(
                    ui,
                    tr("Pop-up delay", "手前に出すまでの待ち時間"),
                    "",
                    &mut b.popup_delay_ms,
                    0..=2000,
                    " ms",
                );
            }
            ui::divider(ui);
            toggle_row(
                ui,
                tr("Auto-hide", "自動的に隠す"),
                tr(
                    "Shows the dock only when the pointer touches the screen edge. Always stays visible while this window is open.",
                    "マウスが画面の端に来たときだけ表示します。設定画面を開いている間は常に表示されます。",
                ),
                &mut b.auto_hide,
            );
            if b.auto_hide {
                slider_row(
                    ui,
                    tr("Auto-hide delay", "隠すまでの待ち時間"),
                    "",
                    &mut b.auto_hide_delay_ms,
                    0..=2000,
                    " ms",
                );
            }
            row(
                ui,
                tr("Toggle hotkey", "表示切り替えキー"),
                tr(
                    "Shows or hides the dock. Leave blank to disable.",
                    "ドックの表示と非表示を切り替えます。空欄で無効。",
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut b.toggle_hotkey)
                                .desired_width(150.0)
                                .hint_text(tr("e.g. Ctrl+Alt+R", "例: Ctrl+Alt+R")),
                        );
                        if b.toggle_hotkey.trim().is_empty() {
                            ui.label(RichText::new(tr("Disabled", "無効")).weak());
                        } else if crate::dock::hotkey::parse(&b.toggle_hotkey).is_some() {
                            ui.label(RichText::new("✔").color(Color32::from_rgb(80, 180, 90)));
                        } else {
                            ui.label(
                                RichText::new(tr("Invalid format", "形式が正しくありません"))
                                    .color(Color32::from_rgb(220, 90, 80)),
                            );
                        }
                    });
                },
            );
            ui::divider(ui);
            let snap = self.cfg.clone();
            split_preview(
                ui,
                300.0,
                |ui| {
                    row(
                        ui,
                        tr("Show / hide effect", "表示・非表示の効果"),
                        tr(
                            "Used for auto-hide, fullscreen suppression, and the toggle hotkey.",
                            "自動的に隠すとき、フルスクリーン、表示切り替えキーで使われます。",
                        ),
                        |ui| {
                            segments(
                                ui,
                                &mut self.cfg.effects.show_effect,
                                &ShowEffect::ALL,
                                ShowEffect::label,
                            );
                        },
                    );
                    slider_row(
                        ui,
                        tr("Show / hide duration", "表示・非表示の速さ"),
                        "",
                        &mut self.cfg.behavior.auto_hide_duration_ms,
                        0..=1000,
                        " ms",
                    );
                },
                |ui| anim_preview::show_hide_preview(ui, &snap, sample, dark),
            );
        });
    }

    fn fullscreen_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        card(ui, tr("Fullscreen", "フルスクリーン"), |ui| {
            let mut mode = self.cfg.behavior.fullscreen_mode();
            row(
                ui,
                tr("When an app is fullscreen", "フルスクリーンのとき"),
                tr(
                    "What the dock does while a fullscreen or borderless-fullscreen window covers its monitor. Use the toggle hotkey to show a hidden dock temporarily.",
                    "ドックのあるモニターにフルスクリーン／ボーダレスのウィンドウがある間の動作です。隠れているドックは表示切り替えキーで一時的に表示できます。",
                ),
                |ui| {
                    if segments(ui, &mut mode, &FullscreenMode::ALL, FullscreenMode::label) {
                        self.cfg.behavior.set_fullscreen_mode(mode);
                    }
                },
            );
            if mode == FullscreenMode::Move {
                self.fullscreen_monitor_row(ui);
            }
            let on = mode != FullscreenMode::Ignore;
            ui::divider(ui);
            row(
                ui,
                tr("Excluded apps", "除外するアプリ"),
                tr(
                    "Apps that should never be treated as fullscreen (such as wallpaper apps).",
                    "画面いっぱいに表示されていてもフルスクリーンとみなさないアプリ（壁紙アプリなど）。",
                ),
                |ui| {
                    ui.add_enabled_ui(on, |ui| {
                        let list = self.cfg.behavior.fullscreen_ignore.clone();
                        let mut remove = None;
                        if list.is_empty() {
                            ui.label(RichText::new(tr("None yet.", "まだありません。")).weak());
                        }
                        for (i, rule) in list.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let (path, name) = self.program_info(rule);
                                match path.as_deref().and_then(|p| self.thumbs.file(ctx, p, 32)) {
                                    Some(t) => {
                                        ui.add(
                                            egui::Image::new(
                                                egui::load::SizedTexture::from_handle(&t),
                                            )
                                            .fit_to_exact_size(Vec2::splat(24.0)),
                                        );
                                    }
                                    None => {
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                    }
                                }
                                ui.vertical(|ui| {
                                    ui.set_width(ui::fit(ui, 380.0, 48.0));
                                    let file = std::path::Path::new(rule)
                                        .file_name()
                                        .map(|f| f.to_string_lossy().to_string())
                                        .unwrap_or_else(|| rule.clone());
                                    ui.label(
                                        RichText::new(name.unwrap_or_else(|| file.clone()))
                                            .strong(),
                                    );
                                    let place = if rule.contains('\\') {
                                        format!("{file}  —  {rule}")
                                    } else if crate::i18n::is_ja() {
                                        format!("{file}（この名前の実行ファイルすべて）")
                                    } else {
                                        format!("{file} (any executable with this name)")
                                    };
                                    ui.label(RichText::new(place).small().weak());
                                });
                                if icon_button(ui, glyph::DELETE, "")
                                    .on_hover_text(tr("Remove", "削除"))
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            self.cfg.behavior.fullscreen_ignore.remove(i);
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if icon_button(
                                ui,
                                glyph::APPS,
                                tr("Pick Running App...", "実行中のアプリから選ぶ..."),
                            )
                            .clicked()
                            {
                                self.app_picker = Some(apppick::Picker::new());
                            }
                            if icon_button(
                                ui,
                                glyph::FOLDER,
                                tr("Browse Executable...", "実行ファイルを選ぶ..."),
                            )
                            .clicked()
                                && let Some(f) = rfd::FileDialog::new()
                                    .add_filter(tr("Applications", "アプリ"), &["exe"])
                                    .pick_file()
                            {
                                self.add_fullscreen_rule(&f.to_string_lossy());
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_ignore)
                                    .desired_width(ui::fit(ui, 340.0, 64.0))
                                    .hint_text(tr(
                                        "Executable name or full path (e.g. wallpaper64.exe)",
                                        "実行ファイル名またはパス（例: wallpaper64.exe）",
                                    )),
                            );
                            if ui.button(tr("Add", "追加")).clicked() {
                                let rule = self.new_ignore.trim().to_string();
                                self.add_fullscreen_rule(&rule);
                                self.new_ignore.clear();
                            }
                        });
                        hint(
                            ui,
                            tr(
                                "A full path matches only that executable; a filename alone matches any executable with the same name.",
                                "パスで登録するとそのアプリだけが対象、名前だけのときは同じ名前の実行ファイルすべてが対象です。",
                            ),
                        );
                    });
                },
            );
        });
    }

    fn fullscreen_monitor_row(&mut self, ui: &mut egui::Ui) {
        let monitors = &self.monitors;
        let p = &self.cfg.position;
        let home = crate::monitors::pick(monitors, &p.monitor_name, p.monitor_index)
            .map(|m| m.name)
            .unwrap_or_default();
        let chosen = &mut self.cfg.behavior.fullscreen_monitor;
        row(
            ui,
            tr("Monitor during fullscreen", "フルスクリーン中のモニター"),
            tr(
                "If it is unavailable or also fullscreen, another free monitor is used. With none free the dock is hidden.",
                "使えないときやそこもフルスクリーンのときは、空いている別のモニターに表示します。空きがなければ隠します。",
            ),
            |ui| {
                let auto = tr("Automatic", "自動");
                let text = if chosen.is_empty() {
                    auto.to_string()
                } else {
                    crate::monitors::index_of(monitors, chosen)
                        .filter(|&i| !monitors[i].name.eq_ignore_ascii_case(&home))
                        .map(|i| monitors[i].describe(i))
                        .unwrap_or_else(|| {
                            tr("(Unavailable: automatic)", "（使えません：自動で選択）").into()
                        })
                };
                egui::ComboBox::from_id_salt("fullscreen-mon")
                    .width(ui::fit(ui, 340.0, 0.0))
                    .selected_text(text)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(chosen.is_empty(), auto).clicked() {
                            chosen.clear();
                        }
                        for (i, m) in monitors.iter().enumerate() {
                            if m.name.eq_ignore_ascii_case(&home) {
                                continue;
                            }
                            let current = m.name.eq_ignore_ascii_case(chosen);
                            if ui.selectable_label(current, m.describe(i)).clicked() {
                                *chosen = m.name.clone();
                            }
                        }
                    });
                if monitors.len() < 2 {
                    hint(
                        ui,
                        tr(
                            "Only one monitor is connected, so the dock is hidden.",
                            "モニターが 1 台だけなので、ドックは隠れます。",
                        ),
                    );
                }
            },
        );
    }

    fn background_card(
        &mut self,
        ui: &mut egui::Ui,
        sample: &[Option<TextureHandle>],
        dark: bool,
    ) {
        let skins = self.skins.clone();
        card(ui, tr("Background", "背景"), |ui| {
            anim_preview::dock_bg_preview(ui, &self.cfg, sample, dark);
            ui.add_space(8.0);

            let mut bg_mode = self.cfg.style.background_mode();
            row(
                ui,
                tr("Background type", "背景の種類"),
                tr(
                    "\"Glass (default)\" uses a liquid-glass backdrop; \"None\" draws icons only with no dock plate.",
                    "「ガラス（標準）」はリキッドグラス風、「背景なし」は背景を描画せずアイコンのみ表示します。",
                ),
                |ui| {
                    if segments(ui, &mut bg_mode, &DockBackground::ALL, DockBackground::label) {
                        self.cfg.style.background = Some(bg_mode);
                        if bg_mode == DockBackground::Skin && self.cfg.style.skin.trim().is_empty()
                            && let Some(first) = skins.first()
                        {
                            self.cfg.style.skin = first.clone();
                        }
                    }
                },
            );

            match bg_mode {
                DockBackground::Glass => {
                    slider_row(
                        ui,
                        tr("Background opacity", "背景の不透明度"),
                        "",
                        &mut self.cfg.style.skin_opacity,
                        0..=100,
                        " %",
                    );
                    ui::divider(ui);
                    let light = self.cfg.effects.lightweight;
                    let g = &mut self.cfg.glass;
                    row(
                        ui,
                        tr("Theme", "テーマ"),
                        tr(
                            "\"Match Windows\" follows your Windows app mode (Light / Dark).",
                            "「Windows に合わせる」は Windows のアプリのモード（ライト／ダーク）に従います。",
                        ),
                        |ui| {
                            segments(ui, &mut g.theme, &ThemeMode::ALL, ThemeMode::label);
                        },
                    );
                    slider_row(
                        ui,
                        tr("Glass tint opacity", "ガラスの濃さ"),
                        tr("0 = fully transparent, 100 = opaque.", "0 で透明、100 で不透明。"),
                        &mut g.tint_opacity,
                        0..=100,
                        " %",
                    );
                    row(ui, tr("Glass color", "ガラスの色"), "", |ui| {
                        ui::optional_color(
                            ui,
                            &mut g.tint_color,
                            tr("Match theme", "テーマに合わせる"),
                            "#3A4050",
                        );
                    });
                    row(
                        ui,
                        tr("Background blur", "背景のぼかし"),
                        if light {
                            tr(
                                "Disabled while Lightweight Mode is enabled.",
                                "軽量モードがオンのため現在は無効です。",
                            )
                        } else {
                            tr(
                                "Blurs what is behind the dock using Windows composition.",
                                "ドックの後ろをぼかします（Windows の機能を使います）。",
                            )
                        },
                        |ui| {
                            ui.add_enabled_ui(!light, |ui| {
                                segments(ui, &mut g.blur, &BlurMode::ALL, BlurMode::label);
                            });
                        },
                    );
                    let can_refract = !light && g.blur != BlurMode::None;
                    row(
                        ui,
                        tr("Live refraction", "リアルタイム屈折"),
                        if !can_refract {
                            tr(
                                "Turn off Lightweight Mode and select Blur or Acrylic.",
                                "軽量モードをオフにして、背景のぼかしを「ぼかし」か「アクリル」にしてください。",
                            )
                        } else if g.tint_opacity == 100 || self.cfg.style.skin_opacity == 0 {
                            tr(
                                "Choose a visible background with a glass tint below 100%.",
                                "背景の不透明度を 0% より大きく、ガラスの濃さを 100% 未満にしてください。",
                            )
                        } else {
                            tr(
                                "Bends the live background along the rim. Uses more CPU and works independently of Windows transparency.",
                                "縁で背後の映像を屈折させます。CPU 負荷が増えます。Windows の透明効果がオフでも動作します。",
                            )
                        },
                        |ui| {
                            ui.add_enabled_ui(can_refract, |ui| {
                                toggle(ui, &mut g.live_refraction);
                            });
                        },
                    );
                    hint(ui, tr(
                        "Reads only the dock area into memory. No recording or upload. The dock is omitted from supported screenshots and screen sharing while active.",
                        "ドックの範囲だけをメモリに読み込みます。保存・送信はしません。動作中は対応するスクリーンショットや画面共有にドックが写りません。",
                    ));
                    slider_row(ui, tr("Corner radius", "角の丸み"), "", &mut g.corner_radius, 0..=64, " px");
                    slider_row(ui, tr("Rim brightness", "縁の明るさ"), "", &mut g.border_opacity, 0..=100, " %");
                    slider_row(
                        ui,
                        tr("Highlight", "光の反射"),
                        tr("Gloss along the top edge.", "上部のつや。"),
                        &mut g.highlight,
                        0..=100,
                        " %",
                    );
                    slider_row(ui, tr("Shadow", "影"), "", &mut g.shadow, 0..=100, " %");
                }
                DockBackground::None => {
                    ui::divider(ui);
                    hint(
                        ui,
                        tr(
                            "No dock plate or dock blur is drawn. Per-icon plates and icon blur remain active.",
                            "背景プレートとドックのぼかしは描画されません。アイコン個別の背景プレートやぼかしは引き続き有効です。",
                        ),
                    );
                    ui.add_space(4.0);
                    row(
                        ui,
                        tr("Theme", "テーマ"),
                        tr(
                            "Used for separators, scroll arrows, and stack popups.",
                            "区切り線・スクロール矢印・スタック表示の配色に使われます。",
                        ),
                        |ui| {
                            segments(
                                ui,
                                &mut self.cfg.glass.theme,
                                &ThemeMode::ALL,
                                ThemeMode::label,
                            );
                        },
                    );
                }
                DockBackground::Skin => {
                    ui::divider(ui);
                    row(
                        ui,
                        tr("Skin", "スキン"),
                        tr(
                            "Reloads the skins folder each time the list is opened.",
                            "一覧を開くたびにスキンフォルダを読み込み直します。",
                        ),
                        |ui| {
                            let open = ui.horizontal(|ui| {
                                let s = &mut self.cfg.style;
                                let text = if s.skin.trim().is_empty() {
                                    tr("(Select a skin)", "（スキンを選択）").to_string()
                                } else {
                                    s.skin.clone()
                                };
                                let combo = egui::ComboBox::from_id_salt("skin")
                                    .width(ui::fit(ui, 240.0, 0.0))
                                    .selected_text(text)
                                    .show_ui(ui, |ui| {
                                        if skins.is_empty() {
                                            ui.label(
                                                RichText::new(tr(
                                                    "No skins found in the skins folder",
                                                    "スキンフォルダにスキンがありません",
                                                ))
                                                .weak(),
                                            );
                                        }
                                        for name in &skins {
                                            ui.selectable_value(&mut s.skin, name.clone(), name);
                                        }
                                    });
                                combo.inner.is_some()
                            });
                            if open.inner && !self.skin_combo_open {
                                self.refresh_skins(true);
                                crate::ipc::notify_dock_reload_skin();
                                ui.ctx().request_repaint();
                            }
                            self.skin_combo_open = open.inner;
                            ui.horizontal(|ui| {
                                if icon_button(
                                    ui,
                                    glyph::FOLDER,
                                    tr("Open Skins Folder", "スキンフォルダを開く"),
                                )
                                .clicked()
                                {
                                    let dir = crate::paths::data_dir().join("skins");
                                    let _ = std::fs::create_dir_all(&dir);
                                    crate::dock::launch::open_path(&dir.to_string_lossy());
                                }
                            });
                            if self.cfg.style.skin.trim().is_empty() {
                                ui.label(
                                    RichText::new(tr(
                                        "No skin selected — falling back to the Glass background.",
                                        "スキンが選ばれていないため、ガラス背景で表示されます。",
                                    ))
                                    .small()
                                    .color(Color32::from_rgb(220, 140, 60)),
                                );
                            } else if !skins.contains(&self.cfg.style.skin) {
                                ui.label(
                                    RichText::new(tr(
                                        "Skin not found (falling back to the Glass background).",
                                        "このスキンは見つかりません（ガラス背景で表示されます）。",
                                    ))
                                    .small()
                                    .color(Color32::from_rgb(220, 140, 60)),
                                );
                            }
                        },
                    );
                    slider_row(
                        ui,
                        tr("Background opacity", "背景の不透明度"),
                        "",
                        &mut self.cfg.style.skin_opacity,
                        0..=100,
                        " %",
                    );
                }
            }

            ui::divider(ui);
            let e = &mut self.cfg.effects;
            let light = e.lightweight;
            row(
                ui,
                tr("Reflection", "反射"),
                if light {
                    tr(
                        "Disabled while Lightweight Mode is enabled.",
                        "軽量モードがオンのため現在は無効です。",
                    )
                } else {
                    tr(
                        "Draws a mirrored reflection of icons toward the screen edge.",
                        "アイコンの鏡像を画面の端の側に映します。",
                    )
                },
                |ui| {
                    if light
                        && ui
                            .small_button(tr("Turn off Lightweight Mode", "軽量モードをオフにする"))
                            .clicked()
                    {
                        e.lightweight = false;
                    }
                    ui.add_enabled_ui(!light, |ui| {
                        toggle(ui, &mut e.reflection);
                        if e.reflection {
                            ui.add(
                                egui::Slider::new(&mut e.reflection_opacity, 0..=100)
                                    .suffix(" %")
                                    .text(tr("Opacity", "濃さ")),
                            );
                            ui.add(
                                egui::Slider::new(&mut e.reflection_size, 5..=100)
                                    .suffix(" %")
                                    .text(tr("Length", "長さ")),
                            );
                        }
                    });
                },
            );
        });
    }

    /// Icons fixed at the start and at the end (outside the scroll boundaries).
    pub(crate) fn fixed_counts(&self) -> (usize, usize) {
        let items = self.dock_items();
        if !items.iter().any(|it| it.kind == ItemKind::ScrollBoundary) {
            return (0, 0);
        }
        let (start, end) = scroll_bounds(&items, |it| it.kind == ItemKind::ScrollBoundary);
        let icons = |slice: &[&Item]| slice.iter().filter(|it| !it.kind.is_divider()).count();
        (icons(&items[..start]), icons(&items[end..]))
    }

    /// Puts the scroll boundaries where `left` icons are fixed at the start and `right` at
    /// the end (at least one icon stays in the scrolling part) of the edited deck. Shared
    /// icons are among them, but a boundary is always between the deck's own ones. The
    /// selection stays on the same item.
    pub(crate) fn set_fixed_counts(&mut self, left: usize, right: usize) {
        let deck = self.deck.clone();
        let selected = move_boundaries(&mut self.cfg, &deck, left, right, self.selected);
        self.selected = selected.or_else(|| self.view().items.first().copied());
    }

    /// The items of the edited deck that the dock shows.
    fn dock_items(&self) -> Vec<&Item> {
        let view = self.cfg.deck_view(&self.deck, self.cfg.decks.shows_shared());
        view.items.iter().map(|&i| &self.cfg.items[i]).collect()
    }

    /// Human-readable summary of the current fixed vs scrollable ranges.
    pub(crate) fn scroll_range_summary(&self) -> String {
        let items = self.dock_items();
        let boundaries = items
            .iter()
            .filter(|it| it.kind == ItemKind::ScrollBoundary)
            .count();
        if boundaries == 0 {
            return tr(
                "No boundaries: all icons scroll.",
                "境界なし：すべてのアイコンがスクロールします。",
            )
            .into();
        }
        let (pre, suf) = self.fixed_counts();
        let total = items.iter().filter(|it| !it.kind.is_divider()).count();
        let mid = total - pre - suf;
        if crate::i18n::is_ja() {
            format!("先頭の {pre} 個を固定 ／ {mid} 個がスクロール ／ 末尾の {suf} 個を固定")
        } else {
            format!("{pre} pinned at start / {mid} scrolling / {suf} pinned at end")
        }
    }
}

/// Gives a deck new scroll boundaries. Returns where the item `follow` is afterwards, unless
/// it was one of the old boundaries.
fn move_boundaries(
    cfg: &mut Config,
    deck: &str,
    left: usize,
    right: usize,
    follow: Option<usize>,
) -> Option<usize> {
    let old: Vec<usize> = {
        let own = cfg.deck_view(deck, false).items;
        own.into_iter().filter(|&i| cfg.items[i].kind == ItemKind::ScrollBoundary).collect()
    };
    let mut follow = follow
        .filter(|i| !old.contains(i))
        .map(|i| i - old.iter().filter(|&&b| b < i).count());
    let mut at = 0;
    cfg.items.retain(|_| {
        at += 1;
        !old.contains(&(at - 1))
    });
    let shown = cfg.deck_view(deck, cfg.decks.shows_shared()).items;
    let all = cfg.deck_view(deck, true).items;
    // Shared items at the start that the dock does not show.
    let hidden = all.iter().position(|i| shown.first() == Some(i)).unwrap_or(0);
    let icons: Vec<usize> =
        (0..shown.len()).filter(|&at| !cfg.items[shown[at]].kind.is_divider()).collect();
    let n = icons.len();
    let left = left.min(n.saturating_sub(1));
    let right = right.min(n.saturating_sub(left + 1));
    let after_left = if left > 0 { icons[left - 1] + 1 } else { 0 };
    let mut add = |at: usize| {
        let new = cfg.insert_into_deck(deck, at + hidden, vec![Item::scroll_boundary()]);
        follow = follow.map(|i| i + (new <= i) as usize);
    };
    if right > 0 {
        add(icons[n - right]);
        add(after_left);
    } else if left > 0 {
        add(after_left);
    }
    follow
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MAIN_DECK, SharedPlace};

    fn text(cfg: &Config, deck: &str) -> String {
        let sign = |&i: &usize| match cfg.items[i].kind {
            ItemKind::ScrollBoundary => "|".to_string(),
            ItemKind::Separator => "-".to_string(),
            _ => cfg.items[i].title.clone(),
        };
        cfg.deck_view(deck, true).items.iter().map(sign).collect()
    }

    fn named(names: &str) -> Vec<Item> {
        let item = |c: char| match c {
            '-' => Item { kind: ItemKind::Separator, ..Default::default() },
            '|' => Item::scroll_boundary(),
            c => Item::shortcut(c.to_string(), "x"),
        };
        names.chars().map(item).collect()
    }

    #[test]
    fn boundaries_move_with_the_number_of_fixed_icons() {
        let start = Config { items: named("ab-cd|ef"), ..Default::default() };
        for (left, right, expected) in [
            (0, 0, "ab-cdef"),
            (1, 0, "a|b-cdef"),
            (2, 1, "ab|-cde|f"),
            (0, 2, "|ab-cd|ef"),
            (9, 9, "ab-cde|f"),
        ] {
            let mut cfg = start.clone();
            // "d" is followed.
            let now = move_boundaries(&mut cfg, MAIN_DECK, left, right, Some(4)).unwrap();
            assert_eq!((text(&cfg, MAIN_DECK).as_str(), cfg.items[now].title.as_str()), (expected, "d"));
        }
        let mut cfg = start.clone();
        assert_eq!(move_boundaries(&mut cfg, MAIN_DECK, 1, 1, Some(5)), None, "the old boundary");
    }

    #[test]
    fn boundaries_stay_between_the_own_items_of_their_deck() {
        let mut cfg = Config { items: named("ab|c"), ..Default::default() };
        let dev = cfg.add_deck("Dev", None);
        cfg.insert_into_deck(&dev, 0, named("defg"));
        cfg.items.push(Item { shared: SharedPlace::Start, ..Item::shortcut("S", "x") });
        cfg.items.push(Item { shared: SharedPlace::End, ..Item::shortcut("T", "x") });
        move_boundaries(&mut cfg, &dev, 2, 2, None);
        assert_eq!((text(&cfg, &dev), text(&cfg, MAIN_DECK)), ("Sd|ef|gT".into(), "Sab|cT".into()));
        // The shared ones cannot be made to scroll by themselves.
        move_boundaries(&mut cfg, &dev, 1, 0, None);
        assert_eq!(text(&cfg, &dev), "S|defgT");
        // Where the dock does not show them, they do not count.
        cfg.decks.scope = crate::config::DeckScope::Dock;
        cfg.decks.include_shared = false;
        move_boundaries(&mut cfg, &dev, 1, 1, None);
        assert_eq!(text(&cfg, &dev), "Sd|ef|gT");
    }
}
