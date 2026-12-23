//! Live readings. A sensor this machine does not have is `None`, and the strip
//! leaves it out. `linux.rs`, `mac.rs` and `win/` do the reading.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Processor {
    /// Busy share, 0 to 100.
    pub load: f32,
    pub clock_mhz: Option<f32>,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
    pub clock_mhz: Option<f32>,
    pub temp_c: Option<f32>,
}

impl Memory {
    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        100.0 * self.used as f32 / self.total as f32
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Disk {
    pub used: u64,
    /// Space still free for ordinary programs.
    pub free: u64,
    pub total: u64,
    pub temp_c: Option<f32>,
}

impl Disk {
    /// Share full, worked out the way `df` does it.
    pub fn percent(&self) -> f32 {
        if self.used + self.free == 0 {
            return 0.0;
        }
        100.0 * self.used as f32 / (self.used + self.free) as f32
    }
}

/// Bytes a second, all wired and wireless adapters together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Network {
    pub down: f64,
    pub up: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fan {
    pub name: String,
    pub rpm: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub name: String,
    /// Share of the whole processor, 0 to 100.
    pub cpu: f32,
}

/// The time on the wall, for the clock card.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LocalTime {
    pub hour: u8,
    pub minute: u8,
    /// 0 is Sunday.
    pub weekday: u8,
    pub day: u8,
    /// 1 to 12.
    pub month: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub time: Option<LocalTime>,
    pub cpu: Processor,
    pub ram: Option<Memory>,
    pub gpu: Option<Processor>,
    pub vram: Option<Memory>,
    pub disks: Vec<Disk>,
    pub network: Option<Network>,
    pub fans: Vec<Fan>,
    pub uptime_secs: Option<u64>,
    /// Busiest first. Only read when asked for.
    pub processes: Vec<Process>,
    /// The apps to switch between, filled in by the app itself (Mac only).
    pub apps: Vec<RunningApp>,
}

/// An app that can be brought forward.
#[derive(Clone, PartialEq)]
pub struct RunningApp {
    pub pid: u32,
    pub name: String,
    /// It is the one in front.
    pub active: bool,
    pub icon: Option<crate::media::Art>,
}

// Not the icon's thousands of bytes.
impl std::fmt::Debug for RunningApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.pid, self.name, self.active)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn local_time() -> Option<LocalTime> {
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

pub trait Sensors: Send {
    /// Load, power, network and process use are averages since the previous
    /// call. Listing processes costs more, so it is only done when wanted.
    fn read(&mut self, processes: bool) -> Reading;
}

/// A slow wave, for previewing without real readings.
#[derive(Default)]
pub struct Mock {
    step: f32,
}

impl Sensors for Mock {
    fn read(&mut self, processes: bool) -> Reading {
        self.step += 0.35;
        let wave = |offset: f32| 0.5 + 0.45 * (self.step + offset).sin();
        let processor = |share: f32| Processor {
            load: 100.0 * share,
            clock_mhz: Some(2000.0 + 3000.0 * share),
            temp_c: Some(40.0 + 40.0 * share),
            power_w: Some(30.0 + 200.0 * share),
        };
        let memory = |share: f32, gib: u64| Memory {
            used: (share * (gib << 30) as f32) as u64,
            total: gib << 30,
            clock_mhz: None,
            temp_c: None,
        };
        Reading {
            time: Some(LocalTime { hour: 14, minute: 5, weekday: 1, day: 14, month: 12 }),
            cpu: processor(wave(0.0)),
            ram: Some(memory(wave(1.5), 32)),
            gpu: Some(processor(wave(3.0))),
            vram: Some(Memory {
                clock_mhz: Some(2500.0),
                temp_c: Some(62.0),
                ..memory(wave(4.5), 16)
            }),
            disks: vec![Disk {
                used: 400 << 30,
                free: 1500 << 30,
                total: 1900 << 30,
                temp_c: Some(40.0),
            }],
            network: Some(Network { down: 2e6 * wave(0.5) as f64, up: 1e6 * wave(2.0) as f64 }),
            fans: vec![Fan { name: "GPU".into(), rpm: (1500.0 * wave(3.0)) as u32 }],
            uptime_secs: Some(90_061),
            processes: if processes {
                [("game", 40.0), ("obs", 12.0), ("firefox", 3.0)]
                    .map(|(name, cpu)| Process { name: name.into(), cpu })
                    .to_vec()
            } else {
                Vec::new()
            },
            apps: mock_apps(),
        }
    }
}

/// Made-up apps with plain coloured squares for icons.
fn mock_apps() -> Vec<RunningApp> {
    static ICONS: std::sync::OnceLock<Vec<crate::media::Art>> = std::sync::OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        [[70, 140, 240], [240, 140, 60], [90, 200, 120], [200, 90, 200], [230, 200, 70]]
            .iter()
            .enumerate()
            .map(|(at, &[r, g, b])| crate::media::Art {
                id: (1 << 62) + at as u64,
                width: 16,
                height: 16,
                pixels: std::sync::Arc::new([r, g, b, 255].repeat(256)),
            })
            .collect()
    });
    ["Browser", "Mail", "Editor", "Music", "Notes"]
        .iter()
        .zip(icons)
        .enumerate()
        .map(|(at, (name, icon))| RunningApp {
            pid: 100 + at as u32,
            name: (*name).into(),
            active: at == 2,
            icon: Some(icon.clone()),
        })
        .collect()
}

pub fn source(mock: bool) -> Box<dyn Sensors> {
    #[cfg(target_os = "linux")]
    if !mock {
        let mut real = crate::linux::Linux::new("/");
        real.read(true); // first call only sets the starting point
        return Box::new(real);
    }
    #[cfg(target_os = "macos")]
    if !mock {
        let mut real = crate::mac::Mac::new();
        real.read(true);
        return Box::new(real);
    }
    #[cfg(windows)]
    if !mock {
        let mut real = crate::win::Win::new();
        real.read(true);
        return Box::new(real);
    }
    let _ = mock;
    Box::new(Mock::default())
}
