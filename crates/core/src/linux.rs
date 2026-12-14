//! Linux readings from `/proc` and `/sys`. Nothing here needs root.
//!
//! CPU power comes from the zenergy driver (Bazzite has it). The kernel's other
//! counter, RAPL, is readable by root only, so it is not used.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::sensors::{Disk, Fan, LocalTime, Memory, Network, Process, Processor, Reading, Sensors};

/// Disks and processes change slowly, so they are read every few calls.
const DISK_EVERY: u32 = 10;
const PROCESS_EVERY: u32 = 3;
const TOP: usize = 4;

pub struct Linux {
    root: PathBuf,
    busy_total: (u64, u64),
    /// File holding the whole CPU's energy counter, in microjoules.
    energy_file: Option<PathBuf>,
    energy: Option<(u64, Instant)>,
    cpu_hwmon: Option<PathBuf>,
    /// Device folder of the graphics card with the most memory.
    gpu: Option<PathBuf>,
    hwmons: Vec<PathBuf>,
    /// Motherboard fan inputs that have been seen turning.
    spun: HashSet<PathBuf>,
    disks: Vec<Disk>,
    disk_wait: u32,
    /// Bytes received and sent at the last call.
    network: Option<(u64, u64, Instant)>,
    /// Ticks used by each process, and by the whole processor, at the last list.
    process_ticks: HashMap<u32, u64>,
    process_total: u64,
    processes: Vec<Process>,
    process_wait: u32,
}

fn text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn number(path: &Path) -> Option<u64> {
    text(path)?.parse().ok()
}

fn entries(path: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(path)
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// The value of the `<kind>N_<what>` file whose label is `label`.
fn labelled(hwmon: &Path, kind: &str, label: &str, what: &str) -> Option<PathBuf> {
    (1..=64).find_map(|n| {
        let name = text(&hwmon.join(format!("{kind}{n}_label")))?;
        (name == label).then(|| hwmon.join(format!("{kind}{n}_{what}")))
    })
}

impl Linux {
    /// `root` is `/` except in tests.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let hwmons = entries(&root.join("sys/class/hwmon"));
        let named = |wanted: &str| {
            hwmons
                .iter()
                .find(|dir| text(&dir.join("name")).as_deref() == Some(wanted))
                .cloned()
        };
        let cpu_hwmon = named("k10temp").or_else(|| named("coretemp"));
        let energy_file =
            named("zenergy").and_then(|dir| labelled(&dir, "energy", "Esocket0", "input"));
        let gpu = entries(&root.join("sys/class/drm"))
            .into_iter()
            .map(|card| card.join("device"))
            .filter_map(|device| {
                number(&device.join("mem_info_vram_total")).map(|total| (total, device))
            })
            .max_by_key(|(total, _)| *total)
            .map(|(_, device)| device);
        Self {
            root,
            busy_total: (0, 0),
            energy_file,
            energy: None,
            cpu_hwmon,
            gpu,
            hwmons,
            spun: HashSet::new(),
            disks: Vec::new(),
            disk_wait: 0,
            network: None,
            process_ticks: HashMap::new(),
            process_total: 0,
            processes: Vec::new(),
            process_wait: 0,
        }
    }

    fn disks(&self) -> Vec<Disk> {
        let mounts = text(&self.root.join("proc/mounts")).unwrap_or_default();
        disk_mounts(&mounts)
            .into_iter()
            .filter_map(|(device, target)| {
                let (total, unused, free) = space(&self.root.join(target.trim_start_matches('/')))?;
                Some(Disk {
                    used: total.saturating_sub(unused),
                    free,
                    total,
                    temp_c: self.disk_temp(&device),
                })
            })
            .collect()
    }

    /// NVMe drives report a temperature: `nvme0` covers `/dev/nvme0n1p3`.
    fn disk_temp(&self, device: &str) -> Option<f32> {
        self.hwmons.iter().find_map(|dir| {
            if text(&dir.join("name"))? != "nvme" {
                return None;
            }
            let controller = fs::canonicalize(dir.join("device")).ok()?;
            let controller = controller.file_name()?.to_str()?;
            device
                .strip_prefix("/dev/")?
                .starts_with(&format!("{controller}n"))
                .then_some(())?;
            Some(number(&dir.join("temp1_input"))? as f32 / 1000.0)
        })
    }

    fn network(&mut self) -> Option<Network> {
        // Only real adapters, so VPN traffic is not counted twice.
        let adapters: Vec<PathBuf> = entries(&self.root.join("sys/class/net"))
            .into_iter()
            .filter(|dir| dir.join("device").exists())
            .collect();
        if adapters.is_empty() {
            return None;
        }
        let total = |file: &str| -> u64 {
            adapters.iter().filter_map(|dir| number(&dir.join("statistics").join(file))).sum()
        };
        let (down, up, at) = (total("rx_bytes"), total("tx_bytes"), Instant::now());
        let Some((old_down, old_up, then)) = self.network.replace((down, up, at)) else {
            return Some(Network::default());
        };
        let seconds = at.duration_since(then).as_secs_f64().max(0.001);
        Some(Network {
            down: down.saturating_sub(old_down) as f64 / seconds,
            up: up.saturating_sub(old_up) as f64 / seconds,
        })
    }

    /// A motherboard header with nothing plugged in reads 0 for ever, so it is
    /// left out until it turns. One that stops later stays, showing 0.
    fn fans(&mut self) -> Vec<Fan> {
        let mut fans = Vec::new();
        for dir in &self.hwmons {
            let gpu = text(&dir.join("name")).as_deref() == Some("amdgpu");
            for n in 1..=16 {
                let input = dir.join(format!("fan{n}_input"));
                let Some(rpm) = number(&input) else {
                    continue;
                };
                if rpm > 0 {
                    self.spun.insert(input.clone());
                } else if !gpu && !self.spun.contains(&input) {
                    continue;
                }
                let name = if gpu {
                    "GPU".to_string()
                } else {
                    text(&dir.join(format!("fan{n}_label"))).unwrap_or_else(|| format!("Fan {n}"))
                };
                fans.push(Fan { name, rpm: rpm as u32 });
            }
        }
        fans
    }

    fn list_processes(&mut self) {
        let Some((_, total)) =
            text(&self.root.join("proc/stat")).and_then(|t| parse_proc_stat(&t))
        else {
            return;
        };
        let span = total.saturating_sub(self.process_total);
        let first = self.process_total == 0;
        self.process_total = total;

        let mut ticks = HashMap::new();
        // Programs such as browsers run as many processes; add them up by name.
        let mut busy: HashMap<String, f32> = HashMap::new();
        for dir in entries(&self.root.join("proc")) {
            let Some(pid) = dir.file_name().and_then(|n| n.to_str()?.parse::<u32>().ok()) else {
                continue;
            };
            let Some((name, used)) =
                text(&dir.join("stat")).and_then(|t| parse_process_stat(&t))
            else {
                continue;
            };
            ticks.insert(pid, used);
            if let Some(before) = self.process_ticks.get(&pid) {
                let spent = used.saturating_sub(*before);
                if spent > 0 && span > 0 && !first {
                    *busy.entry(name).or_default() += 100.0 * spent as f32 / span as f32;
                }
            }
        }
        self.process_ticks = ticks;
        let mut busy: Vec<Process> =
            busy.into_iter().map(|(name, cpu)| Process { name, cpu }).collect();
        busy.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
        busy.truncate(TOP);
        self.processes = busy;
    }

    fn load(&mut self) -> f32 {
        let Some((busy, total)) =
            text(&self.root.join("proc/stat")).and_then(|t| parse_proc_stat(&t))
        else {
            return 0.0;
        };
        let (old_busy, old_total) = std::mem::replace(&mut self.busy_total, (busy, total));
        let span = total.saturating_sub(old_total);
        if span == 0 {
            return 0.0;
        }
        100.0 * busy.saturating_sub(old_busy) as f32 / span as f32
    }

    /// Average over all cores.
    fn cpu_clock(&self) -> Option<f32> {
        let clocks: Vec<u64> = entries(&self.root.join("sys/devices/system/cpu"))
            .iter()
            .filter_map(|cpu| number(&cpu.join("cpufreq/scaling_cur_freq")))
            .collect();
        let count = clocks.len() as f32;
        (count > 0.0).then(|| clocks.iter().sum::<u64>() as f32 / count / 1000.0)
    }

    fn cpu_temp(&self) -> Option<f32> {
        let dir = self.cpu_hwmon.as_ref()?;
        let file = labelled(dir, "temp", "Tctl", "input").unwrap_or_else(|| dir.join("temp1_input"));
        Some(number(&file)? as f32 / 1000.0)
    }

    fn cpu_power(&mut self) -> Option<f32> {
        let now = number(self.energy_file.as_ref()?)?;
        let at = Instant::now();
        let (before, then) = self.energy.replace((now, at))?;
        let seconds = at.duration_since(then).as_secs_f64();
        // A counter that went backwards has wrapped round; skip that sample.
        let used = now.checked_sub(before)?;
        (seconds > 0.0).then(|| (used as f64 / 1e6 / seconds) as f32)
    }

    fn ram(&self) -> Option<Memory> {
        let info = text(&self.root.join("proc/meminfo"))?;
        let field = |name: &str| -> Option<u64> {
            let line = info.lines().find_map(|line| line.strip_prefix(name))?;
            Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
        };
        let total = field("MemTotal:")?;
        let used = total.saturating_sub(field("MemAvailable:")?);
        Some(Memory { used, total, clock_mhz: None, temp_c: self.memory_temp() })
    }

    /// DDR5 sticks report their own temperature; show the warmest.
    fn memory_temp(&self) -> Option<f32> {
        self.hwmons
            .iter()
            .filter(|dir| text(&dir.join("name")).as_deref() == Some("spd5118"))
            .filter_map(|dir| number(&dir.join("temp1_input")))
            .map(|millidegrees| millidegrees as f32 / 1000.0)
            .reduce(f32::max)
    }

    fn graphics(&self) -> (Option<Processor>, Option<Memory>) {
        let Some(device) = &self.gpu else {
            return (None, None);
        };
        let hwmon = entries(&device.join("hwmon")).into_iter().next();
        let sensor = |kind: &str, label: &str, scale: f32| {
            let file = labelled(hwmon.as_ref()?, kind, label, "input")?;
            Some(number(&file)? as f32 / scale)
        };
        // Newer cards give an average, others only the current draw.
        let power = hwmon.as_ref().and_then(|dir| {
            number(&dir.join("power1_average")).or_else(|| number(&dir.join("power1_input")))
        });
        let gpu = number(&device.join("gpu_busy_percent")).map(|load| Processor {
            load: load as f32,
            clock_mhz: sensor("freq", "sclk", 1e6),
            temp_c: sensor("temp", "edge", 1000.0),
            power_w: power.map(|microwatts| microwatts as f32 / 1e6),
        });
        let vram = number(&device.join("mem_info_vram_used"))
            .zip(number(&device.join("mem_info_vram_total")))
            .map(|(used, total)| Memory {
                used,
                total,
                clock_mhz: sensor("freq", "mclk", 1e6),
                temp_c: sensor("temp", "mem", 1000.0),
            });
        (gpu, vram)
    }
}

impl Sensors for Linux {
    fn read(&mut self, processes: bool) -> Reading {
        let cpu = Processor {
            load: self.load(),
            clock_mhz: self.cpu_clock(),
            temp_c: self.cpu_temp(),
            power_w: self.cpu_power(),
        };
        let (gpu, vram) = self.graphics();
        if self.disk_wait == 0 {
            self.disks = self.disks();
            self.disk_wait = DISK_EVERY;
        }
        self.disk_wait -= 1;
        if !processes {
            // Start afresh next time rather than averaging over the gap.
            self.process_ticks.clear();
            self.process_total = 0;
            self.processes.clear();
            self.process_wait = 0;
        } else {
            if self.process_wait == 0 {
                self.list_processes();
                // The first list only sets the starting point.
                self.process_wait = if self.processes.is_empty() { 1 } else { PROCESS_EVERY };
            }
            self.process_wait -= 1;
        }
        Reading {
            time: local_time(),
            cpu,
            ram: self.ram(),
            gpu,
            vram,
            disks: self.disks.clone(),
            network: self.network(),
            fans: self.fans(),
            uptime_secs: text(&self.root.join("proc/uptime"))
                .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
                .map(|seconds| seconds as u64),
            processes: self.processes.clone(),
        }
    }
}

/// (device, mount point) for each drive's filesystem, one entry per device.
fn disk_mounts(mounts: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let (Some(device), Some(target), Some(kind)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let image = matches!(kind, "squashfs" | "iso9660" | "erofs");
        if !device.starts_with("/dev/") || device.starts_with("/dev/loop") || image {
            continue;
        }
        if target.starts_with("/boot") {
            continue;
        }
        let target = target.replace("\\040", " ");
        match found.iter_mut().find(|(known, _)| known == device) {
            Some(entry) if target.len() < entry.1.len() => entry.1 = target,
            Some(_) => {}
            None => found.push((device.to_string(), target)),
        }
    }
    found
}

fn local_time() -> Option<LocalTime> {
    // SAFETY: both calls only write to the values passed to them, and `parts`
    // is only read after `localtime_r` succeeds.
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut parts) }.is_null() {
        return None;
    }
    Some(LocalTime {
        hour: parts.tm_hour as u8,
        minute: parts.tm_min as u8,
        weekday: parts.tm_wday as u8,
        day: parts.tm_mday as u8,
        month: parts.tm_mon as u8 + 1,
    })
}

/// (total, unused, free to ordinary programs) in bytes.
fn space(path: &Path) -> Option<(u64, u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` is a valid C string and `info` is only read after success.
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut info) } != 0 {
        return None;
    }
    let block = info.f_frsize as u64;
    Some((
        info.f_blocks as u64 * block,
        info.f_bfree as u64 * block,
        info.f_bavail as u64 * block,
    ))
}

/// (name, ticks used) from `/proc/<pid>/stat`.
fn parse_process_stat(text: &str) -> Option<(String, u64)> {
    // The name is in brackets and may itself contain spaces and brackets.
    let (start, end) = (text.find('(')?, text.rfind(')')?);
    let name = text.get(start + 1..end)?.to_string();
    let fields: Vec<&str> = text.get(end + 1..)?.split_whitespace().collect();
    let user: u64 = fields.get(11)?.parse().ok()?;
    let system: u64 = fields.get(12)?.parse().ok()?;
    Some((name, user + system))
}

/// (busy, total) from the first line of `/proc/stat`.
fn parse_proc_stat(text: &str) -> Option<(u64, u64)> {
    let mut fields = text.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // user nice system idle iowait irq softirq steal (guest time is already in user)
    let values: Vec<u64> = fields.take(8).filter_map(|v| v.parse().ok()).collect();
    if values.len() < 4 {
        return None;
    }
    let total: u64 = values.iter().sum();
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up `/proc` and `/sys`, removed when dropped.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("edgemon-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            Self(root)
        }

        fn put(&self, path: &str, content: &str) {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn proc_stat_splits_busy_from_idle() {
        let text = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n";
        assert_eq!(parse_proc_stat(text), Some((150, 1000)));
        assert_eq!(parse_proc_stat("intr 5"), None);
    }

    #[test]
    fn reads_the_bigger_card_and_the_cpu_sensors() {
        let fake = Fake::new("full");
        fake.put("proc/meminfo", "MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 750 kB\n");
        fake.put("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "4000000");
        fake.put("sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "5000000");
        fake.put("sys/class/hwmon/hwmon0/name", "k10temp");
        fake.put("sys/class/hwmon/hwmon0/temp1_label", "Tctl");
        fake.put("sys/class/hwmon/hwmon0/temp1_input", "50500");
        fake.put("sys/class/drm/card0/device/mem_info_vram_total", "500");
        let big = "sys/class/drm/card1/device";
        fake.put(&format!("{big}/mem_info_vram_total"), "16000");
        fake.put(&format!("{big}/mem_info_vram_used"), "4000");
        fake.put(&format!("{big}/gpu_busy_percent"), "42");
        for (file, value) in [
            ("temp1_label", "edge"),
            ("temp1_input", "39000"),
            ("temp3_label", "mem"),
            ("temp3_input", "44000"),
            ("freq1_label", "sclk"),
            ("freq1_input", "0"),
            ("freq2_label", "mclk"),
            ("freq2_input", "1258000000"),
            ("power1_average", "38000000"),
        ] {
            fake.put(&format!("{big}/hwmon/hwmon5/{file}"), value);
        }

        let reading = Linux::new(&fake.0).read(true);
        assert_eq!(reading.cpu.clock_mhz, Some(4500.0));
        assert_eq!(reading.cpu.temp_c, Some(50.5));
        assert_eq!(reading.cpu.power_w, None);
        assert_eq!(reading.ram.unwrap().percent(), 25.0);
        let gpu = reading.gpu.unwrap();
        assert_eq!((gpu.load, gpu.clock_mhz), (42.0, Some(0.0)));
        assert_eq!((gpu.temp_c, gpu.power_w), (Some(39.0), Some(38.0)));
        let vram = reading.vram.unwrap();
        assert_eq!((vram.percent(), vram.clock_mhz, vram.temp_c), (25.0, Some(1258.0), Some(44.0)));
    }

    #[test]
    fn power_needs_two_samples_and_a_counter_going_up() {
        let fake = Fake::new("power");
        let dir = "sys/class/hwmon/hwmon7";
        fake.put(&format!("{dir}/name"), "zenergy");
        fake.put(&format!("{dir}/energy9_label"), "Esocket0");
        fake.put(&format!("{dir}/energy9_input"), "1000000");
        let mut sensors = Linux::new(&fake.0);
        assert_eq!(sensors.cpu_power(), None);
        fake.put(&format!("{dir}/energy9_input"), "2000000");
        assert!(sensors.cpu_power().unwrap() > 0.0);
        fake.put(&format!("{dir}/energy9_input"), "5");
        assert_eq!(sensors.cpu_power(), None);
    }

    #[test]
    fn lists_each_drive_once_and_skips_boot() {
        let mounts = "composefs / overlay ro 0 0\n\
            /dev/nvme0n1p3 /var/home btrfs rw 0 0\n\
            /dev/nvme0n1p3 /var btrfs rw 0 0\n\
            /dev/nvme0n1p2 /boot ext4 rw 0 0\n\
            /dev/loop1 /snap squashfs ro 0 0\n\
            cloud.fs /var/home/user/CloudDrive fuse rw 0 0\n";
        assert_eq!(disk_mounts(mounts), [("/dev/nvme0n1p3".to_string(), "/var".to_string())]);
    }

    #[test]
    fn network_and_processes_are_rates_between_two_reads() {
        let fake = Fake::new("rates");
        let put = |received: &str, total: &str, used: &str| {
            fake.put("sys/class/net/eno1/device/x", "");
            fake.put("sys/class/net/eno1/statistics/rx_bytes", received);
            fake.put("sys/class/net/eno1/statistics/tx_bytes", "5");
            fake.put("sys/class/net/tailscale0/statistics/rx_bytes", "999999");
            fake.put("proc/stat", &format!("cpu {total} 0 0 0 0 0 0 0"));
            fake.put("proc/42/stat", &format!("42 (my (game)) S 1 1 1 0 0 0 0 0 0 0 {used} 0 0"));
        };
        put("100", "1000", "10");
        let mut sensors = Linux::new(&fake.0);
        assert_eq!(sensors.network(), Some(Network::default()));
        fake.put("proc/43/stat", "43 (my (game)) S 1 1 1 0 0 0 0 0 0 0 0 0 0");
        sensors.list_processes();
        assert!(sensors.processes.is_empty());
        put("1100", "2000", "260");
        fake.put("proc/43/stat", "43 (my (game)) S 1 1 1 0 0 0 0 0 0 0 100 0 0");
        let network = sensors.network().unwrap();
        assert!(network.down > 0.0 && network.up == 0.0);
        sensors.list_processes();
        assert_eq!(sensors.processes, [Process { name: "my (game)".into(), cpu: 35.0 }]);
    }

    #[test]
    fn empty_fan_headers_are_left_out_until_they_turn() {
        let fake = Fake::new("fans");
        let put = |file: &str, value: &str| fake.put(&format!("sys/class/hwmon/{file}"), value);
        put("hwmon0/name", "amdgpu");
        put("hwmon0/fan1_input", "0");
        put("hwmon1/name", "nct6799");
        put("hwmon1/fan1_input", "0");
        put("hwmon1/fan2_input", "750");
        let mut sensors = Linux::new(&fake.0);
        let names = |fans: Vec<Fan>| fans.into_iter().map(|f| (f.name, f.rpm)).collect::<Vec<_>>();
        assert_eq!(names(sensors.fans()), [("GPU".into(), 0), ("Fan 2".into(), 750)]);
        put("hwmon1/fan2_input", "0");
        assert_eq!(names(sensors.fans()), [("GPU".into(), 0), ("Fan 2".into(), 0)]);
    }

    #[test]
    fn a_machine_without_sensors_gives_none() {
        let reading = Linux::new(Fake::new("empty").0.clone()).read(true);
        assert_eq!(reading, Reading { time: reading.time, ..Reading::default() });
    }
}
