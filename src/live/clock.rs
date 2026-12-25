//! The time of this PC and of other places.

use golideck_core::civil::{Day, Moment};
use golideck_core::places::Place;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, TIME_ZONE_INFORMATION};
use windows::core::{HSTRING, w};

use crate::util::registry_string;

fn moment(t: &SYSTEMTIME) -> Moment {
    Moment {
        day: Day::new(i32::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay)),
        hour: u32::from(t.wHour),
        minute: u32::from(t.wMinute),
        second: u32::from(t.wSecond),
    }
}

pub fn now() -> Moment {
    moment(&unsafe { GetLocalTime() })
}

/// Seconds and milliseconds of the current minute.
pub fn second_and_ms() -> (u32, u32) {
    let t = unsafe { GetLocalTime() };
    (u32::from(t.wSecond), u32::from(t.wMilliseconds).min(999))
}

/// The time zone data that Windows keeps in its registry.
#[repr(C)]
#[derive(Default)]
struct Rules {
    bias: i32,
    standard_bias: i32,
    daylight_bias: i32,
    standard: SYSTEMTIME,
    daylight: SYSTEMTIME,
}

fn rules(zone: &str) -> Option<TIME_ZONE_INFORMATION> {
    let key = HSTRING::from(format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{zone}"));
    let mut data = Rules::default();
    let mut size = std::mem::size_of::<Rules>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            w!("TZI"),
            RRF_RT_REG_BINARY,
            None,
            Some(&raw mut data as *mut _),
            Some(&mut size),
        )
    };
    (read.is_ok() && size as usize == std::mem::size_of::<Rules>()).then(|| TIME_ZONE_INFORMATION {
        Bias: data.bias,
        StandardBias: data.standard_bias,
        DaylightBias: data.daylight_bias,
        StandardDate: data.standard,
        DaylightDate: data.daylight,
        ..Default::default()
    })
}

/// None if this Windows does not know the time zone.
pub fn now_in(place: &Place) -> Option<Moment> {
    thread_local! {
        static KNOWN: std::cell::RefCell<std::collections::HashMap<&'static str, Option<TIME_ZONE_INFORMATION>>> =
            std::cell::RefCell::default();
    }
    let zone = KNOWN.with(|known| *known.borrow_mut().entry(place.zone).or_insert_with(|| rules(place.zone)))?;
    unsafe {
        let mut local = SYSTEMTIME::default();
        SystemTimeToTzSpecificLocalTime(Some(&zone), &GetSystemTime(), &mut local).ok()?;
        Some(moment(&local))
    }
}

/// What the user chose in the region settings of Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region {
    pub hours24: bool,
    /// 0 = Sunday.
    pub week_start: usize,
    pub fahrenheit: bool,
}

impl Region {
    fn from_values(time: Option<&str>, week: Option<&str>, measure: Option<&str>) -> Region {
        Region {
            hours24: time.is_none_or(|format| format.contains('H')),
            // Windows counts from Monday = 0 to Sunday = 6.
            week_start: week.and_then(|n| n.trim().parse::<usize>().ok()).map_or(0, |n| (n + 1) % 7),
            fahrenheit: measure.map(str::trim) == Some("1"),
        }
    }

    pub fn read() -> Region {
        let value = |name| registry_string(HKEY_CURRENT_USER, r"Control Panel\International", name);
        Region::from_values(
            value("sShortTime").as_deref(),
            value("iFirstDayOfWeek").as_deref(),
            value("iMeasure").as_deref(),
        )
    }
}

impl Default for Region {
    fn default() -> Self {
        Region { hours24: true, week_start: 0, fahrenheit: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_settings_are_understood() {
        let read = |t, w, m| Region::from_values(t, w, m);
        assert_eq!(read(None, None, None), Region::default());
        assert_eq!(
            read(Some("h:mm tt"), Some("6"), Some("1")),
            Region { hours24: false, week_start: 0, fahrenheit: true }
        );
        assert_eq!(
            read(Some("HH:mm"), Some("0"), Some("0")),
            Region { hours24: true, week_start: 1, fahrenheit: false }
        );
        assert_eq!(read(Some("H:mm"), Some("x"), Some("")).week_start, 0);
    }

    /// Reads the time zones that are part of every Windows. Nothing is changed.
    #[test]
    fn every_listed_city_has_a_time() {
        let here = moment(&unsafe { GetSystemTime() });
        for place in &golideck_core::places::PLACES {
            let there = now_in(place).unwrap_or_else(|| panic!("{}", place.zone));
            let minutes = there.minutes_from(here);
            assert!((-12 * 60..=14 * 60).contains(&minutes) && minutes % 15 <= 1, "{}: {minutes}", place.key);
        }
        let tokyo = golideck_core::places::find("tokyo").unwrap();
        assert!((539..=541).contains(&now_in(tokyo).unwrap().minutes_from(here)));
    }
}
