//! Live readings. A sensor this machine does not have is `None`, and the strip
//! leaves it out. Linux only for now; Windows and macOS get their own readers.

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

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub cpu: Processor,
    pub ram: Option<Memory>,
    pub gpu: Option<Processor>,
    pub vram: Option<Memory>,
}

pub trait Sensors: Send {
    /// Load and power are averages since the previous call.
    fn read(&mut self) -> Reading;
}

/// A slow wave, for previewing without real readings.
#[derive(Default)]
pub struct Mock {
    step: f32,
}

impl Sensors for Mock {
    fn read(&mut self) -> Reading {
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
            cpu: processor(wave(0.0)),
            ram: Some(memory(wave(1.5), 32)),
            gpu: Some(processor(wave(3.0))),
            vram: Some(Memory {
                clock_mhz: Some(2500.0),
                temp_c: Some(62.0),
                ..memory(wave(4.5), 16)
            }),
        }
    }
}

pub fn source(mock: bool) -> Box<dyn Sensors> {
    #[cfg(target_os = "linux")]
    if !mock {
        let mut real = crate::linux::Linux::new("/");
        real.read(); // first call only sets the starting point
        return Box::new(real);
    }
    let _ = mock;
    Box::new(Mock::default())
}
