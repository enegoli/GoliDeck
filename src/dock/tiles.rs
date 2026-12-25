//! Widgets on the dock are tiles that show values. This keeps their pictures up to date and
//! starts the workers behind them, but only for what can be seen.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, MB_ICONINFORMATION, SetTimer};

use super::gfx::Bitmap;
use super::state::{Dock, IconRes};
use super::{TIMER_TILES, glass};
use crate::config::{
    Config, IconColorMode, IconShape, IconStyle, Item, ItemKind, Widget, WidgetAction, WidgetLook, try_parse_color,
};
use golideck_core::timers::Countdown;

use crate::face::{self, Context};
use crate::i18n::tr;
use crate::live::clock::{self, Region};
use crate::live::desk::{Desk, Rang};
use crate::live::{Hub, Order, Topic, panel_topics, topics_of};
use crate::scene::Scene;
use crate::scene::paint::{Painter, Place, Touch};
use crate::scene::theme::Theme;
use crate::widget_icons::category_color;
use crate::widget_os::{Sound, Track};

/// How long the end of a timer stays on the dock.
const RANG_FOR: Duration = Duration::from_secs(8);

/// What is drawn instead of an icon.
pub(crate) struct Tile {
    pub(crate) scene: Scene<Track>,
    /// Its ground, described like the background of an icon.
    pub(crate) style: IconStyle,
    /// Everything its picture depends on.
    shown: String,
}

pub(crate) struct Tiles {
    pub(crate) hub: Hub,
    pub(crate) desk: Desk,
    pub(crate) painter: Rc<Painter>,
    pub(crate) region: Region,
    /// The mode of Windows, not of the dock's glass.
    pub(crate) system_dark: bool,
    /// Windows shows transparency effects. Without them nothing is blurred.
    pub(super) transparency: bool,
    /// The screen is kept on.
    pub(crate) awake: bool,
    /// The item with a button under the pointer, and which one.
    touch: Option<(usize, Touch)>,
    /// Turns of the wheel over a widget that are not a whole step yet.
    wheel: i32,
    /// What the untouched timer is set to.
    timer_minutes: u32,
}

impl Tiles {
    pub(crate) fn new(hub: Hub, desk: Desk) -> Tiles {
        Tiles {
            hub,
            desk,
            painter: Rc::default(),
            region: Region::read(),
            system_dark: glass::system_dark(),
            transparency: glass::transparency_enabled(),
            awake: false,
            touch: None,
            wheel: 0,
            timer_minutes: Widget::DEFAULT_MINUTES,
        }
    }

    pub(crate) fn context(&self) -> Context<'_> {
        Context {
            live: &self.hub.live,
            desk: &self.desk,
            now: clock::now(),
            region: self.region,
            dark: self.system_dark,
            awake: self.awake,
        }
    }
}

/// The widget as the dock shows it, if it is a tile. An own picture of an item replaces the
/// tile. On an upright dock there is only room for square ones.
pub(crate) fn tile_widget(item: &Item, across: bool) -> Option<Widget> {
    let is_tile = item.kind == ItemKind::Widget && item.icon.is_empty() && item.widget.action().is_some();
    is_tile.then(|| Widget { compact: item.widget.compact || !across, ..item.widget.clone() })
}

/// Whether what is behind the common tile is blurred. `transparency`: Windows shows its
/// transparency effects.
pub(crate) fn tiles_blurred(cfg: &Config, transparency: bool) -> bool {
    (transparency || cfg.widgets.live_refraction) && !cfg.effects.lightweight
}

/// The ground that this widget has without a look of its own.
pub(crate) fn common_tile(cfg: &Config, widget: &Widget, transparency: bool) -> IconStyle {
    let [r, g, b] = category_color(face::category(widget));
    cfg.widgets.tile(&format!("#{r:02X}{g:02X}{b:02X}"), tiles_blurred(cfg, transparency))
}

/// The ground of a widget: its own one, or that of all widgets.
pub(crate) fn tile_style(cfg: &Config, item: &Item, transparency: bool) -> IconStyle {
    item.custom_background().cloned().unwrap_or_else(|| common_tile(cfg, &item.widget, transparency))
}

/// Colors of a widget on a `dark` or light dock. A color for text and signs can come from the
/// widget itself, from the look of all widgets, or from that of all icons.
pub(crate) fn tile_theme(cfg: &Config, item: &Item, dark: bool, transparency: bool) -> Theme {
    let mono = |style: &IconStyle| {
        (style.color_mode == IconColorMode::Mono).then(|| try_parse_color(&style.color)).flatten()
    };
    let ink = item
        .custom_image()
        .and_then(mono)
        .or_else(|| try_parse_color(&cfg.widgets.text_color))
        .or_else(|| mono(&cfg.icon_style));
    Theme::tile(tile_style(cfg, item, transparency), dark, ink)
}

/// The color of the glass of a widget's panel: that of its tile, if the user has chosen one.
pub(crate) fn panel_tint(cfg: &Config, item: Option<&Item>) -> Option<[u8; 3]> {
    let own = item.and_then(Item::custom_background).filter(|s| s.shape != IconShape::None && !s.gradient);
    let color = own.map_or(&cfg.widgets.color, |s| &s.bg_color);
    let common = own.is_none() && cfg.widgets.look != WidgetLook::Glass;
    try_parse_color(color).filter(|_| !common)
}

impl Dock {
    fn tile_of(&self, item: &Item) -> Option<Widget> {
        tile_widget(item, self.geom.edge.is_horizontal())
    }

    /// Width of an item in icon sizes.
    pub(crate) fn item_aspect(&self, idx: usize) -> f32 {
        let widget = self.cfg.items.get(idx).and_then(|i| self.tile_of(i));
        // As its picture, which has a whole number of units.
        widget.map_or(1.0, |w| (face::HEIGHT * w.aspect()).round() / face::HEIGHT)
    }

    fn describe(scene: &Scene<Track>, theme: &Theme, touch: Touch) -> String {
        format!("{:?}{touch:?}{:?}{:?}", scene.nodes, theme.ground, theme.text)
    }

    /// None if this item is not a tile.
    pub(super) fn build_tile(&self, idx: Option<usize>, item: &Item, key: String) -> Option<IconRes> {
        let widget = self.tile_of(item)?;
        let scene = face::face(&widget, &self.tiles.context())?;
        let touch = self.tiles.touch.filter(|(i, _)| Some(*i) == idx).map(|(_, t)| t).unwrap_or_default();
        let theme = tile_theme(&self.cfg, item, !self.light_theme(), self.tiles.transparency);
        let draw = |px: f32| {
            let scale = px / scene.h;
            let mut image = Bitmap::empty((scene.w * scale).round().max(1.0) as u32, px.round().max(1.0) as u32);
            let at = Place { x: 0.0, y: 0.0, scale };
            self.tiles.painter.draw(&self.gfx, &mut image.canvas(), &scene, &theme, at, touch);
            Rc::new(image)
        };
        let size = self.geom.size.max(16.0);
        let zoom = self.geom.zoom_size.max(size);
        let small = Some(draw(size));
        let large = (zoom > size).then(|| draw(zoom));
        let shown = Self::describe(&scene, &theme, touch);
        let style = theme.ground.map(|g| g.style).unwrap_or_default();
        Some(IconRes::tile(key, small, large, Tile { scene, style, shown }))
    }

    /// Draws the shown tiles again whose picture is not up to date.
    pub(super) fn refresh_tiles(&mut self, about: impl Fn(WidgetAction) -> bool) {
        for i in self.view.items.clone() {
            let item = &self.cfg.items[i];
            let Some(widget) = self.tile_of(item).filter(|w| w.action().is_some_and(&about)) else { continue };
            let Some(Some(old)) = self.icons.get(i) else { continue };
            let touch = self.tiles.touch.filter(|(t, _)| *t == i).map(|(_, t)| t).unwrap_or_default();
            let Some(scene) = face::face(&widget, &self.tiles.context()) else { continue };
            let theme = tile_theme(&self.cfg, item, !self.light_theme(), self.tiles.transparency);
            if old.tile.as_ref().is_some_and(|t| t.shown == Self::describe(&scene, &theme, touch)) {
                continue;
            }
            if let Some(new) = self.build_tile(Some(i), item, old.key.clone()) {
                self.icons[i] = Some(new);
                self.needs_redraw = true;
            }
        }
    }

    /// The widgets on the shown deck. Those in groups have no values of their own.
    fn shown_widgets(&self) -> impl Iterator<Item = Widget> + '_ {
        self.view.items.iter().filter_map(|&i| self.tile_of(self.cfg.items.get(i)?))
    }

    /// A timer that nobody has started shows the minutes of its widget.
    fn sync_timer(&mut self) {
        let widget = self.view.items.iter().filter_map(|&i| self.cfg.items.get(i)).map(|i| &i.widget);
        let mut timers = widget.filter(|w| w.action() == Some(WidgetAction::Timer));
        if let Some(minutes) = timers.next().map(Widget::timer_minutes)
            && minutes != self.tiles.timer_minutes
        {
            self.tiles.timer_minutes = minutes;
            if self.tiles.desk.timer.untouched() {
                self.tiles.desk.timer = Countdown::minutes(minutes);
            }
        }
    }

    /// The shown items have changed: another deck, an edit, or the first ones.
    pub(super) fn tiles_changed(&mut self) {
        self.tiles.touch = None;
        self.sync_timer();
        self.refresh_tiles(|_| true);
        self.panel_follows_config();
        self.sync_tiles();
    }

    /// Starts and stops the workers for what can be seen now, and sets the clock.
    pub(super) fn sync_tiles(&mut self) {
        let mut topics: BTreeSet<Topic> = BTreeSet::new();
        let mut places = Vec::new();
        if self.window_visible || self.offscreen {
            for widget in self.shown_widgets() {
                let Some(action) = widget.action() else { continue };
                topics.extend(topics_of(action));
                if action == WidgetAction::Weather {
                    places.extend(widget.place());
                }
            }
        }
        if let Some(panel) = &self.panel {
            topics.extend(panel_topics(panel.kind));
            if topics.contains(&Topic::Weather) {
                places.extend(panel.widget.place());
            }
        }
        places.sort_by_key(|p| p.key);
        places.dedup_by_key(|p| p.key);
        let topics: Vec<Topic> = topics.into_iter().collect();
        self.tiles.hub.want(&topics, places, self.panel.is_some());
        self.schedule_tiles();
    }

    /// Milliseconds until a tile, an open panel or a timer needs attention.
    fn next_tick(&self) -> Option<u32> {
        let desk = &self.tiles.desk;
        let visible = self.window_visible || self.offscreen;
        let tiles = self.shown_widgets().filter(|_| visible).filter_map(|w| face::ticks(w.action()?, desk));
        let period = tiles.chain(self.panel.as_ref().and_then(|p| p.ticks(desk))).min();
        let (second, ms) = clock::second_and_ms();
        let tick = period.map(|period| match period {
            // The running timers count from when they were started.
            0 => 100,
            1 => 1000 - ms,
            _ => (59 - second.min(59)) * 1000 + 1000 - ms,
        });
        let now = desk.now();
        let ring = [&desk.timer, &desk.pomodoro.clock].into_iter().filter(|t| t.counting()).map(|t| t.left(now) as u32);
        // A little late rather than a little early, when nothing has changed yet.
        ring.chain(tick).min().map(|ms| ms + 8)
    }

    fn schedule_tiles(&self) {
        if self.offscreen {
            return;
        }
        unsafe {
            match self.next_tick() {
                Some(ms) => {
                    SetTimer(Some(self.hwnd), TIMER_TILES, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TILES);
                }
            }
        }
    }

    pub(super) fn on_tiles_timer(&mut self) {
        for rang in self.tiles.desk.rang() {
            self.on_rang(rang);
        }
        let ticking = |desk: &Desk, a| face::ticks(a, desk).is_some();
        // What has just run out does not tick any more, but has to show it.
        let timers = [WidgetAction::Timer, WidgetAction::Stopwatch, WidgetAction::Pomodoro];
        let changing: Vec<WidgetAction> = WidgetAction::ALL
            .into_iter()
            .filter(|a| timers.contains(a) || ticking(&self.tiles.desk, *a))
            .collect();
        self.refresh_tiles(|a| changing.contains(&a));
        self.refresh_panel();
        self.schedule_tiles();
        if self.needs_redraw {
            self.frame();
        }
    }

    fn on_rang(&mut self, rang: Rang) {
        let (action, text) = match rang {
            Rang::Timer => (WidgetAction::Timer, tr("Time is up", "時間になりました")),
            Rang::Pomodoro if self.tiles.desk.pomodoro.phase == golideck_core::timers::Phase::Work => {
                (WidgetAction::Pomodoro, tr("The break is over. Back to focus.", "休憩が終わりました。作業を始めましょう"))
            }
            Rang::Pomodoro => (WidgetAction::Pomodoro, tr("Well done. Take a break.", "お疲れさまです。休憩しましょう")),
        };
        let idx = self.view.items.iter().copied().find(|&i| self.cfg.items[i].widget.action() == Some(action));
        if !self.offscreen {
            unsafe {
                let _ = MessageBeep(MB_ICONINFORMATION);
            }
        }
        // A hidden dock comes out to say it.
        self.reveal_state = true;
        self.leave_since = None;
        if let Some(idx) = idx {
            self.start_effect(idx);
        }
        self.show_notice(text.into(), idx, RANG_FOR);
        self.needs_redraw = true;
    }

    /// News from the workers.
    pub(super) fn on_live(&mut self) {
        let (topics, failures) = self.tiles.hub.receive();
        self.refresh_tiles(|a| topics_of(a).iter().any(|t| topics.contains(t)));
        if self.panel.as_ref().is_some_and(|p| panel_topics(p.kind).iter().any(|t| topics.contains(t))) {
            self.refresh_panel();
        }
        if let Some(reason) = failures.into_iter().next_back() {
            let idx = self.panel_owner();
            self.show_notice(reason, idx, super::widgets::REASON_FOR);
        }
        if self.needs_redraw {
            self.frame();
        }
    }

    /// The language, the clock or the colors of Windows may have changed.
    pub(super) fn on_region_change(&mut self) {
        self.tiles.region = Region::read();
        self.tiles.system_dark = glass::system_dark();
        self.tiles.transparency = glass::transparency_enabled();
        self.refresh_tiles(|_| true);
        self.refresh_panel();
        self.schedule_tiles();
        if self.needs_redraw {
            self.frame();
        }
    }

    /// Lights up the button under the pointer.
    pub(super) fn update_tile_touch(&mut self) {
        let hover = if self.hovering && self.drag.is_none() { self.tile_spot(self.mouse_along, self.mouse_cross) } else { None };
        let down = self.press.as_ref().and_then(|p| Some((p.item, p.spot?)));
        let touch = hover.map(|(item, spot)| {
            let down = down.filter(|d| *d == (item, spot)).map(|_| spot);
            (item, Touch { hover: Some(spot), down, focus: None })
        });
        if touch != self.tiles.touch {
            self.tiles.touch = touch;
            self.refresh_tiles(|a| a == WidgetAction::NowPlaying);
        }
    }

    pub(super) fn tile_act(&self, item: usize, spot: usize) -> Option<Track> {
        let tile = self.icons.get(item)?.as_ref()?.tile.as_ref()?;
        tile.scene.spots.get(spot).map(|s| s.act)
    }

    pub(super) fn control_media(&mut self, track: Track) {
        if let Some(media) = &mut self.tiles.hub.live.media
            && track == Track::PlayPause
        {
            // The answer takes a moment.
            let position = media.position();
            media.playing = !media.playing;
            media.seek(position);
        }
        if !self.tiles.hub.order(Order::Track(track)) {
            let idx = self.view.items.first().copied().unwrap_or(usize::MAX);
            self.start_widget_job(idx, super::widgets::Job::Media(track));
        }
        self.refresh_tiles(|a| topics_of(a).contains(&Topic::Media));
        self.refresh_panel();
    }

    /// The wheel over a widget changes its value. False if this place has none.
    pub(super) fn turn_widget(&mut self, along: f32, delta: i32) -> bool {
        let Some(idx) = self.item_at(along).filter(|_| self.drag.is_none()) else { return false };
        let widget = &self.cfg.items[idx].widget;
        let action = widget.action().filter(|a| self.cfg.items[idx].kind == ItemKind::Widget && a.turns());
        let Some(action) = action else { return false };
        self.tiles.wheel += delta;
        let notches = self.tiles.wheel / 120;
        self.tiles.wheel %= 120;
        if notches == 0 {
            return true;
        }
        let points = (notches * widget.volume_step() as i32) as f32;
        let live = &mut self.tiles.hub.live;
        let value = match action {
            WidgetAction::Brightness => {
                for screen in live.screens.iter_mut().flatten() {
                    screen.level = (screen.level + points / 100.0).clamp(0.0, 1.0);
                }
                self.tiles.hub.order(Order::BrightnessStep(points));
                None
            }
            _ => {
                let sound = if action == WidgetAction::Microphone { Sound::Microphone } else { Sound::Playback };
                let endpoint = live.audio.as_mut().and_then(|a| a.endpoint_mut(sound));
                let value = endpoint.map(|e| {
                    e.level = (e.level + points / 100.0).clamp(0.0, 1.0);
                    e.level
                });
                self.tiles.hub.order(Order::Step(sound, points));
                value
            }
        };
        // Those without a number tell it.
        if let Some(value) = value
            && self.item_aspect(idx) <= 1.0
        {
            self.show_notice(face::percent(value), Some(idx), Duration::from_millis(900));
        }
        self.refresh_tiles(|a| topics_of(a).iter().any(|t| topics_of(action).contains(t)));
        self.refresh_panel();
        self.needs_redraw = true;
        true
    }

    /// Lasts until it is switched off or the dock is closed.
    pub(super) fn toggle_awake(&mut self) -> bool {
        self.tiles.awake = !self.tiles.awake;
        if !self.offscreen {
            let state = if self.tiles.awake {
                ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            // Belongs to this thread, which lives as long as the dock.
            unsafe { SetThreadExecutionState(state) };
        }
        self.refresh_tiles(|a| a == WidgetAction::KeepAwake);
        self.refresh_panel();
        self.tiles.awake
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_pictures_replace_the_tile_and_upright_docks_have_square_ones() {
        let mut item = Item::widget(WidgetAction::NowPlaying.into());
        assert!(tile_widget(&item, true).unwrap().aspect() > 4.0);
        assert_eq!(tile_widget(&item, false).unwrap().aspect(), 1.0);
        item.icon = "a.png".into();
        assert!(tile_widget(&item, true).is_none());
        item.icon.clear();
        // A background of its own changes the look of the tile, not what it is or its size.
        let wide = tile_widget(&item, true).unwrap().aspect();
        for shape in IconShape::ALL {
            item.set_style_overrides(&IconStyle { shape, ..Default::default() }, true, false);
            assert!(item.custom_background().is_some());
            assert_eq!(tile_widget(&item, true).unwrap().aspect(), wide, "{shape:?}");
        }
        let unknown = Item::widget(Widget { action: "later".into(), ..Default::default() });
        assert!(tile_widget(&unknown, true).is_none());
        assert!(tile_widget(&Item::separator(), true).is_none());
    }

    #[test]
    fn a_widget_has_its_own_ground_or_the_common_one() {
        let mut cfg = Config::default();
        let mut item = Item::widget(WidgetAction::Volume.into());
        let look = |cfg: &Config, item: &Item| {
            let style = tile_style(cfg, item, true);
            (style.shape, style.bg_color, style.bg_opacity)
        };
        assert_eq!(look(&cfg, &item), (IconShape::Rounded, String::new(), cfg.widgets.tile_opacity(true)));
        assert_eq!(panel_tint(&cfg, Some(&item)), None);
        (cfg.widgets.color, cfg.widgets.opacity) = ("#000000".into(), Some(55));
        assert_eq!(look(&cfg, &item), (IconShape::Rounded, "#000000".into(), 55));
        assert_eq!(panel_tint(&cfg, Some(&item)), Some([0; 3]));
        // The shared look of the icons is for icons.
        cfg.icon_style.shape = IconShape::Circle;
        assert_eq!(look(&cfg, &item).0, IconShape::Rounded);
        let own = IconStyle { shape: IconShape::Squircle, bg_color: "#AA2010".into(), bg_opacity: 80, ..Default::default() };
        item.set_style_overrides(&own, true, false);
        assert_eq!(look(&cfg, &item), (IconShape::Squircle, "#AA2010".into(), 80));
        assert_eq!(panel_tint(&cfg, Some(&item)), Some([0xAA, 0x20, 0x10]));
        cfg.widgets.look = WidgetLook::Color;
        assert_eq!(panel_tint(&cfg, None), None, "a panel does not take the color of the category");
        assert_ne!(look(&cfg, &Item::widget(WidgetAction::Volume.into())).1, "#000000");
    }

    #[test]
    fn the_nearest_choice_for_the_text_counts() {
        let mut cfg = Config::default();
        let mut item = Item::widget(WidgetAction::Clock.into());
        let text = |cfg: &Config, item: &Item| tile_theme(cfg, item, true, true).text;
        let automatic = text(&cfg, &item);
        cfg.icon_style.color = "#010203".into();
        assert_eq!(text(&cfg, &item), automatic, "icons keep their own colors");
        cfg.icon_style.color_mode = IconColorMode::Mono;
        assert_eq!(text(&cfg, &item), [1, 2, 3]);
        cfg.widgets.text_color = "#040506".into();
        assert_eq!(text(&cfg, &item), [4, 5, 6]);
        let own = IconStyle { color_mode: IconColorMode::Mono, color: "#070809".into(), ..Default::default() };
        item.set_style_overrides(&own, false, true);
        assert_eq!(text(&cfg, &item), [7, 8, 9]);
        assert!(item.custom_background().is_none());
    }
}
