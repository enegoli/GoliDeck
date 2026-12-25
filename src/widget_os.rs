//! The parts of Windows that the built-in widgets use: the default audio devices, the
//! player that is active, and a few tools of Windows itself. Nothing here runs text from the
//! configuration, asks for administrator rights, or starts an app that was not asked for.
//!
//! All of it may take a moment: worker threads only, except for [`unavailable`].

use std::sync::Mutex;
use std::time::{Duration, Instant};

use golideck_core::config::stepped_volume;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, EDataFlow, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{HRESULT, Result as WinResult, w};

use crate::config::WidgetAction;
use crate::i18n::{is_ja, tr};
use crate::util::{ComGuard, expand_env};

/// What to show when a widget is done: a new state, nothing, or why it did not work.
pub type Outcome = Result<Option<String>, String>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Track {
    PlayPause,
    Previous,
    Next,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    TaskManager,
    /// Pages of the Windows settings, for what the panels do not offer.
    SoundSettings,
    DisplaySettings,
}

/// The two devices of the Windows sound settings that matter here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Playback,
    Microphone,
}

/// There is no such device at the moment.
const NO_DEVICE: HRESULT = HRESULT(0x8007_0490_u32 as i32);
const NOT_REGISTERED: HRESULT = HRESULT(0x8004_0154_u32 as i32);
/// How long an app may take to answer.
const PATIENCE: Duration = Duration::from_secs(3);

/// Quick clicks must add up: one after the other.
static AUDIO: Mutex<()> = Mutex::new(());

trait Endpoint {
    fn level(&self) -> WinResult<f32>;
    fn set_level(&self, level: f32) -> WinResult<()>;
    fn muted(&self) -> WinResult<bool>;
    fn set_muted(&self, muted: bool) -> WinResult<()>;
}

impl Endpoint for IAudioEndpointVolume {
    fn level(&self) -> WinResult<f32> {
        unsafe { self.GetMasterVolumeLevelScalar() }
    }
    fn set_level(&self, level: f32) -> WinResult<()> {
        unsafe { self.SetMasterVolumeLevelScalar(level, std::ptr::null()) }
    }
    fn muted(&self) -> WinResult<bool> {
        Ok(unsafe { self.GetMute() }?.as_bool())
    }
    fn set_muted(&self, muted: bool) -> WinResult<()> {
        unsafe { self.SetMute(muted, std::ptr::null()) }
    }
}

/// The default device right now. It is never kept: another one can take its place.
fn default_device(sound: Sound) -> WinResult<IAudioEndpointVolume> {
    let flow: EDataFlow = match sound {
        Sound::Playback => eRender,
        Sound::Microphone => eCapture,
    };
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(flow, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

fn on_device<E: Endpoint, T>(
    open: impl Fn() -> WinResult<E>,
    act: impl Fn(&E) -> WinResult<T>,
) -> WinResult<T> {
    match open().and_then(|device| act(&device)) {
        // Unplugged or replaced just now: once more, with the one that took its place.
        Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => open().and_then(|device| act(&device)),
        result => result,
    }
}

fn audio_failure(sound: Sound, e: &windows::core::Error) -> String {
    let missing = matches!(e.code(), NO_DEVICE | AUDCLNT_E_DEVICE_INVALIDATED);
    match (missing, sound) {
        (true, Sound::Playback) => tr("There is no playback device.", "再生デバイスがありません。").into(),
        (true, Sound::Microphone) => tr("There is no recording device.", "録音デバイスがありません。").into(),
        _ => {
            crate::util::log(&format!("audio device: {e}"));
            tr("The audio device did not respond.", "オーディオデバイスを操作できませんでした。").into()
        }
    }
}

fn step_volume<E: Endpoint>(open: impl Fn() -> WinResult<E>, points: f32) -> Outcome {
    let step = on_device(open, |device| {
        device.set_level(stepped_volume(device.level()?, points))?;
        // What Windows made of it, not what was asked for.
        Ok((device.level()?, device.muted()?))
    });
    let (level, muted) = step.map_err(|e| audio_failure(Sound::Playback, &e))?;
    let level = (level * 100.0).round();
    Ok(Some(match (is_ja(), muted) {
        (true, false) => format!("音量 {level}%"),
        (true, true) => format!("音量 {level}%（ミュート中）"),
        (false, false) => format!("Volume {level}%"),
        (false, true) => format!("Volume {level}% (muted)"),
    }))
}

fn flip_mute<E: Endpoint>(sound: Sound, open: impl Fn() -> WinResult<E>) -> Outcome {
    let flip = on_device(open, |device| {
        device.set_muted(!device.muted()?)?;
        device.muted()
    });
    let muted = flip.map_err(|e| audio_failure(sound, &e))?;
    // The microphone may still be muted in an app or with a switch of its own.
    Ok(Some(
        match (sound, muted) {
            (Sound::Playback, true) => tr("Sound muted", "音をミュートしました"),
            (Sound::Playback, false) => tr("Sound on", "音のミュートを解除しました"),
            (Sound::Microphone, true) => tr("Windows microphone: muted", "Windows のマイク：ミュート"),
            (Sound::Microphone, false) => tr("Windows microphone: on", "Windows のマイク：オン"),
        }
        .into(),
    ))
}

pub fn change_volume(points: f32) -> Outcome {
    let _one = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    step_volume(|| default_device(Sound::Playback), points)
}

pub fn toggle_mute(sound: Sound) -> Outcome {
    let _one = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    flip_mute(sound, || default_device(sound))
}

/// The result of an operation of Windows, unless it takes too long.
macro_rules! wait_for {
    ($operation:expr) => {{
        let (operation, start) = ($operation, Instant::now());
        // 0 = still going on.
        while operation.Status()?.0 == 0 {
            if start.elapsed() > PATIENCE {
                let _ = operation.Cancel();
                return Ok(Answer::Silent);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        operation.GetResults()?
    }};
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Done,
    /// The app does not offer this, or not now.
    Refused,
    NothingPlays,
    Silent,
}

fn offers(session: &GlobalSystemMediaTransportControlsSession, track: Track) -> WinResult<bool> {
    let can = session.GetPlaybackInfo()?.Controls()?;
    match track {
        Track::PlayPause => {
            Ok(can.IsPlayPauseToggleEnabled()? || can.IsPlayEnabled()? || can.IsPauseEnabled()?)
        }
        Track::Previous => can.IsPreviousEnabled(),
        Track::Next => can.IsNextEnabled(),
        Track::Stop => can.IsStopEnabled(),
    }
}

/// Asks the player that Windows shows in its own media controls. The media keys would do
/// that as well, but they can start a player when there is none.
fn ask_player(track: Track) -> WinResult<Answer> {
    let manager = wait_for!(GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?);
    let session = match manager.GetCurrentSession() {
        Ok(session) => session,
        // No session, no error.
        Err(e) if e.code().is_ok() => return Ok(Answer::NothingPlays),
        Err(e) => return Err(e),
    };
    if !offers(&session, track)? {
        return Ok(Answer::Refused);
    }
    let done = wait_for!(match track {
        Track::PlayPause => session.TryTogglePlayPauseAsync()?,
        Track::Previous => session.TrySkipPreviousAsync()?,
        Track::Next => session.TrySkipNextAsync()?,
        Track::Stop => session.TryStopAsync()?,
    });
    Ok(if done { Answer::Done } else { Answer::Refused })
}

fn media_outcome(answer: WinResult<Answer>) -> Outcome {
    Err(match answer {
        Ok(Answer::Done) => return Ok(None),
        Ok(Answer::NothingPlays) => tr("Nothing is playing.", "再生中のメディアがありません。"),
        Ok(Answer::Refused) => tr(
            "The player does not offer this now.",
            "再生中のアプリがこの操作に対応していません。",
        ),
        Ok(Answer::Silent) => tr("The player did not respond.", "再生中のアプリが応答しませんでした。"),
        Err(e) if e.code() == NOT_REGISTERED => tr(
            "Needs Windows 10 version 1809 or later.",
            "Windows 10 バージョン 1809 以降が必要です。",
        ),
        Err(e) => {
            crate::util::log(&format!("media control: {e}"));
            tr("Media control is not available.", "メディアを操作できませんでした。")
        }
    }
    .into())
}

/// Why a request to a player came to nothing.
pub fn refused() -> String {
    media_outcome(Ok(Answer::Refused)).err().unwrap_or_default()
}

pub fn control_media(track: Track) -> Outcome {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    media_outcome(ask_player(track))
}

/// What opens the tool: a program in the folder of Windows, or a page of its settings.
pub fn tool_target(tool: Tool) -> String {
    match tool {
        Tool::TaskManager => expand_env(r"%SystemRoot%\System32\taskmgr.exe"),
        Tool::SoundSettings => "ms-settings:sound".into(),
        Tool::DisplaySettings => "ms-settings:display".into(),
    }
}

/// The screen snipping of Windows, which answers Win+Shift+S.
fn has_snipping() -> bool {
    let found = unsafe {
        RegGetValueW(HKEY_CLASSES_ROOT, w!("ms-screenclip"), w!("URL Protocol"), RRF_RT_REG_SZ, None, None, None)
    };
    found == ERROR_SUCCESS
}

/// Why a widget cannot work on this computer, if that is known beforehand.
pub fn unavailable(action: WidgetAction) -> Option<&'static str> {
    let missing = match action {
        WidgetAction::Snip => !has_snipping(),
        WidgetAction::TaskManager => !std::path::Path::new(&tool_target(Tool::TaskManager)).is_file(),
        WidgetAction::Battery if crate::live::system::battery().is_none() => {
            return Some(tr("This PC has no battery.", "この PC にはバッテリーがありません。"));
        }
        _ => false,
    };
    missing.then(|| tr("Not available on this version of Windows.", "この Windows では使用できません。"))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use windows::core::Error;

    use super::*;

    /// A device that notes what was done to it, and can be unplugged.
    #[derive(Clone, Default)]
    struct Fake {
        level: Rc<Cell<f32>>,
        muted: Rc<Cell<bool>>,
        gone: Rc<Cell<bool>>,
    }

    impl Fake {
        fn there(&self) -> WinResult<()> {
            if self.gone.get() { Err(Error::from_hresult(AUDCLNT_E_DEVICE_INVALIDATED)) } else { Ok(()) }
        }
    }

    impl Endpoint for Fake {
        fn level(&self) -> WinResult<f32> {
            self.there().map(|_| self.level.get())
        }
        fn set_level(&self, level: f32) -> WinResult<()> {
            self.there().map(|_| self.level.set(level))
        }
        fn muted(&self) -> WinResult<bool> {
            self.there().map(|_| self.muted.get())
        }
        fn set_muted(&self, muted: bool) -> WinResult<()> {
            self.there().map(|_| self.muted.set(muted))
        }
    }

    #[test]
    fn the_volume_stays_between_0_and_100() {
        let device = Fake::default();
        device.level.set(0.97);
        let step = |points: f32| step_volume(|| Ok(device.clone()), points).unwrap().unwrap();
        assert!(step(5.0).contains("100%"));
        assert!(step(20.0).contains("100%"));
        assert!(step(-20.0).contains("80%"));
        for _ in 0..5 {
            step(-20.0);
        }
        assert_eq!(device.level.get(), 0.0);
        // It stays muted, and says so.
        device.muted.set(true);
        let text = step(5.0);
        assert!(text.contains("5%") && (text.contains("muted") || text.contains("ミュート中")));
        assert!(device.muted.get());
    }

    #[test]
    fn a_device_that_is_unplugged_is_replaced_or_reported() {
        let (old, new) = (Fake::default(), Fake::default());
        old.gone.set(true);
        let plugged = RefCell::new(vec![new.clone(), old.clone()]);
        let open = || plugged.borrow_mut().pop().ok_or_else(|| Error::from_hresult(NO_DEVICE));
        flip_mute(Sound::Microphone, open).unwrap();
        assert!(new.muted.get() && !old.muted.get());
        // None is left.
        let reason = flip_mute(Sound::Microphone, open).unwrap_err();
        assert_eq!(reason, tr("There is no recording device.", "録音デバイスがありません。"));
        // The next one goes away as well: no endless attempts.
        let opened = Cell::new(0);
        let gone = || {
            opened.set(opened.get() + 1);
            Ok(old.clone())
        };
        assert!(step_volume(gone, 5.0).is_err());
        assert_eq!(opened.get(), 2);
    }

    #[test]
    fn the_real_state_is_shown() {
        let device = Fake::default();
        let flip = || flip_mute(Sound::Playback, || Ok(device.clone())).unwrap().unwrap();
        let (first, second) = (flip(), flip());
        assert_eq!(first, tr("Sound muted", "音をミュートしました"));
        assert_eq!(second, tr("Sound on", "音のミュートを解除しました"));
        assert!(!device.muted.get());
    }

    #[test]
    fn media_failures_have_a_reason() {
        assert_eq!(media_outcome(Ok(Answer::Done)), Ok(None));
        let mut reasons = Vec::new();
        for answer in [Ok(Answer::NothingPlays), Ok(Answer::Refused), Ok(Answer::Silent)] {
            reasons.push(media_outcome(answer).unwrap_err());
        }
        for code in [NOT_REGISTERED, HRESULT(0x8000_4005_u32 as i32)] {
            reasons.push(media_outcome(Err(Error::from_hresult(code))).unwrap_err());
        }
        reasons.sort();
        reasons.dedup();
        assert_eq!(reasons.len(), 5);
    }

    #[test]
    fn tools_are_those_of_windows() {
        let target = tool_target(Tool::TaskManager).to_lowercase();
        assert!(target.contains(r"\system32\") && !target.contains('%'), "{target}");
        for tool in [Tool::SoundSettings, Tool::DisplaySettings] {
            let page = tool_target(tool);
            let page = page.strip_prefix("ms-settings:").unwrap();
            assert!(page.chars().all(|c| c.is_ascii_lowercase()), "{page}");
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    /// Reads the devices without changing anything.
    #[test]
    #[ignore = "queries the audio devices of this computer"]
    fn the_default_devices_answer() {
        let _com = ComGuard::new(COINIT_MULTITHREADED);
        for sound in [Sound::Playback, Sound::Microphone] {
            match on_device(|| default_device(sound), |d| Ok((d.level()?, d.muted()?))) {
                Ok((level, muted)) => {
                    println!("{sound:?}: {level} {muted}");
                    assert!((0.0..=1.0).contains(&level));
                }
                Err(e) => println!("{sound:?}: {}", audio_failure(sound, &e)),
            }
        }
        for action in WidgetAction::ALL {
            println!("{action:?}: {:?}", unavailable(action));
        }
    }

    /// Asks for the player, but not for anything to happen.
    #[test]
    #[ignore = "queries the media sessions of this computer"]
    fn the_media_manager_answers() {
        fn look() -> WinResult<Answer> {
            let manager = wait_for!(GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?);
            match manager.GetCurrentSession() {
                Ok(session) => {
                    for track in [Track::PlayPause, Track::Previous, Track::Next, Track::Stop] {
                        println!("{track:?}: {}", offers(&session, track)?);
                    }
                    Ok(Answer::Done)
                }
                Err(e) if e.code().is_ok() => Ok(Answer::NothingPlays),
                Err(e) => Err(e),
            }
        }
        let _com = ComGuard::new(COINIT_MULTITHREADED);
        println!("{:?}", look().unwrap());
    }
}
