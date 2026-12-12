//! Shared icon-plate & glyph style editor used by both the "Icons" tab and per-item overrides.

use eframe::egui;

use crate::config::{IconColorMode, IconShape, IconStyle};
use crate::i18n::tr;
use crate::settings::ui::{self, color_field, row, segments, toggle, toggle_row};

/// Editor of an icon's look: shape, background, border, shadow, glass, the picture.
pub fn style_editor(ui: &mut egui::Ui, s: &mut IconStyle, salt: &str) {
    let had_plate = s.shape != IconShape::None;
    row(ui, tr("Background shape", "背景の形"), "", |ui| {
        segments(ui, &mut s.shape, &IconShape::ALL, IconShape::label);
    });
    let plate = s.shape != IconShape::None;
    if plate && !had_plate && s.plate_untouched() {
        s.use_liquid_glass();
    }
    if plate {
        if matches!(s.shape, IconShape::Rounded | IconShape::Hexagon) {
            ui::slider_row(ui, tr("Corner radius", "角の丸み"), "", &mut s.corner, 0..=50, " %");
        }
        row(ui, tr("Background color", "背景の色"), "", |ui| {
            color_field(ui, &mut s.bg_color);
            ui.horizontal(|ui| {
                toggle(ui, &mut s.gradient);
                ui.label(tr("Gradient", "グラデーション"));
                if s.gradient {
                    color_field(ui, &mut s.bg_color2);
                }
            });
        });
        ui::slider_row(
            ui,
            tr("Background opacity", "背景の不透明度"),
            tr("At 0%, no background is drawn.", "0 にすると背景は描かれません。"),
            &mut s.bg_opacity,
            0..=100,
            " %",
        );
        row(ui, tr("Border", "枠線"), "", |ui| {
            ui.horizontal(|ui| {
                toggle(ui, &mut s.border);
                if s.border {
                    color_field(ui, &mut s.border_color);
                    ui.add(
                        egui::Slider::new(&mut s.border_width, 0.5..=8.0)
                            .step_by(0.5)
                            .suffix(" px"),
                    );
                }
            });
        });
        toggle_row(
            ui,
            tr("Glass finish", "ガラスの質感"),
            tr(
                "Adds edge refraction and a glossy top highlight (liquid glass look).",
                "縁の光の屈折と上部の反射（リキッドグラス風）。",
            ),
            &mut s.glass,
        );
        if s.bg_opacity < 100 {
            toggle_row(
                ui,
                tr("Background blur", "背景のぼかし"),
                tr(
                    "Blurs what is behind the plate (desktop or skin) like frosted glass.",
                    "背景の向こう側（デスクトップやスキン）をすりガラスのようにぼかします。",
                ),
                &mut s.blur,
            );
        }
        ui::slider_row(
            ui,
            tr("Padding", "余白"),
            tr("Space between the plate edge and the icon image.", "背景とアイコン画像の間の空き。"),
            &mut s.padding,
            0..=40,
            " %",
        );
        ui::divider(ui);
    }
    row(
        ui,
        tr("Shadow", "影"),
        if plate {
            tr("Adds a drop shadow beneath the plate.", "背景の下に影を付けます。")
        } else {
            tr("Adds a drop shadow beneath the icon.", "アイコンの下に影を付けます。")
        },
        |ui| {
            ui.horizontal(|ui| {
                toggle(ui, &mut s.shadow);
                if s.shadow {
                    ui.add(egui::Slider::new(&mut s.shadow_strength, 0..=100).suffix(" %"));
                }
            });
        },
    );
    ui::slider_row(
        ui,
        tr("Image scale", "画像の大きさ"),
        tr("Scale of the icon image inside its slot.", "枠内でのアイコン画像の拡大率。"),
        &mut s.scale,
        20..=150,
        " %",
    );
    ui::slider_row(
        ui,
        tr("Image opacity", "画像の不透明度"),
        tr("Opacity of the icon image itself.", "アイコン画像自体の不透明度。"),
        &mut s.opacity,
        0..=100,
        " %",
    );
    row(
        ui,
        tr("Color", "色"),
        tr(
            "Monochrome fills the icon's silhouette with a single color. Icon library icons also use this color.",
            "単色: アイコンの形のまま 1 色で塗ります。アイコンライブラリのアイコンの色もここで決まります。",
        ),
        |ui| {
            ui.horizontal(|ui| {
                for (mode, label) in [
                    (IconColorMode::Original, tr("Original", "元の色")),
                    (IconColorMode::Mono, tr("Monochrome", "単色")),
                ] {
                    if ui
                        .add(egui::Button::selectable(s.color_mode == mode, label))
                        .clicked()
                    {
                        s.color_mode = mode;
                    }
                }
            });
            let mut auto = s.color.trim().is_empty();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut auto, tr("White (auto)", "白（自動）")).changed() {
                    s.color = if auto {
                        String::new()
                    } else {
                        "#FFFFFF".into()
                    };
                }
                if !auto {
                    color_field(ui, &mut s.color);
                }
            });
        },
    );
    let _ = salt;
}
