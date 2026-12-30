//! Pictures of widgets for the settings, drawn by the code that draws them on the dock.
//! The values in them are samples: this window reads neither the sound devices nor the
//! weather.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui;
use egui::{TextureHandle, Vec2};

use crate::config::{Config, DockBackground, Item};
use crate::dock::glass::transparency_enabled;
use crate::dock::{tile_theme, tile_widget};
use crate::dock::gfx::{Bitmap, Gfx};
use crate::face::{self, Context};
use crate::live::clock::{self, Region};
use crate::live::desk::Desk;
use crate::live::{Live, sample_weather};
use crate::scene::paint::{Painter, Place, Touch};
use golideck_core::timers::Countdown;

use super::thumbs::texture;

pub struct Previews {
    /// None if the text system of Windows is not there. Then the plain icons are shown.
    gfx: Option<Gfx>,
    painter: Painter,
    live: Live,
    desk: Desk,
    region: Region,
    made: HashMap<String, TextureHandle>,
    minute: Option<u32>,
}

/// Whether the dock itself is dark: that decides about its tiles, not the mode of this window.
pub fn dock_is_dark(cfg: &Config) -> bool {
    let themed = matches!(cfg.style.background_mode(), DockBackground::Glass | DockBackground::None);
    !themed || crate::dock::glass::is_dark(cfg.glass.theme)
}

impl Previews {
    pub fn new() -> Previews {
        Previews {
            gfx: Gfx::new().ok(),
            painter: Painter::default(),
            live: Live::sample(),
            desk: Desk::default(),
            region: Region::read(),
            made: HashMap::new(),
            minute: None,
        }
    }

    /// The tile of a widget and its size in points. None if the dock shows an icon instead.
    pub fn tile(&mut self, ctx: &egui::Context, cfg: &Config, item: &Item, height: f32) -> Option<(TextureHandle, Vec2)> {
        let widget = &tile_widget(item, cfg.position.edge.is_horizontal())?;
        let gfx = self.gfx.as_ref()?;
        let now = clock::now();
        if self.minute.replace(now.minute) != Some(now.minute) {
            self.made.clear();
        }
        if let Some(place) = widget.place() {
            self.live.weather.entry(place.key).or_insert_with(|| (Instant::now(), Ok(sample_weather())));
        }
        self.desk.timer = Countdown::minutes(widget.timer_minutes());
        let dark = dock_is_dark(cfg);
        let cx = Context { live: &self.live, desk: &self.desk, now, region: self.region, dark, awake: false };
        let scene = face::face(widget, &cx)?;
        let px = (height * ctx.pixels_per_point()).round().clamp(16.0, 256.0);
        let scale = px / scene.h;
        let size = Vec2::new(scene.w / scene.h * height, height);
        let theme = tile_theme(cfg, item, dark, transparency_enabled());
        let lang = crate::i18n::current().code();
        let key = format!("widget|{widget:?}|{:?}|{:?}|{dark}|{lang}|{px}", theme.ground, theme.text);
        if let Some(made) = self.made.get(&key) {
            return Some((made.clone(), size));
        }
        let mut image = Bitmap::empty((scene.w * scale).round().max(1.0) as u32, px as u32);
        let at = Place { x: 0.0, y: 0.0, scale };
        self.painter.draw(gfx, &mut image.canvas(), &scene, &theme, at, Touch::default());
        let made = texture(ctx, &key, &image);
        if self.made.len() > 400 {
            self.made.clear();
        }
        self.made.insert(key, made.clone());
        Some((made, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WidgetAction;

    #[test]
    fn previews_are_made_once_and_follow_the_settings() {
        let _com = crate::util::ComGuard::new(windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let ctx = egui::Context::default();
        let mut previews = Previews::new();
        let mut cfg = Config::default();
        let mut made = 0;
        for action in WidgetAction::ALL {
            let tile = previews.tile(&ctx, &cfg, &Item::widget(action.into()), 44.0);
            // What has a panel shows a value, too.
            assert!(tile.is_some() || action.panel().is_none(), "{action:?}");
            if let Some((picture, size)) = tile {
                made += 1;
                assert_eq!(size.y, 44.0);
                assert_eq!(size.x > 50.0, action.is_wide(), "{action:?}: {size:?}");
                assert!(picture.resolution()[1] == 44 && picture.resolution()[0].abs_diff(size.x as usize) <= 1);
            }
        }
        assert!(made >= 20, "{made}");
        let mut clock = Item::widget(WidgetAction::Clock.into());
        let mut id = |cfg: &Config, item: &Item| previews.tile(&ctx, cfg, item, 44.0).unwrap().0.id();
        let mut seen = vec![id(&cfg, &clock)];
        assert_eq!(id(&cfg, &clock), seen[0]);
        let mut changed = |cfg: &Config, item: &Item, what: &str| {
            let id = id(cfg, item);
            assert!(!seen.contains(&id), "{what} shows at once");
            seen.push(id);
        };
        cfg.widgets.look = crate::config::WidgetLook::Color;
        changed(&cfg, &clock, "look");
        cfg.widgets = Default::default();
        cfg.widgets.color = "#000000".into();
        changed(&cfg, &clock, "color");
        cfg.widgets.opacity = Some(80);
        changed(&cfg, &clock, "opacity");
        cfg.widgets.text_color = "#FF8080".into();
        changed(&cfg, &clock, "text");
        clock.set_style_overrides(&crate::config::IconStyle { bg_color: "#AA2010".into(), ..Default::default() }, true, false);
        changed(&cfg, &clock, "own background");
        clock.icon = "a.png".into();
        assert!(previews.tile(&ctx, &cfg, &clock, 44.0).is_none(), "its own picture is an icon");
    }
}
