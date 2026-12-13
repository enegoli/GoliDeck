//! Visual style, icon plate, glass backdrop, and effects configuration models.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

/// Shape of the background plate behind an icon.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconShape {
    #[default]
    None,
    Square,
    Rounded,
    Squircle,
    Circle,
    Hexagon,
    Diamond,
}

impl IconShape {
    pub const ALL: [IconShape; 7] = [
        IconShape::None,
        IconShape::Square,
        IconShape::Rounded,
        IconShape::Squircle,
        IconShape::Circle,
        IconShape::Hexagon,
        IconShape::Diamond,
    ];
    pub fn label(self) -> &'static str {
        match self {
            IconShape::None => tr("No background", "背景なし"),
            IconShape::Square => tr("Square", "正方形"),
            IconShape::Rounded => tr("Rounded square", "角丸四角形"),
            IconShape::Squircle => tr("Squircle", "スクワークル"),
            IconShape::Circle => tr("Circle", "円形"),
            IconShape::Hexagon => tr("Hexagon", "六角形"),
            IconShape::Diamond => tr("Diamond", "ダイヤモンド形"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconColorMode {
    /// The icon's own colors.
    #[default]
    Original,
    /// One color (`IconStyle::color`), keeping the icon's shape and transparency.
    Mono,
}

/// Look of an icon: the picture and an optional background plate behind it.
/// The dock has one (`Config::icon_style`); items can have their own (`Item::style`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct IconStyle {
    pub shape: IconShape,
    /// Corner radius of the rounded shapes, in percent of the icon size (0..=50).
    pub corner: u8,
    pub bg_color: String,
    /// 0..=100
    pub bg_opacity: u8,
    /// Vertical gradient from `bg_color` (top) to `bg_color2` (bottom).
    pub gradient: bool,
    pub bg_color2: String,
    pub border: bool,
    pub border_color: String,
    /// Border width in pixels at 100% scaling.
    pub border_width: f32,
    pub shadow: bool,
    /// 0..=100
    pub shadow_strength: u8,
    /// Liquid glass look: gloss at the top, a thick light-bending edge and a specular rim.
    pub glass: bool,
    /// Blur what is behind a translucent background (the dock and the desktop).
    pub blur: bool,
    /// Include the live desktop in the glass plate, independently of the dock lens.
    pub live_refraction: bool,
    /// Space between the background and the picture, in percent of the icon size (0..=40).
    pub padding: u8,
    /// Size of the picture in percent (20..=150).
    pub scale: u8,
    /// Opacity of the picture, 0..=100.
    pub opacity: u8,
    pub color_mode: IconColorMode,
    /// Color of one-color pictures (and of icons from the icon library).
    pub color: String,
}

/// Background color and opacity of a liquid glass plate.
const LIQUID_BG: &str = "#FFFFFF";
const LIQUID_BG_OPACITY: u8 = 24;

impl Default for IconStyle {
    fn default() -> Self {
        Self {
            shape: IconShape::None,
            corner: 26,
            bg_color: LIQUID_BG.into(),
            bg_opacity: LIQUID_BG_OPACITY,
            gradient: false,
            bg_color2: "#7A4CE0".into(),
            border: false,
            border_color: "#FFFFFF".into(),
            border_width: 1.0,
            shadow: false,
            shadow_strength: 30,
            glass: true,
            blur: true,
            live_refraction: false,
            padding: 18,
            scale: 100,
            opacity: 100,
            color_mode: IconColorMode::Original,
            color: "#FFFFFF".into(),
        }
    }
}

impl IconStyle {
    /// True if the icon is drawn as it is (no plate, no shadow, no recoloring, no resizing).
    pub fn is_plain(&self) -> bool {
        self.shape == IconShape::None
            && !self.shadow
            && self.scale == 100
            && self.opacity == 100
            && self.color_mode == IconColorMode::Original
    }

    /// The background was never changed from a default: the one of this version
    /// (liquid glass) or the opaque blue plate of older versions.
    pub fn plate_untouched(&self) -> bool {
        let plain = !self.gradient && !self.border;
        let legacy =
            self.bg_color.eq_ignore_ascii_case("#3A7BEA") && self.bg_opacity == 100 && !self.glass;
        let liquid = self.bg_color.eq_ignore_ascii_case(LIQUID_BG)
            && self.bg_opacity == LIQUID_BG_OPACITY
            && self.glass
            && self.blur;
        plain && (legacy || liquid)
    }

    /// Makes the background a plate of liquid glass: clear white glass that blurs what is
    /// behind it, with a soft shadow.
    pub fn use_liquid_glass(&mut self) {
        self.bg_color = LIQUID_BG.into();
        self.bg_opacity = LIQUID_BG_OPACITY;
        self.gradient = false;
        self.border = false;
        self.glass = true;
        self.blur = true;
        self.shadow = true;
        self.shadow_strength = 30;
        self.corner = 26;
        self.padding = 18;
    }

    /// Blur behind the plate is wanted (and can be seen through it).
    pub fn wants_blur(&self) -> bool {
        self.shape != IconShape::None && self.blur && self.bg_opacity < 100
    }

    pub fn wants_refraction(&self) -> bool {
        self.live_refraction && self.glass && self.wants_blur()
    }

    pub(crate) fn sanitize(&mut self) {
        self.corner = self.corner.min(50);
        self.bg_opacity = self.bg_opacity.min(100);
        self.border_width = if self.border_width.is_finite() {
            self.border_width.clamp(0.5, 8.0)
        } else {
            1.0
        };
        self.shadow_strength = self.shadow_strength.min(100);
        self.padding = self.padding.min(40);
        self.scale = self.scale.clamp(20, 150);
        self.opacity = self.opacity.min(100);
    }
}

/// Transition used when the dock is shown and hidden (auto-hide, fullscreen, hotkey).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ShowEffect {
    /// Slides in from the screen edge.
    #[default]
    Slide,
    Fade,
    SlideFade,
    /// Grows out of the screen edge.
    Zoom,
}

impl ShowEffect {
    pub const ALL: [ShowEffect; 4] = [
        ShowEffect::Slide,
        ShowEffect::Fade,
        ShowEffect::SlideFade,
        ShowEffect::Zoom,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ShowEffect::Slide => tr("Slide", "スライド"),
            ShowEffect::Fade => tr("Fade", "フェード"),
            ShowEffect::SlideFade => tr("Slide + Fade", "スライド＋フェード"),
            ShowEffect::Zoom => tr("Zoom", "ズーム"),
        }
    }
}

/// Animation of a stack or group when it opens and closes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum StackEffect {
    /// Items fly out of the dock icon one after another.
    #[default]
    Fly,
    Fade,
    Zoom,
    None,
}

impl StackEffect {
    pub const ALL: [StackEffect; 4] = [
        StackEffect::Fly,
        StackEffect::Fade,
        StackEffect::Zoom,
        StackEffect::None,
    ];
    pub fn label(self) -> &'static str {
        match self {
            StackEffect::Fly => tr("Fly out", "飛び出す"),
            StackEffect::Fade => tr("Fade", "フェード"),
            StackEffect::Zoom => tr("Zoom", "ズーム"),
            StackEffect::None => tr("None", "なし"),
        }
    }
}

/// Visual effects of the dock.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct EffectsConfig {
    /// Turns off the effects that cost the most (glow, reflection, blur, item animations).
    pub lightweight: bool,
    /// Soft light behind the icon under the cursor.
    pub glow: bool,
    pub glow_color: String,
    /// 0..=100
    pub glow_strength: u8,
    /// Mirror image of the icons toward the screen edge.
    pub reflection: bool,
    /// 0..=100
    pub reflection_opacity: u8,
    /// Height of the reflection in percent of the icon (5..=100).
    pub reflection_size: u8,
    /// Strength of the click / launch animation in percent (10..=200).
    pub launch_strength: u8,
    /// Length of the click / launch animation.
    pub launch_ms: u32,
    /// Number of bounces of the "bounce" launch animation (1..=6).
    pub launch_repeat: u8,
    /// Icons grow in when added and shrink away when removed.
    pub add_remove: bool,
    pub add_remove_ms: u32,
    /// Icons glide to their new place when the order changes.
    pub reorder: bool,
    pub reorder_ms: u32,
    pub show_effect: ShowEffect,
    pub stack_effect: StackEffect,
    pub stack_ms: u32,
}

impl Default for EffectsConfig {
    fn default() -> Self {
        Self {
            lightweight: false,
            glow: false,
            glow_color: "#9FD0FF".into(),
            glow_strength: 45,
            reflection: false,
            reflection_opacity: 30,
            reflection_size: 35,
            launch_strength: 100,
            launch_ms: 450,
            launch_repeat: 2,
            add_remove: true,
            add_remove_ms: 220,
            reorder: true,
            reorder_ms: 180,
            show_effect: ShowEffect::Slide,
            stack_effect: StackEffect::Fly,
            stack_ms: 220,
        }
    }
}

impl EffectsConfig {
    pub fn glow_on(&self) -> bool {
        self.glow && !self.lightweight && self.glow_strength > 0
    }
    pub fn reflection_on(&self) -> bool {
        self.reflection && !self.lightweight && self.reflection_opacity > 0
    }
    pub fn add_remove_on(&self) -> bool {
        self.add_remove && !self.lightweight && self.add_remove_ms > 0
    }
    pub fn reorder_on(&self) -> bool {
        self.reorder && !self.lightweight && self.reorder_ms > 0
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Follows the Windows app mode (light / dark).
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Auto, ThemeMode::Light, ThemeMode::Dark];
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Auto => tr("Match Windows", "Windows に合わせる"),
            ThemeMode::Light => tr("Light", "ライト"),
            ThemeMode::Dark => tr("Dark", "ダーク"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum BlurMode {
    None,
    /// Blurs what is behind the dock.
    #[default]
    Blur,
    /// Blur with the Windows acrylic material (adds noise and a tint).
    Acrylic,
}

impl BlurMode {
    pub const ALL: [BlurMode; 3] = [BlurMode::None, BlurMode::Blur, BlurMode::Acrylic];
    pub fn label(self) -> &'static str {
        match self {
            BlurMode::None => tr("None", "なし"),
            BlurMode::Blur => tr("Blur", "ぼかし"),
            BlurMode::Acrylic => tr("Acrylic", "アクリル"),
        }
    }
}

/// The built-in "glass" look of the dock background (used when no skin is chosen).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct GlassConfig {
    pub theme: ThemeMode,
    /// Strength of the tint over the background: 0 = clear glass, 100 = opaque.
    pub tint_opacity: u8,
    /// Tint color ("#RRGGBB"); empty = from the light / dark theme.
    pub tint_color: String,
    pub blur: BlurMode,
    /// Bend the live Windows backdrop along the rim when dock blur is enabled.
    pub live_refraction: bool,
    /// Corner radius in pixels at 100% scaling.
    pub corner_radius: u8,
    /// Light rim, 0..=100.
    pub border_opacity: u8,
    /// Light reflection on the glass, 0..=100.
    pub highlight: u8,
    /// Shadow under the dock, 0..=100.
    pub shadow: u8,
}

impl Default for GlassConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            tint_opacity: 20,
            tint_color: String::new(),
            blur: BlurMode::Blur,
            live_refraction: false,
            corner_radius: 24,
            border_opacity: 72,
            highlight: 76,
            shadow: 35,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum DockBackground {
    /// Built-in liquid glass background.
    Glass,
    /// RocketDock-compatible image skin (`StyleConfig::skin`).
    Skin,
    /// No background plate and no dock blur.
    None,
}

impl DockBackground {
    pub const ALL: [DockBackground; 3] = [
        DockBackground::Glass,
        DockBackground::None,
        DockBackground::Skin,
    ];
    pub fn label(self) -> &'static str {
        match self {
            DockBackground::Glass => tr("Glass (default)", "ガラス（標準）"),
            DockBackground::None => tr("None", "背景なし"),
            DockBackground::Skin => tr("Skin", "スキン"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum LabelMode {
    #[default]
    Hover,
    Always,
    Never,
}

impl LabelMode {
    pub const ALL: [Self; 3] = [Self::Hover, Self::Always, Self::Never];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hover => tr("On hover", "ホバー時のみ"),
            Self::Always => tr("Always show", "常に表示"),
            Self::Never => tr("Never show", "常に非表示"),
        }
    }

    fn read<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Setting {
            Mode(LabelMode),
            Legacy(bool),
        }
        Ok(match Setting::deserialize(de)? {
            Setting::Mode(mode) => mode,
            Setting::Legacy(true) => Self::Hover,
            Setting::Legacy(false) => Self::Never,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct StyleConfig {
    /// Kind of dock background. None = inferred from `skin` for compatibility
    /// (empty `skin` -> Glass, non-empty -> Skin).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<DockBackground>,
    /// Skin folder name. Empty = built-in style.
    pub skin: String,
    /// 0..=100
    pub skin_opacity: u8,
    #[serde(alias = "show_labels", deserialize_with = "LabelMode::read")]
    pub label_mode: LabelMode,
    pub font_family: String,
    /// Label size in pixels (at 100% scaling).
    pub font_size: f32,
    pub font_bold: bool,
    pub font_italic: bool,
    pub font_color: String,
    pub outline_color: String,
    /// 0..=100
    pub outline_opacity: u8,
    pub shadow_color: String,
    /// 0..=100
    pub shadow_opacity: u8,
}

impl StyleConfig {
    /// Effective background mode, keeping backwards compatibility with configs
    /// that only specify `skin`.
    pub fn background_mode(&self) -> DockBackground {
        match self.background {
            Some(mode) => mode,
            None => {
                if self.skin.trim().is_empty() {
                    DockBackground::Glass
                } else {
                    DockBackground::Skin
                }
            }
        }
    }
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self {
            background: None,
            skin: String::new(),
            skin_opacity: 100,
            label_mode: LabelMode::default(),
            font_family: tr("Segoe UI", "Yu Gothic UI").into(),
            font_size: 14.0,
            font_bold: true,
            font_italic: false,
            font_color: "#FFFFFF".into(),
            outline_color: "#000000".into(),
            outline_opacity: 55,
            shadow_color: "#000000".into(),
            shadow_opacity: 35,
        }
    }
}

/// Parses `"#RRGGBB"` into `[r, g, b]`, or `None` if it is not a color.
pub fn try_parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 && h.is_ascii()
        && let Ok(v) = u32::from_str_radix(h, 16) {
            return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
        }
    None
}

/// Parses `"#RRGGBB"` into `[r, g, b]`. Invalid input yields white.
pub fn parse_color(s: &str) -> [u8; 3] {
    try_parse_color(s).unwrap_or([255, 255, 255])
}

pub fn format_color(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Item;

    #[test]
    fn icon_refraction_is_opt_in_and_respects_overrides() {
        let old: IconStyle = toml::from_str("shape = 'circle'").unwrap();
        let custom: IconStyle = toml::from_str("shape = 'circle'\nlive_refraction = true").unwrap();
        assert_ne!(old, custom);
        assert!(!old.live_refraction);
        assert!(custom.wants_refraction());
        let mut item = Item::default();
        assert!(item.style_or(&custom).wants_refraction());
        item.style = Some(old.clone());
        let restored: Item = toml::from_str(&toml::to_string(&item).unwrap()).unwrap();
        assert!(!restored.style_or(&custom).wants_refraction());
        for disabled in [
            IconStyle { shape: IconShape::None, ..custom.clone() },
            IconStyle { glass: false, ..custom.clone() },
            IconStyle { blur: false, ..custom.clone() },
            IconStyle { bg_opacity: 100, ..custom.clone() },
        ] {
            assert!(!disabled.wants_refraction());
        }
        let saved = toml::to_string(&custom).unwrap();
        assert_eq!(toml::from_str::<IconStyle>(&saved).unwrap(), custom);
        assert!(toml::from_str::<IconStyle>("live_refraction = 'on'").is_err());
    }

    #[test]
    fn live_refraction_is_opt_in_and_survives_restart() {
        let old: GlassConfig = toml::from_str("blur = 'acrylic'").unwrap();
        let enabled: GlassConfig = toml::from_str("blur = 'acrylic'\nlive_refraction = true").unwrap();
        assert_ne!(old, enabled);
        for (glass, expected) in [(old, false), (enabled, true)] {
            let saved = toml::to_string(&glass).unwrap();
            assert!(saved.contains(&format!("live_refraction = {expected}")));
            let restored: GlassConfig = toml::from_str(&saved).unwrap();
            assert_eq!(restored, glass);
            assert_eq!(restored.blur, BlurMode::Acrylic);
        }
        assert!(toml::from_str::<GlassConfig>("live_refraction = 'on'").is_err());
    }

    #[test]
    fn label_mode_preserves_old_settings_and_round_trips() {
        for (input, expected) in [
            ("", LabelMode::Hover),
            ("show_labels = true", LabelMode::Hover),
            ("show_labels = false", LabelMode::Never),
        ] {
            assert_eq!(toml::from_str::<StyleConfig>(input).unwrap().label_mode, expected);
        }
        for label_mode in LabelMode::ALL {
            let style = StyleConfig { label_mode, ..Default::default() };
            let saved = toml::to_string(&style).unwrap();
            assert_eq!(toml::from_str::<StyleConfig>(&saved).unwrap(), style);
        }
    }
}
