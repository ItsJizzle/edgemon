//! Linux readings from `/proc` and `/sys`. Nothing here needs root.
//!
//! CPU power comes from the zenergy driver (Bazzite has it). The kernel's other
//! counter, RAPL, is readable by root only, so it is not used.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::sensors::{Memory, Processor, Reading, Sensors};

pub struct Linux {
    root: PathBuf,
    busy_total: (u64, u64),
    /// File holding the whole CPU's energy counter, in microjoules.
    energy_file: Option<PathBuf>,
    energy: Option<(u64, Instant)>,
    cpu_hwmon: Option<PathBuf>,
    /// Device folder of the graphics card with the most memory.
    gpu: Option<PathBuf>,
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
        Self { root, busy_total: (0, 0), energy_file, energy: None, cpu_hwmon, gpu }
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
        Some(Memory { used, total, clock_mhz: None, temp_c: None })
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
    fn read(&mut self) -> Reading {
        let cpu = Processor {
            load: self.load(),
            clock_mhz: self.cpu_clock(),
            temp_c: self.cpu_temp(),
            power_w: self.cpu_power(),
        };
        let (gpu, vram) = self.graphics();
        Reading { cpu, ram: self.ram(), gpu, vram }
    }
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

        let reading = Linux::new(&fake.0).read();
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
    fn a_machine_without_sensors_gives_none() {
        let reading = Linux::new(Fake::new("empty").0.clone()).read();
        assert_eq!(reading, Reading::default());
    }
}
