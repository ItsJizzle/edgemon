//! Readings on Windows, none of them needing administrator rights: load, clock
//! and power from the performance counters, memory, drives, network and
//! processes from the system, the graphics card as in `gpu.rs`. Processor
//! temperature and motherboard fans come from LibreHardwareMonitor when it is
//! running (`lhm.rs`); ARM laptops also report temperatures to Windows itself.

mod gpu;
mod lhm;
mod pdh;

use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::time::{Duration, Instant};

use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessInformation,
};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, StorageDeviceTemperatureProperty,
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR,
};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLocalTime, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::sensors::{
    Disk, Fan, LocalTime, Memory, Network, Process, Processor, Reading, Sensors,
};
use pdh::{Counter, Query};

/// Disks and processes change slowly, so they are read less often.
const DISK_EVERY: u32 = 10;
/// As on the Mac: a short first wait to get a list up, then longer ones.
const FIRST_LIST: Duration = Duration::from_millis(900);
const PROCESS_EVERY: Duration = Duration::from_millis(2900);
const TOP: usize = 4;
const NAME_LENGTH: usize = 15;
/// Enough for the drives people have, few enough for the strip.
const MOST_DISKS: usize = 4;

/// Null-terminated UTF-16, as Windows takes text.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Text from a fixed-size buffer, up to the first null.
pub(crate) fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Text from a null-terminated pointer.
///
/// # Safety
/// `text` is null, or points to UTF-16 ending in a null.
pub(crate) unsafe fn from_wide_pointer(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut length = 0;
    while *text.add(length) != 0 {
        length += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
}

fn local_time() -> Option<LocalTime> {
    // SAFETY: the call fills in the structure it is given.
    let now = unsafe {
        let mut now = zeroed();
        GetLocalTime(&mut now);
        now
    };
    Some(LocalTime {
        hour: now.wHour as u8,
        minute: now.wMinute as u8,
        weekday: now.wDayOfWeek as u8,
        day: now.wDay as u8,
        month: now.wMonth as u8,
    })
}

/// The processor's rated speed, which the boost counter is a share of.
fn base_mhz() -> Option<f32> {
    let key = wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let name = wide("~MHz");
    let (mut mhz, mut size) = (0u32, 4u32);
    // SAFETY: the buffer is the four bytes `size` says it is.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut mhz as *mut u32).cast(),
            &mut size,
        )
    };
    (read == 0 && mhz > 0).then_some(mhz as f32)
}

/// The counters behind the processor card.
struct CpuCounters {
    query: Query,
    utility: Option<Counter>,
    time: Option<Counter>,
    performance: Option<Counter>,
    power: Option<Counter>,
    zones: Option<Counter>,
}

impl CpuCounters {
    fn new() -> Option<Self> {
        let query = Query::new()?;
        let total = r"\Processor Information(_Total)";
        let utility = query.add(&format!(r"{total}\% Processor Utility"));
        let time = query.add(&format!(r"{total}\% Processor Time"));
        let performance = query.add(&format!(r"{total}\% Processor Performance"));
        let power = query.add(r"\Energy Meter(*)\Power");
        // Desktop PCs mostly report a made-up figure here; ARM laptops do not.
        let zones = cfg!(target_arch = "aarch64")
            .then(|| query.add(r"\Thermal Zone Information(*)\Temperature"))
            .flatten();
        query.collect();
        Some(Self { query, utility, time, performance, power, zones })
    }

    /// Load as Task Manager counts it.
    fn load(&self) -> f32 {
        let read = |counter: Option<Counter>| counter.and_then(|c| self.query.value(c));
        let load = read(self.utility).or_else(|| read(self.time)).unwrap_or(0.0);
        load.clamp(0.0, 100.0) as f32
    }

    fn clock(&self, base: Option<f32>) -> Option<f32> {
        let share = self.query.value(self.performance?)?;
        Some(base? * share as f32 / 100.0).filter(|mhz| *mhz > 0.0)
    }

    /// The processor package's draw, where Windows has a meter for it.
    fn watts(&self) -> Option<f32> {
        package_watts(&self.query.values(self.power?))
    }

    fn zone_temp(&self) -> Option<f32> {
        hottest_zone(&self.query.values(self.zones?))
    }
}

/// Meters are in milliwatts; the whole-package ones are named `..._PKG`.
fn package_watts(meters: &[(String, f64)]) -> Option<f32> {
    meters
        .iter()
        .filter(|(name, _)| name.to_ascii_uppercase().ends_with("_PKG"))
        .map(|(_, milliwatts)| (*milliwatts / 1000.0) as f32)
        .reduce(|a, b| a + b)
        .filter(|watts| *watts > 0.0)
}

/// Zones are in kelvin; anything outside a believable range is a placeholder.
fn hottest_zone(zones: &[(String, f64)]) -> Option<f32> {
    zones
        .iter()
        .map(|(_, kelvin)| (*kelvin - 273.15) as f32)
        .filter(|celsius| (15.0..=120.0).contains(celsius))
        .reduce(f32::max)
}

fn memory() -> Option<Memory> {
    // SAFETY: the length is set, as the call requires.
    let status = unsafe {
        let mut status: MEMORYSTATUSEX = zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some(status)
    }?;
    Some(Memory {
        used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        total: status.ullTotalPhys,
        clock_mhz: None,
        temp_c: None,
    })
}

/// Ask a drive about itself. Opening it with no access rights needs none.
fn drive_property<T>(letter: char, property: i32) -> Option<T> {
    let path = wide(&format!(r"\\.\{letter}:"));
    // SAFETY: the handle is closed below; the query and answer are the sizes
    // passed, and the answer is plain data for which zero is valid.
    unsafe {
        let drive = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if drive == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut query: STORAGE_PROPERTY_QUERY = zeroed();
        query.PropertyId = property;
        query.QueryType = PropertyStandardQuery;
        let mut answer: T = zeroed();
        let mut got = 0u32;
        let ok = DeviceIoControl(
            drive,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&query as *const STORAGE_PROPERTY_QUERY).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&mut answer as *mut T).cast(),
            size_of::<T>() as u32,
            &mut got,
            std::ptr::null_mut(),
        );
        CloseHandle(drive);
        (ok != 0 && got > 0).then_some(answer)
    }
}

/// Only solid state drives are asked: asking a sleeping disk would wake it.
fn drive_temp(letter: char) -> Option<f32> {
    let seek: DEVICE_SEEK_PENALTY_DESCRIPTOR =
        drive_property(letter, StorageDeviceSeekPenaltyProperty)?;
    if seek.IncursSeekPenalty {
        return None;
    }
    let data: STORAGE_TEMPERATURE_DATA_DESCRIPTOR =
        drive_property(letter, StorageDeviceTemperatureProperty)?;
    let celsius = data.TemperatureInfo[0].Temperature;
    (data.InfoCount > 0 && (1..=120).contains(&celsius)).then(|| f32::from(celsius))
}

/// The fixed drives, `C:` first.
fn disks() -> Vec<Disk> {
    const FIXED: u32 = 3;
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|at| mask & (1 << at) != 0)
        .filter_map(|at| {
            let letter = char::from(b'A' + at);
            let root = wide(&format!(r"{letter}:\"));
            // SAFETY: the root is null terminated; the numbers are only read on
            // success.
            unsafe {
                if GetDriveTypeW(root.as_ptr()) != FIXED {
                    return None;
                }
                let (mut free, mut total, mut unused) = (0u64, 0u64, 0u64);
                if GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, &mut unused) == 0
                    || total == 0
                {
                    return None;
                }
                Some(Disk {
                    used: total.saturating_sub(unused),
                    free,
                    total,
                    temp_c: drive_temp(letter),
                })
            }
        })
        .take(MOST_DISKS)
        .collect()
}

/// Bytes received and sent since start, over the computer's real adapters.
fn traffic() -> Option<(u64, u64)> {
    // SAFETY: the table is read while it lives and freed once.
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        let count = (*table).NumEntries as usize;
        let rows = std::ptr::addr_of!((*table).Table).cast();
        let rows: &[windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2] =
            std::slice::from_raw_parts(rows, count);
        // Bit 0 marks real hardware, bit 1 a filter layered on it, which would
        // count the same bytes again. VPN tunnels are not hardware.
        let real = rows.iter().filter(|row| row.InterfaceAndOperStatusFlags._bitfield & 0b11 == 0b01);
        let total = real.fold((0u64, 0u64), |(down, up), row| {
            (down.saturating_add(row.InOctets), up.saturating_add(row.OutOctets))
        });
        FreeMibTable(table.cast());
        Some(total)
    }
}

/// The part of the system's process record used here. The same on x64 and ARM64.
#[repr(C)]
struct ProcessRecord {
    next: u32,
    threads: u32,
    skipped: [u64; 4],
    user_time: i64,
    kernel_time: i64,
    name: UNICODE_STRING,
    priority: i32,
    id: usize,
}

/// (pid, CPU seconds, name) for every process. Unlike opening each one, this
/// sees the system's and other users' processes without being an administrator.
fn process_list() -> Vec<(usize, f64, String)> {
    const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
    let mut buffer = vec![0u64; 64 * 1024];
    for _ in 0..4 {
        let mut needed = 0u32;
        // SAFETY: the buffer is as long as said, and aligned for the records.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                &mut needed,
            )
        };
        if status == TOO_SMALL {
            // Processes may start in between, so take some more.
            buffer = vec![0u64; (needed as usize / 8) + 8 * 1024];
            continue;
        }
        if status < 0 {
            break;
        }
        let mut found = Vec::new();
        let mut at = 0usize;
        loop {
            // SAFETY: the system filled the buffer with records, each saying how
            // far on the next one starts.
            let record = unsafe {
                std::ptr::read_unaligned(
                    buffer.as_ptr().cast::<u8>().add(at).cast::<ProcessRecord>(),
                )
            };
            // Number 0 is the idle time.
            if record.id != 0 && !record.name.Buffer.is_null() {
                // SAFETY: the name points into the same buffer.
                let name = unsafe {
                    std::slice::from_raw_parts(record.name.Buffer, record.name.Length as usize / 2)
                };
                let seconds = (record.user_time + record.kernel_time) as f64 / 1e7;
                found.push((record.id, seconds, program(&String::from_utf16_lossy(name))));
            }
            if record.next == 0 {
                return found;
            }
            at += record.next as usize;
        }
    }
    Vec::new()
}

/// `obs64.exe` is shown as `obs64`.
fn program(process: &str) -> String {
    let name = process.strip_suffix(".exe").unwrap_or(process);
    name.chars().take(NAME_LENGTH).collect()
}

pub struct Win {
    counters: Option<CpuCounters>,
    base_mhz: Option<f32>,
    gpu: Option<gpu::Gpu>,
    /// The graphics card's fan has been seen turning.
    gpu_fan: bool,
    board: lhm::Monitor,
    disks: Vec<Disk>,
    disk_wait: u32,
    /// Bytes received and sent at the last call.
    traffic: Option<(u64, u64, Instant)>,
    process_times: Option<(HashMap<usize, f64>, Instant)>,
    processes: Vec<Process>,
}

// SAFETY: the counter and driver handles may be used from any thread, and only
// one thread at a time holds this.
unsafe impl Send for Win {}

impl Win {
    pub fn new() -> Self {
        Self {
            counters: CpuCounters::new(),
            base_mhz: base_mhz(),
            gpu: gpu::Gpu::new(),
            gpu_fan: false,
            board: lhm::Monitor::start(),
            disks: Vec::new(),
            disk_wait: 0,
            traffic: None,
            process_times: None,
            processes: Vec::new(),
        }
    }

    fn network(&mut self) -> Option<Network> {
        let (down, up) = traffic()?;
        let at = Instant::now();
        let Some((old_down, old_up, then)) = self.traffic.replace((down, up, at)) else {
            return Some(Network::default());
        };
        let seconds = at.duration_since(then).as_secs_f64().max(0.001);
        Some(Network {
            down: down.saturating_sub(old_down) as f64 / seconds,
            up: up.saturating_sub(old_up) as f64 / seconds,
        })
    }

    fn list_processes(&mut self) {
        if let Some((_, then)) = &self.process_times {
            let wait = if self.processes.is_empty() { FIRST_LIST } else { PROCESS_EVERY };
            if then.elapsed() < wait {
                return;
            }
        }
        let listed = process_list();
        let now = Instant::now();
        let times = listed.iter().map(|(pid, used, _)| (*pid, *used)).collect();
        // The first look only sets the starting point.
        let Some((before, then)) = self.process_times.replace((times, now)) else {
            return;
        };
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let span = now.duration_since(then).as_secs_f64().max(0.001) * cores;
        // Programs such as browsers run as many processes; add them up by name.
        let mut busy: HashMap<String, f32> = HashMap::new();
        for (pid, used, name) in listed {
            let spent = before.get(&pid).map_or(0.0, |earlier| used - earlier);
            if spent > 0.0 {
                *busy.entry(name).or_default() += (100.0 * spent / span) as f32;
            }
        }
        let mut busy: Vec<Process> =
            busy.into_iter().map(|(name, cpu)| Process { name, cpu }).collect();
        busy.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
        busy.truncate(TOP);
        self.processes = busy;
    }

    fn reading(&mut self, processes: bool, board: lhm::Board) -> Reading {
        if let Some(counters) = &self.counters {
            counters.query.collect();
        }
        let counters = self.counters.as_ref();
        let cpu = Processor {
            load: counters.map_or(0.0, CpuCounters::load),
            clock_mhz: counters.and_then(|c| c.clock(self.base_mhz)),
            temp_c: board.cpu_temp.or_else(|| counters.and_then(CpuCounters::zone_temp)),
            power_w: board.cpu_watts.or_else(|| counters.and_then(CpuCounters::watts)),
        };
        let sample = self.gpu.as_mut().map(gpu::Gpu::sample);
        let gpu = sample.map(|s| Processor {
            load: s.load,
            clock_mhz: s.core_mhz,
            temp_c: s.temp_c.or(board.gpu_temp),
            power_w: s.power_w.or(board.gpu_watts),
        });
        let vram = sample.and_then(|s| {
            let (used, total) = s.memory?;
            Some(Memory { used, total, clock_mhz: s.memory_mhz, temp_c: None })
        });
        let mut fans = Vec::new();
        if let Some(sample) = sample {
            self.gpu_fan |= sample.fan_rpm > 0;
            if self.gpu_fan {
                fans.push(Fan { name: "GPU".into(), rpm: sample.fan_rpm });
            }
        }
        fans.extend(board.fans);
        if self.disk_wait == 0 {
            self.disks = disks();
            self.disk_wait = DISK_EVERY;
        }
        self.disk_wait -= 1;
        if processes {
            self.list_processes();
        } else {
            self.process_times = None;
            self.processes.clear();
        }
        Reading {
            time: local_time(),
            cpu,
            ram: memory(),
            gpu,
            vram,
            disks: self.disks.clone(),
            network: self.network(),
            fans,
            // SAFETY: no arguments.
            uptime_secs: Some(unsafe { GetTickCount64() } / 1000),
            processes: self.processes.clone(),
            apps: Vec::new(),
        }
    }

    /// One reading that waits for LibreHardwareMonitor, for `--sensors`.
    pub fn read_once(&mut self) -> Reading {
        self.board.read_now();
        self.read(true);
        std::thread::sleep(Duration::from_secs(1));
        let board = self.board.read_now();
        self.reading(true, board)
    }
}

impl Default for Win {
    fn default() -> Self {
        Self::new()
    }
}

impl Sensors for Win {
    fn read(&mut self, processes: bool) -> Reading {
        let board = self.board.read();
        self.reading(processes, board)
    }
}

/// The graphics cards found, in words.
pub fn graphics() -> Vec<String> {
    gpu::adapters()
        .into_iter()
        .map(|a| {
            format!("{} (vendor {:04x}, {} MB of its own)", a.name, a.vendor, a.dedicated >> 20)
        })
        .collect()
}

/// The release of Windows and the kind of processor, for a problem report.
pub fn version() -> String {
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let value = |name: &str| {
        let name = wide(name);
        let mut buffer = [0u16; 64];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: the buffer and its size in bytes are passed together.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status == 0 { from_wide(&buffer) } else { "?".into() }
    };
    format!(
        "Windows {} (build {}), program built for {}",
        value("DisplayVersion"),
        value("CurrentBuild"),
        std::env::consts::ARCH
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_named_without_their_ending() {
        assert_eq!(program("obs64.exe"), "obs64");
        assert_eq!(program("Memory Compression"), "Memory Compress");
    }

    #[test]
    fn only_whole_package_meters_count_and_placeholders_do_not() {
        let meters = [
            ("RAPL_Package0_PKG".to_string(), 42_000.0),
            ("RAPL_Package0_PP0".to_string(), 30_000.0),
        ];
        assert_eq!(package_watts(&meters), Some(42.0));
        assert_eq!(package_watts(&[]), None);
        let zones = [("a".to_string(), 0.0), ("b".to_string(), 330.0), ("c".to_string(), 310.0)];
        assert!((hottest_zone(&zones).unwrap() - 56.85).abs() < 0.01);
    }

    #[test]
    fn the_process_record_matches_the_systems_layout() {
        assert_eq!(std::mem::offset_of!(ProcessRecord, user_time), 40);
        assert_eq!(std::mem::offset_of!(ProcessRecord, name), 56);
        assert_eq!(std::mem::offset_of!(ProcessRecord, id), 80);
        let own = std::process::id() as usize;
        assert!(process_list().iter().any(|(pid, _, name)| *pid == own && !name.is_empty()));
    }

    #[test]
    fn this_computer_gives_sensible_readings() {
        let mut win = Win::new();
        win.read(true);
        std::thread::sleep(Duration::from_secs(1));
        let reading = win.read(true);
        println!("{reading:#?}");
        let ram = reading.ram.expect("memory");
        assert!(ram.used > 0 && ram.used <= ram.total);
        let disk = &reading.disks[0];
        assert!(disk.used > 0 && disk.used + disk.free <= disk.total);
        assert!(reading.time.is_some() && reading.uptime_secs.is_some_and(|s| s > 0));
        assert!((0.0..=100.0).contains(&reading.cpu.load));
        assert!(reading.cpu.clock_mhz.is_some_and(|mhz| mhz > 100.0), "{:?}", reading.cpu);
        assert!(reading.network.is_some());
        assert!(!reading.processes.is_empty() && reading.processes.len() <= TOP);
    }
}
