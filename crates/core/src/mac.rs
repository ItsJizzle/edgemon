//! Readings on macOS, none of them needing sudo: load, memory and network from
//! `sysinfo`; temperatures, clocks, power and any fans from `macmon` (Apple
//! Silicon); processes from `ps`. Memory is shared with the graphics, so there
//! is no VRAM, and Macs do not report memory or drive temperatures here.

use std::collections::HashMap;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use sysinfo::{Networks, System};

use crate::sensors::{
    local_time, Disk, Fan, Memory, Network, Process, Processor, Reading, Sensors,
};

/// Disks and processes change slowly, so they are read less often.
const DISK_EVERY: u32 = 10;
/// Use per process is an average, so it needs time between samples: a short
/// first wait to get a list up, then longer ones. Both sit just under a whole
/// number of the strip's one-second ticks.
const FIRST_LIST: Duration = Duration::from_millis(900);
const PROCESS_EVERY: Duration = Duration::from_millis(2900);
const TOP: usize = 4;
/// As long as Linux process names get, so the list fits its card.
const NAME_LENGTH: usize = 15;

/// What only the chip itself can tell us.
#[derive(Debug, Clone, Default)]
struct Chip {
    cpu_temp: Option<f32>,
    cpu_mhz: f32,
    cpu_watts: f32,
    gpu_load: f32,
    gpu_temp: Option<f32>,
    gpu_mhz: f32,
    gpu_watts: f32,
    fans: Vec<Fan>,
}

/// `macmon` reads the chip on a thread of its own: its handles cannot move
/// between threads, and a slow reading must not stall the strip.
struct Sampler {
    ask: Sender<()>,
    answers: Receiver<Chip>,
}

impl Sampler {
    fn start() -> Self {
        let (ask, asked) = channel::<()>();
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            let mut sampler = match macmon::Sampler::new() {
                Ok(sampler) => sampler,
                Err(error) => {
                    return eprintln!("edgemon: no temperature or power readings: {error}");
                }
            };
            while asked.recv().is_ok() {
                let Ok(metrics) = sampler.get_metrics_now() else {
                    continue;
                };
                // A temperature of zero means "not reported".
                let real = |value: f32| (value > 0.0).then_some(value);
                let fastest = metrics.cpu_tiers.iter().map(|tier| tier.freq_mhz).max();
                let chip = Chip {
                    cpu_temp: metrics.temp.cpu_temp_avg.and_then(real),
                    cpu_mhz: fastest.unwrap_or(0) as f32,
                    cpu_watts: metrics.cpu_power,
                    gpu_load: 100.0 * metrics.gpu_active_ratio,
                    gpu_temp: metrics.temp.gpu_temp_avg.and_then(real),
                    gpu_mhz: metrics.gpu_freq_mhz as f32,
                    gpu_watts: metrics.gpu_power,
                    fans: metrics
                        .fans
                        .iter()
                        .map(|fan| Fan { name: fan_name(&fan.name), rpm: fan.rpm })
                        .collect(),
                };
                if answer.send(chip).is_err() {
                    break;
                }
            }
        });
        Self { ask, answers }
    }
}

/// `macmon` numbers fans from `fan0`; people count from 1.
fn fan_name(raw: &str) -> String {
    match raw.strip_prefix("fan").and_then(|number| number.parse::<u32>().ok()) {
        Some(number) => format!("Fan {}", number + 1),
        None => raw.to_string(),
    }
}

pub struct Mac {
    /// `None` if macOS refused; load and memory are then left out.
    system: Option<System>,
    sampler: Sampler,
    chip: Option<Chip>,
    disks: Vec<Disk>,
    disk_wait: u32,
    networks: Option<Networks>,
    network_at: Instant,
    /// CPU seconds each process had used, and when that was looked at. Only
    /// kept while processes are wanted, so each list starts afresh.
    process_times: Option<(HashMap<u32, f64>, Instant)>,
    processes: Vec<Process>,
}

impl Mac {
    pub fn new() -> Self {
        Self {
            system: System::new().ok(),
            sampler: Sampler::start(),
            chip: None,
            disks: Vec::new(),
            disk_wait: 0,
            networks: Networks::new_with_refreshed_list().ok(),
            network_at: Instant::now(),
            process_times: None,
            processes: Vec::new(),
        }
    }

    /// The newest answer so far, and a request for the next one. Nothing is
    /// asked while nothing calls, so a hidden strip reads nothing.
    fn chip(&mut self) -> Option<Chip> {
        if let Some(newest) = self.sampler.answers.try_iter().last() {
            self.chip = Some(newest);
        }
        let _ = self.sampler.ask.send(());
        if self.chip.is_none() {
            // Only until the first answer, so the strip does not start blank.
            self.chip = self.sampler.answers.recv_timeout(Duration::from_secs(1)).ok();
        }
        self.chip.clone()
    }

    fn network(&mut self) -> Option<Network> {
        let networks = self.networks.as_mut()?;
        networks.refresh(true);
        let at = Instant::now();
        let seconds = at.duration_since(self.network_at).as_secs_f64().max(0.001);
        self.network_at = at;
        // Real adapters (Wi-Fi, Ethernet) are the `en` ones. Counting VPN
        // tunnels as well would count their traffic twice.
        let (down, up) = networks
            .iter()
            .filter(|(name, _)| name.to_string_lossy().starts_with("en"))
            .fold((0, 0), |(down, up), (_, data)| {
                (down + data.received(), up + data.transmitted())
            });
        Some(Network { down: down as f64 / seconds, up: up as f64 / seconds })
    }

    fn list_processes(&mut self) {
        if let Some((_, then)) = &self.process_times {
            let wait = if self.processes.is_empty() { FIRST_LIST } else { PROCESS_EVERY };
            if then.elapsed() < wait {
                return;
            }
        }
        // `ps` may look at every process. This app by itself sees only the
        // user's own, which would leave out the likes of `WindowServer`.
        let Ok(output) = Command::new("/bin/ps").args(["-Aceo", "pid=,time=,comm="]).output()
        else {
            return;
        };
        let now = Instant::now();
        let text = String::from_utf8_lossy(&output.stdout);
        let listed = parse_ps(&text);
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
                *busy.entry(program(name)).or_default() += (100.0 * spent / span) as f32;
            }
        }
        let mut busy: Vec<Process> =
            busy.into_iter().map(|(name, cpu)| Process { name, cpu }).collect();
        busy.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
        busy.truncate(TOP);
        self.processes = busy;
    }
}

/// (pid, CPU seconds, name) from lines such as `  902 218:00.58 Some App`.
fn parse_ps(text: &str) -> Vec<(u32, f64, &str)> {
    text.lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(' ')?;
            let (time, name) = rest.trim_start().split_once(' ')?;
            let (minutes, seconds) = time.split_once(':')?;
            let used = minutes.parse::<f64>().ok()? * 60.0 + seconds.parse::<f64>().ok()?;
            Some((pid.parse().ok()?, used, name.trim()))
        })
        .collect()
}

/// "Some Browser Helper (Renderer)" counts towards "Some Browser".
fn program(process: &str) -> String {
    let whole = process.split(" Helper").next().unwrap_or(process);
    whole.chars().take(NAME_LENGTH).collect()
}

/// The space on the startup drive. Its volumes share one pool, so `/` speaks
/// for all of them.
fn startup_disk() -> Option<Disk> {
    // SAFETY: the path is a valid C string and `info` is only read after success.
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c"/".as_ptr(), &mut info) } != 0 {
        return None;
    }
    let block = u64::from(info.f_bsize);
    Some(Disk {
        used: info.f_blocks.saturating_sub(info.f_bfree) * block,
        free: info.f_bavail * block,
        total: info.f_blocks * block,
        temp_c: None,
    })
}

impl Default for Mac {
    fn default() -> Self {
        Self::new()
    }
}

impl Sensors for Mac {
    fn read(&mut self, processes: bool) -> Reading {
        let (load, ram) = self.system.as_mut().map_or((0.0, None), |system| {
            system.refresh_cpu_usage();
            system.refresh_memory();
            let ram = Memory {
                used: system.used_memory(),
                total: system.total_memory(),
                clock_mhz: None,
                temp_c: None,
            };
            (system.global_cpu_usage(), (ram.total > 0).then_some(ram))
        });
        let chip = self.chip();
        let cpu = Processor {
            load,
            clock_mhz: chip.as_ref().map(|c| c.cpu_mhz),
            temp_c: chip.as_ref().and_then(|c| c.cpu_temp),
            power_w: chip.as_ref().map(|c| c.cpu_watts),
        };
        let gpu = chip.as_ref().map(|c| Processor {
            load: c.gpu_load,
            clock_mhz: Some(c.gpu_mhz),
            temp_c: c.gpu_temp,
            power_w: Some(c.gpu_watts),
        });
        if self.disk_wait == 0 {
            self.disks = startup_disk().into_iter().collect();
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
            ram,
            gpu,
            vram: None,
            disks: self.disks.clone(),
            network: self.network(),
            fans: chip.map(|c| c.fans).unwrap_or_default(),
            uptime_secs: System::uptime().ok(),
            processes: self.processes.clone(),
            apps: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_count_towards_their_program() {
        assert_eq!(program("Brave Browser Helper (Renderer)"), "Brave Browser");
        assert_eq!(program("com.apple.WebKit.WebContent"), "com.apple.WebKi");
        assert_eq!(program("Finder"), "Finder");
    }

    #[test]
    fn fans_are_counted_from_one() {
        assert_eq!(fan_name("fan0"), "Fan 1");
        assert_eq!(fan_name("fan1"), "Fan 2");
        assert_eq!(fan_name("Exhaust"), "Exhaust");
    }

    #[test]
    fn reads_what_ps_prints() {
        let text = "  902 218:00.58 Some App Helper\n 1153   0:01.50 top\nnonsense\n";
        assert_eq!(parse_ps(text), [(902, 13080.58, "Some App Helper"), (1153, 1.5, "top")]);
    }

    #[test]
    fn this_mac_gives_sensible_readings() {
        let mut mac = Mac::new();
        mac.read(true);
        std::thread::sleep(Duration::from_secs(1));
        let reading = mac.read(true);
        let ram = reading.ram.expect("memory");
        assert!(ram.used > 0 && ram.used <= ram.total);
        let disk = &reading.disks[0];
        assert!(disk.used > 0 && disk.used + disk.free <= disk.total);
        assert!(reading.time.is_some() && reading.uptime_secs.is_some_and(|s| s > 0));
        assert!((0.0..=100.0).contains(&reading.cpu.load));
        assert!(!reading.processes.is_empty() && reading.processes.len() <= TOP);
    }
}
