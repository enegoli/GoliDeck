//! Wi-Fi and Bluetooth: whether they are on, and the switch.

use std::time::Duration;

use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::core::Result as WinResult;

use super::{Next, Order, Orders, Post, Update, finish};
use crate::i18n::tr;
use crate::util::ComGuard;
use crate::widget_os::Outcome;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Wifi,
    Bluetooth,
}

/// None = this PC has no such radio, or it is not known yet.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Radios {
    pub known: bool,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// Name of the network that leads to the internet.
    pub network: Option<String>,
    /// That network is a wireless one.
    pub wireless: bool,
}

impl Radios {
    pub fn get(&self, kind: Kind) -> Option<bool> {
        match kind {
            Kind::Wifi => self.wifi,
            Kind::Bluetooth => self.bluetooth,
        }
    }

    pub fn set(&mut self, kind: Kind, on: bool) {
        let slot = match kind {
            Kind::Wifi => &mut self.wifi,
            Kind::Bluetooth => &mut self.bluetooth,
        };
        // A radio that is not there stays that way.
        *slot = slot.map(|_| on);
    }

    pub fn sample() -> Radios {
        Radios {
            known: true,
            wifi: Some(true),
            bluetooth: Some(true),
            network: Some("Home".into()),
            wireless: true,
        }
    }
}

fn all() -> WinResult<Vec<(Kind, Radio)>> {
    let list = finish!(Radio::GetRadiosAsync()?);
    let mut radios = Vec::new();
    for radio in &list {
        let kind = match radio.Kind()? {
            RadioKind::WiFi => Kind::Wifi,
            RadioKind::Bluetooth => Kind::Bluetooth,
            _ => continue,
        };
        radios.push((kind, radio));
    }
    Ok(radios)
}

fn read(radios: &[(Kind, Radio)]) -> Radios {
    let state = |kind: Kind| {
        let mut states = radios.iter().filter(|(k, _)| *k == kind).filter_map(|(_, r)| r.State().ok()).peekable();
        states.peek()?;
        Some(states.any(|s| s == RadioState::On))
    };
    let network = NetworkInformation::GetInternetConnectionProfile().ok();
    Radios {
        known: true,
        wifi: state(Kind::Wifi),
        bluetooth: state(Kind::Bluetooth),
        network: network.as_ref().and_then(|n| n.ProfileName().ok()).map(|n| n.to_string_lossy()),
        wireless: network.as_ref().and_then(|n| n.IsWlanConnectionProfile().ok()).unwrap_or(false),
    }
}

/// True if Windows let it happen.
fn switch(radios: &[(Kind, Radio)], kind: Kind, on: bool) -> WinResult<bool> {
    if finish!(Radio::RequestAccessAsync()?) != RadioAccessStatus::Allowed {
        return Ok(false);
    }
    let state = if on { RadioState::On } else { RadioState::Off };
    let mut done = false;
    for (_, radio) in radios.iter().filter(|(k, _)| *k == kind) {
        done |= finish!(radio.SetStateAsync(state)?) == RadioAccessStatus::Allowed;
    }
    Ok(done)
}

fn not_allowed() -> String {
    tr("Windows did not allow this.", "Windows がこの操作を許可しませんでした。").into()
}

/// Turns a radio on or off, whatever it is not. Worker threads only.
pub fn flip(kind: Kind) -> Outcome {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    let flipped = all().and_then(|radios| match read(&radios).get(kind) {
        Some(on) => switch(&radios, kind, !on).map(|done| done.then_some(!on)).map(Some),
        None => Ok(None),
    });
    match (flipped, kind) {
        (Ok(Some(Some(on))), kind) => Ok(Some(
            match (kind, on) {
                (Kind::Wifi, true) => tr("Wi-Fi on", "Wi-Fi をオンにしました"),
                (Kind::Wifi, false) => tr("Wi-Fi off", "Wi-Fi をオフにしました"),
                (Kind::Bluetooth, true) => tr("Bluetooth on", "Bluetooth をオンにしました"),
                (Kind::Bluetooth, false) => tr("Bluetooth off", "Bluetooth をオフにしました"),
            }
            .into(),
        )),
        (Ok(Some(None)), _) => Err(not_allowed()),
        (Ok(None), Kind::Wifi) => Err(tr("This PC has no Wi-Fi.", "この PC には Wi-Fi がありません。").into()),
        (Ok(None), Kind::Bluetooth) => {
            Err(tr("This PC has no Bluetooth.", "この PC には Bluetooth がありません。").into())
        }
        (Err(e), _) => {
            crate::util::log(&format!("radio: {e}"));
            Err(not_allowed())
        }
    }
}

pub fn work(orders: &Orders, post: &Post) {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    let mut detail = false;
    let mut last = None;
    loop {
        let radios = all().inspect_err(|e| crate::util::log(&format!("radios: {e}"))).unwrap_or_default();
        let now = read(&radios);
        if last.as_ref() != Some(&now) {
            post.send(Update::Radio(now.clone()));
            last = Some(now);
        }
        match orders.wait(Duration::from_secs(if detail { 3 } else { 10 })) {
            Next::Stop => return,
            Next::Nothing => {}
            Next::Orders(orders) => {
                for order in orders {
                    match order {
                        Order::Detail(on) => detail = on,
                        Order::Radio(kind, on) => {
                            let done = switch(&radios, kind, on).unwrap_or_else(|e| {
                                crate::util::log(&format!("radio: {e}"));
                                false
                            });
                            if !done {
                                post.send(Update::Failed(not_allowed()));
                            }
                            // Show what Windows made of it.
                            last = None;
                        }
                        _ => {}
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
    fn a_missing_radio_cannot_be_turned_on() {
        let mut r = Radios { bluetooth: Some(false), ..Default::default() };
        r.set(Kind::Wifi, true);
        r.set(Kind::Bluetooth, true);
        assert_eq!((r.get(Kind::Wifi), r.get(Kind::Bluetooth)), (None, Some(true)));
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    /// Reads the radios. They are not switched.
    #[test]
    #[ignore = "queries the radios of this computer"]
    fn radios_tell_their_state() {
        let _com = ComGuard::new(COINIT_MULTITHREADED);
        let now = read(&all().unwrap());
        println!("wifi {:?} bluetooth {:?} named {}", now.wifi, now.bluetooth, now.network.is_some());
        assert!(now.known);
    }
}
