//! Readings on macOS. So far the processor only: load from `sysinfo`, and
//! temperature, clock speed and power from `macmon` (Apple Silicon, no sudo).

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use sysinfo::System;

use crate::sensors::{Processor, Reading, Sensors};

/// What only the chip itself can tell us.
#[derive(Debug, Clone, Copy, Default)]
struct Chip {
    temp_c: Option<f32>,
    clock_mhz: Option<f32>,
    power_w: Option<f32>,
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
                // Zero means "not reported", not a real reading.
                let real = |value: f32| (value > 0.0).then_some(value);
                let fastest = metrics.cpu_tiers.iter().map(|tier| tier.freq_mhz).max();
                let chip = Chip {
                    temp_c: metrics.temp.cpu_temp_avg.and_then(real),
                    clock_mhz: fastest.and_then(|mhz| real(mhz as f32)),
                    power_w: real(metrics.cpu_power),
                };
                if answer.send(chip).is_err() {
                    break;
                }
            }
        });
        Self { ask, answers }
    }
}

pub struct Mac {
    /// `None` if macOS refused; the processor then shows without a load.
    system: Option<System>,
    sampler: Sampler,
    chip: Option<Chip>,
}

impl Mac {
    pub fn new() -> Self {
        Self { system: System::new().ok(), sampler: Sampler::start(), chip: None }
    }

    /// The newest answer so far, and a request for the next one. Nothing is
    /// asked while nothing calls, so a hidden strip reads nothing.
    fn chip(&mut self) -> Chip {
        if let Some(newest) = self.sampler.answers.try_iter().last() {
            self.chip = Some(newest);
        }
        let _ = self.sampler.ask.send(());
        if self.chip.is_none() {
            // Only until the first answer, so the strip does not start blank.
            self.chip = self.sampler.answers.recv_timeout(Duration::from_secs(1)).ok();
        }
        self.chip.unwrap_or_default()
    }
}

impl Default for Mac {
    fn default() -> Self {
        Self::new()
    }
}

impl Sensors for Mac {
    fn read(&mut self, _processes: bool) -> Reading {
        let load = self.system.as_mut().map_or(0.0, |system| {
            system.refresh_cpu_usage();
            system.global_cpu_usage()
        });
        let chip = self.chip();
        Reading {
            cpu: Processor {
                load,
                clock_mhz: chip.clock_mhz,
                temp_c: chip.temp_c,
                power_w: chip.power_w,
            },
            ..Reading::default()
        }
    }
}
