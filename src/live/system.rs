//! Load of the processor, the graphics processor, the memory and the network, free space
//! and battery. Everything is read only; no driver and no administrator rights are needed.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{HSTRING, PCWSTR, w};

use super::{Next, Order, Orders, Post, Update};
use crate::util::expand_env;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Drive {
    /// `C:`
    pub name: String,
    pub total: u64,
    pub free: u64,
}

impl Drive {
    pub fn used(&self) -> f32 {
        if self.total == 0 { 0.0 } else { 1.0 - self.free as f32 / self.total as f32 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    /// 0 to 1.
    pub level: f32,
    pub charging: bool,
    pub plugged: bool,
    /// Seconds until it is empty.
    pub left: Option<u32>,
}

/// One look at the PC. Loads are 0 to 1, speeds in bytes per second.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sample {
    pub cpu: f32,
    pub gpu: Option<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub down: f32,
    pub up: f32,
    pub drives: Vec<Drive>,
    pub battery: Option<Battery>,
    /// Seconds since Windows started.
    pub uptime: u64,
}

impl Sample {
    pub fn memory(&self) -> f32 {
        if self.memory_total == 0 { 0.0 } else { self.memory_used as f32 / self.memory_total as f32 }
    }
}

/// The latest looks, the newest last.
#[derive(Default)]
pub struct System {
    samples: VecDeque<Sample>,
}

impl System {
    pub const KEPT: usize = 60;

    pub fn add(&mut self, sample: Sample) {
        if self.samples.len() >= Self::KEPT {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn now(&self) -> Option<&Sample> {
        self.samples.back()
    }

    pub fn graph<'a>(&'a self, value: impl Fn(&Sample) -> f32 + 'a) -> impl Iterator<Item = f32> + 'a {
        self.samples.iter().map(value)
    }

    pub fn sample() -> System {
        let mut system = System::default();
        for i in 0..Self::KEPT {
            let wave = (i as f32 * 0.55).sin() * 0.5 + 0.5;
            system.add(Sample {
                cpu: 0.18 + 0.3 * wave * (i as f32 * 0.21).cos().abs(),
                gpu: Some(0.12 + 0.2 * wave),
                memory_used: 11 << 30,
                memory_total: 16 << 30,
                down: 1.8e6 * wave + 6e5,
                up: 2.1e5 * (1.0 - wave) + 4e4,
                drives: vec![Drive { name: "C:".into(), total: 512 << 30, free: 190 << 30 }],
                battery: Some(Battery { level: 0.82, charging: false, plugged: false, left: Some(4 * 3600) }),
                uptime: 93_600,
            });
        }
        system
    }
}

fn ticks(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

/// Part of the time between two looks in which the processors were busy.
/// Each: idle time, kernel time (idle included), user time.
fn busy(before: [u64; 3], now: [u64; 3]) -> f32 {
    let [idle, kernel, user] = std::array::from_fn(|i| now[i].saturating_sub(before[i]));
    let all = kernel + user;
    if all == 0 { 0.0 } else { (all.saturating_sub(idle) as f32 / all as f32).clamp(0.0, 1.0) }
}

fn cpu_times() -> Option<[u64; 3]> {
    let mut t = [FILETIME::default(); 3];
    let [idle, kernel, user] = &mut t;
    unsafe { GetSystemTimes(Some(idle), Some(kernel), Some(user)) }.ok()?;
    Some(t.map(ticks))
}

/// Bytes received and sent by all real network adapters that are connected.
fn traffic() -> Option<[u64; 2]> {
    /// Bits of `InterfaceAndOperStatusFlags`.
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        if table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let real = |flags: u8| flags & HARDWARE != 0 && flags & FILTER == 0;
        let sum = rows
            .iter()
            .filter(|r| r.OperStatus == IfOperStatusUp && real(r.InterfaceAndOperStatusFlags._bitfield))
            .fold([0u64; 2], |[down, up], r| [down.wrapping_add(r.InOctets), up.wrapping_add(r.OutOctets)]);
        FreeMibTable(table as *const _);
        Some(sum)
    }
}

/// The counters start again when an adapter is replaced: that is no traffic.
fn speed(before: u64, now: u64, seconds: f32) -> f32 {
    if now < before || seconds <= 0.0 { 0.0 } else { (now - before) as f32 / seconds }
}

fn drives() -> Vec<Drive> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let name = format!("{}:", char::from(b'A' + i));
            let root = HSTRING::from(format!(r"{name}\"));
            unsafe {
                // Network and removable drives can take seconds to answer.
                if GetDriveTypeW(&root) != FIXED {
                    return None;
                }
                let (mut total, mut free) = (0, 0);
                GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)).ok()?;
                Some(Drive { name, total, free })
            }
        })
        .collect()
}

fn battery_of(s: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    const NONE: u8 = 128;
    const CHARGING: u8 = 8;
    const UNKNOWN: u8 = 255;
    if s.BatteryFlag == UNKNOWN || s.BatteryFlag & NONE != 0 || s.BatteryLifePercent == UNKNOWN {
        return None;
    }
    Some(Battery {
        level: f32::from(s.BatteryLifePercent.min(100)) / 100.0,
        charging: s.BatteryFlag & CHARGING != 0,
        plugged: s.ACLineStatus == 1,
        left: (s.BatteryLifeTime != u32::MAX && s.ACLineStatus != 1).then_some(s.BatteryLifeTime),
    })
}

pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    battery_of(&status)
}

fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut m) } {
        Ok(()) => (m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys),
        Err(_) => (0, 0),
    }
}

/// Load of a graphics processor as in the Task Manager: that of its busiest unit. Every
/// process has a value of its own for each unit.
fn busiest<'a>(values: impl Iterator<Item = (&'a str, f64)>) -> f32 {
    let mut units: HashMap<&str, f64> = HashMap::new();
    for (name, value) in values {
        // "pid_1234_luid_0x00000000_0x0000D1B6_phys_0_eng_0_engtype_3D"
        let unit = name.find("luid_").map_or(name, |i| &name[i..]);
        *units.entry(unit).or_default() += value.max(0.0);
    }
    (units.into_values().fold(0.0, f64::max) / 100.0).clamp(0.0, 1.0) as f32
}

struct Gpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Gpu {
    fn open() -> Option<Gpu> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut gpu = Gpu { query, counter: PDH_HCOUNTER::default() };
            let path = w!(r"\GPU Engine(*)\Utilization Percentage");
            let ready = PdhAddEnglishCounterW(gpu.query, path, 0, &mut gpu.counter) == 0;
            // The first look is only the start of the first span.
            ready.then(|| PdhCollectQueryData(gpu.query));
            ready.then_some(gpu)
        }
    }

    fn load(&self) -> Option<f32> {
        /// There is more to say than fits.
        const MORE: u32 = 0x8000_07D2;
        const LIMIT: u32 = 16 << 20;
        /// PDH_FMT_NOCAP100: values above 100 stay as they are.
        const NOT_CUT: u32 = 0x8000;
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let format = PDH_FMT(PDH_FMT_DOUBLE.0 | NOT_CUT);
            let (mut size, mut count) = (0u32, 0u32);
            let first = PdhGetFormattedCounterArrayW(self.counter, format, &mut size, &mut count, None);
            if first != MORE || size > LIMIT {
                return None;
            }
            // The names lie behind the items in the same memory.
            let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity((size as usize).div_ceil(item));
            let at = Some(items.as_mut_ptr());
            if PdhGetFormattedCounterArrayW(self.counter, format, &mut size, &mut count, at) != 0 {
                return None;
            }
            if count as usize > items.capacity() {
                return None;
            }
            items.set_len(count as usize);
            let named: Vec<(String, f64)> = items
                .iter()
                .filter(|i| i.FmtValue.CStatus == 0)
                .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                .collect();
            Some(busiest(named.iter().map(|(name, value)| (name.as_str(), *value))))
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// The drive that Windows is on, `C:` as a rule.
pub fn system_drive(drives: &[Drive]) -> Option<&Drive> {
    let name = expand_env("%SystemDrive%");
    drives.iter().find(|d| d.name.eq_ignore_ascii_case(&name)).or(drives.first())
}

pub fn work(orders: &Orders, post: &Post) {
    const SPACE_EVERY: Duration = Duration::from_secs(20);
    let gpu = Gpu::open();
    let (mut cpu, mut net, mut at) = (cpu_times(), traffic(), Instant::now());
    let mut space = drives();
    let mut space_at = Instant::now();
    let mut detail = false;
    // The first values soon, then calmly.
    let mut patience = Duration::from_millis(250);
    loop {
        match orders.wait(patience) {
            Next::Stop => return,
            Next::Nothing => {}
            Next::Orders(orders) => {
                for order in orders {
                    if let Order::Detail(on) = order {
                        detail = on;
                    }
                }
            }
        }
        // An order must not lead to a span too short to measure.
        if at.elapsed() < Duration::from_millis(200) {
            continue;
        }
        let seconds = at.elapsed().as_secs_f32();
        let (new_cpu, new_net) = (cpu_times(), traffic());
        let load = cpu.zip(new_cpu).map_or(0.0, |(a, b)| busy(a, b));
        let [down, up] = net.zip(new_net).map_or([0.0; 2], |(a, b)| [0, 1].map(|i| speed(a[i], b[i], seconds)));
        (cpu, net, at) = (new_cpu, new_net, Instant::now());
        if space_at.elapsed() > SPACE_EVERY {
            (space, space_at) = (drives(), Instant::now());
        }
        let (memory_used, memory_total) = memory();
        post.send(Update::System(Sample {
            cpu: load,
            gpu: gpu.as_ref().and_then(Gpu::load),
            memory_used,
            memory_total,
            down,
            up,
            drives: space.clone(),
            battery: battery(),
            uptime: unsafe { GetTickCount64() } / 1000,
        }));
        patience = Duration::from_millis(if detail { 1000 } else { 2000 });
    }
}

/// `1.2 MB`, with at most three digits.
pub fn bytes_text(bytes: f64) -> String {
    let mut value = bytes.max(0.0);
    let mut unit = 0;
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(unit > 0 && value < 9.95);
    format!("{value:.digits$} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_are_parts_of_the_time_between_two_looks() {
        assert_eq!(busy([0; 3], [50, 80, 20]), 0.5);
        assert_eq!(busy([10, 10, 10], [10, 10, 10]), 0.0);
        assert_eq!(busy([9, 9, 9], [0, 0, 0]), 0.0);
        assert_eq!(speed(1000, 3000, 2.0), 1000.0);
        assert_eq!(speed(3000, 1000, 2.0), 0.0);
        assert_eq!(speed(0, 1000, 0.0), 0.0);
    }

    #[test]
    fn a_graphics_processor_is_as_busy_as_its_busiest_unit() {
        let name = |pid: u32, unit: u32| format!("pid_{pid}_luid_0x0_0xD1B6_phys_0_eng_{unit}_engtype_3D");
        let names = [name(1, 0), name(2, 0), name(1, 1), name(3, 1)];
        let values = [30.0, 12.0, 20.0, f64::MIN];
        let load = busiest(names.iter().map(String::as_str).zip(values));
        assert!((load - 0.42).abs() < 1e-6);
        assert_eq!(busiest([("x", 900.0)].into_iter()), 1.0);
        assert_eq!(busiest(std::iter::empty()), 0.0);
    }

    #[test]
    fn a_desktop_pc_has_no_battery() {
        let status = |flag, percent, line, life| SYSTEM_POWER_STATUS {
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            ACLineStatus: line,
            BatteryLifeTime: life,
            ..Default::default()
        };
        assert_eq!(battery_of(&status(128, 255, 1, u32::MAX)), None);
        assert_eq!(battery_of(&status(255, 50, 0, 9)), None);
        let b = battery_of(&status(8 | 1, 77, 1, u32::MAX)).unwrap();
        assert!(b.charging && b.plugged && b.left.is_none() && (b.level - 0.77).abs() < 1e-6);
        assert_eq!(battery_of(&status(1, 90, 0, 3600)).unwrap().left, Some(3600));
    }

    #[test]
    fn sizes_have_at_most_three_digits() {
        let texts = [0.0, 999.0, 1000.0, 1536.0, 12.0 * 1048576.0, 5.5e11, -4.0].map(bytes_text);
        assert_eq!(texts, ["0 B", "999 B", "1.0 KB", "1.5 KB", "12 MB", "512 GB", "0 B"]);
    }

    #[test]
    fn only_the_latest_looks_are_kept() {
        let mut s = System::default();
        for i in 0..200 {
            s.add(Sample { cpu: i as f32, memory_used: 1, memory_total: 4, ..Default::default() });
        }
        assert_eq!(s.graph(|s| s.cpu).count(), System::KEPT);
        assert_eq!((s.now().unwrap().cpu, s.now().unwrap().memory()), (199.0, 0.25));
        assert_eq!(Sample::default().memory(), 0.0);
        assert_eq!(Drive::default().used(), 0.0);
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "reads the performance counters of this computer"]
    fn this_computer_has_values() {
        let gpu = Gpu::open();
        let (cpu, net) = (cpu_times().unwrap(), traffic().unwrap());
        std::thread::sleep(Duration::from_millis(600));
        println!("cpu {}", busy(cpu, cpu_times().unwrap()));
        println!("gpu {:?}", gpu.map(|g| g.load()));
        println!("network {:?}", traffic().unwrap().iter().zip(net).map(|(b, a)| b - a).collect::<Vec<_>>());
        println!("memory {:?} drives {:?} battery {:?}", memory(), drives(), battery());
        assert!(memory().1 > 1 << 30 && !drives().is_empty());
    }
}
