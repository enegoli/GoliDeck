//! Volume of the playback and recording devices and of the apps that play sound.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use golideck_core::config::stepped_volume;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, ERole, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture,
    eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, STGM_READ,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Result as WinResult};
use windows_core::{implement, interface};

use super::media::Art;
use super::{Next, Order, Orders, Post, Update};
use crate::i18n::tr;
use crate::util::{ComGuard, take_co_string};
use crate::widget_os::Sound;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    /// 0 to 1.
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct App {
    /// Path of the program, or [`SYSTEM_SOUNDS`]. All sounds of a program are one row.
    pub key: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
    pub icon: Option<Arc<Art>>,
}

pub const SYSTEM_SOUNDS: &str = "*system*";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Audio {
    pub playback: Option<Endpoint>,
    pub microphone: Option<Endpoint>,
    /// The lists are filled only while a panel is open.
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
}

impl Audio {
    pub fn endpoint(&self, sound: Sound) -> Option<&Endpoint> {
        match sound {
            Sound::Playback => self.playback.as_ref(),
            Sound::Microphone => self.microphone.as_ref(),
        }
    }

    pub fn endpoint_mut(&mut self, sound: Sound) -> Option<&mut Endpoint> {
        match sound {
            Sound::Playback => self.playback.as_mut(),
            Sound::Microphone => self.microphone.as_mut(),
        }
    }

    pub fn devices(&self, sound: Sound) -> &[Device] {
        match sound {
            Sound::Playback => &self.outputs,
            Sound::Microphone => &self.inputs,
        }
    }

    pub fn sample() -> Audio {
        let device = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
        let app = |name: &str, level, muted| App { key: name.into(), name: name.into(), level, muted, icon: None };
        Audio {
            playback: Some(Endpoint { id: "a".into(), name: "Speakers".into(), level: 0.64, muted: false }),
            microphone: Some(Endpoint { id: "m".into(), name: "Microphone".into(), level: 0.8, muted: false }),
            outputs: vec![device("a", "Speakers"), device("b", "Headphones")],
            inputs: vec![device("m", "Microphone")],
            apps: vec![app("Music", 0.8, false), app("Browser", 0.5, false), app("Game", 0.3, true)],
        }
    }
}

/// Windows has no public way to choose the default device. This interface is what its own
/// settings use, and what tools for this purpose have used since Windows 7. If a version
/// of Windows drops it, creating the object fails and nothing changes.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self, id: PCWSTR, format: *mut *mut core::ffi::c_void) -> HRESULT;
    fn get_device_format(&self, id: PCWSTR, default: i32, format: *mut *mut core::ffi::c_void) -> HRESULT;
    fn reset_device_format(&self, id: PCWSTR) -> HRESULT;
    fn set_device_format(&self, id: PCWSTR, a: *mut core::ffi::c_void, b: *mut core::ffi::c_void) -> HRESULT;
    fn get_processing_period(&self, id: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
    fn set_processing_period(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
    fn get_share_mode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn set_share_mode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn get_property_value(&self, id: PCWSTR, fx: i32, key: *const core::ffi::c_void, v: *mut core::ffi::c_void) -> HRESULT;
    fn set_property_value(&self, id: PCWSTR, fx: i32, key: *const core::ffi::c_void, v: *mut core::ffi::c_void) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    fn set_endpoint_visibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Wakes the worker when anyone changes the volume.
#[implement(IAudioEndpointVolumeCallback)]
struct Listener(Sender<Order>);

impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> WinResult<()> {
        let _ = self.0.send(Order::Look);
        Ok(())
    }
}

/// The default device while it stays the default one.
struct Open {
    id: String,
    name: String,
    device: IMMDevice,
    volume: IAudioEndpointVolume,
    listener: Option<IAudioEndpointVolumeCallback>,
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(listener) = &self.listener {
            unsafe {
                let _ = self.volume.UnregisterControlChangeNotify(listener);
            }
        }
    }
}

fn device_id(device: &IMMDevice) -> WinResult<String> {
    Ok(take_co_string(unsafe { device.GetId() }?).unwrap_or_default())
}

fn device_name(device: &IMMDevice) -> String {
    unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
            .map(|value| value.to_string())
            .unwrap_or_default()
    }
}

struct Worker<'a> {
    all: IMMDeviceEnumerator,
    open: [Option<Open>; 2],
    detail: bool,
    poke: &'a Sender<Order>,
}

const SOUNDS: [Sound; 2] = [Sound::Playback, Sound::Microphone];

fn flow(sound: Sound) -> windows::Win32::Media::Audio::EDataFlow {
    match sound {
        Sound::Playback => eRender,
        Sound::Microphone => eCapture,
    }
}

impl Worker<'_> {
    /// The default device right now, opened anew only if it is another one.
    fn device(&mut self, sound: Sound) -> WinResult<&Open> {
        let slot = &mut self.open[sound as usize];
        unsafe {
            let found = self.all.GetDefaultAudioEndpoint(flow(sound), eConsole);
            let device = found.inspect_err(|_| *slot = None)?;
            let id = device_id(&device)?;
            if slot.as_ref().is_none_or(|open| open.id != id) {
                *slot = None;
                let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
                let listener: IAudioEndpointVolumeCallback = Listener(self.poke.clone()).into();
                let listener = volume.RegisterControlChangeNotify(&listener).is_ok().then_some(listener);
                *slot = Some(Open { id, name: device_name(&device), device, volume, listener });
            }
        }
        slot.as_ref().ok_or_else(windows::core::Error::empty)
    }

    fn endpoint(&mut self, sound: Sound) -> Option<Endpoint> {
        let read = |open: &Open| unsafe {
            WinResult::Ok(Endpoint {
                id: open.id.clone(),
                name: open.name.clone(),
                level: open.volume.GetMasterVolumeLevelScalar()?,
                muted: open.volume.GetMute()?.as_bool(),
            })
        };
        let result = self.device(sound).and_then(read);
        if result.is_err() {
            // Unplugged a moment ago: opened again the next time.
            self.open[sound as usize] = None;
        }
        result.ok()
    }

    fn devices(&self, sound: Sound) -> WinResult<Vec<Device>> {
        unsafe {
            let list = self.all.EnumAudioEndpoints(flow(sound), DEVICE_STATE_ACTIVE)?;
            (0..list.GetCount()?.min(24))
                .map(|i| {
                    let device = list.Item(i)?;
                    Ok(Device { id: device_id(&device)?, name: device_name(&device) })
                })
                .collect()
        }
    }

    /// Every sound of the apps on the default device, with the name of its program.
    fn sessions(&mut self) -> WinResult<Vec<(String, ISimpleAudioVolume, String)>> {
        let open = self.device(Sound::Playback)?;
        let mut found = Vec::new();
        unsafe {
            let manager: IAudioSessionManager2 = open.device.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for i in 0..list.GetCount()?.min(256) {
                let Ok(session) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else {
                    continue;
                };
                if session.GetState() == Ok(AudioSessionStateExpired) {
                    continue;
                }
                let own_name = session.GetDisplayName().ok().and_then(take_co_string).unwrap_or_default();
                let key = if session.IsSystemSoundsSession() == HRESULT(0) {
                    SYSTEM_SOUNDS.to_string()
                } else {
                    let path = session.GetProcessId().ok().and_then(process_path);
                    match path {
                        Some(path) => path,
                        // The program ended, or is protected.
                        None if own_name.is_empty() || own_name.starts_with('@') => continue,
                        None => own_name.clone(),
                    }
                };
                found.push((key, session.cast()?, own_name));
            }
        }
        Ok(found)
    }

    fn apps(&mut self) -> WinResult<Vec<App>> {
        let mut apps: Vec<App> = Vec::new();
        for (key, volume, own_name) in self.sessions()? {
            let (level, muted) = unsafe { (volume.GetMasterVolume()?, volume.GetMute()?.as_bool()) };
            match apps.iter_mut().find(|a| a.key == key) {
                // One row for all its sounds: it is muted when all of them are.
                Some(app) => {
                    app.level = app.level.max(level);
                    app.muted &= muted;
                }
                None => {
                    let icon = if key == SYSTEM_SOUNDS { None } else { app_icon(&key) };
                    apps.push(App { name: app_name(&key, &own_name), key, level, muted, icon });
                }
            }
        }
        sort_apps(&mut apps);
        Ok(apps)
    }

    fn on_app(&mut self, key: &str, act: impl Fn(&ISimpleAudioVolume) -> WinResult<()>) -> WinResult<()> {
        for (found, volume, _) in self.sessions()? {
            if found == key {
                act(&volume)?;
            }
        }
        Ok(())
    }

    fn make_default(&self, sound: Sound, id: &str) -> WinResult<()> {
        // Only a device that is there now, never any other text.
        if !self.devices(sound)?.iter().any(|d| d.id == id) {
            return Err(windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED.into());
        }
        let id = HSTRING::from(id);
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            for role in [eConsole, eMultimedia, eCommunications] {
                policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()?;
            }
        }
        Ok(())
    }

    fn carry_out(&mut self, order: &Order) -> WinResult<()> {
        let none = std::ptr::null();
        unsafe {
            match order {
                Order::Level(sound, level) => {
                    let open = self.device(*sound)?;
                    open.volume.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), none)?;
                    // Turning it up is meant to be heard.
                    if *level > 0.0 && open.volume.GetMute()?.as_bool() {
                        open.volume.SetMute(false, none)?;
                    }
                    Ok(())
                }
                Order::Step(sound, points) => {
                    let volume = &self.device(*sound)?.volume;
                    let level = stepped_volume(volume.GetMasterVolumeLevelScalar()?, *points);
                    volume.SetMasterVolumeLevelScalar(level, none)
                }
                Order::Muted(sound, muted) => self.device(*sound)?.volume.SetMute(*muted, none),
                Order::Device(sound, id) => self.make_default(*sound, id),
                Order::AppLevel(key, level) => self.on_app(key, |v| {
                    v.SetMasterVolume(level.clamp(0.0, 1.0), none)?;
                    if *level > 0.0 && v.GetMute()?.as_bool() { v.SetMute(false, none) } else { Ok(()) }
                }),
                Order::AppMuted(key, muted) => self.on_app(key, |v| v.SetMute(*muted, none)),
                _ => Ok(()),
            }
        }
    }

    fn read(&mut self) -> Audio {
        let mut audio = Audio {
            playback: self.endpoint(Sound::Playback),
            microphone: self.endpoint(Sound::Microphone),
            ..Default::default()
        };
        if self.detail {
            [audio.outputs, audio.inputs] = SOUNDS.map(|sound| self.devices(sound).unwrap_or_default());
            audio.apps = self.apps().unwrap_or_default();
        }
        audio
    }
}

fn process_path(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let name = windows::core::PWSTR(path.as_mut_ptr());
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name, &mut len);
        let _ = CloseHandle(process);
        read.ok()?;
        Some(String::from_utf16_lossy(&path[..len as usize]))
    }
}

/// What the program calls itself, or the name of its file.
fn app_name(key: &str, own_name: &str) -> String {
    if key == SYSTEM_SOUNDS {
        return tr("System sounds", "システム音").into();
    }
    // "@" starts a reference to a text inside of a DLL.
    if !own_name.trim().is_empty() && !own_name.starts_with('@') {
        return own_name.trim().into();
    }
    thread_local! {
        static NAMES: std::cell::RefCell<HashMap<String, String>> = std::cell::RefCell::default();
    }
    NAMES.with(|names| {
        names
            .borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                let name = crate::apps::file_description(key);
                if !name.is_empty() {
                    return name;
                }
                let stem = std::path::Path::new(key).file_stem();
                stem.map_or_else(|| key.to_string(), |s| s.to_string_lossy().into_owned())
            })
            .clone()
    })
}

/// The picture of the program, once for as long as the panels are used.
fn app_icon(path: &str) -> Option<Arc<Art>> {
    const PX: u32 = 48;
    let load = || {
        let loader = crate::images::ImageLoader::new().ok()?;
        // Programs of the store have no picture inside, but the shell knows them.
        let source = loader.load_resource_icon(path, 0, PX).or_else(|_| loader.load_shell(path, PX)).ok()?;
        let image = crate::dock::gfx::Bitmap::from_wic(&loader.scaled(&source, PX).ok()?.into())?;
        (image.width == image.height).then(|| {
            let bgra = image.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
            Arc::new(Art { size: image.width, bgra })
        })
    };
    thread_local! {
        static ICONS: std::cell::RefCell<HashMap<String, Option<Arc<Art>>>> = std::cell::RefCell::default();
    }
    ICONS.with(|icons| icons.borrow_mut().entry(path.to_string()).or_insert_with(load).clone())
}

/// By name, so that the rows keep their places. The sounds of Windows come last.
fn sort_apps(apps: &mut [App]) {
    apps.sort_by_cached_key(|a| (a.key == SYSTEM_SOUNDS, a.name.to_lowercase(), a.key.clone()));
}

pub fn work(orders: &Orders, post: &Post, poke: &Sender<Order>) {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    let all = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(all) => all,
        Err(e) => {
            crate::util::log(&format!("audio devices: {e}"));
            post.send(Update::Audio(Audio::default()));
            return;
        }
    };
    let mut worker = Worker { all, open: [None, None], detail: false, poke };
    let mut last = None;
    loop {
        let audio = worker.read();
        if last.as_ref() != Some(&audio) {
            post.send(Update::Audio(audio.clone()));
            last = Some(audio);
        }
        let patience = if worker.detail { 700 } else { 2500 };
        match orders.wait(Duration::from_millis(patience)) {
            Next::Stop => return,
            Next::Nothing => {}
            Next::Orders(orders) => {
                for order in orders {
                    if let Order::Detail(on) = order {
                        worker.detail = on;
                        continue;
                    }
                    // Unplugged or replaced just now: once more, with the one that took its place.
                    let done = worker.carry_out(&order).or_else(|_| worker.carry_out(&order));
                    if let Err(e) = done {
                        crate::util::log(&format!("audio: {e}"));
                        let reason = match order {
                            Order::Device(..) => tr(
                                "The device could not be changed.",
                                "デバイスを切り替えられませんでした。",
                            ),
                            _ => tr("The audio device did not respond.", "オーディオデバイスを操作できませんでした。"),
                        };
                        post.send(Update::Failed(reason.into()));
                        // The slider goes back to the real value.
                        last = None;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_named_and_keep_their_order() {
        assert_eq!(app_name(SYSTEM_SOUNDS, "@%SystemRoot%\\x.dll,-1"), tr("System sounds", "システム音"));
        assert_eq!(app_name(r"C:\nowhere\player.exe", " Player One "), "Player One");
        assert_eq!(app_name(r"C:\nowhere\player.exe", "@x"), "player");
        let app = |key: &str, name: &str| App { key: key.into(), name: name.into(), ..Default::default() };
        let mut apps = [app(SYSTEM_SOUNDS, "A"), app("2", "zoom"), app("1", "Browser")];
        sort_apps(&mut apps);
        assert_eq!(apps.map(|a| a.name), ["Browser", "zoom", "A"]);
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    /// Reads the devices and the apps without changing anything.
    #[test]
    #[ignore = "queries the audio devices of this computer"]
    fn devices_and_apps_are_listed() {
        let _com = ComGuard::new(COINIT_MULTITHREADED);
        let (poke, _rx) = std::sync::mpsc::channel();
        let all = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.unwrap();
        let mut worker = Worker { all, open: [None, None], detail: true, poke: &poke };
        let audio = worker.read();
        println!("{audio:#?}");
        for sound in SOUNDS {
            if let Some(e) = audio.endpoint(sound) {
                assert!(audio.devices(sound).iter().any(|d| d.id == e.id && d.name == e.name));
                assert!(!e.name.is_empty() && (0.0..=1.0).contains(&e.level));
            }
        }
        // The object of the device choice exists in this Windows. It is not used.
        let policy: WinResult<IPolicyConfig> = unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) };
        assert!(policy.is_ok());
        assert!(worker.make_default(Sound::Playback, "no such device").is_err());
    }
}
