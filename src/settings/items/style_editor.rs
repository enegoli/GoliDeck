//! Shared icon-plate & glyph style editor used by both the "Icons" tab and per-item overrides.

use eframe::egui;

use crate::config::{IconColorMode, IconShape, IconStyle, Item, try_parse_color};
use crate::i18n::tr;
use crate::settings::ui::{self, color_field, row, segments, toggle, toggle_row};

/// What a background is behind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Behind {
    DockIcon,
    /// An icon in a group. Nothing is refracted there.
    GroupIcon,
    /// A widget. Its color can follow the dock, and its content has its own margins.
    Widget,
}

/// A color that suits the dock, white, black, or any other one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shade {
    Auto,
    White,
    Black,
    Own,
}

impl Shade {
    const ALL: [Shade; 4] = [Shade::Auto, Shade::White, Shade::Black, Shade::Own];

    fn of(hex: &str) -> Shade {
        match try_parse_color(hex) {
            None => Shade::Auto,
            Some([255, 255, 255]) => Shade::White,
            Some([0, 0, 0]) => Shade::Black,
            Some(_) => Shade::Own,
        }
    }

    /// The color to begin with.
    fn color(self) -> &'static str {
        match self {
            Shade::Auto => "",
            Shade::White => "#FFFFFF",
            Shade::Black => "#000000",
            Shade::Own => "#3A7BEA",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Shade::Auto => tr("Auto", "自動"),
            Shade::White => tr("White", "ホワイト"),
            Shade::Black => tr("Black", "ブラック"),
            Shade::Own => tr("Color", "カラー"),
        }
    }
}

/// Choice of a color for widgets. Empty = automatic.
pub(in crate::settings) fn shade_field(ui: &mut egui::Ui, hex: &mut String) -> bool {
    let mut shade = Shade::of(hex);
    let mut changed = segments(ui, &mut shade, &Shade::ALL, Shade::label);
    if changed {
        *hex = shade.color().into();
    }
    if shade == Shade::Own {
        changed |= color_field(ui, hex);
    }
    changed
}

/// The color that a widget has for its own text and signs. Empty: none of its own.
fn own_text_color(item: &Item) -> String {
    let own = item.custom_image().filter(|s| s.color_mode == IconColorMode::Mono);
    own.map(|s| s.color.clone()).unwrap_or_default()
}

fn set_own_text_color(item: &mut Item, common: &IconStyle, hex: String) {
    item.set_style_overrides(common, item.custom_background().is_some(), !hex.is_empty());
    if !hex.is_empty() && let Some(style) = &mut item.style {
        style.color_mode = IconColorMode::Mono;
        style.color = hex;
    }
}

/// Gives a widget this ground, whatever it has had so far. `common`: that of all widgets.
fn set_own_ground(item: &mut Item, common: &IconStyle, ground: IconStyle) {
    if item.custom_background().is_none() {
        item.set_style_overrides(common, true, item.custom_image().is_some());
    }
    if let Some(own) = &mut item.style {
        *own = IconStyle {
            scale: own.scale,
            opacity: own.opacity,
            color_mode: own.color_mode,
            color: own.color.clone(),
            ..ground
        };
    }
}

/// The look of one widget: that of all widgets, or one of its own. `common`: the former.
pub(in crate::settings) fn widget_look_editor(ui: &mut egui::Ui, item: &mut Item, common: &IconStyle, lightweight: bool) {
    let mut own = item.style.is_some();
    if ui::toggle_row(
        ui,
        tr("Own look for this widget", "このウィジェットだけ見た目を変える"),
        tr("Off: as all widgets.", "オフのときは共通の見た目です。"),
        &mut own,
    ) {
        item.set_style_overrides(common, own, false);
    }
    if !own {
        return;
    }
    let before = item.custom_background().unwrap_or(common).clone();
    let mut ground = before.clone();
    let mut text = own_text_color(item);
    let mut text_changed = false;
    // Two halves of about the same length.
    let wide = ui.available_width() >= ui::SIDE_BY_SIDE;
    ui::columns(ui, wide, |ui, col| {
        if col == 0 {
            shape_and_color(ui, &mut ground, Behind::Widget);
            let label = tr("Text and Signs", "文字とアイコンの色");
            text_changed = row(ui, label, "", |ui| shade_field(ui, &mut text));
        } else {
            finish(ui, &mut ground, lightweight, Behind::Widget);
        }
    });
    if ground != before {
        set_own_ground(item, common, ground);
    }
    if text_changed {
        set_own_text_color(item, common, text);
    }
}

/// Shared look. Item overrides expose the same two editors independently.
pub fn style_editor(ui: &mut egui::Ui, s: &mut IconStyle, lightweight: bool) {
    background_editor(ui, s, lightweight, Behind::DockIcon);
    ui::divider(ui);
    image_editor(ui, s);
}

pub(super) fn background_editor(ui: &mut egui::Ui, s: &mut IconStyle, lightweight: bool, behind: Behind) {
    shape_and_color(ui, s, behind);
    finish(ui, s, lightweight, behind);
}

/// The first half of a background: what it is.
fn shape_and_color(ui: &mut egui::Ui, s: &mut IconStyle, behind: Behind) {
    let widget = behind == Behind::Widget;
    let had_plate = s.shape != IconShape::None;
    row(ui, tr("Background shape", "背景の形"), "", |ui| {
        segments(ui, &mut s.shape, &IconShape::ALL, IconShape::label);
    });
    let plate = s.shape != IconShape::None;
    if plate && !had_plate {
        if !widget && s.plate_untouched() {
            s.use_liquid_glass();
        } else if widget && s.bg_opacity == 0 {
            // The look without tiles, where this one starts from, has nothing to show.
            s.bg_opacity = 50;
        }
    }
    if plate {
        if matches!(s.shape, IconShape::Rounded | IconShape::Hexagon) {
            ui::slider_row(ui, tr("Corner radius", "角の丸み"), "", &mut s.corner, 0..=50, " %");
        }
        row(ui, tr("Background color", "背景の色"), "", |ui| {
            if widget {
                shade_field(ui, &mut s.bg_color);
            } else {
                color_field(ui, &mut s.bg_color);
            }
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
    }
}

/// The other half: what is done with its edge, and with what is behind it.
fn finish(ui: &mut egui::Ui, s: &mut IconStyle, lightweight: bool, behind: Behind) {
    let widget = behind == Behind::Widget;
    let plate = s.shape != IconShape::None;
    if plate {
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
    }
    if behind != Behind::GroupIcon && (plate || !widget) {
        live_option(ui, s, lightweight, widget);
    }
    if plate && !widget {
        ui::slider_row(
            ui,
            tr("Padding", "余白"),
            tr("Space between the plate edge and the icon image.", "背景とアイコン画像の間の空き。"),
            &mut s.padding,
            0..=40,
            " %",
        );
    }
    if widget && !plate {
        return;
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
}

pub(super) fn image_editor(ui: &mut egui::Ui, s: &mut IconStyle) {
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
}

fn live_option(ui: &mut egui::Ui, s: &mut IconStyle, lightweight: bool, widget: bool) {
    let available = !lightweight && s.glass && s.wants_blur();
    row(
        ui,
        if widget {
            tr("Bend the Desktop", "背後をぼかして屈折")
        } else {
            tr("Live icon refraction", "アイコンのリアルタイム屈折")
        },
        if lightweight {
            tr("Disabled in Lightweight Mode.", "軽量モードでは停止します。")
        } else if !available {
            tr(
                "Select a shape, use opacity below 100%, and enable Glass finish and Background blur.",
                "背景の形を選び、不透明度を100%未満にして「ガラスの質感」と「背景のぼかし」をオンにしてください。",
            )
        } else if widget {
            tr(
                "Real glass, live. Uses more CPU.",
                "背後の画面をリアルタイムに映します。CPU 負荷が増えます。",
            )
        } else {
            tr(
                "Bends the desktop along the icon rim, even without a dock background. Uses more CPU.",
                "ドックの背景がなくても、アイコンの縁で背後の映像を屈折させます。CPU負荷が増えます。",
            )
        },
        |ui| {
            ui.add_enabled_ui(available || s.live_refraction, |ui| {
                toggle(ui, &mut s.live_refraction);
            });
        },
    );
    if available || s.live_refraction {
        ui::hint(ui, tr(
            "Reads the dock area into memory only. No saving or uploading. The dock is omitted from supported screenshots and screen sharing while active.",
            "ドックの範囲だけをメモリに読み込み、保存・送信はしません。動作中は対応するスクリーンショットや画面共有にドックが写りません。",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WidgetAction;

    #[test]
    fn a_shade_and_its_color_lead_to_each_other() {
        for shade in Shade::ALL {
            assert_eq!(Shade::of(shade.color()), shade);
        }
        assert_eq!(Shade::of("no color"), Shade::Auto);
        assert_eq!(Shade::of("#fffffe"), Shade::Own);
    }

    #[test]
    fn ground_and_text_of_a_widget_are_set_apart() {
        let common = IconStyle { shape: IconShape::Rounded, bg_opacity: 34, bg_color: String::new(), ..Default::default() };
        let mut item = Item::widget(WidgetAction::Volume.into());
        assert_eq!(own_text_color(&item), "");
        set_own_ground(&mut item, &common, IconStyle { bg_color: "#102030".into(), ..common.clone() });
        assert_eq!(item.custom_background().unwrap().bg_color, "#102030");
        assert!(item.custom_image().is_none(), "the text still follows");
        set_own_text_color(&mut item, &common, "#FFEEDD".into());
        assert_eq!(own_text_color(&item), "#FFEEDD");
        assert_eq!(item.custom_background().unwrap().bg_color, "#102030");
        set_own_ground(&mut item, &common, IconStyle { bg_opacity: 90, ..common.clone() });
        assert_eq!(own_text_color(&item), "#FFEEDD");
        assert_eq!(item.custom_background().unwrap().bg_opacity, 90);
        set_own_text_color(&mut item, &common, String::new());
        assert_eq!((own_text_color(&item), item.custom_background().unwrap().bg_opacity), (String::new(), 90));
        // Only the text: the ground goes on following all widgets.
        let mut item = Item::widget(WidgetAction::Volume.into());
        set_own_text_color(&mut item, &common, "#000000".into());
        assert!(item.custom_background().is_none());
        set_own_text_color(&mut item, &common, String::new());
        assert_eq!(item, Item::widget(WidgetAction::Volume.into()), "nothing is left behind");
    }
}
