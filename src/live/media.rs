//! What is playing, as Windows shows it in its own media controls.

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::core::Result as WinResult;

use super::{Next, Order, Orders, Post, Update, finish};
use crate::util::ComGuard;
use crate::widget_os::control_media;

/// A square picture, premultiplied BGRA.
#[derive(PartialEq, Eq)]
pub struct Art {
    pub size: u32,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Art({} at {self:p})", self.size)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_play: bool,
    pub can_next: bool,
    pub can_seek: bool,
    /// Seconds. 0 = not known, as for live streams.
    pub length: f32,
    position: f32,
    at: Instant,
    pub art: Option<Arc<Art>>,
}

impl Media {
    /// Seconds from the start, right now.
    pub fn position(&self) -> f32 {
        let run = if self.playing { self.at.elapsed().as_secs_f32() } else { 0.0 };
        (self.position + run).clamp(0.0, self.length)
    }

    /// Shows the new place at once, before the player has answered.
    pub fn seek(&mut self, position: f32) {
        (self.position, self.at) = (position.clamp(0.0, self.length), Instant::now());
    }

    pub fn sample() -> Media {
        Media {
            title: crate::i18n::tr("Song Title", "曲のタイトル").into(),
            artist: crate::i18n::tr("Artist", "アーティスト").into(),
            playing: true,
            can_previous: true,
            can_play: true,
            can_next: true,
            can_seek: true,
            length: 214.0,
            position: 80.0,
            at: Instant::now(),
            art: None,
        }
    }

    /// The same to look at: only the place moved as expected.
    fn same(&self, other: &Media) -> bool {
        let still = |m: &Media| Media { position: 0.0, at: self.at, ..m.clone() };
        (self.position() - other.position()).abs() < 1.5 && still(self) == still(other)
    }
}

fn one_line(text: windows::core::HSTRING) -> String {
    let text: String = text.to_string_lossy().chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
    text.trim().to_string()
}

const ART: u32 = 256;
/// Covers are small. Anything else is not worth the memory.
const MAX_ART_BYTES: u64 = 16 << 20;

fn load_art(reference: &IRandomAccessStreamReference) -> WinResult<Option<Art>> {
    let stream = finish!(reference.OpenReadAsync()?);
    let size = stream.Size()?;
    if size == 0 || size > MAX_ART_BYTES {
        return Ok(None);
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    let read = finish!(reader.LoadAsync(size as u32)?);
    let mut bytes = vec![0; read as usize];
    reader.ReadBytes(&mut bytes)?;
    let loader = crate::images::ImageLoader::new()?;
    let image = loader.load_bytes(&bytes)?;
    Ok(square(&loader, &image))
}

/// The middle of the picture, as wide pictures of videos have bars or scenery at the sides.
fn square(
    loader: &crate::images::ImageLoader,
    image: &windows::Win32::Graphics::Imaging::IWICBitmapSource,
) -> Option<Art> {
    use crate::dock::gfx::{Bitmap, rectf};
    let (w, h) = crate::images::ImageLoader::size(image);
    let long = (u64::from(ART) * u64::from(w.max(h)) / u64::from(w.min(h).max(1))).min(2048) as u32;
    let image = Bitmap::from_wic(&loader.scaled(image, long).ok()?.into())?;
    let (w, h) = image.size();
    let side = w.min(h);
    let src = rectf((w - side) * 0.5, (h - side) * 0.5, (w + side) * 0.5, (h + side) * 0.5);
    let mut art = Bitmap::empty(ART, ART);
    let all = rectf(0.0, 0.0, ART as f32, ART as f32);
    art.canvas().draw_bitmap(&image, &all, 1.0, Some(&src));
    Some(Art { size: ART, bgra: art.pixels().iter().flat_map(|p| p.to_le_bytes()).collect() })
}

/// The session that is watched, and its picture.
struct Watched {
    session: Session,
    properties: i64,
    playback: i64,
    timeline: i64,
    art: Option<Arc<Art>>,
    /// Title and artist that the picture belongs to.
    art_of: Option<(String, String)>,
}

impl Watched {
    fn new(session: Session, poke: &Sender<Order>) -> WinResult<Self> {
        let look = |poke: &Sender<Order>| {
            let poke = poke.clone();
            move || {
                let _ = poke.send(Order::Look);
                Ok(())
            }
        };
        let (a, b, c) = (look(poke), look(poke), look(poke));
        Ok(Watched {
            properties: session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| a()))?,
            playback: session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| b()))?,
            timeline: session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| c()))?,
            session,
            art: None,
            art_of: None,
        })
    }

    fn properties(&self) -> WinResult<Properties> {
        Ok(finish!(self.session.TryGetMediaPropertiesAsync()?))
    }

    fn read(&mut self) -> WinResult<Media> {
        let (info, properties) = (self.session.GetPlaybackInfo()?, self.properties()?);
        let can = info.Controls()?;
        let (title, artist) = (one_line(properties.Title()?), one_line(properties.Artist()?));
        let name = Some((title.clone(), artist.clone()));
        // Players often send the picture a moment after the title.
        if self.art_of != name || self.art.is_none() {
            self.art = properties.Thumbnail().and_then(|t| load_art(&t)).ok().flatten().map(Arc::new);
            self.art_of = name;
        }
        let seconds = |steps: i64| steps as f32 / 1e7;
        let playing = info.PlaybackStatus()? == Status::Playing;
        let (mut position, mut length) = (0.0, 0.0);
        if let Ok(line) = self.session.GetTimelineProperties() {
            length = (seconds(line.EndTime()?.duration - line.StartTime()?.duration)).max(0.0);
            position = seconds(line.Position()?.duration - line.StartTime()?.duration);
            // Players report the place now and then only.
            let age = since(line.LastUpdatedTime()?.universal_time);
            if playing && (0.0..24.0 * 3600.0).contains(&age) {
                position += age;
            }
        }
        Ok(Media {
            title,
            artist,
            playing,
            can_previous: can.IsPreviousEnabled()?,
            can_play: can.IsPlayPauseToggleEnabled()? || can.IsPlayEnabled()? || can.IsPauseEnabled()?,
            can_next: can.IsNextEnabled()?,
            can_seek: length > 0.0 && can.IsPlaybackPositionEnabled()?,
            length,
            position: position.clamp(0.0, length),
            at: Instant::now(),
            art: self.art.clone(),
        })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.properties);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.timeline);
    }
}

/// Seconds since a time of Windows: steps of 100 ns since 1601.
fn since(steps: i64) -> f32 {
    const FROM_1601_TO_1970: f64 = 11_644_473_600.0;
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    (unix + FROM_1601_TO_1970 - steps as f64 / 1e7) as f32
}

fn request_manager() -> WinResult<Manager> {
    Ok(finish!(Manager::RequestAsync()?))
}

fn seek(session: &Session, seconds: f32) -> WinResult<bool> {
    let start = session.GetTimelineProperties()?.StartTime()?.duration;
    Ok(finish!(session.TryChangePlaybackPositionAsync(start + (f64::from(seconds) * 1e7) as i64)?))
}

pub fn work(orders: &Orders, post: &Post, poke: &Sender<Order>) {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    let manager = match request_manager() {
        Ok(manager) => manager,
        Err(e) => {
            crate::util::log(&format!("media sessions: {e}"));
            post.send(Update::Media(None));
            return;
        }
    };
    let changed = {
        let poke = poke.clone();
        manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = poke.send(Order::Look);
            Ok(())
        }))
    };
    let mut watched: Option<Watched> = None;
    let mut last: Option<Option<Media>> = None;
    loop {
        // No session is no error.
        let session = manager.GetCurrentSession().ok();
        if watched.as_ref().map(|w| &w.session) != session.as_ref() {
            watched = session.and_then(|s| Watched::new(s, poke).ok());
        }
        let media = watched.as_mut().and_then(|w| w.read().ok()).filter(|m| !m.title.is_empty() || m.playing);
        let same = match (&last, &media) {
            (Some(Some(old)), Some(new)) => old.same(new),
            (Some(None), None) => true,
            _ => false,
        };
        if !same {
            post.send(Update::Media(media.clone()));
            last = Some(media);
        }
        // Events tell about every change. Now and then it looks by itself, in case one is lost.
        match orders.wait(Duration::from_secs(10)) {
            Next::Stop => break,
            Next::Nothing => {}
            Next::Orders(orders) => {
                for order in orders {
                    let result = match order {
                        Order::Track(track) => control_media(track).map(|_| ()),
                        Order::Seek(to) => {
                            let moved = watched.as_ref().is_some_and(|w| seek(&w.session, to) == Ok(true));
                            // Show where it really is.
                            last = None;
                            if moved { Ok(()) } else { Err(crate::widget_os::refused()) }
                        }
                        _ => Ok(()),
                    };
                    if let Err(reason) = result {
                        post.send(Update::Failed(reason));
                    }
                }
                // Players tell about one change in several steps.
                std::thread::sleep(Duration::from_millis(60));
            }
        }
    }
    drop(watched);
    if let Ok(token) = changed {
        let _ = manager.RemoveCurrentSessionChanged(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_moves_on_while_it_plays() {
        let mut m = Media::sample();
        m.at = Instant::now() - Duration::from_secs(10);
        assert!((90.0..91.0).contains(&m.position()));
        let later = Media { position: m.position(), at: Instant::now(), ..m.clone() };
        assert!(m.same(&later), "no news");
        m.playing = false;
        assert_eq!(m.position(), 80.0);
        assert!(!m.same(&later));
        m.seek(9_999.0);
        assert_eq!(m.position(), m.length);
        // A live stream has no length.
        m.length = 0.0;
        assert_eq!(m.position(), 0.0);
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "queries the media sessions of this computer"]
    fn the_current_session_is_read() {
        let _com = ComGuard::new(COINIT_MULTITHREADED);
        let manager = request_manager().unwrap();
        let (poke, _rx) = std::sync::mpsc::channel();
        match manager.GetCurrentSession() {
            Ok(s) => {
                let mut watched = Watched::new(s, &poke).unwrap();
                let media = watched.read().unwrap();
                println!("length {} position {} art {:?}", media.length, media.position(), media.art);
            }
            Err(_) => println!("nothing plays"),
        }
    }
}
