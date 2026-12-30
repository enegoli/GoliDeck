//! What a widget looks like on the dock: a tile, as high as an icon and as wide as what it
//! shows. The settings draw the same pictures.

use golideck_core::civil::{Day, Moment, Span};
use golideck_core::timers::{Phase, clock_text};
use golideck_core::weather::degrees;

use crate::config::{Widget, WidgetAction, WidgetCategory};
use crate::i18n::{current, tr, trf};
use crate::live::clock::{Region, now_in};
use crate::live::desk::Desk;
use crate::live::system::{bytes_text, system_drive};
use crate::live::Live;
use crate::scene::{Align, Draw, Ink, Rect, Scene, Weight, rect};
use crate::widget_icons::Sign;
use crate::widget_os::Track;

/// Height of every face in its own units, and width of a square one.
pub const HEIGHT: f32 = 48.0;

/// Everything that a face can depend on.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub live: &'a Live,
    pub desk: &'a Desk,
    pub now: Moment,
    pub region: Region,
    /// The dark mode of Windows.
    pub dark: bool,
    /// The screen is kept on.
    pub awake: bool,
}

pub fn weekday_name(weekday: usize, long: bool) -> &'static str {
    const SHORT: [(&str, &str); 7] = [
        ("Sun", "日"),
        ("Mon", "月"),
        ("Tue", "火"),
        ("Wed", "水"),
        ("Thu", "木"),
        ("Fri", "金"),
        ("Sat", "土"),
    ];
    const LONG: [(&str, &str); 7] = [
        ("Sunday", "日曜日"),
        ("Monday", "月曜日"),
        ("Tuesday", "火曜日"),
        ("Wednesday", "水曜日"),
        ("Thursday", "木曜日"),
        ("Friday", "金曜日"),
        ("Saturday", "土曜日"),
    ];
    let (en, ja) = if long { LONG } else { SHORT }[weekday % 7];
    tr(en, ja)
}

/// The short name of a day where it stands alone, not above a column of days.
fn weekday_alone(day: Day) -> String {
    trf!("{weekday}", "{weekday}", weekday = weekday_name(day.weekday(), false))
}

pub fn month_name(month: u32) -> &'static str {
    const NAMES: [(&str, &str); 12] = [
        ("Jan", "1月"),
        ("Feb", "2月"),
        ("Mar", "3月"),
        ("Apr", "4月"),
        ("May", "5月"),
        ("Jun", "6月"),
        ("Jul", "7月"),
        ("Aug", "8月"),
        ("Sep", "9月"),
        ("Oct", "10月"),
        ("Nov", "11月"),
        ("Dec", "12月"),
    ];
    let (en, ja) = NAMES[(month as usize + 11) % 12];
    tr(en, ja)
}

/// `12月26日` or `Dec 26`.
pub fn date_text(day: Day) -> String {
    trf!("{month} {day}", "{month}{day}日", month = month_name(day.month), day = day.day)
}

/// `12/26`, for places with little room.
pub fn short_date(day: Day) -> String {
    trf!("{month}/{day}", "{month}/{day}", month = day.month, day = day.day)
}

/// `20:08`, or `8:08` and `PM`.
pub fn time_text(t: Moment, region: Region) -> (String, &'static str) {
    if region.hours24 {
        return (format!("{}:{:02}", t.hour, t.minute), "");
    }
    let half = if t.hour < 12 { tr("AM", "午前") } else { tr("PM", "午後") };
    (format!("{}:{:02}", (t.hour + 11) % 12 + 1, t.minute), half)
}

pub fn percent(v: f32) -> String {
    format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round())
}

/// Loads above these are worth a look.
pub fn load_ink(v: f32) -> Ink {
    match v {
        v if v >= 0.9 => Ink::Bad,
        v if v >= 0.75 => Ink::Warn,
        _ => Ink::Accent,
    }
}

pub fn speaker(level: f32, muted: bool) -> Sign {
    match (muted, level) {
        (true, _) => Sign::Widget(WidgetAction::VolumeMute),
        (_, l) if l <= 0.0 => Sign::Speaker(0),
        (_, l) if l < 0.5 => Sign::Speaker(1),
        _ => Sign::Speaker(2),
    }
}

/// How far the time of another place is ahead: `+9`, `-3:30`.
pub fn offset_text(minutes: i64) -> String {
    // The two clocks are read one after the other.
    let quarters = (minutes as f64 / 15.0).round() as i64;
    let sign = if quarters < 0 { "-" } else { "+" };
    let (h, m) = (quarters.abs() / 4, quarters.abs() % 4 * 15);
    if m == 0 { format!("{sign}{h}") } else { format!("{sign}{h}:{m:02}") }
}

pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Work => tr("Focus", "作業"),
        Phase::Break => tr("Break", "休憩"),
        Phase::LongBreak => tr("Long break", "長い休憩"),
    }
}

const UNKNOWN: &str = "–";

struct Face<'a> {
    scene: Scene<Track>,
    /// The whole tile without its edge.
    area: Rect,
    wide: bool,
    cx: &'a Context<'a>,
}

impl Face<'_> {
    fn small(&mut self, r: Rect, text: impl Into<String>, size: f32, ink: Ink, align: Align) {
        self.scene.text(r, text, size, Weight::Semibold, ink, align);
    }

    fn center(&mut self, y: f32, h: f32, text: impl Into<String>, size: f32, ink: Ink) {
        let r = rect(3.0, y, self.scene.w - 6.0, h);
        self.small(r, text, size, ink, Align::Center);
    }

    fn icon(&mut self, sign: Sign, ink: Ink) {
        let side = 25.0;
        self.scene.sign(self.area.middle(side), sign, ink);
    }

    /// Off, or not there: still to be recognized.
    fn faint(&mut self, sign: Sign) {
        let r = self.area.middle(25.0);
        self.scene.add(r, Draw::Sign { sign, ink: Ink::Text, alpha: 0.45 });
    }

    fn switch(&mut self, sign: Sign, on: Option<bool>) {
        if on == Some(true) { self.icon(sign, Ink::Accent) } else { self.faint(sign) }
    }

    /// A sign, a value from 0 to 1 and its number.
    fn level(&mut self, sign: Sign, value: Option<f32>, dim: bool) {
        let ink = if dim { Ink::Muted } else { Ink::Text };
        let bar = if dim { Ink::Muted } else { Ink::Accent };
        if self.wide {
            self.scene.sign(rect(10.0, 13.0, 22.0, 22.0), sign, ink);
            let text = value.map_or(UNKNOWN.into(), percent);
            let mut line = rect(38.0, 0.0, self.scene.w - 46.0, HEIGHT);
            let number = line.cut_right(36.0);
            self.small(number, text, 12.5, ink, Align::End);
            self.scene.add(rect(line.x, 21.5, line.w - 2.0, 5.0), Draw::Bar { value: value.unwrap_or(0.0), ink: bar });
        } else {
            self.scene.sign(rect(12.5, 8.0, 23.0, 23.0), sign, ink);
            self.scene.add(rect(9.0, 36.5, 30.0, 4.0), Draw::Bar { value: value.unwrap_or(0.0), ink: bar });
        }
    }

    /// A ring with its number, and what it is.
    fn load(&mut self, name: &str, value: Option<f32>) {
        let value_or_0 = value.unwrap_or(0.0);
        self.scene.add(rect(8.5, 4.5, 31.0, 31.0), Draw::Ring { value: value_or_0, ink: load_ink(value_or_0), width: 11.0 });
        let number = value.map_or(UNKNOWN.into(), |v| format!("{}", (v * 100.0).round()));
        self.small(rect(10.0, 4.5, 28.0, 31.0), number, 11.5, Ink::Text, Align::Center);
        self.center(36.0, 10.0, name, 8.5, Ink::Muted);
    }

    fn progress(&mut self, span: Span, name: &str) {
        let value = self.cx.now.passed(span);
        // It is not over before it is over.
        let text = format!("{}%", (value * 100.0).floor());
        if !self.wide {
            self.scene.add(rect(8.5, 4.5, 31.0, 31.0), Draw::Ring { value, ink: Ink::Accent, width: 11.0 });
            self.small(rect(10.0, 4.5, 28.0, 31.0), format!("{}", (value * 100.0).floor()), 11.5, Ink::Text, Align::Center);
            self.center(36.0, 10.0, name, 8.5, Ink::Muted);
            return;
        }
        let mut line = rect(11.0, 8.0, self.scene.w - 22.0, 18.0);
        let number = line.cut_right(38.0);
        self.small(number, text, 13.0, Ink::Text, Align::End);
        self.small(line, name, 11.5, Ink::Muted, Align::Start);
        self.scene.add(rect(11.0, 31.0, self.scene.w - 22.0, 6.0), Draw::Bar { value, ink: Ink::Accent });
    }

    fn clock(&mut self) {
        let (time, half) = time_text(self.cx.now, self.cx.region);
        let day = self.cx.now.day;
        if self.wide {
            let weekday = weekday_name(day.weekday(), false);
            let date = if current().is_wide() {
                trf!("{date} ({weekday})", "{date} ({weekday})", date = short_date(day), weekday = weekday)
            } else {
                trf!("{weekday} {date}", "{weekday} {date}", weekday = weekday, date = date_text(day))
            };
            if half.is_empty() {
                self.scene.text(rect(4.0, 4.0, self.scene.w - 8.0, 26.0), time, 21.0, Weight::Semibold, Ink::Text, Align::Center);
            } else {
                let mut line = rect(8.0, 4.0, self.scene.w - 16.0, 26.0);
                let end = line.cut_right(25.0);
                self.scene.text(line, time, 20.0, Weight::Semibold, Ink::Text, Align::End);
                self.small(rect(end.x + 2.0, end.y + 5.0, end.w - 2.0, 18.0), half, 9.5, Ink::Muted, Align::Start);
            }
            self.center(29.0, 14.0, date, 10.5, Ink::Muted);
        } else {
            self.center(10.0, 18.0, time, 15.0, Ink::Text);
            let below = if half.is_empty() { short_date(day) } else { half.into() };
            self.center(28.0, 12.0, below, 9.5, Ink::Muted);
        }
    }

    fn week(&mut self) {
        let today = self.cx.now.day;
        if !self.wide {
            let week = today.iso_week().to_string();
            self.center(6.0, 24.0, week, 19.0, Ink::Text);
            self.center(30.0, 12.0, tr("week", "週目"), 9.0, Ink::Muted);
            return;
        }
        let first = today.week_start(self.cx.region.week_start);
        let area = rect(6.0, 5.0, self.scene.w - 12.0, HEIGHT - 10.0);
        for (i, r) in area.columns(7, 2.0).enumerate() {
            let day = first.plus(i as i64);
            let now = day == today;
            if now {
                self.scene.fill(r, 8.0, Ink::Accent, 1.0);
            }
            let (name, number) = if now { (Ink::OnAccent, Ink::OnAccent) } else { (Ink::Muted, Ink::Text) };
            let letters = weekday_name(day.weekday(), false);
            self.small(rect(r.x, r.y + 3.0, r.w, 13.0), letters, 8.5, name, Align::Center);
            self.small(rect(r.x, r.y + 16.0, r.w, 19.0), day.day.to_string(), 13.0, number, Align::Center);
        }
    }

    fn world(&mut self, widget: &Widget) {
        let Some(place) = widget.place() else { return };
        let there = now_in(place);
        let (time, half) = there.map_or((UNKNOWN.into(), ""), |t| time_text(t, self.cx.region));
        let away = there.map(|t| offset_text(t.minutes_from(self.cx.now)));
        if self.wide {
            let mut top = rect(9.0, 6.0, self.scene.w - 18.0, 14.0);
            let offset = top.cut_right(26.0);
            self.small(top, place.label(), 10.0, Ink::Muted, Align::Start);
            self.small(offset, away.unwrap_or_default(), 9.5, Ink::Muted, Align::End);
            let mut line = rect(9.0, 19.0, self.scene.w - 18.0, 24.0);
            if !half.is_empty() {
                let end = line.cut_right(25.0);
                self.small(rect(end.x, end.y + 3.0, end.w, 20.0), half, 9.5, Ink::Muted, Align::End);
            }
            self.scene.text(line, time, 19.0, Weight::Semibold, Ink::Text, Align::Start);
        } else {
            self.center(8.0, 13.0, place.label(), 8.5, Ink::Muted);
            self.center(21.0, 18.0, time, 14.5, Ink::Text);
        }
    }

    fn now_playing(&mut self) {
        let media = self.cx.live.media.as_ref();
        let art = media.and_then(|m| m.art.clone());
        let cover = |face: &mut Self, r: Rect, radius: f32| match &art {
            Some(art) => face.scene.add(r, Draw::Art { art: art.clone(), radius }),
            None => {
                face.scene.fill(r, radius, Ink::Text, 0.10);
                face.scene.sign(r.middle(r.h * 0.52), Sign::Widget(WidgetAction::NowPlaying), Ink::Text);
            }
        };
        if !self.wide {
            cover(self, rect(5.0, 5.0, 38.0, 38.0), 9.0);
            return;
        }
        cover(self, rect(6.0, 6.0, 36.0, 36.0), 8.0);
        let mut rest = rect(50.0, 0.0, self.scene.w - 57.0, HEIGHT);
        let mut buttons = rest.cut_right(80.0);
        let names = match media {
            Some(m) => [if m.title.is_empty() { tr("Unknown", "不明な曲") } else { &m.title }, m.artist.as_str()],
            None => [tr("Nothing playing", "再生していません"), ""],
        }
        .map(String::from);
        let [title, artist] = names;
        let text = rect(rest.x, 0.0, rest.w - 4.0, HEIGHT);
        if artist.is_empty() {
            self.small(text, title, 12.0, if media.is_some() { Ink::Text } else { Ink::Muted }, Align::Start);
        } else {
            self.small(rect(text.x, 7.0, text.w, 18.0), title, 12.0, Ink::Text, Align::Start);
            self.small(rect(text.x, 24.0, text.w, 15.0), artist, 10.0, Ink::Muted, Align::Start);
        }
        let Some(media) = media else { return };
        let play = if media.playing { Sign::Pause } else { Sign::Play };
        for (sign, enabled, track, w, side) in [
            (Sign::Widget(WidgetAction::MediaPrevious), media.can_previous, Track::Previous, 25.0, 15.0),
            (play, media.can_play, Track::PlayPause, 30.0, 21.0),
            (Sign::Widget(WidgetAction::MediaNext), media.can_next, Track::Next, 25.0, 15.0),
        ] {
            let r = buttons.cut_left(w);
            if enabled {
                self.scene.button(rect(r.x, 10.0, r.w, 28.0), crate::scene::Surface::Quiet, 8.0, track);
                self.scene.sign(r.middle(side), sign, Ink::Text);
            } else {
                self.scene.add(r.middle(side), Draw::Sign { sign, ink: Ink::Text, alpha: 0.3 });
            }
        }
    }

    fn system(&mut self, action: WidgetAction) {
        let now = self.cx.live.system.now();
        match action {
            WidgetAction::Cpu => self.load("CPU", now.map(|s| s.cpu)),
            WidgetAction::Memory => self.load(tr("Memory", "メモリ"), now.map(|s| s.memory())),
            WidgetAction::Gpu => self.load("GPU", now.and_then(|s| s.gpu)),
            WidgetAction::Storage => {
                let drive = now.and_then(|s| system_drive(&s.drives));
                self.load(drive.map_or("C:", |d| &d.name), drive.map(|d| d.used()));
            }
            WidgetAction::System => {
                let rows = [("CPU", now.map(|s| s.cpu)), (tr("RAM", "メモリ"), now.map(|s| s.memory()))];
                if !self.wide {
                    let rings = [(rect(5.0, 5.0, 38.0, 38.0), 11.0), (rect(12.0, 12.0, 24.0, 24.0), 17.0)];
                    for ((r, width), (_, value)) in rings.into_iter().zip(rows) {
                        let value = value.unwrap_or(0.0);
                        self.scene.add(r, Draw::Ring { value, ink: load_ink(value), width });
                    }
                    return;
                }
                for (i, (name, value)) in rows.into_iter().enumerate() {
                    let y = 6.0 + 19.0 * i as f32;
                    let mut line = rect(9.0, y, self.scene.w - 18.0, 13.0);
                    let number = line.cut_right(32.0);
                    self.small(line, name, 9.5, Ink::Muted, Align::Start);
                    self.small(number, value.map_or(UNKNOWN.into(), percent), 10.5, Ink::Text, Align::End);
                    let value = value.unwrap_or(0.0);
                    let bar = rect(9.0, y + 13.5, self.scene.w - 18.0, 3.0);
                    self.scene.add(bar, Draw::Bar { value, ink: load_ink(value) });
                }
            }
            WidgetAction::Network => {
                for (i, (sign, speed)) in
                    [(Sign::Down, now.map(|s| s.down)), (Sign::Up, now.map(|s| s.up))].into_iter().enumerate()
                {
                    let y = 7.0 + 17.0 * i as f32;
                    let x = if self.wide { 9.0 } else { 3.0 };
                    let side = if self.wide { 12.0 } else { 9.0 };
                    self.scene.sign(rect(x, y + (17.0 - side) * 0.5, side, side), sign, Ink::Accent);
                    let text = speed.map_or(UNKNOWN.into(), |v| bytes_text(f64::from(v)));
                    let (text, size) = if self.wide { (format!("{text}/s"), 11.0) } else { (short(&text), 9.5) };
                    let r = rect(x + side + 2.0, y, self.scene.w - 2.0 * x - side - 2.0, 17.0);
                    self.small(r, text, size, Ink::Text, Align::End);
                }
            }
            _ => {
                let battery = now.and_then(|s| s.battery);
                let level = battery.map_or(0.0, |b| b.level);
                let ink = match battery {
                    Some(b) if b.charging || b.plugged => Ink::Good,
                    Some(b) if b.level <= 0.2 => Ink::Bad,
                    _ => Ink::Text,
                };
                self.scene.fill(rect(9.0, 10.0, 27.0, 15.0), 4.0, Ink::Text, 0.22);
                self.scene.fill(rect(37.0, 14.5, 2.5, 6.0), 1.0, Ink::Text, 0.5);
                if level > 0.0 {
                    self.scene.fill(rect(11.0, 12.0, (23.0 * level).max(2.0), 11.0), 2.5, ink, 1.0);
                }
                if battery.is_some_and(|b| b.charging) {
                    self.scene.sign(rect(16.0, 11.0, 13.0, 13.0), Sign::Bolt, Ink::Text);
                }
                let text = battery.map_or(UNKNOWN.into(), |b| percent(b.level));
                self.center(27.0, 15.0, text, 11.0, Ink::Text);
            }
        }
    }

    fn weather(&mut self, widget: &Widget) {
        let report = self.cx.live.weather_of(widget);
        let place = widget.place();
        let Some(Ok(w)) = report else {
            let sign = Sign::Widget(WidgetAction::Weather);
            let state = match (place, report) {
                (None, _) => tr("Choose a city", "都市を選択"),
                (_, Some(_)) => tr("No data", "取得できません"),
                _ => "…",
            };
            if self.wide {
                self.scene.add(rect(7.0, 12.0, 24.0, 24.0), Draw::Sign { sign, ink: Ink::Text, alpha: 0.6 });
                self.small(rect(34.0, 0.0, self.scene.w - 38.0, HEIGHT), state, 9.5, Ink::Muted, Align::Start);
            } else {
                self.faint(sign);
            }
            return;
        };
        let sign = Sign::Sky { sky: w.sky, daylight: w.daylight };
        let temp = degrees(w.temp, self.cx.region.fahrenheit);
        if self.wide {
            self.scene.sign(rect(9.0, 10.0, 28.0, 28.0), sign, Ink::Text);
            self.scene.text(rect(42.0, 5.0, self.scene.w - 46.0, 24.0), temp, 19.0, Weight::Semibold, Ink::Text, Align::Start);
            let name = place.map_or("", |p| p.label());
            self.small(rect(42.0, 28.0, self.scene.w - 46.0, 13.0), name, 9.5, Ink::Muted, Align::Start);
        } else {
            self.scene.sign(rect(12.5, 6.0, 23.0, 23.0), sign, Ink::Text);
            self.center(29.0, 15.0, temp, 11.5, Ink::Text);
        }
    }

    fn timer(&mut self, action: WidgetAction) {
        let desk = self.cx.desk;
        let now = desk.now();
        let (passed, text, active, name, ink) = match action {
            WidgetAction::Timer => {
                let t = &desk.timer;
                (t.passed(now), clock_text(t.left(now), true), !t.untouched(), "", Ink::Accent)
            }
            WidgetAction::Stopwatch => {
                let ms = desk.stopwatch.elapsed(now);
                ((ms % 60_000) as f32 / 60_000.0, clock_text(ms, false), ms > 0, "", Ink::Accent)
            }
            _ => {
                let p = &desk.pomodoro;
                let ink = if p.phase == Phase::Work { Ink::Accent } else { Ink::Good };
                let active = !p.clock.untouched() || p.phase != Phase::Work || p.round > 0;
                (p.clock.passed(now), clock_text(p.clock.left(now), true), active, phase_name(p.phase), ink)
            }
        };
        let sign = Sign::Widget(action);
        if self.wide {
            let ring = rect(8.0, 9.0, 30.0, 30.0);
            if active {
                self.scene.add(ring, Draw::Ring { value: passed, ink, width: 11.0 });
                self.scene.sign(ring.middle(14.0), sign, Ink::Text);
            } else {
                self.scene.sign(ring.middle(23.0), sign, Ink::Text);
            }
            let mut r = rect(42.0, 0.0, self.scene.w - 48.0, HEIGHT);
            if active && !name.is_empty() {
                self.small(rect(r.x, 29.0, r.w, 13.0), name, 9.0, Ink::Muted, Align::Center);
                r = rect(r.x, 8.0, r.w, 22.0);
            }
            let size = if text.len() > 5 { 13.5 } else { 17.0 };
            self.scene.text(r, text, size, Weight::Semibold, Ink::Text, Align::Center);
        } else if active {
            self.scene.add(rect(5.0, 5.0, 38.0, 38.0), Draw::Ring { value: passed, ink, width: 8.0 });
            let size = if text.len() > 5 { 8.5 } else { 11.0 };
            self.small(rect(8.0, 5.0, 32.0, 38.0), text, size, Ink::Text, Align::Center);
        } else {
            self.icon(sign, Ink::Text);
        }
    }

    fn draw(&mut self, widget: &Widget, action: WidgetAction) {
        use WidgetAction as A;
        let live = self.cx.live;
        match action {
            A::Clock => self.clock(),
            A::AnalogClock => {
                let t = self.cx.now;
                let dial = self.area.middle(40.0);
                self.scene.add(dial, Draw::Ring { value: 0.0, ink: Ink::Text, width: 5.0 });
                let minute = (t.minute as f32 + t.second as f32 / 60.0) / 60.0;
                let hour = ((t.hour % 12) as f32 + minute) / 12.0;
                let second = Some(t.second as f32 / 60.0);
                self.scene.add(dial, Draw::Hands { hour, minute, second });
            }
            A::Date => {
                let day = self.cx.now.day;
                if self.wide {
                    self.center(6.0, 15.0, weekday_name(day.weekday(), true), 10.5, Ink::Muted);
                    self.center(20.0, 22.0, date_text(day), 16.5, Ink::Text);
                } else {
                    self.center(9.0, 18.0, short_date(day), 14.5, Ink::Text);
                    self.center(27.0, 13.0, weekday_alone(day), 9.5, Ink::Muted);
                }
            }
            A::Calendar => {
                let day = self.cx.now.day;
                let ink = if day.weekday() == 0 { Ink::Bad } else { Ink::Accent };
                self.center(6.0, 12.0, weekday_alone(day), 9.5, ink);
                let r = rect(3.0, 16.0, 42.0, 28.0);
                self.scene.text(r, day.day.to_string(), 23.0, Weight::Regular, Ink::Text, Align::Center);
            }
            A::Week => self.week(),
            A::WorldClock => self.world(widget),
            A::DayProgress => self.progress(Span::Day, tr("Today", "今日")),
            A::MonthProgress => self.progress(Span::Month, month_name(self.cx.now.day.month)),
            A::YearProgress => self.progress(Span::Year, &self.cx.now.day.year.to_string()),
            A::Volume => {
                let e = live.audio.as_ref().and_then(|a| a.playback.as_ref());
                let (level, muted) = e.map_or((0.0, false), |e| (e.level, e.muted));
                self.level(speaker(level, muted), e.map(|e| e.level), muted || e.is_none());
            }
            A::Microphone => {
                let e = live.audio.as_ref().and_then(|a| a.microphone.as_ref());
                let muted = e.is_none_or(|e| e.muted);
                let sign = Sign::Widget(if muted { A::MicMute } else { A::Microphone });
                self.level(sign, e.map(|e| e.level), muted);
            }
            A::VolumeMute => {
                let muted = live.audio.as_ref().and_then(|a| a.playback.as_ref()).is_some_and(|e| e.muted);
                if muted { self.icon(Sign::Widget(action), Ink::Bad) } else { self.icon(Sign::Speaker(2), Ink::Text) }
            }
            A::MicMute => {
                let muted = live.audio.as_ref().and_then(|a| a.microphone.as_ref()).is_some_and(|e| e.muted);
                if muted {
                    self.icon(Sign::Widget(action), Ink::Bad);
                } else {
                    self.icon(Sign::Widget(A::Microphone), Ink::Text);
                }
            }
            A::MediaPlay => {
                let playing = live.media.as_ref().is_some_and(|m| m.playing);
                self.icon(if playing { Sign::Pause } else { Sign::Play }, Ink::Text);
            }
            A::NowPlaying => self.now_playing(),
            A::System | A::Cpu | A::Memory | A::Gpu | A::Network | A::Storage | A::Battery => self.system(action),
            A::Brightness => {
                let screens = live.screens.as_deref().unwrap_or_default();
                let level = (!screens.is_empty())
                    .then(|| screens.iter().map(|s| s.level).sum::<f32>() / screens.len() as f32);
                self.level(Sign::Widget(action), level, level.is_none());
            }
            A::DarkMode => self.switch(Sign::Widget(action), Some(self.cx.dark)),
            A::Wifi => self.switch(Sign::Widget(action), live.radios.wifi),
            A::Bluetooth => self.switch(Sign::Widget(action), live.radios.bluetooth),
            A::KeepAwake => self.switch(Sign::Widget(action), Some(self.cx.awake)),
            A::Weather => self.weather(widget),
            A::Timer | A::Stopwatch | A::Pomodoro => self.timer(action),
            A::Todo => {
                let left = self.cx.desk.notes.left();
                if left == 0 {
                    self.icon(Sign::Widget(action), Ink::Text);
                } else {
                    self.scene.sign(rect(6.0, 13.0, 21.0, 21.0), Sign::Widget(action), Ink::Text);
                    self.small(rect(26.0, 11.0, 20.0, 26.0), left.to_string(), 14.0, Ink::Accent, Align::Center);
                }
            }
            _ => self.icon(Sign::Widget(action), Ink::Text),
        }
    }
}

/// `1.2 MB` as `1.2M`.
fn short(size: &str) -> String {
    size.trim_end_matches('B').replace(' ', "")
}

/// None if the action is unknown: such a widget keeps its picture with the question mark.
pub fn face(widget: &Widget, cx: &Context) -> Option<Scene<Track>> {
    let action = widget.action()?;
    let aspect = widget.aspect();
    let scene = Scene::new((HEIGHT * aspect).round(), HEIGHT);
    let area = rect(0.0, 0.0, scene.w, scene.h);
    let mut face = Face { scene, area, wide: aspect > 1.0, cx };
    // It leaves some room around it, as icons do.
    face.scene.add(area, Draw::Tile);
    face.draw(widget, action);
    Some(face.scene)
}

/// Seconds between two different pictures, if they change with the clock.
pub fn ticks(action: WidgetAction, desk: &Desk) -> Option<u32> {
    use WidgetAction as A;
    match action {
        A::AnalogClock => Some(1),
        A::Clock | A::WorldClock | A::DayProgress => Some(60),
        A::Date | A::Calendar | A::Week | A::MonthProgress | A::YearProgress => Some(60),
        A::Timer if desk.timer.counting() => Some(1),
        A::Stopwatch if desk.stopwatch.counting() => Some(1),
        A::Pomodoro if desk.pomodoro.clock.counting() => Some(1),
        _ => None,
    }
}

/// The color a tile gets in the colored look.
pub fn category(widget: &Widget) -> Option<WidgetCategory> {
    widget.action().map(WidgetAction::category)
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use super::*;
    use crate::live::audio::{Audio, Endpoint};

    pub fn moment() -> Moment {
        Moment { day: Day::new(2026, 12, 26), hour: 20, minute: 8, second: 30 }
    }

    pub fn context<'a>(live: &'a Live, desk: &'a Desk) -> Context<'a> {
        Context { live, desk, now: moment(), region: Region::default(), dark: true, awake: false }
    }

    #[test]
    fn every_face_fits_its_tile_with_and_without_values() {
        let (empty, full) = (Live::default(), Live::sample());
        let mut busy = Desk::default();
        busy.timer.toggle(0);
        busy.stopwatch.toggle(0);
        busy.pomodoro.clock.toggle(0);
        busy.notes.add("a");
        busy.pass(Duration::from_secs(11 * 3600));
        let calm = Desk::default();
        for action in WidgetAction::ALL {
            for (compact, live, desk) in
                [(false, &empty, &calm), (true, &empty, &calm), (false, &full, &busy), (true, &full, &busy)]
            {
                for hours24 in [true, false] {
                    let widget = Widget { compact, ..action.into() };
                    let mut cx = context(live, desk);
                    cx.region.hours24 = hours24;
                    let scene = face(&widget, &cx).unwrap();
                    scene.check().unwrap_or_else(|e| panic!("{action:?} compact {compact}: {e}"));
                    assert_eq!(scene.w, (HEIGHT * widget.aspect()).round());
                    assert!(scene.nodes.len() > 1, "{action:?} is empty");
                }
            }
        }
        assert!(face(&Widget::default(), &context(&full, &calm)).is_none());
    }

    #[test]
    fn faces_show_their_values() {
        let (mut live, desk) = (Live::sample(), Desk::default());
        let words = |live: &Live, action: WidgetAction| face(&action.into(), &context(live, &desk)).unwrap().words();
        assert!(words(&live, WidgetAction::Volume).contains("64%"));
        assert!(words(&live, WidgetAction::Clock).contains("20:08"));
        assert!(words(&live, WidgetAction::Calendar).contains("26"));
        assert!(words(&live, WidgetAction::Timer).contains("05:00"));
        assert!(words(&live, WidgetAction::YearProgress).contains("98%"));
        // Without a device there is a dash, not a volume of 0%.
        live.audio = Some(Audio::default());
        assert!(words(&live, WidgetAction::Volume).contains(UNKNOWN));
        let silent = Endpoint { level: 0.4, muted: true, ..Default::default() };
        live.audio = Some(Audio { playback: Some(silent), ..Default::default() });
        let scene = face(&WidgetAction::Volume.into(), &context(&live, &desk)).unwrap();
        let crossed = Sign::Widget(WidgetAction::VolumeMute);
        assert!(scene.nodes.iter().any(|n| matches!(n.draw, Draw::Sign { sign, .. } if sign == crossed)));
    }

    #[test]
    fn only_the_player_has_buttons_and_only_those_that_work() {
        let (mut live, desk) = (Live::sample(), Desk::default());
        for action in WidgetAction::ALL {
            let scene = face(&action.into(), &context(&live, &desk)).unwrap();
            let expected = if action == WidgetAction::NowPlaying { 3 } else { 0 };
            assert_eq!(scene.spots.len(), expected, "{action:?}");
        }
        let player = |live: &Live| {
            let scene = face(&WidgetAction::NowPlaying.into(), &context(live, &desk)).unwrap();
            scene.spots.into_iter().map(|s| s.act).collect::<Vec<_>>()
        };
        live.media.as_mut().unwrap().can_previous = false;
        assert_eq!(player(&live), [Track::PlayPause, Track::Next]);
        live.media = None;
        assert_eq!(player(&live), []);
    }

    #[test]
    fn times_and_offsets_are_written_as_usual() {
        let region = Region { hours24: false, ..Default::default() };
        let at = |hour| Moment { hour, minute: 5, ..moment() };
        assert_eq!(time_text(at(0), region), ("12:05".into(), tr("AM", "午前")));
        assert_eq!(time_text(at(12), region), ("12:05".into(), tr("PM", "午後")));
        assert_eq!(time_text(at(23), region), ("11:05".into(), tr("PM", "午後")));
        assert_eq!(time_text(at(9), Region::default()).0, "9:05");
        assert_eq!([0, 540, -839, -210, 345, 1].map(offset_text), ["+0", "+9", "-14", "-3:30", "+5:45", "+0"]);
        assert_eq!(percent(0.996), "100%");
        assert_eq!(short("1.2 MB"), "1.2M");
    }
}
