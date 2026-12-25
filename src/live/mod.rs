//! What the widgets show: volume, media, load of the PC, brightness, radios and weather.
//!
//! Everything is read on worker threads, one for each topic. A thread runs only while a
//! widget on the visible dock or an open panel needs its topic. The dock's thread receives
//! finished values and sends orders, and never waits for Windows.

pub mod audio;
pub mod clock;
pub mod desk;
pub mod display;
pub mod media;
pub mod radio;
pub mod system;
pub mod theme;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use golideck_core::places::Place;
use golideck_core::weather::{self, Weather};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::config::{Widget, WidgetAction, WidgetPanel};
use crate::widget_os::{Sound, Track};

/// Posted to the dock when there is something in the inbox.
pub const WM_APP_LIVE: u32 = WM_APP + 9;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Topic {
    Audio,
    Media,
    System,
    Display,
    Radio,
    Weather,
}

impl Topic {
    #[cfg(test)]
    pub const ALL: [Self; 6] =
        [Self::Audio, Self::Media, Self::System, Self::Display, Self::Radio, Self::Weather];
}

/// The values of a widget come from these topics.
pub fn topics_of(action: WidgetAction) -> &'static [Topic] {
    use WidgetAction as A;
    match action {
        A::Volume | A::VolumeMixer | A::VolumeMute | A::Microphone | A::MicMute => &[Topic::Audio],
        A::NowPlaying | A::MediaPlay => &[Topic::Media],
        A::System | A::Cpu | A::Memory | A::Gpu | A::Network | A::Storage | A::Battery => &[Topic::System],
        A::Brightness => &[Topic::Display],
        A::Wifi | A::Bluetooth => &[Topic::Radio],
        A::Weather => &[Topic::Weather],
        _ => &[],
    }
}

pub fn panel_topics(panel: WidgetPanel) -> &'static [Topic] {
    match panel {
        WidgetPanel::Sound | WidgetPanel::Microphone => &[Topic::Audio],
        WidgetPanel::Media => &[Topic::Media, Topic::Audio],
        WidgetPanel::System => &[Topic::System],
        WidgetPanel::Display => &[Topic::Display],
        WidgetPanel::Quick => {
            &[Topic::Audio, Topic::Media, Topic::System, Topic::Display, Topic::Radio]
        }
        WidgetPanel::Weather => &[Topic::Weather],
        _ => &[],
    }
}

/// An instruction for a worker thread.
#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    /// Volume from 0 to 1.
    Level(Sound, f32),
    /// Points of 100, up or down.
    Step(Sound, f32),
    Muted(Sound, bool),
    /// Makes a device the default one.
    Device(Sound, String),
    AppLevel(String, f32),
    AppMuted(String, bool),
    Track(Track),
    /// Seconds from the start.
    Seek(f32),
    /// Number of the screen (None = all) and 0 to 1.
    Brightness(Option<usize>, f32),
    /// Points of 100, up or down, on all screens.
    BrightnessStep(f32),
    Radio(radio::Kind, bool),
    Places(Vec<&'static Place>),
    /// A panel is open: look more often and at everything.
    Detail(bool),
    /// Something may have changed: look now.
    Look,
    Stop,
}

impl Order {
    fn topic(&self) -> Option<Topic> {
        Some(match self {
            Order::Level(..) | Order::Step(..) | Order::Muted(..) | Order::Device(..) => Topic::Audio,
            Order::AppLevel(..) | Order::AppMuted(..) => Topic::Audio,
            Order::Track(_) | Order::Seek(_) => Topic::Media,
            Order::Brightness(..) | Order::BrightnessStep(_) => Topic::Display,
            Order::Radio(..) => Topic::Radio,
            Order::Places(_) => Topic::Weather,
            Order::Detail(_) | Order::Look | Order::Stop => return None,
        })
    }

    /// Whether `later` makes this order pointless, as while a slider is dragged.
    fn replaced_by(&self, later: &Order) -> bool {
        match (self, later) {
            (Order::Level(a, _), Order::Level(b, _)) => a == b,
            (Order::AppLevel(a, _), Order::AppLevel(b, _)) => a == b,
            (Order::Brightness(a, _), Order::Brightness(b, _)) => a == b,
            (Order::Seek(_), Order::Seek(_)) => true,
            (Order::Look, Order::Look) => true,
            _ => false,
        }
    }
}

/// A value that a worker found.
pub enum Update {
    Audio(audio::Audio),
    Media(Option<media::Media>),
    System(system::Sample),
    Display(Vec<display::Screen>),
    Radio(radio::Radios),
    Weather(&'static str, Result<Weather, String>),
    /// Why an order did not work.
    Failed(String),
}

impl Update {
    /// Only the latest one of these matters.
    fn replaces(&self, older: &Update) -> bool {
        match (self, older) {
            (Update::Weather(a, _), Update::Weather(b, _)) => a == b,
            // Every sample is a point of the graphs.
            (Update::System(_), _) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(older),
        }
    }
}

#[derive(Default)]
struct Inbox {
    updates: Mutex<Vec<Update>>,
    posted: AtomicBool,
}

/// Where a worker puts what it found. The dock is told once, until it has looked.
#[derive(Clone)]
pub struct Post {
    inbox: Arc<Inbox>,
    hwnd: isize,
}

impl Post {
    pub fn send(&self, update: Update) {
        let mut updates = self.inbox.updates.lock().unwrap_or_else(|e| e.into_inner());
        updates.retain(|old| !update.replaces(old));
        updates.push(update);
        // A dock that is busy for minutes must not collect endless samples.
        let extra = updates.len().saturating_sub(64);
        updates.drain(..extra);
        drop(updates);
        if self.hwnd != 0 && !self.inbox.posted.swap(true, Ordering::SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_APP_LIVE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The orders for one worker. Waits, and drops what a later order replaces.
pub struct Orders {
    rx: Receiver<Order>,
}

pub enum Next {
    Orders(Vec<Order>),
    Nothing,
    Stop,
}

impl Orders {
    pub fn wait(&self, patience: Duration) -> Next {
        let first = match self.rx.recv_timeout(patience) {
            Ok(order) => order,
            Err(RecvTimeoutError::Timeout) => return Next::Nothing,
            Err(RecvTimeoutError::Disconnected) => return Next::Stop,
        };
        let mut orders: Vec<Order> = vec![first];
        orders.extend(self.rx.try_iter());
        if orders.contains(&Order::Stop) {
            return Next::Stop;
        }
        let mut i = 0;
        while i < orders.len() {
            if orders[i + 1..].iter().any(|later| orders[i].replaced_by(later)) {
                orders.remove(i);
            } else {
                i += 1;
            }
        }
        Next::Orders(orders)
    }
}

/// Everything the widgets know. None = not known yet, or not there.
#[derive(Default)]
pub struct Live {
    pub audio: Option<audio::Audio>,
    pub media: Option<media::Media>,
    pub system: system::System,
    /// None = still looking, empty = no screen can be controlled.
    pub screens: Option<Vec<display::Screen>>,
    pub radios: radio::Radios,
    pub weather: BTreeMap<&'static str, (Instant, Result<Weather, String>)>,
}

impl Live {
    fn apply(&mut self, update: Update) -> Result<Topic, String> {
        Ok(match update {
            Update::Audio(audio) => {
                self.audio = Some(audio);
                Topic::Audio
            }
            Update::Media(media) => {
                self.media = media;
                Topic::Media
            }
            Update::System(sample) => {
                self.system.add(sample);
                Topic::System
            }
            Update::Display(screens) => {
                self.screens = Some(screens);
                Topic::Display
            }
            Update::Radio(radios) => {
                self.radios = radios;
                Topic::Radio
            }
            Update::Weather(place, report) => {
                match (self.weather.get_mut(place), report) {
                    // An hour-old forecast is better than none.
                    (Some((at, Ok(_))), Err(_)) if at.elapsed() < Duration::from_secs(6 * 3600) => {}
                    (_, report) => {
                        self.weather.insert(place, (Instant::now(), report));
                    }
                }
                Topic::Weather
            }
            Update::Failed(reason) => return Err(reason),
        })
    }

    pub fn weather_of(&self, widget: &Widget) -> Option<&Result<Weather, String>> {
        self.weather.get(widget.place()?.key).map(|(_, report)| report)
    }

    /// Values for the pictures in the settings.
    pub fn sample() -> Live {
        Live {
            audio: Some(audio::Audio::sample()),
            media: Some(media::Media::sample()),
            system: system::System::sample(),
            screens: Some(vec![display::Screen { name: "Display".into(), level: 0.7 }]),
            radios: radio::Radios::sample(),
            weather: BTreeMap::new(),
        }
    }
}

/// A sunny day for the pictures in the settings.
pub fn sample_weather() -> Weather {
    use golideck_core::weather::{Forecast, Hour, Sky};
    let today = clock::now();
    let skies = [Sky::Clear, Sky::Partly, Sky::Cloudy, Sky::Rain, Sky::Clear, Sky::Partly];
    Weather {
        temp: 22.0,
        feels: Some(21.0),
        humidity: Some(48.0),
        wind: Some(3.0),
        sky: Sky::Clear,
        daylight: true,
        hours: (0..6).map(|i| Hour { hour: (9 + 2 * i) as u32, sky: skies[i], temp: 18.0 + i as f32 }).collect(),
        days: (0..6)
            .map(|i| Forecast {
                day: today.day.plus(i as i64),
                sky: skies[i],
                high: 24.0 - i as f32,
                low: 13.0 + i as f32 * 0.5,
                rain: Some(i as f32 * 12.0),
            })
            .collect(),
    }
}

/// The workers and their results. Without a window, as in tests, orders are only noted.
#[derive(Default)]
pub struct Hub {
    hwnd: isize,
    inbox: Arc<Inbox>,
    workers: BTreeMap<Topic, Sender<Order>>,
    detail: bool,
    places: Vec<&'static Place>,
    pub live: Live,
    /// Orders that nobody carries out.
    #[cfg(test)]
    pub noted: Vec<Order>,
}

impl Hub {
    pub fn new(hwnd: HWND) -> Hub {
        let mut hub = Hub::default();
        hub.hwnd = hwnd.0 as isize;
        hub
    }

    /// Starts and stops workers, so that exactly these topics are watched.
    pub fn want(&mut self, topics: &[Topic], places: Vec<&'static Place>, detail: bool) {
        self.workers.retain(|topic, orders| {
            let keep = topics.contains(topic);
            if !keep {
                let _ = orders.send(Order::Stop);
            }
            keep
        });
        for &topic in topics {
            if self.hwnd == 0 || self.workers.contains_key(&topic) {
                continue;
            }
            let (tx, rx) = channel();
            if detail {
                let _ = tx.send(Order::Detail(true));
            }
            if topic == Topic::Weather {
                let _ = tx.send(Order::Places(places.clone()));
            }
            let post = Post { inbox: self.inbox.clone(), hwnd: self.hwnd };
            let orders = Orders { rx };
            let poke = tx.clone();
            let run = move || match topic {
                Topic::Audio => audio::work(&orders, &post, &poke),
                Topic::Media => media::work(&orders, &post, &poke),
                Topic::System => system::work(&orders, &post),
                Topic::Display => display::work(&orders, &post),
                Topic::Radio => radio::work(&orders, &post),
                Topic::Weather => watch_weather(&orders, &post),
            };
            let name = format!("golideck-{topic:?}").to_lowercase();
            match std::thread::Builder::new().name(name).spawn(run) {
                Ok(_) => {
                    self.workers.insert(topic, tx);
                }
                Err(e) => crate::util::log(&format!("widget thread: {e}")),
            }
        }
        if self.detail != detail {
            for orders in self.workers.values() {
                let _ = orders.send(Order::Detail(detail));
            }
        }
        if self.places != places
            && let Some(orders) = self.workers.get(&Topic::Weather)
        {
            let _ = orders.send(Order::Places(places.clone()));
        }
        (self.detail, self.places) = (detail, places);
    }

    /// False if nobody watches the topic of this order.
    pub fn order(&mut self, order: Order) -> bool {
        #[cfg(test)]
        self.noted.push(order.clone());
        let Some(topic) = order.topic() else { return false };
        self.workers.get(&topic).is_some_and(|orders| orders.send(order).is_ok())
    }

    /// Looks again at once: after a change of the devices or the screens.
    pub fn look(&self) {
        for orders in self.workers.values() {
            let _ = orders.send(Order::Look);
        }
    }

    /// Takes the news in. Returns the topics that changed and what went wrong.
    pub fn receive(&mut self) -> (Vec<Topic>, Vec<String>) {
        self.inbox.posted.store(false, Ordering::SeqCst);
        let updates = std::mem::take(&mut *self.inbox.updates.lock().unwrap_or_else(|e| e.into_inner()));
        let (mut topics, mut failures) = (Vec::new(), Vec::new());
        for update in updates {
            match self.live.apply(update) {
                Ok(topic) => topics.push(topic),
                Err(reason) => failures.push(reason),
            }
        }
        topics.sort();
        topics.dedup();
        (topics, failures)
    }

    #[cfg(test)]
    pub fn post(&self) -> Post {
        Post { inbox: self.inbox.clone(), hwnd: 0 }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        for orders in self.workers.values() {
            let _ = orders.send(Order::Stop);
        }
    }
}

/// Reports are kept for half an hour. After a failure it asks again a little later.
fn watch_weather(orders: &Orders, post: &Post) {
    const FRESH: Duration = Duration::from_secs(30 * 60);
    const RETRY: Duration = Duration::from_secs(5 * 60);
    const LIMIT: usize = 256 << 10;
    let mut due: BTreeMap<&'static str, (&'static Place, Instant)> = BTreeMap::new();
    loop {
        let now = Instant::now();
        let next = due.values().map(|(_, at)| *at).min();
        let patience = next.map_or(FRESH, |at| at.saturating_duration_since(now));
        match orders.wait(patience) {
            Next::Stop => return,
            Next::Nothing => {}
            Next::Orders(orders) => {
                for order in orders {
                    match order {
                        Order::Places(places) => {
                            due.retain(|key, _| places.iter().any(|p| p.key == *key));
                            for place in places {
                                due.entry(place.key).or_insert((place, Instant::now()));
                            }
                        }
                        // Clicked again after a while, or the network came back.
                        Order::Look => {
                            for (_, at) in due.values_mut() {
                                *at = (*at).min(Instant::now() + Duration::from_secs(1));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for (place, at) in due.values_mut() {
            if *at > Instant::now() {
                continue;
            }
            let url = weather::url(place);
            let report = crate::net::get_on_host(&url, weather::HOST, true, "application/json", LIMIT, 10_000)
                .and_then(|r| match r.status {
                    200 => weather::parse(&String::from_utf8_lossy(&r.body)).ok_or("no report".into()),
                    status => Err(format!("status {status}")),
                });
            if let Err(e) = &report {
                crate::util::log(&format!("weather: {e}"));
            }
            *at = Instant::now() + if report.is_ok() { FRESH } else { RETRY };
            post.send(Update::Weather(place.key, report));
        }
    }
}

/// The result of an operation of Windows, unless it takes too long.
macro_rules! finish {
    ($operation:expr) => {{
        let (operation, start) = ($operation, std::time::Instant::now());
        // 0 = still going on.
        while operation.Status()?.0 == 0 {
            if start.elapsed() > std::time::Duration::from_secs(3) {
                let _ = operation.Cancel();
                return Err(windows::Win32::Foundation::ERROR_TIMEOUT.to_hresult().into());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        operation.GetResults()?
    }};
}
pub(crate) use finish;

#[cfg(test)]
mod tests {
    use super::*;

    fn orders(list: Vec<Order>) -> Orders {
        let (tx, rx) = channel();
        list.into_iter().for_each(|o| tx.send(o).unwrap());
        // The sender is gone, as when the dock ends.
        Orders { rx }
    }

    #[test]
    fn a_dragged_slider_leaves_only_its_last_value() {
        use Sound::*;
        let queue = orders(vec![
            Order::Level(Playback, 0.1),
            Order::Level(Microphone, 0.9),
            Order::Step(Playback, 5.0),
            Order::Level(Playback, 0.2),
            Order::Step(Playback, 5.0),
            Order::AppLevel("a".into(), 0.4),
            Order::Level(Playback, 0.3),
            Order::AppLevel("b".into(), 0.5),
        ]);
        let Next::Orders(left) = queue.wait(Duration::ZERO) else { panic!() };
        assert_eq!(
            left,
            [
                Order::Level(Microphone, 0.9),
                Order::Step(Playback, 5.0),
                Order::Step(Playback, 5.0),
                Order::AppLevel("a".into(), 0.4),
                Order::Level(Playback, 0.3),
                Order::AppLevel("b".into(), 0.5),
            ]
        );
        assert!(matches!(queue.wait(Duration::ZERO), Next::Stop), "the thread ends with the dock");
        let queue = orders(vec![Order::Look, Order::Stop, Order::Look]);
        assert!(matches!(queue.wait(Duration::ZERO), Next::Stop));
    }

    #[test]
    fn nothing_starts_without_a_window_and_news_arrive_in_order() {
        let mut hub = Hub::default();
        hub.want(&Topic::ALL, Vec::new(), true);
        assert!(hub.workers.is_empty());
        assert!(!hub.order(Order::Level(Sound::Playback, 0.5)));
        assert_eq!(hub.noted.len(), 1);

        let post = hub.post();
        for level in [0.1, 0.6] {
            post.send(Update::Audio(audio::Audio {
                playback: Some(audio::Endpoint { level, ..Default::default() }),
                ..Default::default()
            }));
        }
        for cpu in [0.2, 0.4] {
            post.send(Update::System(system::Sample { cpu, ..Default::default() }));
        }
        post.send(Update::Failed("no".into()));
        let (topics, failures) = hub.receive();
        assert_eq!(topics, [Topic::Audio, Topic::System]);
        assert_eq!(failures, ["no"]);
        assert_eq!(hub.live.audio.as_ref().unwrap().playback.as_ref().unwrap().level, 0.6);
        assert_eq!(hub.live.system.graph(|s| s.cpu).count(), 2);
        assert_eq!(hub.receive().0, []);
    }

    #[test]
    fn a_failed_request_does_not_take_a_fresh_forecast_away() {
        let mut live = Live::default();
        let widget = Widget { place: "tokyo".into(), ..WidgetAction::Weather.into() };
        assert!(live.apply(Update::Weather("tokyo", Err("offline".into()))).is_ok());
        assert!(live.weather_of(&widget).unwrap().is_err());
        let text = r#"{"current":{"time":"2026-12-26T09:00","temperature_2m":5,"weather_code":0}}"#;
        for report in [Ok(weather::parse(text).unwrap()), Err("offline".into())] {
            live.apply(Update::Weather("tokyo", report)).unwrap();
            assert!(live.weather_of(&widget).unwrap().is_ok());
        }
        assert!(live.weather_of(&WidgetAction::Weather.into()).is_none());
    }

    #[test]
    fn topics_are_watched_only_for_widgets_that_need_them() {
        for action in WidgetAction::ALL {
            if action.panel() == Some(WidgetPanel::Calendar) {
                assert!(topics_of(action).is_empty(), "{action:?}");
            }
        }
        assert!(panel_topics(WidgetPanel::Weather) == [Topic::Weather]);
        assert!(!panel_topics(WidgetPanel::Quick).contains(&Topic::Weather), "no request without a city");
    }
}
