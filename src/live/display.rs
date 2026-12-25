//! Brightness: of external screens over their cable (DDC/CI), of a built-in screen through
//! its driver.

use std::time::Duration;

use windows::Win32::Devices::Display::{
    DISPLAY_BRIGHTNESS, DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::w;

use super::{Next, Order, Orders, Post, Update};
use crate::i18n::tr;

#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    pub name: String,
    /// 0 to 1.
    pub level: f32,
}

/// Something with a brightness. The scale of a screen can be any range of numbers.
trait Light {
    fn read(&self) -> Option<Range>;
    fn write(&self, value: u32) -> bool;
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Range {
    min: u32,
    now: u32,
    max: u32,
}

impl Range {
    fn level(self) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        (self.now.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
    }

    fn value(self, level: f32) -> u32 {
        self.min + (level.clamp(0.0, 1.0) * self.max.saturating_sub(self.min) as f32).round() as u32
    }
}

struct External(PHYSICAL_MONITOR);

impl Light for External {
    fn read(&self) -> Option<Range> {
        let (mut min, mut now, mut max) = (0, 0, 0);
        let handle = self.0.hPhysicalMonitor;
        // The cable is slow and sometimes busy: a second attempt often works.
        let read = (0..2).any(|_| unsafe { GetMonitorBrightness(handle, &mut min, &mut now, &mut max) } != 0);
        (read && max > min).then_some(Range { min, now, max })
    }
    fn write(&self, value: u32) -> bool {
        (0..2).any(|_| unsafe { SetMonitorBrightness(self.0.hPhysicalMonitor, value) } != 0)
    }
}

impl Drop for External {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitors(&[self.0]);
        }
    }
}

/// The screen of a notebook.
struct BuiltIn(HANDLE);

/// CTL_CODE(FILE_DEVICE_VIDEO, 0x127, METHOD_BUFFERED, FILE_ANY_ACCESS), ntddvdeo.h
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;

impl BuiltIn {
    fn open() -> Option<Self> {
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        unsafe { CreateFileW(w!(r"\\.\LCD"), access, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) }
            .ok()
            .map(BuiltIn)
    }
}

impl Light for BuiltIn {
    fn read(&self) -> Option<Range> {
        let mut state = DISPLAY_BRIGHTNESS::default();
        let size = std::mem::size_of::<DISPLAY_BRIGHTNESS>() as u32;
        let mut got = 0;
        let out = Some(&raw mut state as *mut _);
        unsafe {
            DeviceIoControl(self.0, IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS, None, 0, out, size, Some(&mut got), None)
        }
        .ok()?;
        const ON_BATTERY: u8 = 2;
        let now = if state.ucDisplayPolicy == ON_BATTERY { state.ucDCBrightness } else { state.ucACBrightness };
        (got == size && now <= 100).then_some(Range { min: 0, now: now.into(), max: 100 })
    }
    fn write(&self, value: u32) -> bool {
        const ALWAYS: u8 = 3;
        let value = value.min(100) as u8;
        let state = DISPLAY_BRIGHTNESS { ucDisplayPolicy: ALWAYS, ucACBrightness: value, ucDCBrightness: value };
        let size = std::mem::size_of::<DISPLAY_BRIGHTNESS>() as u32;
        let mut got = 0;
        let data = Some(&raw const state as *const _);
        unsafe {
            DeviceIoControl(self.0, IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS, data, size, None, 0, Some(&mut got), None)
        }
        .is_ok()
    }
}

impl Drop for BuiltIn {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct Lamp {
    name: String,
    light: Box<dyn Light>,
    range: Range,
}

fn externals() -> Vec<(String, External)> {
    let mut found = Vec::new();
    for (i, monitor) in crate::monitors::enumerate().iter().enumerate() {
        unsafe {
            let mut count = 0;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor.handle, &mut count).is_err() || count > 16 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(monitor.handle, &mut list).is_ok() {
                let number = i + 1;
                let name = if crate::i18n::is_ja() { format!("画面 {number}") } else { format!("Display {number}") };
                found.extend(list.into_iter().map(|m| (name.clone(), External(m))));
            }
        }
    }
    found
}

fn lamps() -> Vec<Lamp> {
    let mut lamps = Vec::new();
    if let Some(light) = BuiltIn::open()
        && let Some(range) = light.read()
    {
        let name = tr("Built-in display", "内蔵ディスプレイ").into();
        lamps.push(Lamp { name, light: Box::new(light), range });
    }
    for (name, light) in externals() {
        if let Some(range) = light.read() {
            lamps.push(Lamp { name, light: Box::new(light), range });
        }
    }
    lamps
}

/// Sets the chosen screens. False if one of them refused.
fn turn(lamps: &mut [Lamp], which: Option<usize>, level: impl Fn(f32) -> f32) -> bool {
    let mut done = true;
    for (i, lamp) in lamps.iter_mut().enumerate() {
        if which.is_some_and(|w| w != i) {
            continue;
        }
        let value = lamp.range.value(level(lamp.range.level()));
        if value == lamp.range.now {
            continue;
        }
        if lamp.light.write(value) {
            lamp.range.now = value;
        } else {
            done = false;
        }
    }
    done
}

pub fn work(orders: &Orders, post: &Post) {
    let mut lamps = lamps();
    loop {
        let shown = lamps.iter().map(|l| Screen { name: l.name.clone(), level: l.range.level() }).collect();
        post.send(Update::Display(shown));
        // The buttons of the screen can change it too.
        let mut done = true;
        match orders.wait(Duration::from_secs(60)) {
            Next::Stop => return,
            Next::Nothing => {
                for lamp in &mut lamps {
                    lamp.range = lamp.light.read().unwrap_or(lamp.range);
                }
            }
            Next::Orders(orders) => {
                for order in orders {
                    done &= match order {
                        Order::Brightness(which, level) => turn(&mut lamps, which, |_| level),
                        Order::BrightnessStep(points) => {
                            turn(&mut lamps, None, |now| golideck_core::config::stepped_volume(now, points))
                        }
                        // Screens were plugged in or out.
                        Order::Look => {
                            lamps.clear();
                            lamps = self::lamps();
                            true
                        }
                        _ => true,
                    };
                }
            }
        }
        if !done {
            let reason = tr("The screen did not respond.", "画面の明るさを変更できませんでした。");
            post.send(Update::Failed(reason.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    struct Fake(Rc<Cell<u32>>, bool);

    impl Light for Fake {
        fn read(&self) -> Option<Range> {
            Some(Range { min: 0, now: self.0.get(), max: 50 })
        }
        fn write(&self, value: u32) -> bool {
            if self.1 {
                self.0.set(value);
            }
            self.1
        }
    }

    #[test]
    fn every_scale_becomes_percent() {
        let r = Range { min: 20, now: 45, max: 70 };
        assert_eq!(r.level(), 0.5);
        assert_eq!((r.value(0.0), r.value(0.5), r.value(7.0)), (20, 45, 70));
        assert_eq!(Range { min: 5, now: 5, max: 5 }.level(), 0.0);
        assert_eq!(Range { min: 0, now: 900, max: 100 }.level(), 1.0);
    }

    #[test]
    fn one_or_all_screens_are_turned_and_a_refusal_is_noticed() {
        let values: [Rc<Cell<u32>>; 2] = std::array::from_fn(|_| Rc::new(Cell::new(25)));
        let mut lamps: Vec<Lamp> = values
            .iter()
            .map(|v| {
                let light = Fake(v.clone(), true);
                Lamp { name: String::new(), range: light.read().unwrap(), light: Box::new(light) }
            })
            .collect();
        assert!(turn(&mut lamps, Some(1), |_| 1.0));
        assert_eq!(values.each_ref().map(|v| v.get()), [25, 50]);
        assert!(turn(&mut lamps, None, |now| now - 0.5));
        assert_eq!(values.each_ref().map(|v| v.get()), [0, 25]);
        assert!(turn(&mut lamps, Some(9), |_| 1.0));
        lamps[0].light = Box::new(Fake(values[0].clone(), false));
        assert!(!turn(&mut lamps, None, |_| 1.0));
        assert_eq!(lamps[0].range.now, 0, "the slider shows the real value");
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "asks the screens of this computer"]
    fn screens_tell_their_brightness() {
        for lamp in lamps() {
            println!("{} {:?}", lamp.name, lamp.range);
        }
    }
}
