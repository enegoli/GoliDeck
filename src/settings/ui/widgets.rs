//! Interactive widgets and layout helpers for the settings window.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::epaint::{Shadow, Shape};
use egui::{Align2, Color32, FontId, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::glass::{rim, surface, vgradient};
use super::{ACCENT, ACCENT_LIGHT, LABEL_W, has_icons, icon_family, ink, look, text_color, white};
use crate::config::{format_color, parse_color, try_parse_color};

/// The selected look of an item: a glossy accent pill with a soft glow; `t` fades it.
fn accent_pill(painter: &egui::Painter, rect: Rect, r: f32, t: f32) {
    if t <= 0.0 {
        return;
    }
    painter.add(
        Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: ACCENT.gamma_multiply(0.45 * t),
        }
        .as_shape(rect, r),
    );
    painter.add(Shape::mesh(vgradient(
        rect,
        r,
        ACCENT_LIGHT.gamma_multiply(t),
        ACCENT.gamma_multiply(t),
        1.0,
    )));
    painter.add(Shape::mesh(vgradient(
        rect,
        r,
        white((70.0 * t) as u8),
        Color32::TRANSPARENT,
        0.5,
    )));
    painter.add(rim(
        rect,
        r,
        white((150.0 * t) as u8),
        white((30.0 * t) as u8),
    ));
}

const TAB_FONT: f32 = 14.5;
/// Beside the label of a tab without an icon: those are for narrow windows.
const TAB_PAD: f32 = 13.0;

/// How wide `tab` is.
pub fn tab_width(ui: &Ui, icon: bool, label: &str) -> f32 {
    let font = FontId::proportional(TAB_FONT);
    let text = ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE);
    text.size().x + if icon && has_icons(ui.ctx()) { 58.0 } else { 2.0 * TAB_PAD }
}

/// A tab of the bar at the top of the window: icon (if there is room for it) and label,
/// the selected one on an accent pill.
pub fn tab(ui: &mut Ui, selected: bool, icon: Option<char>, label: &str) -> egui::Response {
    let font = FontId::proportional(TAB_FONT);
    let icon = icon.filter(|_| has_icons(ui.ctx()));
    let h = 36.0;
    let w = tab_width(ui, icon.is_some(), label);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let dark = look(ui.ctx()).dark;
        let t = ui.ctx().animate_bool_with_time(resp.id, selected, 0.16);
        let painter = ui.painter();
        let r = h * 0.5;
        if t < 1.0 && resp.hovered() {
            painter.rect_filled(rect, r, if dark { white(18) } else { white(150) });
        }
        accent_pill(painter, rect, r, t);
        let fg = text_color(dark).lerp_to_gamma(Color32::WHITE, t);
        let mut x = rect.left() + if icon.is_some() { 18.0 } else { TAB_PAD };
        if let Some(c) = icon {
            painter.text(
                pos2(x + 8.0, rect.center().y),
                Align2::CENTER_CENTER,
                c,
                FontId::new(15.5, icon_family()),
                fg,
            );
            x += 22.0;
        }
        painter.text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
    }
    resp
}

/// Lays out `add` in a column `w` wide, centered in the width there is.
pub fn centered<R>(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_width();
    let w = w.min(avail);
    let pad = ((avail - w) * 0.5).floor();
    let spacing = ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(pad);
        ui.allocate_ui_with_layout(
            vec2(w, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.x = spacing;
                add(ui)
            },
        )
        .inner
    })
    .inner
}

/// The rows of a card stand in two columns from this width on.
pub const SIDE_BY_SIDE: f32 = 780.0;

/// Cards in two columns side by side when `wide`; otherwise the first column, then the
/// second.
pub fn columns(ui: &mut Ui, wide: bool, mut add: impl FnMut(&mut Ui, usize)) {
    if !wide {
        add(ui, 0);
        add(ui, 1);
        return;
    }
    let gap = 14.0;
    let w = ((ui.available_width() - gap) * 0.5).floor();
    let spacing = ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for col in 0..2 {
            ui.allocate_ui_with_layout(
                vec2(w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.x = spacing;
                    add(ui, col);
                },
            );
        }
    });
}

/// On / off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let size = vec2(46.0, 26.0);
    let (outer, mut resp) = ui.allocate_exact_size(
        vec2(size.x, ui.spacing().interact_size.y.max(size.y)),
        Sense::click(),
    );
    let rect = Rect::from_center_size(outer.center(), size);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, value, ""));
    if ui.is_rect_visible(rect) {
        let dark = look(ui.ctx()).dark;
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let dim = if enabled { 1.0 } else { 0.45 };
        let painter = ui.painter();
        let r = rect.height() * 0.5;
        let off = if dark { white(40) } else { ink(36) };
        painter.rect_filled(rect, r, off.gamma_multiply(dim * (1.0 - t)));
        accent_pill_flat(painter, rect, r, t * dim);
        let cx = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
        let knob = r - 3.0 + if resp.hovered() && enabled { 0.8 } else { 0.0 };
        let center = pos2(cx, rect.center().y);
        painter.circle_filled(
            center + vec2(0.0, 1.0),
            knob + 0.6,
            Color32::from_black_alpha((50.0 * dim) as u8),
        );
        painter.circle_filled(
            center,
            knob,
            Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.8 }),
        );
    }
    resp
}

/// The accent fill of a switch (no glow: switches are many).
fn accent_pill_flat(painter: &egui::Painter, rect: Rect, r: f32, t: f32) {
    if t <= 0.0 {
        return;
    }
    painter.add(Shape::mesh(vgradient(
        rect,
        r,
        ACCENT_LIGHT.gamma_multiply(t),
        ACCENT.gamma_multiply(t),
        1.0,
    )));
    painter.add(rim(
        rect,
        r,
        white((120.0 * t) as u8),
        white((20.0 * t) as u8),
    ));
}

/// A card: a glass panel with a title, holding related settings.
pub fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    surface(ui, 18.0, Margin::symmetric(18, 14), false, |ui| {
        ui.set_width(ui.available_width());
        if !title.is_empty() {
            ui.label(RichText::new(title).strong().size(15.5));
            ui.add_space(6.0);
        }
        add(ui);
    });
    ui.add_space(12.0);
}

/// A colored ground for pictures of what the dock shows, like a desktop behind it.
pub fn stage(rect: Rect, radius: f32, dark: bool) -> Shape {
    let (top, bottom) = if dark {
        (Color32::from_rgb(46, 62, 108), Color32::from_rgb(92, 62, 112))
    } else {
        (Color32::from_rgb(158, 190, 236), Color32::from_rgb(206, 186, 228))
    };
    Shape::mesh(vgradient(rect, radius, top, bottom, 1.0))
}

/// A subtle horizontal divider inside a card.
pub fn divider(ui: &mut Ui) {
    ui.add_space(4.0);
    let dark = look(ui.ctx()).dark;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let col = if dark { white(22) } else { ink(20) };
        ui.painter()
            .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, col));
    }
    ui.add_space(4.0);
}

// --- search highlight -------------------------------------------------------

#[derive(Clone)]
struct Highlight {
    label: String,
    since: Instant,
    scrolled: bool,
}

fn hl_id() -> egui::Id {
    egui::Id::unique("golideck-settings-highlight")
}

/// Highlights the row with this label for a moment and scrolls it into view.
pub fn set_highlight(ctx: &egui::Context, label: &str) {
    ctx.data_mut(|d| {
        d.insert_temp(
            hl_id(),
            Highlight {
                label: label.to_string(),
                since: Instant::now(),
                scrolled: false,
            },
        )
    });
}

/// (highlighted, needs scrolling)
fn highlight_of(ctx: &egui::Context, label: &str) -> (bool, bool) {
    let Some(h) = ctx.data(|d| d.get_temp::<Highlight>(hl_id())) else {
        return (false, false);
    };
    if h.label != label {
        return (false, false);
    }
    if h.since.elapsed() > Duration::from_millis(2200) {
        ctx.data_mut(|d| d.remove::<Highlight>(hl_id()));
        return (false, false);
    }
    ctx.request_repaint_after(Duration::from_millis(100));
    if !h.scrolled {
        ctx.data_mut(|d| d.insert_temp(hl_id(), Highlight { scrolled: true, ..h }));
        return (true, true);
    }
    (true, false)
}

// --- rows ---------------------------------------------------------------------

/// A setting: its name (and an explanation) on the left, the control on the right.
/// The name lines up with the middle of the control's first line.
pub fn row<R>(ui: &mut Ui, label: &str, explain: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (hl, scroll) = highlight_of(ui.ctx(), label);
    let fill = if hl {
        ACCENT.gamma_multiply(0.22)
    } else {
        Color32::TRANSPARENT
    };
    let inner = egui::Frame::new()
        .fill(fill)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(4, 3))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(LABEL_W.min(ui.available_width() * 0.32));
                    let line = ui.text_style_height(&egui::TextStyle::Body);
                    ui.add_space(((ui.spacing().interact_size.y - line) * 0.5).max(0.0));
                    ui.add(egui::Label::new(label).wrap());
                    if !explain.is_empty() {
                        ui.add(egui::Label::new(RichText::new(explain).small().weak()).wrap());
                    }
                });
                ui.vertical(|ui| add(ui)).inner
            })
            .inner
        });
    if scroll {
        inner.response.scroll_to_me(Some(egui::Align::Center));
    }
    inner.inner
}

/// A row with an on / off switch. Returns true when it was changed.
pub fn toggle_row(ui: &mut Ui, label: &str, explain: &str, on: &mut bool) -> bool {
    row(ui, label, explain, |ui| toggle(ui, on).changed())
}

pub fn slider_row<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    explain: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &str,
) -> bool {
    row(ui, label, explain, |ui| {
        ui.add(egui::Slider::new(value, range).suffix(suffix))
            .changed()
    })
}

/// Choice from a short list of values.
pub fn combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    all: &[T],
    label: fn(T) -> &'static str,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(fit(ui, 240.0, 0.0))
        // Eight lines: a list that ends after the fifth hides that there are more.
        .height(304.0)
        .selected_text(label(*value))
        .show_ui(ui, |ui| {
            for &v in all {
                if ui.selectable_value(value, v, label(v)).clicked() {
                    changed = true;
                }
            }
        });
    changed
}

/// Segmented control: a glass track with a raised capsule under the chosen value,
/// which slides to the value that is clicked. Falls back to wrapping buttons when the
/// line is too narrow.
pub fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    all: &[T],
    label: fn(T) -> &'static str,
) -> bool {
    let mut changed = false;
    let font = FontId::proportional(13.5);
    let (pad, h, inner) = (14.0, 28.0, 3.0);
    let galleys: Vec<_> = all
        .iter()
        .map(|&v| {
            ui.painter()
                .layout_no_wrap(label(v).to_string(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + pad * 2.0).collect();
    let total = widths.iter().sum::<f32>() + inner * 2.0;
    if total > ui.available_width() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for &v in all {
                if ui.add(egui::Button::selectable(*value == v, label(v))).clicked()
                    && *value != v
                {
                    *value = v;
                    changed = true;
                }
            }
        });
        return changed;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(total, h + inner * 2.0), Sense::hover());
    let dark = look(ui.ctx()).dark;
    let r = rect.height() * 0.5;
    let mut slots = Vec::with_capacity(all.len());
    let mut x = rect.left() + inner;
    for w in &widths {
        slots.push(Rect::from_min_size(pos2(x, rect.top() + inner), vec2(*w, h)));
        x += w;
    }
    let mut clicked: Option<usize> = None;
    let responses: Vec<egui::Response> = slots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let rr = ui.interact(*s, resp.id.with(i), Sense::click());
            let sel = all[i] == *value;
            let text = label(all[i]);
            rr.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, text)
            });
            if rr.clicked() {
                clicked = Some(i);
            }
            rr
        })
        .collect();
    if let Some(i) = clicked
        && *value != all[i] {
            *value = all[i];
            changed = true;
        }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, r, if dark { white(16) } else { ink(14) });
        painter.rect_stroke(
            rect,
            r,
            Stroke::new(1.0, if dark { white(24) } else { white(200) }),
            StrokeKind::Inside,
        );
        let selected = all.iter().position(|v| *v == *value);
        if let Some(i) = selected {
            let ctx = ui.ctx();
            let x0 = ctx.animate_value_with_time(resp.id.with("x0"), slots[i].left(), 0.18);
            let x1 = ctx.animate_value_with_time(resp.id.with("x1"), slots[i].right(), 0.18);
            let cap = Rect::from_x_y_ranges(x0..=x1, slots[i].y_range());
            let cr = cap.height() * 0.5;
            painter.add(
                Shadow {
                    offset: [0, 2],
                    blur: 8,
                    spread: 0,
                    color: Color32::from_black_alpha(if dark { 70 } else { 30 }),
                }
                .as_shape(cap, cr),
            );
            painter.rect_filled(cap, cr, if dark { white(46) } else { Color32::WHITE });
            painter.add(rim(
                cap,
                cr,
                white(if dark { 70 } else { 255 }),
                white(if dark { 12 } else { 160 }),
            ));
        }
        for (i, (g, s)) in galleys.into_iter().zip(&slots).enumerate() {
            let sel = Some(i) == selected;
            if !sel && responses[i].hovered() {
                painter.rect_filled(
                    s.shrink(1.0),
                    (h - 2.0) * 0.5,
                    if dark { white(14) } else { white(110) },
                );
            }
            let color = if sel {
                text_color(dark)
            } else {
                text_color(dark).gamma_multiply(0.72)
            };
            let pos = s.center() - g.size() * 0.5;
            painter.galley(pos, g, color);
        }
    }
    changed
}

/// Color button with the color as "#RRGGBB" text next to it.
pub fn color_field(ui: &mut Ui, hex: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut c = parse_color(hex);
        if ui.color_edit_button_srgb(&mut c).changed() {
            *hex = format_color(c);
            changed = true;
        }
        let mut text = hex.clone();
        let r = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(76.0)
                .font(egui::TextStyle::Monospace),
        );
        if r.changed() {
            let t = text.trim().to_string();
            let t = if t.starts_with('#') {
                t
            } else {
                format!("#{t}")
            };
            if try_parse_color(&t).is_some() {
                *hex = t.to_uppercase();
                changed = true;
            }
        }
    });
    changed
}

/// Color that may be left to an automatic choice (empty string).
pub fn optional_color(ui: &mut Ui, hex: &mut String, auto_label: &str, default: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut auto = hex.trim().is_empty();
        if ui.checkbox(&mut auto, auto_label).changed() {
            *hex = if auto {
                String::new()
            } else {
                default.to_string()
            };
            changed = true;
        }
        if !auto {
            changed |= color_field(ui, hex);
        }
    });
    changed
}

/// Width for a field that shares its line with `reserve` pixels of buttons: at most
/// `want`, never wider than what is left (so cards do not grow past the window).
pub fn fit(ui: &Ui, want: f32, reserve: f32) -> f32 {
    (ui.available_width() - reserve).min(want).max(60.0)
}

/// The main action of a dialog: a filled accent button.
pub fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(ACCENT)
        .stroke(Stroke::new(1.0, ACCENT_LIGHT))
        .min_size(vec2(96.0, 30.0));
    ui.add(button)
}
