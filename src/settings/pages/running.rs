//! The "Running" tab: running-app indicators and window management.

use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2};

use super::lightweight_note;
use crate::config::{
    IndicatorColor, IndicatorShape, IndicatorSide, MinimizedView, WindowClick, WindowList,
    WindowSort, parse_color, try_parse_color,
};
use crate::dock::window_list::colors::{Rgb, center_opacity, colors};
use crate::i18n::tr;
use crate::settings::anim_preview::backdrop_texture;
use crate::settings::ui::{self, card, hint, row, segments, slider_row, toggle_row};
use crate::settings::{Page, SettingsApp};

impl SettingsApp {
    pub(crate) fn running_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;
        let sample = self.sample_icons(&ctx, 4);
        ui::columns(ui, self.wide, |ui, col| {
            if col == 0 {
                self.running_indicator_card(ui, &sample, dark);
            } else {
                self.running_windows_card(ui);
                self.running_list_card(ui);
            }
        });
        self.reset_footer(ui, Page::Running);
    }

    fn running_indicator_card(
        &mut self,
        ui: &mut egui::Ui,
        sample: &[Option<TextureHandle>],
        dark: bool,
    ) {
        card(ui, tr("Running Indicators", "起動中の印"), |ui| {
            toggle_row(
                ui,
                tr("Show running indicator", "起動中の印を表示"),
                tr(
                    "Marks icons of apps that currently have a window.",
                    "ウィンドウを持つアプリのアイコンに印を付けます。",
                ),
                &mut self.cfg.running.indicator,
            );
            if !self.cfg.running.indicator {
                hint(
                    ui,
                    tr(
                        "Turn this on to choose the shape, position and color. Other running settings are kept.",
                        "形・位置・色は、この印をオンにすると設定できます。ほかの起動中の設定はそのまま残ります。",
                    ),
                );
                return;
            }
            ui.add_space(6.0);
            indicator_preview(ui, &self.cfg.running, sample, dark);
            ui.add_space(8.0);
            let r = &mut self.cfg.running;
            row(ui, tr("Indicator shape", "印の形"), "", |ui| {
                segments(
                    ui,
                    &mut r.shape,
                    &IndicatorShape::ALL,
                    IndicatorShape::label,
                );
            });
            row(
                ui,
                tr("Indicator position", "印の位置"),
                tr(
                    "\"Automatic\" places the mark toward the screen edge.",
                    "「自動」は画面の端側に印を置きます。",
                ),
                |ui| {
                    segments(ui, &mut r.side, &IndicatorSide::ALL, IndicatorSide::label);
                },
            );
            toggle_row(
                ui,
                tr("Draw inside the icon", "アイコンの内側に描く"),
                tr(
                    "Place the mark on the icon instead of just outside it.",
                    "アイコンの外側ではなく、アイコンの上に印を重ねます。",
                ),
                &mut r.inside,
            );
            row(ui, tr("Indicator color", "印の色"), "", |ui| {
                segments(
                    ui,
                    &mut r.color_mode,
                    &IndicatorColor::ALL,
                    IndicatorColor::label,
                );
            });
            if r.color_mode == IndicatorColor::Fixed {
                row(ui, tr("Fixed color", "固定の色"), "", |ui| {
                    ui::color_field(ui, &mut r.color);
                });
            }
            slider_row(
                ui,
                tr("Indicator opacity", "印の不透明度"),
                "",
                &mut r.opacity,
                0..=100,
                " %",
            );
            slider_row(
                ui,
                tr("Indicator size", "印の大きさ"),
                "",
                &mut r.size,
                2..=16,
                " px",
            );
            if !r.inside
                && !matches!(
                    r.shape,
                    IndicatorShape::Highlight | IndicatorShape::Glow | IndicatorShape::Ring
                )
            {
                slider_row(
                    ui,
                    tr("Indicator gap", "印との間隔"),
                    tr(
                        "Space between the icon and the mark.",
                        "アイコンと印のすき間。",
                    ),
                    &mut r.gap,
                    0..=12,
                    " px",
                );
            }
            toggle_row(
                ui,
                tr("Mark the active window", "前面のウィンドウを示す"),
                "",
                &mut r.active,
            );
            toggle_row(
                ui,
                tr("Mark minimized windows", "最小化中も示す"),
                "",
                &mut r.minimized,
            );
            if r.shape != IndicatorShape::Badge {
                toggle_row(
                    ui,
                    tr("Show window count", "ウィンドウ数を表示"),
                    tr(
                        "Shows how many windows the app has when there is more than one.",
                        "同じアプリのウィンドウが複数あるとき、数を表示します。",
                    ),
                    &mut r.count,
                );
            }
        });
    }

    fn running_windows_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Windows", "ウィンドウ"), |ui| {
            toggle_row(
                ui,
                tr("Manage windows", "ウィンドウを操作"),
                tr(
                    "Lets a click show, minimize or list the app's windows.",
                    "クリックでウィンドウの表示・最小化・一覧ができます。",
                ),
                &mut self.cfg.running.management,
            );
            hint(
                ui,
                tr(
                    "Shift+click always launches a new instance.",
                    "Shift を押しながらクリックすると、常に新しく起動します。",
                ),
            );
            if !self.cfg.running.management {
                hint(
                    ui,
                    tr(
                        "Clicks keep launching the app until window management is on.",
                        "操作をオンにするまで、クリックは従来どおり起動します。",
                    ),
                );
                return;
            }
            ui.add_space(6.0);
            let r = &mut self.cfg.running;
            row(
                ui,
                tr("Click action", "クリック時の動作"),
                tr(
                    "\"List multiple windows\" opens the list only when the app has more than one window.",
                    "「複数のとき一覧を表示」は、ウィンドウが複数あるときだけ一覧を開きます。",
                ),
                |ui| {
                    segments(ui, &mut r.click, &WindowClick::ALL, WindowClick::label);
                },
            );
            row(
                ui,
                tr("Minimized windows", "最小化中のウィンドウ"),
                tr(
                    "Registered apps only; put every minimized window in its own group; or group only unregistered minimized windows.",
                    "登録アプリのみ。すべての最小化を専用グループ。未登録の最小化だけを専用グループ。",
                ),
                |ui| {
                    segments(
                        ui,
                        &mut r.minimized_view,
                        &MinimizedView::ALL,
                        MinimizedView::label,
                    );
                },
            );
            toggle_row(
                ui,
                tr("Current monitor only", "今のモニターだけ"),
                "",
                &mut r.current_monitor,
            );
            toggle_row(
                ui,
                tr("Minimized windows only", "最小化中だけ"),
                "",
                &mut r.only_minimized,
            );
            let mut hover = r.hover_ms != 0;
            if toggle_row(
                ui,
                tr("Open list on hover", "ホバーで一覧を開く"),
                tr(
                    "0 turns this off. When on, wait 300–2000 ms.",
                    "オフのときは無効です。オンのときは 300〜2000 ミリ秒待ちます。",
                ),
                &mut hover,
            ) {
                r.hover_ms = if hover { 500 } else { 0 };
            }
            if r.hover_ms != 0 {
                slider_row(
                    ui,
                    tr("Hover delay", "ホバーまでの時間"),
                    "",
                    &mut r.hover_ms,
                    300..=2000,
                    " ms",
                );
                toggle_row(
                    ui,
                    tr("Hover only for multiple windows", "複数のときだけホバー"),
                    tr(
                        "Do not open the list on hover when the app has a single window.",
                        "ウィンドウが 1 つだけのときは、ホバーしても一覧を開きません。",
                    ),
                    &mut r.hover_multiple,
                );
            }
        });
    }

    fn running_list_card(&mut self, ui: &mut egui::Ui) {
        card(ui, tr("Window List", "ウィンドウ一覧"), |ui| {
            if !self.cfg.running.management {
                hint(
                    ui,
                    tr(
                        "Turn on window management to choose how the list looks.",
                        "一覧の見た目は、ウィンドウの操作をオンにすると設定できます。",
                    ),
                );
                return;
            }
            let lightweight = self.cfg.effects.lightweight;
            lightweight_note(
                ui,
                &mut self.cfg.effects.lightweight,
                tr("Thumbnail previews are", "サムネイル表示"),
            );
            let dark = crate::dock::glass::is_dark(self.cfg.glass.theme);
            let blurs = !lightweight && self.backdrop_state.is_none_or(|(_, _, on)| on);
            ui.add_space(6.0);
            list_preview(ui, &self.cfg.running, dark);
            ui.add_space(8.0);
            let chosen = self.cfg.running.list;
            let effective = chosen.effective(lightweight);
            let r = &mut self.cfg.running;
            row(
                ui,
                tr("List style", "一覧の表示"),
                tr(
                    "In Lightweight Mode, thumbnail styles use icons. Your choice is kept.",
                    "軽量モードではサムネイル表示をアイコンに切り替えます。選んだ表示はそのまま残ります。",
                ),
                |ui| {
                    segments(ui, &mut r.list, &WindowList::ALL, WindowList::label);
                },
            );
            if effective != chosen {
                hint(
                    ui,
                    tr(
                        "Showing icons while Lightweight Mode is on.",
                        "軽量モード中はアイコンで表示します。",
                    ),
                );
            }
            row(ui, tr("List color", "一覧の色"), "", |ui| {
                ui::optional_color(
                    ui,
                    &mut r.list_color,
                    tr("Match theme", "テーマに合わせる"),
                    "#3A4050",
                );
            });
            slider_row(
                ui,
                tr("List opacity", "一覧の不透明度"),
                tr(
                    "0 = fully transparent, 100 = opaque. Text color and outline adjust to stay readable.",
                    "0 で透明、100 で不透明。文字の色と縁取りは読みやすいように自動で変わります。",
                ),
                &mut r.list_opacity,
                0..=100,
                " %",
            );
            if !blurs && r.list_opacity < 100 {
                hint(
                    ui,
                    if lightweight {
                        tr(
                            "What is behind the list is not blurred in Lightweight Mode.",
                            "軽量モードでは一覧の後ろをぼかしません。",
                        )
                    } else {
                        tr(
                            "What is behind the list is not blurred while Windows \"Transparency effects\" are off (Settings > Personalization > Colors).",
                            "Windows の「透明効果」がオフのため、一覧の後ろはぼけずにそのまま見えます（設定 → 個人用設定 → 色）。",
                        )
                    },
                );
            }
            match effective {
                WindowList::Text => {}
                WindowList::Details | WindowList::Icons => {
                    slider_row(
                        ui,
                        tr("List icon size", "一覧のアイコンサイズ"),
                        "",
                        &mut r.icon_size,
                        16..=64,
                        " px",
                    );
                }
                WindowList::Strip | WindowList::Grid => {
                    slider_row(
                        ui,
                        tr("Thumbnail size", "サムネイルの大きさ"),
                        "",
                        &mut r.thumbnail_size,
                        96..=320,
                        " px",
                    );
                }
            }
            slider_row(
                ui,
                tr("List spacing", "一覧の間隔"),
                "",
                &mut r.spacing,
                2..=24,
                " px",
            );
            slider_row(
                ui,
                tr("Items per page", "1 ページの件数"),
                tr(
                    "Extra windows stay available on the next page.",
                    "入りきらないウィンドウは次のページで開けます。",
                ),
                &mut r.limit,
                1..=30,
                "",
            );
            if matches!(effective, WindowList::Grid | WindowList::Icons) {
                slider_row(ui, tr("Columns", "列数"), "", &mut r.columns, 1..=8, "");
            }
            if effective != WindowList::Text {
                toggle_row(ui, tr("Show titles", "タイトルを表示"), "", &mut r.titles);
            }
            toggle_row(
                ui,
                tr("Close button", "閉じるボタン"),
                "",
                &mut r.close_button,
            );
            row(ui, tr("Sort windows", "並べ替え"), "", |ui| {
                segments(ui, &mut r.sort, &WindowSort::ALL, WindowSort::label);
            });
        });
    }
}

/// Two rows of the window list over a wallpaper, in the colors the dock will use.
fn list_preview(ui: &mut egui::Ui, running: &crate::config::RunningConfig, dark: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let paint = |(rgb, a): (Rgb, f32)| {
        Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (a * 255.0).round() as u8)
    };
    let opacity = f32::from(running.list_opacity) / 100.0;
    let c = colors(dark, try_parse_color(&running.list_color), opacity);
    let painter = ui.painter().with_clip_rect(rect);
    let wallpaper = backdrop_texture(ui.ctx(), dark);
    painter.add(
        egui::epaint::RectShape::filled(rect, 12.0, Color32::WHITE).with_texture(
            wallpaper.id(),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        ),
    );
    let pane = Rect::from_center_size(rect.center(), vec2((rect.width() - 32.0).min(300.0), 80.0));
    painter.rect_filled(pane, 16.0, paint((c.body, center_opacity(opacity))));
    let rim = Stroke::new(1.0, paint(([255; 3], c.rim)));
    painter.rect_stroke(pane, 16.0, rim, StrokeKind::Inside);
    for (i, (title, state)) in [
        (tr("Meeting notes", "会議のメモ"), tr("Active", "使用中")),
        (tr("Pictures", "ピクチャ"), tr("Minimized", "最小化")),
    ]
    .into_iter()
    .enumerate()
    {
        let row = Rect::from_min_size(
            pane.min + vec2(8.0, 8.0 + 34.0 * i as f32),
            vec2(pane.width() - 16.0, 30.0),
        );
        if i == 0 {
            painter.rect_filled(row, 10.0, paint(c.selected));
            let mark = Rect::from_center_size(row.left_center() + vec2(6.0, 0.0), vec2(3.0, 14.0));
            painter.rect_filled(mark, 1.5, paint((c.accent, 1.0)));
        }
        let ink = if i == 0 { c.text } else { c.muted };
        for (at, align, size, text, ink) in [
            (
                row.left_center() + vec2(16.0, 0.0),
                Align2::LEFT_CENTER,
                13.0,
                title,
                ink,
            ),
            (
                row.right_center() - vec2(12.0, 0.0),
                Align2::RIGHT_CENTER,
                12.0,
                state,
                c.muted,
            ),
        ] {
            let font = FontId::proportional(size);
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                let halo = paint((c.halo.0, 0.6 * c.halo.1));
                painter.text(at + vec2(dx, dy), align, text, font.clone(), halo);
            }
            // Small text is fainter here than in the list, so draw it twice.
            for _ in 0..2 {
                painter.text(at, align, text, font.clone(), paint((ink, 1.0)));
            }
        }
    }
}

fn indicator_preview(
    ui: &mut egui::Ui,
    running: &crate::config::RunningConfig,
    sample: &[Option<TextureHandle>],
    dark: bool,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        12.0,
        if dark {
            Color32::from_white_alpha(16)
        } else {
            Color32::from_black_alpha(12)
        },
    );
    let icon = 40.0;
    let thumbs: Vec<Option<&TextureHandle>> = if sample.is_empty() {
        vec![None]
    } else {
        sample.iter().take(4).map(Option::as_ref).collect()
    };
    let count = thumbs.len();
    let gap = 18.0;
    let total = count as f32 * icon + (count.saturating_sub(1) as f32) * gap;
    let mut x = rect.center().x - total * 0.5;
    let y = rect.center().y - icon * 0.5;
    let color = preview_color(running, dark);
    for (i, thumb) in thumbs.into_iter().enumerate() {
        let icon_rect = Rect::from_min_size(pos2(x, y), vec2(icon, icon));
        if let Some(tex) = thumb {
            painter.image(
                tex.id(),
                icon_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(
                icon_rect,
                8.0,
                Color32::from_gray(if dark { 70 } else { 190 }),
            );
        }
        if i == 0 || running.minimized {
            draw_indicator(painter, icon_rect, running, color);
        }
        x += icon + gap;
    }
}

fn preview_color(running: &crate::config::RunningConfig, dark: bool) -> Color32 {
    let rgb = match running.color_mode {
        IndicatorColor::Fixed => parse_color(&running.color),
        IndicatorColor::Icon => [120, 180, 255],
        IndicatorColor::Theme => {
            if dark {
                [230, 236, 255]
            } else {
                [40, 90, 180]
            }
        }
    };
    Color32::from_rgba_unmultiplied(
        rgb[0],
        rgb[1],
        rgb[2],
        (running.opacity as u16 * 255 / 100) as u8,
    )
}

fn draw_indicator(
    painter: &egui::Painter,
    icon: Rect,
    running: &crate::config::RunningConfig,
    color: Color32,
) {
    let size = running.size as f32;
    let gap = if running.inside {
        0.0
    } else {
        running.gap as f32
    };
    let (cx, cy) = match running.side {
        IndicatorSide::Auto | IndicatorSide::Edge | IndicatorSide::Bottom => {
            (icon.center().x, icon.bottom() + gap + size * 0.5)
        }
        IndicatorSide::Center | IndicatorSide::Top => {
            (icon.center().x, icon.top() - gap - size * 0.5)
        }
        IndicatorSide::Left => (icon.left() - gap - size * 0.5, icon.center().y),
        IndicatorSide::Right => (icon.right() + gap + size * 0.5, icon.center().y),
    };
    let at = pos2(cx, cy);
    match running.shape {
        IndicatorShape::Dot => {
            painter.circle_filled(at, size * 0.5, color);
        }
        IndicatorShape::Line => {
            painter.rect_filled(
                Rect::from_center_size(at, vec2(size * 2.4, (size * 0.35).max(1.5))),
                2.0,
                color,
            );
        }
        IndicatorShape::Pill => {
            painter.rect_filled(
                Rect::from_center_size(at, vec2(size * 2.2, size * 0.7)),
                size,
                color,
            );
        }
        IndicatorShape::Dots => {
            for dx in [-size, 0.0, size] {
                painter.circle_filled(pos2(at.x + dx, at.y), size * 0.28, color);
            }
        }
        IndicatorShape::Triangle => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(at.x, at.y - size * 0.55),
                    pos2(at.x - size * 0.5, at.y + size * 0.4),
                    pos2(at.x + size * 0.5, at.y + size * 0.4),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        IndicatorShape::Ring => {
            painter.circle_stroke(
                at,
                size * 0.5,
                egui::Stroke::new((size * 0.22).max(1.0), color),
            );
        }
        IndicatorShape::Highlight => {
            painter.rect_filled(icon.expand(2.0), 8.0, color.gamma_multiply(0.28));
        }
        IndicatorShape::Glow => {
            painter.circle_filled(
                icon.center(),
                icon.width() * 0.62,
                color.gamma_multiply(0.22),
            );
        }
        IndicatorShape::Badge => {
            painter.circle_filled(
                pos2(icon.right() - 2.0, icon.top() + 2.0),
                (size * 0.55).max(4.0),
                color,
            );
        }
    }
}
