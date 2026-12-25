//! The "Icons", "Dock" and "General" tabs, and the index used by the search box.
//!
//! Each tab lays its cards out in two columns (side by side in a wide window, one after
//! the other otherwise), and what belongs together stays in one column.

mod decks;
mod dock;
mod general;
mod icons;
mod running;
mod search;
mod widgets;

use eframe::egui;
use egui::{Color32, RichText, TextureHandle, Vec2};

pub use self::search::search;
pub(super) use self::widgets::WidgetView;
use super::ui::{glyph, icon_button};
use super::{Confirm, Page, SettingsApp};
use crate::config::{Config, Item};

/// Lays out animation controls on the left and a live preview on the right when wide,
/// or stacks the preview above the controls on narrow windows.
pub(super) fn split_preview(
    ui: &mut egui::Ui,
    preview_w: f32,
    controls: impl FnOnce(&mut egui::Ui),
    preview: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    if avail >= 640.0 {
        let gap = 14.0;
        let pw = preview_w.min(avail * 0.32).max(220.0);
        let cw = (avail - pw - gap).max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                Vec2::new(cw, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(cw);
                    ui.set_max_width(cw);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.spacing_mut().slider_width = (cw - 270.0).clamp(120.0, 200.0);
                    controls(ui);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(pw, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(pw);
                    ui.set_max_width(pw);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    preview(ui);
                },
            );
        });
    } else {
        preview(ui);
        ui.add_space(8.0);
        controls(ui);
    }
}

/// Note above settings that the lightweight mode ("General" tab) turns off, with a
/// button to turn it off right here.
pub(super) fn lightweight_note(ui: &mut egui::Ui, lightweight: &mut bool, what: &str) {
    if !*lightweight {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let msg = if crate::i18n::is_ja() {
            format!("軽量モードがオンのため、{what}は停止しています。")
        } else {
            format!("{what} paused while Lightweight Mode is enabled.")
        };
        ui.label(
            RichText::new(msg)
                .small()
                .color(Color32::from_rgb(220, 160, 60)),
        );
        if ui
            .small_button(crate::i18n::tr(
                "Turn off Lightweight Mode",
                "軽量モードをオフにする",
            ))
            .clicked()
        {
            *lightweight = false;
        }
    });
    ui.add_space(4.0);
}

impl SettingsApp {
    /// Sample icons from the user's dock items for live previews.
    pub(super) fn sample_icons(
        &mut self,
        ctx: &egui::Context,
        count: usize,
    ) -> Vec<Option<TextureHandle>> {
        let items: Vec<Item> = self
            .view()
            .items
            .iter()
            .map(|&i| &self.cfg.items[i])
            .filter(|it| !it.kind.is_divider())
            .take(count)
            .cloned()
            .collect();
        items
            .iter()
            .map(|it| self.thumbs.item(ctx, it, &self.cfg.icon_style, 64))
            .collect()
    }

    /// The button that puts a tab's settings back, at the end of the tab.
    pub(super) fn reset_footer(&mut self, ui: &mut egui::Ui, page: Page) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if icon_button(
                ui,
                glyph::RESET,
                crate::i18n::tr(
                    "Reset this tab to defaults...",
                    "このタブの設定を初期値に戻す...",
                ),
            )
            .clicked()
            {
                self.confirm = Some(Confirm::ResetPage(page));
            }
        });
    }

    /// Puts the settings of a tab back to their defaults (each tab exactly the settings it
    /// shows; the items, and the scroll boundaries among them, stay).
    pub(super) fn reset_page(&mut self, page: Page) {
        if page == Page::Decks {
            self.reset_decks_page();
        }
        let d = Config::default();
        let c = &mut self.cfg;
        match page {
            Page::Items | Page::Decks | Page::General => {}
            Page::Widgets => c.widgets = d.widgets,
            Page::Running => {
                c.running = d.running;
            }
            Page::Icons => {
                let (i, di) = (&mut c.icons, &d.icons);
                i.size = di.size;
                i.spacing = di.spacing;
                i.opacity = di.opacity;
                i.zoom_opaque = di.zoom_opaque;
                i.zoom_effect = di.zoom_effect;
                i.zoom_size = di.zoom_size.max(di.size);
                i.zoom_width = di.zoom_width;
                i.zoom_duration_ms = di.zoom_duration_ms;
                let (e, de) = (&mut c.effects, &d.effects);
                e.glow = de.glow;
                e.glow_color = de.glow_color.clone();
                e.glow_strength = de.glow_strength;
                e.launch_strength = de.launch_strength;
                e.launch_ms = de.launch_ms;
                e.launch_repeat = de.launch_repeat;
                e.stack_effect = de.stack_effect;
                e.stack_ms = de.stack_ms;
                e.add_remove = de.add_remove;
                e.add_remove_ms = de.add_remove_ms;
                e.reorder = de.reorder;
                e.reorder_ms = de.reorder_ms;
                c.behavior.click_effect = d.behavior.click_effect;
                let (s, ds) = (&mut c.style, &d.style);
                s.label_mode = ds.label_mode;
                s.font_family = ds.font_family.clone();
                s.font_size = ds.font_size;
                s.font_bold = ds.font_bold;
                s.font_italic = ds.font_italic;
                s.font_color = ds.font_color.clone();
                s.outline_color = ds.outline_color.clone();
                s.outline_opacity = ds.outline_opacity;
                s.shadow_color = ds.shadow_color.clone();
                s.shadow_opacity = ds.shadow_opacity;
                c.icon_style = d.icon_style;
            }
            Page::Dock => {
                c.position = d.position.clone();
                let (i, di) = (&mut c.icons, &d.icons);
                i.max_visible = di.max_visible;
                i.scroll_buttons = di.scroll_buttons;
                i.scroll_wheel = di.scroll_wheel;
                i.scroll_cursor = di.scroll_cursor;
                i.scroll_ms = di.scroll_ms;
                let (b, db) = (&mut c.behavior, &d.behavior);
                b.auto_hide = db.auto_hide;
                b.auto_hide_delay_ms = db.auto_hide_delay_ms;
                b.auto_hide_duration_ms = db.auto_hide_duration_ms;
                b.popup_on_mouseover = db.popup_on_mouseover;
                b.popup_delay_ms = db.popup_delay_ms;
                b.visible_on_show_desktop = db.visible_on_show_desktop;
                b.toggle_hotkey = db.toggle_hotkey.clone();
                b.set_fullscreen_mode(db.fullscreen_mode());
                b.fullscreen_monitor = db.fullscreen_monitor.clone();
                b.fullscreen_ignore = db.fullscreen_ignore.clone();
                c.effects.show_effect = d.effects.show_effect;
                c.effects.reflection = d.effects.reflection;
                c.effects.reflection_opacity = d.effects.reflection_opacity;
                c.effects.reflection_size = d.effects.reflection_size;
                c.glass = d.glass.clone();
                c.style.background = d.style.background;
                c.style.skin = d.style.skin.clone();
                c.style.skin_opacity = d.style.skin_opacity;
            }
        }
        let status = if crate::i18n::is_ja() {
            format!("「{}」タブの設定を初期値に戻しました。", page.label())
        } else {
            format!(
                "Reset settings on the \"{}\" tab to defaults.",
                page.label()
            )
        };
        self.set_status(status);
    }
}
