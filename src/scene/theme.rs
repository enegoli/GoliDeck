//! Colors of scenes: on the glass of a panel, and on the tiles of the dock.

use super::{Ink, Rgb};
use crate::config::{IconShape, IconStyle, try_parse_color};
use crate::dock::shapes::CLEAR;
use crate::dock::window_list::colors::{Colors, center_opacity, colors, contrast, mix};

/// What a widget on the dock lies on.
#[derive(Clone, PartialEq, Debug)]
pub struct Ground {
    pub style: IconStyle,
    /// The dock behind it is dark.
    pub dark: bool,
}

pub struct Theme {
    pub dark: bool,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub faint: Rgb,
    pub good: Rgb,
    pub warn: Rgb,
    pub bad: Rgb,
    /// Ground of text fields. Their text is `text`.
    pub field: Rgb,
    /// Only for a widget on the dock. Signs have a halo there, too.
    pub ground: Option<Ground>,
    /// Color of glass buttons and tracks, and their opacity: at rest and under the pointer.
    pub tint: Rgb,
    pub glass: (f32, f32),
    pub rim: f32,
    pub halo: (Rgb, f32),
}

const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [10, 14, 22];

/// Opacity of the glass of a panel when Windows cannot blur what is behind it. The wish
/// still counts, but its long texts can always be read.
pub fn solid(opacity: f32) -> f32 {
    0.88 + 0.12 * opacity
}

/// `ink`, or what is sure to be seen instead of it.
fn seen(ink: Rgb, ground: Rgb, least: f32, instead: Rgb) -> Rgb {
    if contrast(ink, ground) >= least { ink } else { instead }
}

impl Theme {
    /// `tint`: a color of the glass that the user has chosen, `opacity`: of that glass.
    pub fn panel(dark: bool, tint: Option<Rgb>, opacity: f32) -> Theme {
        let c: Colors = colors(dark, tint, opacity);
        let dark = c.dark;
        let muted = if dark { [196, 204, 218] } else { [66, 74, 92] };
        let glass = if dark { (0.10, 0.20) } else { (0.07, 0.14) };
        let accent = seen(if dark { [92, 160, 255] } else { [22, 104, 232] }, c.body, 2.6, c.text);
        let button = mix(c.body, c.tint, glass.1);
        let signal = |bright: Rgb, deep: Rgb| {
            let ink = if dark { bright } else { deep };
            seen(seen(ink, c.body, 3.0, c.text), button, 2.6, c.text)
        };
        Theme {
            dark,
            text: c.text,
            muted: seen(muted, c.body, 4.5, c.text),
            accent,
            on_accent: if contrast(BLACK, accent) >= contrast(WHITE, accent) { [8, 18, 36] } else { WHITE },
            faint: mix(c.text, c.body, 0.52),
            good: signal([98, 214, 140], [12, 112, 56]),
            warn: signal([255, 190, 84], [150, 84, 0]),
            bad: signal([255, 122, 116], [204, 44, 38]),
            field: if dark { [20, 24, 33] } else { [252, 253, 255] },
            ground: None,
            tint: c.tint,
            glass,
            rim: if dark { 0.22 } else { 0.55 },
            halo: c.halo,
        }
    }

    /// For a widget on a `dark` or light dock. `ink`: the color of its text and signs, if the
    /// user has chosen one.
    pub fn tile(style: IconStyle, dark: bool, ink: Option<Rgb>) -> Theme {
        let body = try_parse_color(&style.bg_color).unwrap_or(CLEAR[usize::from(dark)]);
        let body = match try_parse_color(&style.bg_color2) {
            Some(below) if style.gradient => mix(body, below, 0.5),
            _ => body,
        };
        let opacity = if style.shape == IconShape::None { 0.0 } else { center_opacity(style.bg_opacity as f32 / 100.0) };
        // What is behind the dock is not known. Its own color is the best guess.
        let ground = mix(if dark { [38, 42, 52] } else { [224, 230, 240] }, body, opacity);
        // White is what the eye expects on colored glass.
        let bright = match ink {
            Some(ink) => contrast(ink, BLACK) >= contrast(ink, WHITE),
            None => contrast(WHITE, ground) >= 2.5,
        };
        let base = Theme::panel(bright, None, 1.0);
        let text = ink.unwrap_or(base.text);
        let muted = ink.unwrap_or(if bright { [222, 228, 238] } else { [44, 51, 68] });
        let see = |ink: Rgb| seen(ink, ground, 2.4, text);
        let accent = see(base.accent);
        Theme {
            text,
            muted,
            accent,
            on_accent: if contrast(BLACK, accent) >= contrast(WHITE, accent) { BLACK } else { WHITE },
            faint: mix(text, ground, 0.5),
            good: see(base.good),
            warn: see(base.warn),
            bad: see(base.bad),
            halo: halo(if bright { BLACK } else { WHITE }, [text, muted], body, opacity),
            ground: Some(Ground { style, dark }),
            ..base
        }
    }

    pub fn ink(&self, ink: Ink) -> Rgb {
        match ink {
            Ink::Text => self.text,
            Ink::Muted => self.muted,
            Ink::Faint => self.faint,
            Ink::Accent => self.accent,
            Ink::OnAccent => self.on_accent,
            Ink::Good => self.good,
            Ink::Warn => self.warn,
            Ink::Bad => self.bad,
        }
    }
}

/// The weakest halo with which text can be read on this glass over a black window as well as
/// over a white one: nothing is blurred while the transparency effects of Windows are off.
fn halo(rgb: Rgb, [text, muted]: [Rgb; 2], body: Rgb, opacity: f32) -> (Rgb, f32) {
    let read = |strength: f32| {
        [[0; 3], WHITE].into_iter().all(|desktop| {
            let near = mix(mix(desktop, body, opacity), rgb, strength);
            contrast(text, near) >= 4.5 && contrast(muted, near) >= 3.6
        })
    };
    let step = (0..=20).find(|&step| read(step as f32 / 20.0)).unwrap_or(20);
    (rgb, step as f32 / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WidgetCategory;
    use crate::widget_icons::category_color;

    #[test]
    fn everything_can_be_read_on_its_ground() {
        let tints = [None, Some(WHITE), Some([0; 3]), Some([200, 30, 40]), Some([40, 90, 220]), Some([250, 210, 60]), Some([128; 3])];
        for (dark, tint) in [true, false].into_iter().flat_map(|d| tints.map(|t| (d, t))) {
            let panel = Theme::panel(dark, tint, 1.0);
            let ground = colors(dark, tint, 1.0).body;
            let least = contrast(panel.text, ground).min(4.5);
            assert!(least >= 4.0, "{dark} {tint:?}");
            for ink in [Ink::Text, Ink::Muted, Ink::Good, Ink::Warn, Ink::Bad] {
                let least = if matches!(ink, Ink::Text | Ink::Muted) { least } else { 3.0 };
                assert!(contrast(panel.ink(ink), ground) >= least, "{dark} {tint:?} {ink:?}");
                let button = mix(ground, panel.tint, panel.glass.1);
                assert!(contrast(panel.ink(ink), button) >= 2.4, "{dark} {tint:?} {ink:?} on a button");
            }
            assert!(contrast(panel.accent, ground) >= 2.6, "{dark} {tint:?}");
            assert!(contrast(panel.text, panel.field) >= 7.0);
            assert!(contrast(panel.on_accent, panel.accent) >= 4.0, "{dark} {tint:?}");
        }
        // Black text of the panel, over a black window that shines through.
        for dark in [true, false] {
            let behind = if dark { WHITE } else { [0; 3] };
            let panel = Theme::panel(dark, None, solid(0.0));
            let ground = mix(behind, colors(dark, None, 1.0).body, solid(0.0));
            assert!(contrast(panel.text, ground) >= 7.0 && contrast(panel.muted, ground) >= 4.0, "{dark}");
        }
    }

    fn glass(color: &str, bg_opacity: u8) -> IconStyle {
        IconStyle { shape: IconShape::Rounded, bg_color: color.into(), bg_opacity, ..Default::default() }
    }

    #[test]
    fn clear_tiles_can_be_read_over_black_and_white_windows() {
        for (dark, color, opacity) in [true, false].into_iter().flat_map(|dark| {
            ["", "#FFFFFF", "#000000", "#D9730D", "#3A62D8", "#808080"]
                .into_iter()
                .flat_map(move |color| [0, 34, 70, 100].map(|opacity| (dark, color, opacity)))
        }) {
            let theme = Theme::tile(glass(color, opacity), dark, None);
            let body = try_parse_color(color).unwrap_or(CLEAR[usize::from(dark)]);
            for desktop in [[0; 3], WHITE] {
                let pane = mix(desktop, body, center_opacity(opacity as f32 / 100.0));
                let near = mix(pane, theme.halo.0, theme.halo.1);
                let what = format!("{dark} {color} {opacity} over {desktop:?}");
                assert!(contrast(theme.text, near) >= 4.4, "{what}");
                assert!(contrast(theme.muted, near) >= 3.5, "{what}");
            }
        }
        // The denser the glass, the less it needs the halo.
        for dark in [true, false] {
            assert_eq!(Theme::tile(glass("", 100), dark, None).halo.1, 0.0);
            assert!(Theme::tile(glass("", 34), dark, None).halo.1 > 0.1);
        }
    }

    #[test]
    fn text_follows_the_glass_unless_it_has_a_color_of_its_own() {
        let bright = |color, opacity, dark| Theme::tile(glass(color, opacity), dark, None).text[0] > 128;
        // Without a color: as the dock.
        assert!(bright("", 34, true) && !bright("", 34, false));
        // Dense glass decides, clear glass does not.
        assert!(!bright("#FFFFFF", 90, true) && bright("#000000", 90, false));
        assert!(bright("#FFFFFF", 10, true) && !bright("#000000", 10, false));
        for category in WidgetCategory::ALL {
            let [r, g, b] = category_color(Some(category));
            let theme = Theme::tile(glass(&format!("#{r:02X}{g:02X}{b:02X}"), 86), false, None);
            assert!(theme.dark && theme.text[0] > 200, "white on {category:?}");
        }
        let own = Theme::tile(glass("", 34), true, Some([1, 2, 3]));
        assert_eq!((own.ink(Ink::Text), own.ink(Ink::Muted)), ([1, 2, 3], [1, 2, 3]));
        assert_eq!(own.halo.0, WHITE, "dark text needs light around it");
    }
}
