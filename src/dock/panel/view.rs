//! What is on the panels, from top to bottom. Only a description: see `scene`.

use golideck_core::civil::{Day, Moment, Span};
use golideck_core::places::{COMPARED, Place, find};
use golideck_core::timers::{Phase, Pomodoro, clock_text};
use golideck_core::weather::{self, SOURCE, degrees};

use crate::config::{Widget, WidgetAction, WidgetPanel};
use crate::face::{
    Context, date_text, load_ink, month_name, offset_text, percent, phase_name, short_date, speaker, time_text, weekday_name,
};
use crate::i18n::{current, tr, trf};
use crate::live::clock::now_in;
use crate::live::radio::Kind;
use crate::live::system::bytes_text;
use crate::scene::{Align, Draw, Ink, Rect, Scene, Surface, Weight, rect};
use crate::widget_icons::Sign;
use crate::widget_os::{Sound, Tool, Track};

/// What a click or a slider on a panel does.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Level(Sound),
    Mute(Sound),
    /// Shows or hides the list of devices.
    Devices(Sound),
    Device(Sound, String),
    AppLevel(String),
    AppMute(String),
    Track(Track),
    Seek,
    Brightness(usize),
    Radio(Kind),
    Dark,
    Awake,
    /// Months forward or back.
    Month(i32),
    ThisMonth,
    TimerSet(u32),
    TimerAdd(i32),
    TimerToggle,
    TimerReset,
    WatchToggle,
    WatchLap,
    WatchReset,
    PomodoroToggle,
    PomodoroSkip,
    PomodoroReset,
    TodoAdd,
    TodoToggle(usize),
    TodoRemove(usize),
    TodoClear,
    /// Loads the weather again.
    Refresh,
    /// The website the weather comes from.
    Source,
    /// The Windows menu for a second screen.
    Project,
    Open(Tool),
    /// The settings of this widget.
    Settings,
}

/// What the user has opened or scrolled to on a panel.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct State {
    pub devices: Option<Sound>,
    pub month: i32,
    /// First row that is shown of a long list.
    pub row: usize,
}

/// Where text can be typed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Input {
    pub rect: Rect,
    pub lines: bool,
}

pub struct View {
    pub scene: Scene<Act>,
    pub input: Option<Input>,
    /// The last value that makes sense for `State::row`.
    pub rows_beyond: usize,
}

pub const WIDTH: f32 = 336.0;
const EDGE: f32 = 16.0;
const INNER: f32 = WIDTH - 2.0 * EDGE;

struct Page<'a> {
    scene: Scene<Act>,
    /// Everything above this is taken.
    y: f32,
    input: Option<Input>,
    rows_beyond: usize,
    cx: &'a Context<'a>,
    state: &'a State,
}

fn on_off(on: Option<bool>) -> &'static str {
    match on {
        Some(true) => tr("On", "オン"),
        Some(false) => tr("Off", "オフ"),
        None => tr("Not available", "利用できません"),
    }
}

impl Page<'_> {
    /// The next row over the whole width.
    fn row(&mut self, h: f32) -> Rect {
        let r = rect(EDGE, self.y, INNER, h);
        self.y += h;
        r
    }

    fn gap(&mut self, h: f32) {
        self.y += h;
    }

    fn header(&mut self, sign: Sign, title: &str, tool: Option<Act>) {
        self.gap(12.0);
        let mut r = self.row(28.0);
        let icon = r.cut_left(28.0);
        self.scene.sign(rect(icon.x, icon.y + 4.0, 20.0, 20.0), sign, Ink::Accent);
        if let Some(tool) = tool {
            let button = r.cut_right(28.0);
            self.scene.sign_button(button, Surface::Quiet, Sign::Gear, 17.0, tool);
        }
        self.scene.text(r, title, 14.5, Weight::Semibold, Ink::Text, Align::Start);
        self.gap(8.0);
    }

    fn line(&mut self) {
        self.gap(8.0);
        let r = self.row(1.0);
        self.scene.fill(r, 0.0, Ink::Text, 0.12);
        self.gap(8.0);
    }

    fn caption(&mut self, text: &str) {
        let r = self.row(18.0);
        self.scene.text(r, text, 11.0, Weight::Semibold, Ink::Muted, Align::Start);
        self.gap(2.0);
    }

    /// Something that has to be said instead of a list.
    fn message(&mut self, text: &str) {
        let r = self.row(40.0);
        let draw = Draw::Text {
            text: text.into(),
            size: 12.0,
            weight: Weight::Regular,
            ink: Ink::Muted,
            align: Align::Start,
            lines: 2,
        };
        self.scene.add(r, draw);
    }

    /// A sign that mutes, a slider and its number.
    fn level_row(&mut self, sign: Sign, mute: Option<Act>, value: Option<f32>, dim: bool, act: Act) {
        let mut r = self.row(34.0);
        let icon = r.cut_left(34.0);
        match mute {
            Some(mute) => {
                let surface = if dim && value.is_some() { Surface::On } else { Surface::Glass };
                self.scene.sign_button(icon, surface, sign, 18.0, mute);
            }
            None => self.scene.sign(icon.middle(20.0), sign, Ink::Text),
        }
        let number = r.cut_right(42.0);
        r.cut_left(8.0);
        let Some(value) = value else {
            self.scene.text(r, tr("Not available", "利用できません"), 12.0, Weight::Regular, Ink::Muted, Align::Start);
            return;
        };
        self.scene.slider(rect(r.x, r.y + 5.0, r.w, 24.0), value, dim, act);
        let ink = if dim { Ink::Muted } else { Ink::Text };
        self.scene.text(number, percent(value), 12.5, Weight::Semibold, ink, Align::End);
    }

    fn volume_row(&mut self, sound: Sound) {
        let endpoint = self.cx.live.audio.as_ref().and_then(|a| a.endpoint(sound));
        let (level, muted) = endpoint.map_or((0.0, true), |e| (e.level, e.muted));
        let sign = match (sound, muted) {
            (Sound::Playback, _) => speaker(level, muted),
            (Sound::Microphone, true) => Sign::Widget(WidgetAction::MicMute),
            (Sound::Microphone, false) => Sign::Widget(WidgetAction::Microphone),
        };
        let mute = endpoint.map(|_| Act::Mute(sound));
        self.level_row(sign, mute, endpoint.map(|e| e.level), muted, Act::Level(sound));
    }

    /// The default device, and all of them after a click on it.
    fn devices(&mut self, sound: Sound) {
        let Some(audio) = &self.cx.live.audio else { return };
        let Some(endpoint) = audio.endpoint(sound) else { return };
        let devices = audio.devices(sound);
        let open = self.state.devices == Some(sound) && devices.len() > 1;
        let mut r = self.row(34.0);
        if devices.len() > 1 {
            self.scene.button(r, Surface::Glass, 9.0, Act::Devices(sound));
        } else {
            self.scene.fill(r, 9.0, Ink::Text, 0.06);
        }
        self.scene.sign(rect(r.x + 9.0, r.y + 8.5, 17.0, 17.0), Sign::Device, Ink::Text);
        r.cut_left(34.0);
        let arrow = r.cut_right(30.0);
        if devices.len() > 1 {
            self.scene.sign(arrow.middle(13.0), if open { Sign::Up } else { Sign::Down }, Ink::Muted);
        }
        self.scene.text(r, endpoint.name.clone(), 12.5, Weight::Semibold, Ink::Text, Align::Start);
        self.gap(4.0);
        if open {
            for device in devices.iter().take(8) {
                let mut r = self.row(30.0);
                let chosen = device.id == endpoint.id;
                self.scene.button(r, Surface::Quiet, 8.0, Act::Device(sound, device.id.clone()));
                let mark = r.cut_left(34.0);
                if chosen {
                    self.scene.sign(mark.middle(15.0), Sign::Check, Ink::Accent);
                }
                r.cut_right(8.0);
                self.scene.text(r, device.name.clone(), 12.0, Weight::Regular, Ink::Text, Align::Start);
            }
        }
        self.gap(4.0);
    }

    /// The rows of a long list that are shown, with a bar that tells where they are.
    fn list(&mut self, count: usize, most: usize, h: f32) -> Vec<(usize, Rect)> {
        self.rows_beyond = count.saturating_sub(most);
        let first = self.state.row.min(self.rows_beyond);
        let shown = count.min(most);
        let top = self.y;
        let bar = if self.rows_beyond > 0 { 10.0 } else { 0.0 };
        let rows = (first..first + shown)
            .map(|i| {
                let r = self.row(h);
                (i, rect(r.x, r.y, r.w - bar, r.h))
            })
            .collect();
        if self.rows_beyond > 0 {
            let track = rect(WIDTH - EDGE - 3.0, top + 2.0, 3.0, self.y - top - 4.0);
            let part = |n: usize| track.h * n as f32 / count as f32;
            self.scene.fill(track, 1.5, Ink::Text, 0.10);
            self.scene.fill(rect(track.x, track.y + part(first), 3.0, part(most)), 1.5, Ink::Text, 0.42);
        }
        rows
    }

    fn apps(&mut self) {
        let Some(audio) = &self.cx.live.audio else { return };
        self.line();
        self.caption(tr("Apps", "アプリ"));
        if audio.apps.is_empty() {
            self.message(tr("No app is using sound.", "音を使用しているアプリはありません。"));
            return;
        }
        for (i, r) in self.list(audio.apps.len(), 5, 44.0) {
            let app = &audio.apps[i];
            let mut r = rect(r.x, r.y + 2.0, r.w, 40.0);
            let icon = r.cut_left(34.0);
            let icon = rect(icon.x, icon.y + 7.0, 26.0, 26.0);
            match &app.icon {
                Some(art) => self.scene.add(icon, Draw::Art { art: art.clone(), radius: 0.0 }),
                None => self.scene.sign(icon.middle(20.0), Sign::App, Ink::Text),
            }
            let button = r.cut_right(30.0);
            let button = rect(button.x, button.y + 5.0, 30.0, 30.0);
            let surface = if app.muted { Surface::On } else { Surface::Quiet };
            self.scene.sign_button(button, surface, speaker(app.level, app.muted), 16.0, Act::AppMute(app.key.clone()));
            r.cut_right(6.0);
            let mut name = rect(r.x, r.y, r.w, 17.0);
            let number = name.cut_right(38.0);
            let ink = if app.muted { Ink::Muted } else { Ink::Text };
            self.scene.text(name, app.name.clone(), 11.5, Weight::Semibold, ink, Align::Start);
            self.scene.text(number, percent(app.level), 11.0, Weight::Regular, Ink::Muted, Align::End);
            self.scene.slider(rect(r.x, r.y + 17.0, r.w, 21.0), app.level, app.muted, Act::AppLevel(app.key.clone()));
        }
    }

    fn sound(&mut self) {
        let sign = Sign::Widget(WidgetAction::Volume);
        self.header(sign, tr("Sound", "サウンド"), Some(Act::Open(Tool::SoundSettings)));
        self.devices(Sound::Playback);
        self.volume_row(Sound::Playback);
        self.apps();
    }

    fn microphone(&mut self) {
        let sign = Sign::Widget(WidgetAction::Microphone);
        self.header(sign, tr("Microphone", "マイク"), Some(Act::Open(Tool::SoundSettings)));
        self.devices(Sound::Microphone);
        self.volume_row(Sound::Microphone);
        if self.cx.live.audio.as_ref().is_some_and(|a| a.microphone.is_none()) {
            self.message(tr("No microphone is connected.", "マイクが接続されていません。"));
        }
    }

    fn cover(&mut self, r: Rect, radius: f32) {
        match self.cx.live.media.as_ref().and_then(|m| m.art.clone()) {
            Some(art) => self.scene.add(r, Draw::Art { art, radius }),
            None => {
                self.scene.fill(r, radius, Ink::Text, 0.10);
                self.scene.sign(r.middle(r.h * 0.46), Sign::Widget(WidgetAction::NowPlaying), Ink::Muted);
            }
        }
    }

    /// Previous, play or pause, and next in the middle of `r`.
    fn player_buttons(&mut self, r: Rect, side: f32) {
        let Some(media) = &self.cx.live.media else { return };
        let play = if media.playing { Sign::Pause } else { Sign::Play };
        let previous = Sign::Widget(WidgetAction::MediaPrevious);
        let next = Sign::Widget(WidgetAction::MediaNext);
        let small = side * 0.82;
        let gap = side * 0.32;
        let mut x = r.x + (r.w - side - 2.0 * (small + gap)) * 0.5;
        for (sign, enabled, track, side, surface) in [
            (previous, media.can_previous, Track::Previous, small, Surface::Quiet),
            (play, media.can_play, Track::PlayPause, side, Surface::On),
            (next, media.can_next, Track::Next, small, Surface::Quiet),
        ] {
            let button = rect(x, r.y + (r.h - side) * 0.5, side, side);
            if enabled {
                self.scene.sign_button(button, surface, sign, side * 0.5, Act::Track(track));
            } else {
                self.scene.add(button.middle(side * 0.5), Draw::Sign { sign, ink: Ink::Text, alpha: 0.3 });
            }
            x += side + gap;
        }
    }

    fn media(&mut self) {
        self.header(Sign::Widget(WidgetAction::NowPlaying), tr("Now Playing", "再生中"), None);
        let mut r = self.row(84.0);
        let cover = r.cut_left(84.0);
        self.cover(cover, 10.0);
        r.cut_left(14.0);
        let Some(media) = &self.cx.live.media else {
            let text = tr("Play something and it appears here.", "音楽や動画を再生すると、ここに表示されます。");
            let draw = Draw::Text {
                text: text.into(),
                size: 12.5,
                weight: Weight::Regular,
                ink: Ink::Muted,
                align: Align::Start,
                lines: 3,
            };
            self.scene.add(rect(r.x, r.y + 14.0, r.w, 60.0), draw);
            return;
        };
        let title = if media.title.is_empty() { tr("Unknown", "不明な曲") } else { &media.title };
        let title = Draw::Text {
            text: title.into(),
            size: 14.5,
            weight: Weight::Semibold,
            ink: Ink::Text,
            align: Align::Start,
            lines: 2,
        };
        self.scene.add(rect(r.x, r.y + 8.0, r.w, 44.0), title);
        self.scene.text(rect(r.x, r.y + 54.0, r.w, 20.0), media.artist.clone(), 12.0, Weight::Regular, Ink::Muted, Align::Start);
        self.gap(8.0);
        if media.length > 0.0 {
            let position = media.position();
            let value = position / media.length;
            let bar = self.row(22.0);
            if media.can_seek {
                self.scene.slider(bar, value, false, Act::Seek);
            } else {
                self.scene.add(rect(bar.x, bar.y + 8.0, bar.w, 5.0), Draw::Bar { value, ink: Ink::Accent });
            }
            let times = self.row(14.0);
            let time = |s: f32| {
                let text = clock_text((s.max(0.0) * 1000.0) as u64, false);
                text.strip_prefix('0').map(String::from).unwrap_or(text)
            };
            self.scene.text(times, time(position), 10.5, Weight::Regular, Ink::Muted, Align::Start);
            self.scene.text(times, time(media.length), 10.5, Weight::Regular, Ink::Muted, Align::End);
        }
        let r = self.row(48.0);
        self.player_buttons(r, 42.0);
        self.line();
        self.volume_row(Sound::Playback);
    }

    fn calendar(&mut self) {
        let now = self.cx.now;
        self.gap(14.0);
        let (time, half) = time_text(now, self.cx.region);
        let mut r = self.row(42.0);
        let date = r.cut_right(150.0);
        let clock = if half.is_empty() { time } else { trf!("{time} {half}", "{time} {half}", time = time, half = half) };
        self.scene.text(r, clock, 31.0, Weight::Light, Ink::Text, Align::Start);
        let day = now.day;
        let long = trf!("{date}, {year}", "{year}年{date}", date = date_text(day), year = day.year);
        self.scene.text(rect(date.x, date.y + 5.0, date.w, 17.0), long, 12.5, Weight::Semibold, Ink::Text, Align::End);
        self.scene.text(rect(date.x, date.y + 22.0, date.w, 16.0), weekday_name(day.weekday(), true), 11.5, Weight::Regular, Ink::Muted, Align::End);
        self.line();
        let first = day.month_start(self.state.month);
        let mut r = self.row(28.0);
        let next = r.cut_right(28.0);
        let previous = r.cut_right(30.0);
        self.scene.sign_button(rect(previous.x, previous.y, 28.0, 28.0), Surface::Quiet, Sign::Left, 14.0, Act::Month(-1));
        self.scene.sign_button(next, Surface::Quiet, Sign::Right, 14.0, Act::Month(1));
        if self.state.month != 0 {
            let today = r.cut_right(62.0);
            self.scene.text_button(rect(today.x, today.y + 2.0, 58.0, 24.0), Surface::Glass, tr("Today", "今日"), Act::ThisMonth);
        }
        let name = trf!("{month} {year}", "{year}年{month}", month = month_name(first.month), year = first.year);
        self.scene.text(r, name, 14.0, Weight::Semibold, Ink::Text, Align::Start);
        self.gap(6.0);
        let week_start = self.cx.region.week_start;
        let names = self.row(18.0);
        let ink = |weekday: usize| match weekday {
            0 => Ink::Bad,
            6 => Ink::Accent,
            _ => Ink::Text,
        };
        for (i, r) in names.columns(7, 0.0).enumerate() {
            let weekday = (week_start + i) % 7;
            let ink = if weekday == 0 || weekday == 6 { ink(weekday) } else { Ink::Muted };
            self.scene.text(r, weekday_name(weekday, false), 10.5, Weight::Semibold, ink, Align::Center);
        }
        let start = first.week_start(week_start);
        // Always six weeks: the panel keeps its height from month to month.
        for week in 0..6 {
            let r = self.row(31.0);
            for (i, r) in r.columns(7, 0.0).enumerate() {
                let d = start.plus(week * 7 + i as i64);
                let today = d == day;
                if today {
                    self.scene.fill(r.middle(28.0), 14.0, Ink::Accent, 1.0);
                }
                let other = d.month != first.month;
                let (weight, ink) = match () {
                    _ if today => (Weight::Semibold, Ink::OnAccent),
                    _ if other => (Weight::Light, Ink::Faint),
                    _ => (Weight::Regular, ink(d.weekday())),
                };
                self.scene.text(r, d.day.to_string(), 12.5, weight, ink, Align::Center);
            }
        }
    }

    fn world(&mut self, widget: &Widget) {
        self.header(Sign::Widget(WidgetAction::WorldClock), tr("World Clock", "世界時計"), Some(Act::Settings));
        let own = widget.place();
        let others = COMPARED.iter().filter_map(|key| find(key)).filter(|p| own.is_none_or(|own| own.key != p.key));
        let places: Vec<&Place> = own.into_iter().chain(others).collect();
        for place in places {
            let r = self.row(42.0);
            let there = now_in(place);
            let (day, time) = match there {
                Some(t) => (self.day_there(t), time_text(t, self.cx.region)),
                None => (String::new(), ("–".into(), "")),
            };
            let mut line = r;
            let mut right = line.cut_right(112.0);
            let ink = if Some(place.key) == own.map(|p| p.key) { Ink::Accent } else { Ink::Text };
            self.scene.text(rect(line.x, line.y + 4.0, line.w, 18.0), place.label(), 13.0, Weight::Semibold, ink, Align::Start);
            self.scene.text(rect(line.x, line.y + 21.0, line.w, 15.0), day, 10.5, Weight::Regular, Ink::Muted, Align::Start);
            if !time.1.is_empty() {
                let half = right.cut_right(28.0);
                self.scene.text(rect(half.x, half.y + 6.0, half.w, 32.0), time.1, 11.0, Weight::Regular, Ink::Muted, Align::End);
            }
            self.scene.text(right, time.0, 21.0, Weight::Light, Ink::Text, Align::End);
        }
    }

    /// `Tomorrow, +9 h`.
    fn day_there(&self, there: Moment) -> String {
        let here = self.cx.now;
        let day = match there.day.number() - here.day.number() {
            0 => tr("Today", "今日"),
            1 => tr("Tomorrow", "明日"),
            _ => tr("Yesterday", "昨日"),
        };
        let offset = offset_text(there.minutes_from(here));
        trf!("{day}, {offset} h", "{day}　時差 {offset} 時間", day = day, offset = offset)
    }

    /// A name with its value and the past minute as bars.
    fn graph(&mut self, r: Rect, name: &str, text: String, values: Vec<f32>, ink: Ink) {
        self.scene.fill(r, 10.0, Ink::Text, 0.06);
        let inner = r.inset(10.0, 7.0);
        let top = rect(inner.x, inner.y, inner.w, 16.0);
        self.scene.text(rect(top.x, top.y, top.w * 0.45, top.h), name, 11.0, Weight::Semibold, Ink::Muted, Align::Start);
        self.scene.text(rect(top.x + top.w * 0.3, top.y, top.w * 0.7, top.h), text, 12.0, Weight::Semibold, Ink::Text, Align::End);
        self.scene.add(rect(inner.x, inner.y + 21.0, inner.w, inner.h - 21.0), Draw::Graph { values, ink });
    }

    fn system(&mut self) {
        let tool = Some(Act::Open(Tool::TaskManager));
        self.header(Sign::Widget(WidgetAction::System), tr("System", "システム"), tool);
        let system = &self.cx.live.system;
        let Some(now) = system.now() else {
            self.message(tr("Measuring…", "計測しています…"));
            return;
        };
        let load = |v: Option<f32>| v.map_or("–".into(), percent);
        let ink = |v: Option<f32>| load_ink(v.unwrap_or(0.0));
        let pair = self.row(74.0);
        let mut pair = pair.columns(2, 8.0);
        let (left, right) = (pair.next().unwrap_or_default(), pair.next().unwrap_or_default());
        self.graph(left, "CPU", load(Some(now.cpu)), system.graph(|s| s.cpu).collect(), ink(Some(now.cpu)));
        self.graph(right, "GPU", load(now.gpu), system.graph(|s| s.gpu.unwrap_or(0.0)).collect(), ink(now.gpu));
        self.gap(8.0);
        let r = self.row(62.0);
        let memory = format!("{} / {}", bytes_text(now.memory_used as f64), bytes_text(now.memory_total as f64));
        self.graph(r, tr("Memory", "メモリ"), memory, system.graph(|s| s.memory()).collect(), ink(Some(now.memory())));
        self.gap(8.0);
        let pair = self.row(62.0);
        let mut pair = pair.columns(2, 8.0);
        let (left, right) = (pair.next().unwrap_or_default(), pair.next().unwrap_or_default());
        // Speeds have no top: the fastest moment of the last minute is.
        let most = system.graph(|s| s.down.max(s.up)).fold(65_536.0, f32::max);
        let speed = |v: f32| format!("{}/s", bytes_text(f64::from(v)));
        self.graph(left, tr("Down", "受信"), speed(now.down), system.graph(move |s| s.down / most).collect(), Ink::Good);
        self.graph(right, tr("Up", "送信"), speed(now.up), system.graph(move |s| s.up / most).collect(), Ink::Warn);
        self.gap(10.0);
        for drive in now.drives.iter().take(4) {
            let r = self.row(32.0);
            let (free, total) = (bytes_text(drive.free as f64), bytes_text(drive.total as f64));
            let text = trf!("{free} free of {total}", "{free} 空き / {total}", free = free, total = total);
            self.scene.text(rect(r.x, r.y, 60.0, 16.0), drive.name.clone(), 11.5, Weight::Semibold, Ink::Text, Align::Start);
            self.scene.text(rect(r.x + 60.0, r.y, r.w - 60.0, 16.0), text, 11.0, Weight::Regular, Ink::Muted, Align::End);
            let used = drive.used();
            let ink = if used >= 0.9 { Ink::Bad } else { Ink::Accent };
            self.scene.add(rect(r.x, r.y + 19.0, r.w, 5.0), Draw::Bar { value: used, ink });
        }
        let mut foot = Vec::new();
        if let Some(b) = now.battery {
            let state = match (b.charging, b.plugged, b.left) {
                (true, ..) => tr("charging", "充電中").to_string(),
                (_, true, _) => tr("plugged in", "電源に接続").into(),
                (_, _, Some(s)) => trf!("about {time}", "残り約 {time}", time = duration(u64::from(s))),
                _ => String::new(),
            };
            foot.push(format!("{} {} {state}", tr("Battery", "バッテリー"), percent(b.level)).trim_end().to_string());
        }
        foot.push(trf!("Running for {time}", "起動から {time}", time = duration(now.uptime)));
        for text in foot {
            let r = self.row(18.0);
            self.scene.text(r, text, 11.0, Weight::Regular, Ink::Muted, Align::Start);
        }
    }

    /// Something that is on or off.
    fn switch_row(&mut self, sign: Sign, name: &str, on: Option<bool>, act: Act) {
        let r = self.row(40.0);
        let r = rect(r.x, r.y, r.w, 36.0);
        self.switch(r, sign, name, on, on_off(on), act);
    }

    fn switch(&mut self, r: Rect, sign: Sign, name: &str, on: Option<bool>, state: &str, act: Act) {
        let lit = on == Some(true);
        let (ink, small) = if lit { (Ink::OnAccent, Ink::OnAccent) } else { (Ink::Text, Ink::Muted) };
        if on.is_some() {
            self.scene.button(r, if lit { Surface::On } else { Surface::Glass }, 11.0, act);
        } else {
            self.scene.fill(r, 11.0, Ink::Text, 0.06);
        }
        let side = 19.0;
        self.scene.sign(rect(r.x + 11.0, r.y + (r.h - side) * 0.5, side, side), sign, if on.is_some() { ink } else { Ink::Muted });
        let text = rect(r.x + 38.0, r.y, r.w - 44.0, r.h);
        if r.h >= 44.0 {
            let middle = r.y + r.h * 0.5;
            self.scene.text(rect(text.x, middle - 17.0, text.w, 18.0), name, 12.0, Weight::Semibold, ink, Align::Start);
            self.scene.text(rect(text.x, middle, text.w, 15.0), state, 10.5, Weight::Regular, small, Align::Start);
        } else {
            self.scene.text(text, name, 12.0, Weight::Semibold, ink, Align::Start);
            self.scene.text(rect(text.x, text.y, text.w - 6.0, text.h), state, 11.0, Weight::Regular, small, Align::End);
        }
    }

    fn display(&mut self) {
        let sign = Sign::Widget(WidgetAction::Brightness);
        self.header(sign, tr("Display", "ディスプレイ"), Some(Act::Open(Tool::DisplaySettings)));
        match self.cx.live.screens.as_deref() {
            None => self.message(tr("Looking for screens…", "画面を確認しています…")),
            Some([]) => self.message(tr(
                "The brightness of the connected screens cannot be changed from the PC.",
                "接続中の画面は、PC から明るさを変更できません。",
            )),
            Some(screens) => {
                for (i, screen) in screens.iter().enumerate().take(6) {
                    if screens.len() > 1 {
                        self.caption(&screen.name);
                    }
                    self.level_row(sign, None, Some(screen.level), false, Act::Brightness(i));
                    self.gap(4.0);
                }
            }
        }
        self.gap(6.0);
        self.switch_row(Sign::Widget(WidgetAction::DarkMode), tr("Dark Mode", "ダークモード"), Some(self.cx.dark), Act::Dark);
        let awake = WidgetAction::KeepAwake;
        self.switch_row(Sign::Widget(awake), awake.label(), Some(self.cx.awake), Act::Awake);
        let r = self.row(36.0);
        self.scene.button(r, Surface::Glass, 11.0, Act::Project);
        self.scene.sign(rect(r.x + 11.0, r.y + 8.5, 19.0, 19.0), Sign::Project, Ink::Text);
        let text = rect(r.x + 38.0, r.y, r.w - 44.0, r.h);
        self.scene.text(text, tr("Second Screen…", "画面の複製・拡張…"), 12.0, Weight::Semibold, Ink::Text, Align::Start);
    }

    fn quick(&mut self) {
        self.gap(16.0);
        let radios = &self.cx.live.radios;
        let microphone = self.cx.live.audio.as_ref().and_then(|a| a.microphone.as_ref());
        let switches = [
            (WidgetAction::Wifi, "Wi-Fi", radios.wifi, Act::Radio(Kind::Wifi)),
            (WidgetAction::Bluetooth, tr("Bluetooth", "Bluetooth"), radios.bluetooth, Act::Radio(Kind::Bluetooth)),
            (WidgetAction::DarkMode, tr("Dark Mode", "ダークモード"), Some(self.cx.dark), Act::Dark),
            (WidgetAction::KeepAwake, tr("Keep On", "画面をつけたまま"), Some(self.cx.awake), Act::Awake),
            (WidgetAction::Microphone, tr("Microphone", "マイク"), microphone.map(|m| !m.muted), Act::Mute(Sound::Microphone)),
        ];
        let count = switches.len();
        let mut places = Vec::new();
        for _ in 0..count.div_ceil(2) {
            let r = self.row(50.0);
            places.extend(r.columns(2, 8.0));
            self.gap(8.0);
        }
        let mut places = places.into_iter();
        for (action, name, on, act) in switches {
            let sign = if action == WidgetAction::Microphone && on == Some(false) { WidgetAction::MicMute } else { action };
            // The name of the network says more than that there is one.
            let network = radios.network.as_deref().filter(|_| action == WidgetAction::Wifi && on == Some(true) && radios.wireless);
            let state = network.unwrap_or(on_off(on));
            self.switch(places.next().unwrap_or_default(), Sign::Widget(sign), name, on, state, act);
        }
        if let Some(r) = places.next() {
            self.scene.button(r, Surface::Glass, 11.0, Act::Project);
            self.scene.sign(rect(r.x + 11.0, r.y + 15.5, 19.0, 19.0), Sign::Project, Ink::Text);
            let text = rect(r.x + 38.0, r.y, r.w - 44.0, r.h);
            self.scene.text(text, tr("Second Screen", "画面の複製・拡張"), 12.0, Weight::Semibold, Ink::Text, Align::Start);
        }
        self.gap(4.0);
        self.volume_row(Sound::Playback);
        if let Some(screens) = self.cx.live.screens.as_deref()
            && let Some(screen) = screens.first()
        {
            self.gap(4.0);
            self.level_row(Sign::Widget(WidgetAction::Brightness), None, Some(screen.level), false, Act::Brightness(0));
        }
        if let Some(media) = &self.cx.live.media {
            self.gap(10.0);
            let card = self.row(54.0);
            self.scene.fill(card, 12.0, Ink::Text, 0.06);
            let mut r = card.inset(8.0, 8.0);
            let cover = r.cut_left(38.0);
            self.cover(cover, 7.0);
            r.cut_left(10.0);
            let buttons = r.cut_right(104.0);
            self.player_buttons(buttons, 32.0);
            let title = if media.title.is_empty() { tr("Unknown", "不明な曲") } else { &media.title };
            self.scene.text(rect(r.x, r.y + 2.0, r.w, 18.0), title, 12.0, Weight::Semibold, Ink::Text, Align::Start);
            self.scene.text(rect(r.x, r.y + 20.0, r.w, 16.0), media.artist.clone(), 10.5, Weight::Regular, Ink::Muted, Align::Start);
        }
        self.gap(10.0);
        let mut r = self.row(18.0);
        if let Some(b) = self.cx.live.system.now().and_then(|s| s.battery) {
            let mark = r.cut_left(18.0);
            let sign = if b.charging { Sign::Bolt } else { Sign::Widget(WidgetAction::Battery) };
            self.scene.sign(mark.middle(15.0), sign, Ink::Muted);
            let text = r.cut_left(60.0);
            self.scene.text(rect(text.x + 4.0, text.y, text.w - 4.0, text.h), percent(b.level), 11.0, Weight::Regular, Ink::Muted, Align::Start);
        }
        let day = self.cx.now.day;
        let weekday = day.weekday();
        let date = trf!(
            "{weekday}, {date}",
            "{date} ({weekday})",
            weekday = weekday_name(weekday, !current().is_wide()),
            date = date_text(day),
        );
        self.scene.text(r, date, 11.0, Weight::Regular, Ink::Muted, Align::End);
    }

    /// The time in a large ring.
    fn dial(&mut self, value: f32, text: String, below: &str, ink: Ink) {
        let r = self.row(158.0);
        let ring = r.middle(150.0);
        self.scene.add(ring, Draw::Ring { value, ink, width: 5.0 });
        let size = if text.len() > 5 { 29.0 } else { 38.0 };
        self.scene.text(rect(ring.x + 12.0, ring.y + 45.0, ring.w - 24.0, 52.0), text, size, Weight::Light, Ink::Text, Align::Center);
        self.scene.text(rect(ring.x + 20.0, ring.y + 95.0, ring.w - 40.0, 18.0), below, 11.5, Weight::Regular, Ink::Muted, Align::Center);
        self.gap(10.0);
    }

    /// The main button in the middle, and one on each side.
    fn controls(&mut self, main: (bool, Act), left: Option<(Sign, Act)>, right: Option<(Sign, Act)>) {
        let r = self.row(46.0);
        let middle = r.x + r.w * 0.5;
        let sign = if main.0 { Sign::Pause } else { Sign::Play };
        self.scene.sign_button(rect(middle - 23.0, r.y, 46.0, 46.0), Surface::On, sign, 22.0, main.1);
        for (side, x) in [(left, middle - 80.0), (right, middle + 42.0)] {
            if let Some((sign, act)) = side {
                self.scene.sign_button(rect(x, r.y + 4.0, 38.0, 38.0), Surface::Glass, sign, 17.0, act);
            }
        }
    }

    fn timer(&mut self) {
        self.header(Sign::Widget(WidgetAction::Timer), tr("Timer", "タイマー"), None);
        let desk = self.cx.desk;
        let (now, t) = (desk.now(), &desk.timer);
        let below = match () {
            _ if t.counting() => self.end_time(t.left(now)),
            _ if t.untouched() => String::new(),
            _ => tr("Paused", "一時停止中").into(),
        };
        self.dial(t.passed(now), clock_text(t.left(now), true), &below, Ink::Accent);
        let r = self.row(30.0);
        for (minutes, r) in [1, 3, 5, 10, 15, 30].into_iter().zip(r.columns(6, 6.0)) {
            let text = trf!("{minutes}m", "{minutes}分", minutes = minutes);
            self.scene.text_button(r, Surface::Glass, text, Act::TimerSet(minutes));
        }
        self.gap(8.0);
        let r = self.row(30.0);
        for ((minutes, text), r) in [(-1, "−1"), (1, "+1"), (5, "+5"), (10, "+10")].into_iter().zip(r.columns(4, 6.0)) {
            let text = trf!("{minutes} min", "{minutes} 分", minutes = text);
            self.scene.text_button(r, Surface::Quiet, text, Act::TimerAdd(minutes));
        }
        self.gap(10.0);
        self.controls((t.counting(), Act::TimerToggle), Some((Sign::Refresh, Act::TimerReset)), None);
    }

    /// When something that takes this long will be over.
    fn end_time(&self, ms: u64) -> String {
        let now = self.cx.now;
        let seconds = u64::from(now.seconds_of_day()) + ms / 1000;
        let end = Moment { hour: (seconds / 3600 % 24) as u32, minute: (seconds / 60 % 60) as u32, ..now };
        let (time, half) = time_text(end, self.cx.region);
        if half.is_empty() {
            trf!("until {time}", "{time} に終了", time = time)
        } else {
            trf!("until {time} {half}", "{time}{half} に終了", time = time, half = half)
        }
    }

    fn stopwatch(&mut self) {
        self.header(Sign::Widget(WidgetAction::Stopwatch), tr("Stopwatch", "ストップウォッチ"), None);
        let desk = self.cx.desk;
        let (now, s) = (desk.now(), &desk.stopwatch);
        let ms = s.elapsed(now);
        self.gap(6.0);
        let r = self.row(54.0);
        let text = format!("{}.{:02}", clock_text(ms, false), ms / 10 % 100);
        self.scene.text(r, text, 42.0, Weight::Light, Ink::Text, Align::Center);
        self.gap(10.0);
        let lap = s.counting().then_some((Sign::Flag, Act::WatchLap));
        let reset = (ms > 0).then_some((Sign::Refresh, Act::WatchReset));
        self.controls((s.counting(), Act::WatchToggle), reset, lap);
        let mut laps: Vec<(usize, u64, u64)> = s.laps().collect();
        if laps.is_empty() {
            return;
        }
        laps.reverse();
        self.line();
        for (i, r) in self.list(laps.len(), 6, 24.0) {
            let (number, lap, total) = laps[i];
            let time = |ms: u64| format!("{}.{:02}", clock_text(ms, false), ms / 10 % 100);
            let mut columns = r.columns(3, 0.0);
            let mut cell = |scene: &mut Scene<Act>, text: String, ink, align| {
                if let Some(r) = columns.next() {
                    scene.text(r, text, 12.0, Weight::Regular, ink, align);
                }
            };
            cell(&mut self.scene, trf!("Lap {n}", "ラップ {n}", n = number), Ink::Muted, Align::Start);
            cell(&mut self.scene, time(lap), Ink::Text, Align::Center);
            cell(&mut self.scene, time(total), Ink::Muted, Align::End);
        }
    }

    fn pomodoro(&mut self) {
        self.header(Sign::Widget(WidgetAction::Pomodoro), tr("Pomodoro", "ポモドーロ"), None);
        let desk = self.cx.desk;
        let (now, p) = (desk.now(), &desk.pomodoro);
        let ink = if p.phase == Phase::Work { Ink::Accent } else { Ink::Good };
        self.dial(p.clock.passed(now), clock_text(p.clock.left(now), true), phase_name(p.phase), ink);
        // One dot for each round of work until the long break.
        let r = self.row(10.0);
        let done = p.round + u32::from(p.phase != Phase::Work);
        for i in 0..Pomodoro::ROUNDS {
            let x = r.x + r.w * 0.5 + (i as f32 - (Pomodoro::ROUNDS - 1) as f32 * 0.5) * 18.0 - 4.0;
            let (ink, alpha) = if i < done { (Ink::Accent, 1.0) } else { (Ink::Text, 0.22) };
            self.scene.fill(rect(x, r.y + 1.0, 8.0, 8.0), 4.0, ink, alpha);
        }
        self.gap(14.0);
        let reset = Some((Sign::Refresh, Act::PomodoroReset));
        self.controls((p.clock.counting(), Act::PomodoroToggle), reset, Some((Sign::Skip, Act::PomodoroSkip)));
        self.gap(8.0);
        let r = self.row(18.0);
        let text = tr("25 min focus, 5 min break, 15 min after 4 rounds", "作業25分・休憩5分、4回ごとに15分休憩");
        self.scene.text(r, text, 10.5, Weight::Regular, Ink::Muted, Align::Center);
    }

    fn notes_error(&mut self) {
        if self.cx.desk.notes_error.is_some() {
            self.message(tr(
                "The saved notes could not be read. Changes are not saved, to protect the file.",
                "保存済みのメモを読み込めません。ファイルを保護するため、変更は保存されません。",
            ));
        }
    }

    fn todo(&mut self) {
        self.header(Sign::Widget(WidgetAction::Todo), tr("To-Do", "やること"), None);
        self.notes_error();
        let notes = &self.cx.desk.notes;
        let mut r = self.row(34.0);
        let add = r.cut_right(34.0);
        self.scene.sign_button(add, Surface::On, Sign::Plus, 16.0, Act::TodoAdd);
        r.cut_right(8.0);
        self.field(r, false);
        self.gap(8.0);
        if notes.todos.is_empty() {
            self.message(tr("Type something and press Enter.", "入力して Enter を押すと追加されます。"));
            return;
        }
        for (i, r) in self.list(notes.todos.len(), 8, 34.0) {
            let todo = &notes.todos[i];
            let mut r = rect(r.x, r.y + 1.0, r.w, 32.0);
            let remove = r.cut_right(28.0);
            self.scene.sign_button(rect(remove.x + 2.0, remove.y + 3.0, 26.0, 26.0), Surface::Quiet, Sign::Cross, 12.0, Act::TodoRemove(i));
            r.cut_right(4.0);
            self.scene.button(r, Surface::Quiet, 8.0, Act::TodoToggle(i));
            let circle = rect(r.x + 6.0, r.y + 7.0, 18.0, 18.0);
            if todo.done {
                self.scene.fill(circle, 9.0, Ink::Accent, 1.0);
                self.scene.sign(circle.middle(12.0), Sign::Check, Ink::OnAccent);
            } else {
                self.scene.add(circle, Draw::Ring { value: 0.0, ink: Ink::Text, width: 10.0 });
            }
            let ink = if todo.done { Ink::Faint } else { Ink::Text };
            self.scene.text(rect(r.x + 32.0, r.y, r.w - 38.0, r.h), todo.text.clone(), 12.5, Weight::Regular, ink, Align::Start);
        }
        self.gap(6.0);
        let mut r = self.row(26.0);
        if notes.todos.iter().any(|t| t.done) {
            let clear = r.cut_right(130.0);
            self.scene.text_button(clear, Surface::Quiet, tr("Remove Completed", "完了した項目を削除"), Act::TodoClear);
        }
        let left = notes.left();
        let text = trf!("{left} left", "残り {left} 件", left = left);
        self.scene.text(r, text, 11.0, Weight::Regular, Ink::Muted, Align::Start);
    }

    /// A place to type, drawn as a well in the glass.
    fn field(&mut self, r: Rect, lines: bool) {
        self.scene.add(r, Draw::Field { radius: 9.0 });
        let height = if lines { r.h - 16.0 } else { 19.0 };
        self.input = Some(Input { rect: rect(r.x + 10.0, r.y + (r.h - height) * 0.5, r.w - 20.0, height), lines });
    }

    fn memo(&mut self) {
        self.header(Sign::Widget(WidgetAction::Memo), tr("Memo", "メモ"), None);
        self.notes_error();
        let r = self.row(224.0);
        self.field(r, true);
        self.gap(6.0);
        let r = self.row(16.0);
        let text = tr("Saved on this PC as you type", "入力した内容は、この PC に自動で保存されます");
        self.scene.text(r, text, 10.5, Weight::Regular, Ink::Muted, Align::Start);
    }

    fn weather(&mut self, widget: &Widget) {
        let place = widget.place();
        let title = place.map_or(tr("Weather", "天気"), |p| p.label());
        self.header(Sign::Widget(WidgetAction::Weather), title, Some(Act::Settings));
        if place.is_none() {
            self.message(tr("Choose a city to see its weather.", "都市を選ぶと、天気が表示されます。"));
            let r = self.row(34.0);
            self.scene.text_button(r, Surface::On, tr("Choose a City", "都市を選択"), Act::Settings);
            return;
        }
        let w = match self.cx.live.weather_of(widget) {
            None => return self.message(tr("Loading…", "読み込んでいます…")),
            Some(Err(reason)) => {
                let text = format!("{}\n{reason}", tr("The weather could not be loaded.", "天気を取得できませんでした。"));
                self.message(&text);
                let r = self.row(34.0);
                self.scene.text_button(r, Surface::Glass, tr("Try Again", "もう一度試す"), Act::Refresh);
                return;
            }
            Some(Ok(w)) => w,
        };
        let f = self.cx.region.fahrenheit;
        self.weather_now(w, f);
        if !w.hours.is_empty() {
            self.line();
            let r = self.row(66.0);
            for (hour, r) in w.hours.iter().zip(r.columns(6, 0.0)) {
                let daylight = (6..18).contains(&hour.hour);
                let hours = trf!("{hour}:00", "{hour}時", hour = hour.hour);
                self.scene.text(rect(r.x, r.y, r.w, 16.0), hours, 10.5, Weight::Regular, Ink::Muted, Align::Center);
                self.scene.sign(rect(r.x + (r.w - 24.0) * 0.5, r.y + 19.0, 24.0, 24.0), Sign::Sky { sky: hour.sky, daylight }, Ink::Text);
                self.scene.text(rect(r.x, r.y + 46.0, r.w, 17.0), degrees(hour.temp, f), 12.0, Weight::Semibold, Ink::Text, Align::Center);
            }
        }
        self.line();
        let today = self.cx.now.day;
        for day in w.days.iter().take(5) {
            let mut r = self.row(27.0);
            let name = if day.day == today { tr("Today", "今日").into() } else { weekday_long(day.day) };
            let name_box = r.cut_left(96.0);
            self.scene.text(name_box, name, 12.0, Weight::Semibold, Ink::Text, Align::Start);
            let sign = r.cut_left(30.0);
            self.scene.sign(sign.middle(20.0), Sign::Sky { sky: day.sky, daylight: true }, Ink::Text);
            let rain = r.cut_left(54.0);
            if let Some(chance) = day.rain.filter(|c| *c >= 10.0) {
                self.scene.text(rain, format!("{}%", chance.round()), 11.5, Weight::Semibold, Ink::Accent, Align::Center);
            }
            let low = r.cut_right(44.0);
            self.scene.text(low, degrees(day.low, f), 12.0, Weight::Regular, Ink::Muted, Align::End);
            let high = r.cut_right(44.0);
            self.scene.text(high, degrees(day.high, f), 12.0, Weight::Semibold, Ink::Text, Align::End);
        }
        self.gap(6.0);
        let mut r = self.row(24.0);
        let refresh = r.cut_right(24.0);
        self.scene.sign_button(refresh, Surface::Quiet, Sign::Refresh, 13.0, Act::Refresh);
        let source = r.cut_left(150.0);
        self.scene.button(source, Surface::Quiet, 7.0, Act::Source);
        let text = trf!("Data: {source}", "データ: {source}", source = SOURCE);
        self.scene.text(rect(source.x + 6.0, source.y, source.w - 8.0, source.h), text, 10.5, Weight::Regular, Ink::Muted, Align::Start);
    }

    fn weather_now(&mut self, w: &weather::Weather, fahrenheit: bool) {
        let mut r = self.row(66.0);
        let sign = r.cut_left(70.0);
        self.scene.sign(sign.middle(60.0), Sign::Sky { sky: w.sky, daylight: w.daylight }, Ink::Text);
        r.cut_left(8.0);
        let temp = r.cut_left(94.0);
        self.scene.text(temp, degrees(w.temp, fahrenheit), 39.0, Weight::Light, Ink::Text, Align::Start);
        let mut lines = vec![(w.sky.label().to_string(), Weight::Semibold, Ink::Text)];
        let mut small = |text: String| lines.push((text, Weight::Regular, Ink::Muted));
        if let Some(v) = w.feels {
            small(trf!("Feels like {degrees}", "体感 {degrees}", degrees = degrees(v, fahrenheit)));
        }
        let humidity = w.humidity.map(|v| trf!("Humidity {percent}%", "湿度 {percent}%", percent = v.round()));
        let wind = w.wind.map(|v| trf!("Wind {speed} m/s", "風 {speed} m/s", speed = format!("{v:.0}")));
        let both: Vec<String> = humidity.into_iter().chain(wind).collect();
        // The two words are short enough for one line.
        if current().is_wide() && both.len() == 2 {
            small(both.join("　"));
        } else {
            both.into_iter().for_each(small);
        }
        let h = 16.0;
        let top = r.y + (r.h - h * lines.len() as f32) * 0.5;
        for (i, (text, weight, ink)) in lines.into_iter().enumerate() {
            self.scene.text(rect(r.x, top + h * i as f32, r.w, h), text, 11.5, weight, ink, Align::Start);
        }
    }
}

fn weekday_long(day: Day) -> String {
    let date = if current().is_wide() { short_date(day) } else { date_text(day) };
    trf!("{weekday} {date}", "{weekday} {date}", weekday = weekday_name(day.weekday(), false), date = date)
}

/// `2 d 3 h`, `4 h 20 min`.
fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours) {
        (0, 0) => trf!("{m} min", "{m}分", m = minutes),
        (0, h) => trf!("{h} h {m} min", "{h}時間{m}分", h = h, m = minutes),
        (d, h) => trf!("{d} d {h} h", "{d}日{h}時間", d = d, h = h),
    }
}

pub fn view(kind: WidgetPanel, widget: &Widget, cx: &Context, state: &State) -> View {
    let mut page = Page { scene: Scene::new(WIDTH, 0.0), y: 0.0, input: None, rows_beyond: 0, cx, state };
    match kind {
        WidgetPanel::Sound => page.sound(),
        WidgetPanel::Microphone => page.microphone(),
        WidgetPanel::Media => page.media(),
        WidgetPanel::Calendar => {
            page.calendar();
            page.progress();
        }
        WidgetPanel::World => page.world(widget),
        WidgetPanel::System => page.system(),
        WidgetPanel::Display => page.display(),
        WidgetPanel::Quick => page.quick(),
        WidgetPanel::Timer => page.timer(),
        WidgetPanel::Stopwatch => page.stopwatch(),
        WidgetPanel::Pomodoro => page.pomodoro(),
        WidgetPanel::Todo => page.todo(),
        WidgetPanel::Memo => page.memo(),
        WidgetPanel::Weather => page.weather(widget),
    }
    page.gap(EDGE - 2.0);
    page.scene.h = page.y;
    View { scene: page.scene, input: page.input, rows_beyond: page.rows_beyond }
}

impl Page<'_> {
    /// How much of the year is over, under the calendar.
    fn progress(&mut self) {
        self.gap(6.0);
        let now = self.cx.now;
        let left = now.days_left(Span::Year);
        let r = self.row(16.0);
        let text = trf!("Week {n}", "第{n}週", n = now.day.iso_week());
        let rest = trf!("{left} days left this year", "今年は残り {left} 日", left = left);
        self.scene.text(rect(r.x, r.y, r.w * 0.35, r.h), text, 10.5, Weight::Regular, Ink::Muted, Align::Start);
        self.scene.text(rect(r.x + r.w * 0.35, r.y, r.w * 0.65, r.h), rest, 10.5, Weight::Regular, Ink::Muted, Align::End);
        self.gap(2.0);
        let r = self.row(4.0);
        self.scene.add(r, Draw::Bar { value: now.passed(Span::Year), ink: Ink::Accent });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::face::tests::context;
    use crate::live::desk::Desk;
    use crate::live::display::Screen;
    use crate::live::{Hub, Live, Update};

    fn show(kind: WidgetPanel, live: &Live, desk: &Desk, state: &State) -> View {
        let widget = Widget { place: "tokyo".into(), ..Default::default() };
        view(kind, &widget, &context(live, desk), state)
    }

    fn busy() -> Desk {
        let mut desk = Desk::default();
        desk.timer.toggle(0);
        desk.stopwatch.toggle(0);
        desk.pomodoro.clock.toggle(0);
        for i in 0..12 {
            desk.stopwatch.lap(1000 * (i + 1));
            desk.notes.add(&"long ".repeat(20));
        }
        desk.notes.todos[0].done = true;
        desk.pass(Duration::from_secs(200));
        desk
    }

    fn weather() -> Live {
        let mut hub = Hub::default();
        hub.live = Live::sample();
        let post = hub.post();
        post.send(Update::Weather("tokyo", Ok(crate::live::sample_weather())));
        hub.receive();
        std::mem::take(&mut hub.live)
    }

    #[test]
    fn every_panel_holds_together_in_every_state() {
        let (empty, full) = (Live::default(), weather());
        let mut crowded = weather();
        let audio = crowded.audio.as_mut().unwrap();
        audio.apps = vec![audio.apps.clone(); 7].concat();
        audio.outputs = vec![audio.outputs.clone(); 9].concat();
        crowded.screens = Some(vec![Screen { name: "A".repeat(90), level: 0.5 }; 3]);
        let mut quiet = Live::sample();
        (quiet.media, quiet.screens) = (None, Some(vec![]));
        let (calm, busy) = (Desk::default(), busy());
        let state = |row| State { devices: Some(Sound::Playback), month: 14, row };
        for kind in WidgetPanel::ALL {
            for live in [&empty, &full, &crowded, &quiet] {
                for desk in [&calm, &busy] {
                    for state in [State::default(), state(2), state(999)] {
                        let view = show(kind, live, desk, &state);
                        view.scene.check().unwrap_or_else(|e| panic!("{kind:?}: {e}"));
                        assert!(view.scene.h > 60.0 && view.scene.h < 640.0, "{kind:?}: {}", view.scene.h);
                        assert!(view.scene.nodes.len() > 2, "{kind:?} is empty");
                    }
                }
            }
        }
    }

    #[test]
    fn the_sound_panel_controls_everything_by_itself() {
        let (live, desk) = (Live::sample(), Desk::default());
        let acts = |state: &State| {
            let view = show(WidgetPanel::Sound, &live, &desk, state);
            view.scene.spots.into_iter().map(|s| (s.act, s.slider)).collect::<Vec<_>>()
        };
        let closed = acts(&State::default());
        assert!(closed.contains(&(Act::Level(Sound::Playback), Some(0.64))));
        assert!(closed.contains(&(Act::Mute(Sound::Playback), None)));
        assert!(closed.contains(&(Act::AppLevel("Game".into()), Some(0.3))));
        assert!(closed.contains(&(Act::AppMute("Game".into()), None)));
        assert!(!closed.iter().any(|(a, _)| matches!(a, Act::Device(..))));
        let open = acts(&State { devices: Some(Sound::Playback), ..Default::default() });
        assert!(open.contains(&(Act::Device(Sound::Playback, "b".into()), None)));
        // The settings of Windows are one small button, not the way to do it.
        assert_eq!(open.iter().filter(|(a, _)| matches!(a, Act::Open(_))).count(), 1);
    }

    #[test]
    fn long_lists_scroll_to_their_end_and_not_further() {
        let (live, desk) = (Live::default(), busy());
        let rows = |row| {
            let view = show(WidgetPanel::Todo, &live, &desk, &State { row, ..Default::default() });
            let shown: Vec<usize> =
                view.scene.spots.iter().filter_map(|s| if let Act::TodoToggle(i) = s.act { Some(i) } else { None }).collect();
            (shown, view.rows_beyond, view.scene.h)
        };
        let (first, beyond, h) = rows(0);
        assert_eq!((first, beyond), ((0..8).collect(), 4));
        assert_eq!(rows(4), ((4..12).collect(), 4, h));
        assert_eq!(rows(500), rows(4));
    }

    #[test]
    fn the_calendar_marks_today_only_in_its_month() {
        let (live, desk) = (Live::default(), Desk::default());
        let marks = |month| {
            let view = show(WidgetPanel::Calendar, &live, &desk, &State { month, ..Default::default() });
            let round = |n: &&crate::scene::Node| matches!(n.draw, Draw::Fill { ink: Ink::Accent, alpha: 1.0, .. });
            (view.scene.nodes.iter().filter(round).count(), view.scene.h, view.scene.words())
        };
        let (now, next, far) = (marks(0), marks(1), marks(7));
        // The last days of December are still on the page of January.
        assert_eq!((now.0, next.0, far.0), (1, 0, 0));
        assert_eq!((now.1, now.1), (next.1, far.1));
        assert!(now.2.contains("2026") && next.2.contains("2027"));
    }

    #[test]
    fn missing_things_are_said_and_offer_no_control() {
        let mut live = Live::sample();
        let desk = Desk::default();
        live.audio.as_mut().unwrap().playback = None;
        live.screens = Some(vec![]);
        live.radios = Default::default();
        let spots = |kind| show(kind, &live, &desk, &State::default()).scene.spots;
        assert!(!spots(WidgetPanel::Sound).iter().any(|s| matches!(s.act, Act::Level(_) | Act::Mute(_))));
        assert!(!spots(WidgetPanel::Display).iter().any(|s| matches!(s.act, Act::Brightness(_))));
        assert!(!spots(WidgetPanel::Quick).iter().any(|s| matches!(s.act, Act::Radio(_))));
        let nowhere = view(WidgetPanel::Weather, &Widget::default(), &context(&live, &desk), &State::default());
        assert!(nowhere.scene.spots.iter().all(|s| s.act == Act::Settings));
    }

    #[test]
    fn times_are_told_in_two_units() {
        assert_eq!(duration(59), tr("0 min", "0分"));
        assert_eq!(duration(3600 * 4 + 1200), tr("4 h 20 min", "4時間20分"));
        assert_eq!(duration(86_400 * 2 + 3 * 3600 + 5), tr("2 d 3 h", "2日3時間"));
    }
}
