//! Phase 0 has one live number, total CPU load, so the gauge has something real
//! to move. Phase 1 replaces this with the full sensor interface.

pub trait CpuSource: Send {
    /// Total load, 0 to 100, since the previous call.
    fn percent(&mut self) -> f32;
}

/// A slow wave, for previewing without real readings.
#[derive(Default)]
pub struct Mock {
    step: f32,
}

impl CpuSource for Mock {
    fn percent(&mut self) -> f32 {
        self.step += 0.35;
        50.0 + 45.0 * self.step.sin()
    }
}

/// Reads `/proc/stat`, the kernel's running totals of busy and idle time.
#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct ProcStat {
    previous: (u64, u64),
}

#[cfg(target_os = "linux")]
impl CpuSource for ProcStat {
    fn percent(&mut self) -> f32 {
        let Some((busy, total)) = std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| parse_proc_stat(&text))
        else {
            return 0.0;
        };
        let (old_busy, old_total) = std::mem::replace(&mut self.previous, (busy, total));
        let span = total.saturating_sub(old_total);
        if span == 0 {
            return 0.0;
        }
        100.0 * busy.saturating_sub(old_busy) as f32 / span as f32
    }
}

/// (busy, total) from the first line of `/proc/stat`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

pub fn source(mock: bool) -> Box<dyn CpuSource> {
    #[cfg(target_os = "linux")]
    if !mock {
        let mut real = ProcStat::default();
        real.percent(); // first call only sets the starting point
        return Box::new(real);
    }
    let _ = mock;
    Box::new(Mock::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat_splits_busy_from_idle() {
        let text = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n";
        assert_eq!(parse_proc_stat(text), Some((150, 1000)));
        assert_eq!(parse_proc_stat("intr 5"), None);
    }
}
