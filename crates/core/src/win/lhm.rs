//! Readings from LibreHardwareMonitor, if the user runs it. Windows tells an
//! ordinary program nothing about the processor's temperature or the
//! motherboard's fans; that takes a hardware driver. LibreHardwareMonitor has
//! one, and its "remote web server" shares what it reads with programs on this
//! computer. EdgeMon only ever asks 127.0.0.1, and only reads.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::sensors::Fan;

/// LibreHardwareMonitor's usual port. `EDGEMON_LHM` names another address.
const ADDRESS: &str = "http://127.0.0.1:8085";
/// While it answers it is asked this often; while it does not, this often.
const EVERY: Duration = Duration::from_millis(1900);
const RETRY: Duration = Duration::from_secs(20);

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Board {
    pub cpu_temp: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub gpu_watts: Option<f32>,
    /// Motherboard fans and pumps that are turning, or have been.
    pub fans: Vec<Fan>,
}

/// Asks on a thread of its own, so a slow answer never stalls the strip.
pub struct Monitor {
    ask: Sender<()>,
    answers: Receiver<Option<Board>>,
    latest: Board,
}

impl Monitor {
    pub fn start() -> Self {
        let (ask, asked) = channel::<()>();
        let (answer, answers) = channel();
        let address = std::env::var("EDGEMON_LHM").unwrap_or_else(|_| ADDRESS.into());
        std::thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .max_redirects(0)
                // Straight to this computer, whatever proxy Windows has set.
                .proxy(None)
                .timeout_global(Some(Duration::from_secs(3)))
                .build()
                .into();
            let url = format!("{address}/data.json");
            let mut next = Instant::now();
            let mut spun = Vec::new();
            let mut answering = false;
            while asked.recv().is_ok() {
                // Several asks may have piled up while waiting.
                while asked.try_recv().is_ok() {}
                if Instant::now() < next {
                    continue;
                }
                let board = fetch(&agent, &url).map(|data| parse(&data, &mut spun));
                next = Instant::now() + if board.is_ok() { EVERY } else { RETRY };
                if board.is_ok() != answering {
                    answering = board.is_ok();
                    match &board {
                        Ok(_) => println!("edgemon: reading LibreHardwareMonitor"),
                        Err(error) => {
                            println!("edgemon: LibreHardwareMonitor stopped answering: {error}")
                        }
                    }
                }
                if answer.send(board.ok()).is_err() {
                    break;
                }
            }
        });
        Self { ask, answers, latest: Board::default() }
    }

    /// The newest answer, and a request for the next. Everything is empty while
    /// LibreHardwareMonitor is not there.
    pub fn read(&mut self) -> Board {
        if let Some(newest) = self.answers.try_iter().last() {
            self.latest = newest.unwrap_or_default();
        }
        let _ = self.ask.send(());
        self.latest.clone()
    }

    /// For a single look: wait for the answer.
    pub fn read_now(&mut self) -> Board {
        let _ = self.ask.send(());
        if let Ok(answer) = self.answers.recv_timeout(Duration::from_secs(5)) {
            self.latest = answer.unwrap_or_default();
        }
        self.latest.clone()
    }
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<Value, String> {
    let mut response = agent.get(url).call().map_err(|error| error.to_string())?;
    let text = response
        .body_mut()
        .with_config()
        .limit(8 << 20)
        .read_to_string()
        .map_err(|error| error.to_string())?;
    // It writes a sensor with no reading as NaN, which JSON does not allow.
    let text = text.replace(":NaN", ":null").replace(":-Infinity", ":null");
    let text = text.replace(":Infinity", ":null");
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

/// One sensor out of the tree.
struct Sensor {
    id: String,
    kind: String,
    name: String,
    value: f32,
}

/// The number at the start of `45,3 °C`, whichever decimal mark the computer uses.
fn number(value: &Value) -> Option<f32> {
    let number = match value {
        Value::Number(number) => number.as_f64()? as f32,
        Value::String(text) => {
            let start: String = text
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
                .collect();
            start.replace(',', ".").parse().ok()?
        }
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn collect(node: &Value, found: &mut Vec<Sensor>) {
    if let (Some(id), Some(kind)) = (node["SensorId"].as_str(), node["Type"].as_str()) {
        // The raw figure where there is one; the worded one otherwise.
        if let Some(value) = number(&node["RawValue"]).or_else(|| number(&node["Value"])) {
            let name = node["Text"].as_str().unwrap_or_default().to_string();
            found.push(Sensor { id: id.into(), kind: kind.into(), name, value });
        }
    }
    for child in node["Children"].as_array().into_iter().flatten() {
        collect(child, found);
    }
}

/// The first of these names there is, else the highest of the rest.
fn pick(sensors: &[&Sensor], preferred: &[&str]) -> Option<f32> {
    preferred
        .iter()
        .find_map(|name| sensors.iter().find(|s| s.name == *name))
        .map(|s| s.value)
        .or_else(|| sensors.iter().map(|s| s.value).reduce(f32::max))
}

fn parse(data: &Value, spun: &mut Vec<String>) -> Board {
    let mut sensors = Vec::new();
    collect(data, &mut sensors);
    let of = |prefix: &[&str], kind: &str| -> Vec<&Sensor> {
        sensors
            .iter()
            .filter(|s| s.kind == kind && prefix.iter().any(|p| s.id.starts_with(p)))
            // How far off the limit it is, not a temperature.
            .filter(|s| !s.name.contains("Distance"))
            .collect()
    };
    let cpu: &[&str] = &["/intelcpu/", "/amdcpu/"];
    let gpu: &[&str] = &["/gpu-"];
    let cpu_temp = pick(
        &of(cpu, "Temperature"),
        &["CPU Package", "Core (Tctl/Tdie)", "Core (Tdie)", "Core (Tctl)", "Core Average"],
    );
    let package = |sensors: Vec<&Sensor>| {
        sensors
            .iter()
            .find(|s| s.name == "CPU Package" || s.name == "Package" || s.name == "GPU Package")
            .map(|s| s.value)
    };

    let mut fans = Vec::new();
    for fan in sensors.iter().filter(|s| s.kind == "Fan" && !s.id.starts_with("/gpu-")) {
        // A header with nothing plugged in reads 0 for ever, so it is left out
        // until it turns. One that stops later stays, showing 0.
        if fan.value >= 1.0 {
            if !spun.contains(&fan.id) {
                spun.push(fan.id.clone());
            }
        } else if !spun.contains(&fan.id) {
            continue;
        }
        fans.push(Fan { name: fan.name.replace('#', ""), rpm: fan.value.round() as u32 });
    }

    // A temperature of zero means "not reported".
    let real = |value: Option<f32>| value.filter(|v| *v > 0.0);
    Board {
        cpu_temp: real(cpu_temp),
        cpu_watts: real(package(of(cpu, "Power"))),
        gpu_temp: real(pick(&of(gpu, "Temperature"), &["GPU Core"])),
        gpu_watts: real(package(of(gpu, "Power"))),
        fans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sensor(id: &str, kind: &str, name: &str, value: &str) -> Value {
        json!({ "SensorId": id, "Type": kind, "Text": name, "Value": value, "Children": [] })
    }

    #[test]
    fn picks_the_readings_out_of_the_tree() {
        let data = json!({ "Text": "Sensor", "Children": [{ "Text": "PC", "Children": [
            sensor("/amdcpu/0/temperature/0", "Temperature", "Core (Tctl/Tdie)", "61,5 °C"),
            sensor("/amdcpu/0/temperature/1", "Temperature", "CCD1 (Tdie)", "70,0 °C"),
            sensor("/amdcpu/0/power/0", "Power", "Package", "88.2 W"),
            sensor("/gpu-nvidia/0/temperature/0", "Temperature", "GPU Core", "48.0 °C"),
            sensor("/gpu-nvidia/0/fan/0", "Fan", "GPU Fan", "900 RPM"),
            sensor("/lpc/nct6798d/0/fan/0", "Fan", "Fan #1", "1200 RPM"),
            sensor("/lpc/nct6798d/0/fan/1", "Fan", "Fan #2", "0 RPM"),
        ]}]});
        let mut spun = Vec::new();
        let board = parse(&data, &mut spun);
        assert_eq!(board.cpu_temp, Some(61.5));
        assert_eq!(board.cpu_watts, Some(88.2));
        assert_eq!(board.gpu_temp, Some(48.0));
        assert_eq!(board.fans, [Fan { name: "Fan 1".into(), rpm: 1200 }]);
    }

    #[test]
    fn prefers_the_raw_figure_and_copes_with_junk() {
        let data = json!({ "Children": [
            { "SensorId": "/intelcpu/0/temperature/0", "Type": "Temperature",
              "Text": "Core Max", "Value": "-", "RawValue": 55.25 },
            { "SensorId": "/intelcpu/0/temperature/1", "Type": "Temperature",
              "Text": "CPU Core #1 Distance to TjMax", "Value": "90 °C" },
            sensor("/intelcpu/0/power/0", "Power", "CPU Package", "-"),
        ]});
        let board = parse(&data, &mut Vec::new());
        assert_eq!(board.cpu_temp, Some(55.25));
        assert_eq!(board.cpu_watts, None);
        assert_eq!(parse(&json!({}), &mut Vec::new()), Board::default());
    }
}
