//! Colors of the window list for any glass color and opacity. Pure calculation, shared
//! by the list and its preview in the settings.
//!
//! The desktop behind the glass can be anything from white to black. The ink is picked
//! from the glass color, and a halo around the text makes up for what clear glass lacks.

pub(crate) type Rgb = [u8; 3];

/// Reflection on the pane, as in `GlassLook::highlight`.
pub(crate) const HIGHLIGHT: f32 = 0.9;

/// Lowest contrast between text and its halo, over the worst possible desktop.
const READABLE: f32 = 4.5;

pub(crate) struct Colors {
    /// Color of the glass itself.
    pub body: Rgb,
    /// The glass is dark, so ink and light reflections are bright.
    pub dark: bool,
    pub text: Rgb,
    pub muted: Rgb,
    pub disabled: Rgb,
    pub accent: Rgb,
    /// White on dark glass and ink on light glass, for lines and small buttons.
    pub tint: Rgb,
    /// Opacity of `tint` on a small button under the pointer.
    pub button: f32,
    /// Denser glass under the pointer and under the selected window.
    pub hover: (Rgb, f32),
    pub selected: (Rgb, f32),
    /// Fill behind previews without a live thumbnail.
    pub well: (Rgb, f32),
    /// Light on the edge of capsules.
    pub rim: f32,
    pub halo: (Rgb, f32),
}

pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| {
        (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8
    })
}

pub(crate) fn contrast(a: Rgb, b: Rgb) -> f32 {
    let light = |c: Rgb| {
        let [r, g, b] = c.map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The glass shading keeps the middle of the pane clearer than its edge.
pub(crate) fn center_opacity(opacity: f32) -> f32 {
    opacity * (1.0 - 0.24 * (1.0 - opacity))
}

/// `color` is the user's choice, or `None` to follow the light or dark theme.
pub(crate) fn colors(theme_dark: bool, color: Option<Rgb>, opacity: f32) -> Colors {
    const WHITE: Rgb = [250, 252, 255];
    const BLACK: Rgb = [12, 16, 26];
    let dark = match color {
        Some(c) => contrast(c, WHITE) >= contrast(c, BLACK),
        None => theme_dark,
    };
    let body = color.unwrap_or(if dark { [30, 36, 46] } else { [242, 246, 252] });
    let accent = if dark {
        [104, 172, 255]
    } else {
        [28, 108, 240]
    };
    // The mark of the active window must not vanish on blue glass.
    let accent = match contrast(accent, body) {
        ratio if ratio >= 2.0 => accent,
        _ if dark => WHITE,
        _ => BLACK,
    };
    let mut c = if dark {
        Colors {
            body,
            dark,
            text: WHITE,
            muted: [232, 237, 246],
            disabled: mix(WHITE, body, 0.55),
            accent,
            tint: [255; 3],
            button: 0.20,
            hover: (mix(body, [255; 3], 0.20), 0.58),
            selected: (mix(body, accent, 0.42), 0.66),
            well: ([0; 3], 0.20),
            rim: 0.42,
            halo: (BLACK, 0.0),
        }
    } else {
        Colors {
            body,
            dark,
            text: BLACK,
            muted: [32, 37, 49],
            disabled: mix(BLACK, body, 0.55),
            accent,
            tint: [16, 28, 60],
            button: 0.12,
            hover: (mix(body, [16, 28, 60], 0.12), 0.58),
            selected: (mix(body, accent, 0.28), 0.66),
            well: ([16, 28, 60], 0.07),
            rim: 0.85,
            halo: ([255; 3], 0.0),
        }
    };
    c.halo.1 = halo_strength(&c, opacity);
    c
}

/// The weakest halo that keeps the secondary text readable. Never zero: sharp windows
/// show through while Windows transparency effects are off.
fn halo_strength(c: &Colors, opacity: f32) -> f32 {
    let gloss = HIGHLIGHT * if c.dark { 0.075 } else { 0.0 };
    let clear = center_opacity(opacity);
    let mut strength = 0.25f32;
    for desktop in [[0; 3], [255; 3]] {
        let pane = mix(mix(desktop, c.body, clear), [255; 3], gloss);
        for (fill, a) in [(c.body, 0.0), (c.tint, c.button), c.hover, c.selected] {
            let shown = mix(pane, fill, a);
            // A small margin for rounding and for the changing shade along the pane.
            while strength < 1.0
                && contrast(c.muted, mix(shown, c.halo.0, strength)) < READABLE + 0.15
            {
                strength = (strength + 0.03).min(1.0);
            }
        }
    }
    strength
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_follows_the_glass_color_not_only_the_theme() {
        assert!(colors(true, None, 0.6).dark && !colors(false, None, 0.6).dark);
        // A pale glass in the dark theme needs dark text, and the other way round.
        assert!(!colors(true, Some([250, 240, 200]), 0.6).dark);
        assert!(colors(false, Some([20, 40, 90]), 0.6).dark);
    }

    #[test]
    fn clearer_glass_gets_a_stronger_halo() {
        for dark in [true, false] {
            let halo = |opacity| colors(dark, None, opacity).halo.1;
            assert!(halo(0.0) > halo(0.6) && halo(0.6) >= halo(1.0));
            assert!(halo(1.0) <= 0.25 + f32::EPSILON);
        }
    }
}
