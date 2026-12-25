//! Colors of scenes: on the glass of a panel, and on the tiles of the dock.

use super::{Ink, Rgb};
use crate::config::{WidgetCategory, WidgetLook};
use crate::dock::window_list::colors::{Colors, colors, mix};
use crate::widget_icons::category_color;

pub struct Theme {
    pub dark: bool,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub faint: Rgb,
    /// Ground of text fields. Their text is `text`.
    pub field: Rgb,
    /// Color and opacity of the tile, and of its edge.
    pub tile: Option<(Rgb, f32, f32)>,
    /// Color of glass buttons and tracks, and their opacity: at rest and under the pointer.
    pub tint: Rgb,
    pub glass: (f32, f32),
    pub rim: f32,
    pub halo: (Rgb, f32),
}

const WHITE: Rgb = [255; 3];

/// Opacity of glass when Windows cannot blur what is behind it. The wish still counts, but
/// text on it can always be read.
pub fn solid(opacity: f32) -> f32 {
    0.88 + 0.12 * opacity
}

impl Theme {
    /// `opacity`: of the glass that the panel is made of.
    pub fn panel(dark: bool, opacity: f32) -> Theme {
        let c: Colors = colors(dark, None, opacity);
        Theme {
            dark,
            text: c.text,
            muted: if dark { [196, 204, 218] } else { [66, 74, 92] },
            accent: if dark { [92, 160, 255] } else { [22, 104, 232] },
            on_accent: if dark { [8, 18, 36] } else { WHITE },
            faint: mix(c.text, c.body, 0.52),
            field: if dark { [20, 24, 33] } else { [252, 253, 255] },
            tile: None,
            tint: c.tint,
            glass: if dark { (0.10, 0.20) } else { (0.07, 0.14) },
            rim: if dark { 0.22 } else { 0.55 },
            halo: c.halo,
        }
    }

    /// `ink`: the color that all pictures on the dock have, if the user chose one.
    pub fn face(look: WidgetLook, category: Option<WidgetCategory>, dark: bool, ink: Option<Rgb>) -> Theme {
        // White is what the eye expects on a colored tile in either mode.
        let on_dark = dark || look == WidgetLook::Color;
        let mut theme = Theme::panel(on_dark, 1.0);
        theme.halo = if on_dark { ([0, 0, 0], 0.28) } else { (WHITE, 0.5) };
        theme.tile = match look {
            WidgetLook::Glass if dark => Some(([30, 36, 48], 0.46, 0.16)),
            WidgetLook::Glass => Some((WHITE, 0.62, 0.7)),
            WidgetLook::Color => Some((mix(category_color(category), [16, 20, 30], 0.12), 0.94, 0.22)),
            WidgetLook::Plain => None,
        };
        if look == WidgetLook::Color {
            theme.accent = WHITE;
            theme.on_accent = category_color(category);
            theme.muted = [244, 247, 252];
            theme.halo.1 = 0.0;
        } else if look == WidgetLook::Plain {
            // Only the text itself stands out from whatever lies behind the dock.
            theme.halo.1 = 0.6;
        }
        if let Some(ink) = ink {
            (theme.text, theme.muted) = (ink, ink);
        }
        theme
    }

    /// For a tile with nothing blurred behind it: more of its own color, so that the text of
    /// a window below does not mix with its own.
    pub fn without_blur(mut self) -> Theme {
        if let Some((_, alpha, _)) = &mut self.tile {
            *alpha = solid(*alpha);
        }
        self
    }

    pub fn ink(&self, ink: Ink) -> Rgb {
        match (ink, self.dark) {
            (Ink::Text, _) => self.text,
            (Ink::Muted, _) => self.muted,
            (Ink::Faint, _) => self.faint,
            (Ink::Accent, _) => self.accent,
            (Ink::OnAccent, _) => self.on_accent,
            (Ink::Good, true) => [98, 214, 140],
            (Ink::Good, false) => [12, 112, 56],
            (Ink::Warn, true) => [255, 190, 84],
            (Ink::Warn, false) => [150, 84, 0],
            (Ink::Bad, true) => [255, 122, 116],
            (Ink::Bad, false) => [204, 44, 38],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::window_list::colors::contrast;

    #[test]
    fn everything_can_be_read_on_its_ground() {
        for dark in [true, false] {
            let panel = Theme::panel(dark, 1.0);
            let ground = colors(dark, None, 1.0).body;
            for ink in [Ink::Text, Ink::Muted, Ink::Good, Ink::Warn, Ink::Bad] {
                assert!(contrast(panel.ink(ink), ground) >= 4.5, "{dark} {ink:?}");
                let button = mix(ground, panel.tint, panel.glass.1);
                assert!(contrast(panel.ink(ink), button) >= 3.0, "{dark} {ink:?} on a button");
            }
            assert!(contrast(panel.accent, ground) >= 3.0);
            assert!(contrast(panel.text, panel.field) >= 7.0);
            assert!(contrast(panel.on_accent, panel.accent) >= 4.5);
            for look in WidgetLook::ALL {
                for category in WidgetCategory::ALL {
                    let face = Theme::face(look, Some(category), dark, None);
                    let ground = face.tile.map_or(ground, |(tile, alpha, _)| mix(ground, tile, alpha));
                    for ink in [Ink::Text, Ink::Muted] {
                        assert!(contrast(face.ink(ink), ground) >= 3.0, "{look:?} {category:?} {dark} {ink:?}");
                    }
                }
            }
        }
        // Black text of the panel, over a black window that shines through.
        for dark in [true, false] {
            let behind = if dark { WHITE } else { [0; 3] };
            let panel = Theme::panel(dark, solid(0.0));
            let ground = mix(behind, colors(dark, None, 1.0).body, solid(0.0));
            assert!(contrast(panel.text, ground) >= 7.0 && contrast(panel.muted, ground) >= 4.0, "{dark}");
            let face = Theme::face(WidgetLook::Glass, None, dark, None).without_blur();
            let (tile, alpha, _) = face.tile.unwrap();
            assert!(contrast(face.text, mix(behind, tile, alpha)) >= 7.0, "{dark}");
        }
        let own = Theme::face(WidgetLook::Glass, None, true, Some([1, 2, 3]));
        assert_eq!(own.ink(Ink::Text), [1, 2, 3]);
    }
}
