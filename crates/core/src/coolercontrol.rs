//! Fan control through CoolerControl on this computer. EdgeMon never sets a fan
//! speed: it lists the Modes the user saved there and switches between them.
//! "Boost" is the Mode of that name, with a button of its own; afterwards the
//! Mode that was on before comes back.
//!
//! If EdgeMon is killed during a boost, a systemd timer it set beforehand runs
//! `edgemon --fan-restore` and puts the Mode back.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config::Config;
pub use crate::fans::FanState;
use crate::fans::{next_mode, FanMode, Fans, Rule};

pub const ADDRESS: &str = "http://127.0.0.1:11987";
const BOOST: &str = "Boost";
/// Preferred if there is no record of the Mode that was on before.
const STANDARD: &str = "Standard";
const TIMER: &str = "edgemon-fan-restore";
/// While the automatic rule holds a boost, the safety timer is kept this far ahead.
const LEASE: Duration = Duration::from_secs(180);
const RULE_HOLD: Duration = Duration::from_secs(60);
/// How often the Modes are read again while the strip shows, and how often an
/// unanswering CoolerControl is tried.
const REFRESH: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(30);

/// The token the user made in CoolerControl. No file means no fan control.
fn token_file(variant: &str) -> Option<PathBuf> {
    Some(Config::path(variant)?.with_file_name("coolercontrol-token"))
}

/// Says a boost is on, and which Mode to go back to.
fn marker_file(variant: &str) -> Option<PathBuf> {
    Some(Config::path(variant)?.with_file_name("fan-boost"))
}

#[derive(Deserialize)]
struct Modes {
    modes: Vec<FanMode>,
}

#[derive(Deserialize)]
struct Active {
    current_mode_uid: Option<String>,
}

struct Client {
    address: String,
    token: String,
    agent: ureq::Agent,
}

impl Client {
    fn new(address: &str, token: String) -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            // Straight to this computer, whatever proxy the desktop has set.
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .into();
        Self { address: address.into(), token, agent }
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let url = format!("{}{path}", self.address);
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", self.bearer())
            .call()
            .map_err(|error| error.to_string())?;
        let text = response.body_mut().read_to_string().map_err(|error| error.to_string())?;
        serde_json::from_str(&text).map_err(|error| error.to_string())
    }

    fn modes(&self) -> Result<Vec<FanMode>, String> {
        Ok(self.get::<Modes>("/modes")?.modes)
    }

    fn active(&self) -> Result<Option<String>, String> {
        Ok(self.get::<Active>("/modes-active")?.current_mode_uid)
    }

    fn activate(&self, uid: &str) -> Result<(), String> {
        let url = format!("{}/modes-active/{uid}", self.address);
        self.agent
            .post(&url)
            .header("Authorization", self.bearer())
            .send_empty()
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

fn find<'a>(modes: &'a [FanMode], name: &str) -> Option<&'a str> {
    modes.iter().find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.uid.as_str())
}

/// Where to go after a boost when what was on before is not known: `Standard`,
/// or else the first Mode that is not Boost.
fn fallback(modes: &[FanMode]) -> Option<&str> {
    let boost = find(modes, BOOST);
    let other = modes.iter().map(|m| m.uid.as_str()).find(|uid| Some(*uid) != boost);
    find(modes, STANDARD).or(other)
}

/// Set the safety timer to fire in `after`, or cancel it.
fn systemd_timer(after: Option<Duration>) {
    let quiet = |command: &mut Command| {
        command.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    quiet(Command::new("systemctl").args(["--user", "stop", &format!("{TIMER}.timer")]));
    let Some(after) = after else { return };
    let Some(program) = crate::install::own_path() else { return };
    let set = quiet(Command::new("systemd-run").args([
        "--user",
        "--collect",
        &format!("--unit={TIMER}"),
        &format!("--on-active={}s", after.as_secs().max(1)),
        "--timer-property=AccuracySec=1s",
        &program.to_string_lossy(),
        "--fan-restore",
    ]));
    if !set {
        eprintln!("edgemon: could not set the fan safety timer");
    }
}

type Timer = Box<dyn FnMut(Option<Duration>) + Send>;

struct Driver {
    client: Client,
    marker: PathBuf,
    timer: Timer,
    fans: Fans,
    reading: Option<f32>,
    boosting: bool,
    /// When the safety timer will fire.
    leased: Option<Instant>,
    modes: Vec<FanMode>,
    active: Option<String>,
    /// The last Mode seen on that was not Boost.
    usual: Option<String>,
    refused: bool,
    checked: Instant,
    /// So a failure that repeats every second is only printed once.
    complained: bool,
}

impl Driver {
    fn new(client: Client, marker: PathBuf, timer: Timer) -> Self {
        Self {
            client,
            marker,
            timer,
            fans: Fans::default(),
            reading: None,
            boosting: false,
            leased: None,
            modes: Vec::new(),
            active: None,
            usual: None,
            refused: false,
            checked: Instant::now(),
            complained: false,
        }
    }

    fn ready(&self) -> bool {
        !self.modes.is_empty()
    }

    /// Read the Modes and which one is on, as they may have changed over there.
    fn check(&mut self) {
        self.checked = Instant::now();
        match self.client.modes().and_then(|modes| Ok((modes, self.client.active()?))) {
            Ok((modes, active)) => {
                self.modes = modes;
                self.seen(active);
            }
            Err(error) => {
                // Said once, not every time it is tried.
                if self.ready() || !self.complained {
                    eprintln!("edgemon: cannot reach CoolerControl: {error}");
                    self.complained = true;
                }
                self.modes.clear();
                self.active = None;
            }
        }
    }

    /// Note which Mode is on. One picked over there during a boost ends it.
    fn seen(&mut self, active: Option<String>) {
        let boost = find(&self.modes, BOOST).map(str::to_string);
        if active.is_some() && active != boost {
            self.usual = active.clone();
            if self.boosting {
                self.forget_boost();
                self.fans.picked_by_hand();
            }
        }
        self.active = active;
    }

    /// The boost is over without going back anywhere.
    fn forget_boost(&mut self) {
        let _ = std::fs::remove_file(&self.marker);
        self.boosting = false;
        self.leased = None;
        (self.timer)(None);
    }

    /// The user chose a Mode: it stays, whatever a boost had in mind.
    fn pick(&mut self, uid: &str) -> Result<(), String> {
        self.client.activate(uid)?;
        if self.boosting {
            self.forget_boost();
        }
        self.fans.picked_by_hand();
        self.active = Some(uid.to_string());
        if Some(uid) != find(&self.modes, BOOST) {
            self.usual = self.active.clone();
        }
        Ok(())
    }

    /// On to the Mode after the one that is on. Boost is left out: it has its
    /// own button, which ends by itself.
    fn pick_next(&mut self) -> Result<(), String> {
        self.check();
        let boost = find(&self.modes, BOOST);
        let others: Vec<FanMode> =
            self.modes.iter().filter(|m| Some(m.uid.as_str()) != boost).cloned().collect();
        // While boosting, go on from the Mode that was on before.
        let from = if self.boosting { &self.usual } else { &self.active };
        let next = next_mode(&others, from.as_deref()).map(|m| m.uid.clone());
        self.pick(&next.ok_or("no Modes to switch between")?)
    }

    fn start(&mut self) -> Result<(), String> {
        let modes = self.client.modes()?;
        let boost = find(&modes, BOOST).ok_or("no Mode called Boost")?;
        let known = |uid: &String| uid != boost && modes.iter().any(|m| m.uid == *uid);
        // If Boost is on already, or nothing is, back means the usual one.
        let before = self.client.active()?.filter(known).or_else(|| self.usual.clone().filter(known));
        let before = before.as_deref().or_else(|| fallback(&modes).filter(|uid| *uid != boost));
        let before = before.ok_or("no other Mode to go back to")?;
        // Written first, so a crash between the two still gets put right.
        std::fs::write(&self.marker, before).map_err(|error| error.to_string())?;
        self.client.activate(boost)?;
        self.active = Some(boost.to_string());
        self.boosting = true;
        self.refused = false;
        Ok(())
    }

    /// Go back, unless the user has since picked another Mode themselves.
    fn end(&mut self) -> Result<(), String> {
        let modes = self.client.modes()?;
        let boost = find(&modes, BOOST);
        if boost.is_some() && self.client.active()?.as_deref() == boost {
            let saved = std::fs::read_to_string(&self.marker).unwrap_or_default();
            let known = modes.iter().any(|m| m.uid == saved.trim());
            let back = if known { Some(saved.trim()) } else { fallback(&modes) };
            let back = back.ok_or("no Mode to go back to")?;
            self.client.activate(back)?;
            self.active = Some(back.to_string());
        }
        self.forget_boost();
        Ok(())
    }

    /// Put right a boost that an earlier run left behind.
    fn recover(&mut self) -> Result<(), String> {
        if !self.marker.exists() {
            return Ok(());
        }
        self.end()
    }

    fn step(&mut self, now: Instant) {
        let asked = self.fans.wants_boost(now, self.reading);
        // Not tried while the list is known to have no Boost in it.
        let possible = self.modes.is_empty() || find(&self.modes, BOOST).is_some();
        let wanted = asked && (self.boosting || possible);
        if wanted && !self.boosting {
            if let Err(error) = self.start() {
                eprintln!("edgemon: could not boost the fans: {error}");
                self.fans.cancel();
                self.refused = true;
            }
        } else if !wanted && self.boosting {
            match self.end() {
                Ok(()) => self.complained = false,
                // Tried again next time round; the safety timer is still set.
                Err(error) if !self.complained => {
                    eprintln!("edgemon: could not end the fan boost: {error}");
                    self.complained = true;
                }
                Err(_) => {}
            }
        }
        if self.boosting && wanted {
            self.lease(now);
        }
    }

    /// Keep the safety timer just past the time the boost should end.
    fn lease(&mut self, now: Instant) {
        let timed = self.fans.until(now);
        let due = match timed {
            Some(until) => until + Duration::from_secs(15),
            None => now + LEASE,
        };
        let stale = match self.leased {
            None => true,
            Some(at) if timed.is_some() => at != due,
            Some(at) => at.saturating_duration_since(now) < LEASE / 3,
        };
        if stale {
            (self.timer)(Some(due.duration_since(now)));
            self.leased = Some(due);
        }
    }

    fn state(&self, now: Instant) -> FanState {
        FanState {
            ready: self.ready(),
            modes: self.modes.clone(),
            active: self.active.clone(),
            can_boost: find(&self.modes, BOOST).is_some(),
            boosting: self.boosting,
            until: self.fans.until(now),
            refused: self.refused,
        }
    }
}

enum Request {
    /// Start a timed boost, or end whatever boost is on.
    Toggle(Duration),
    /// Switch to this Mode, or with `None` the one after the one that is on.
    Pick(Option<String>),
    /// Whether the strip is showing, so worth keeping up to date.
    Watch(bool),
    /// The reading the automatic rule watches.
    Reading(Option<f32>),
    Rule(Option<(f32, f32)>),
    Stop(Sender<()>),
}

/// The strip's end of the fan thread.
#[derive(Clone)]
pub struct Remote(Sender<Request>);

impl Remote {
    pub fn toggle(&self, length: Duration) {
        let _ = self.0.send(Request::Toggle(length));
    }

    /// Switch to the Mode with this uid; it stays until something else is picked.
    pub fn pick(&self, uid: String) {
        let _ = self.0.send(Request::Pick(Some(uid)));
    }

    pub fn pick_next(&self) {
        let _ = self.0.send(Request::Pick(None));
    }

    /// Say `true` while the strip shows, or again to have the Modes read now.
    pub fn watch(&self, showing: bool) {
        let _ = self.0.send(Request::Watch(showing));
    }

    pub fn reading(&self, value: Option<f32>) {
        let _ = self.0.send(Request::Reading(value));
    }

    /// `(on_at, off_at)`, or `None` for no automatic boost.
    pub fn rule(&self, rule: Option<(f32, f32)>) {
        let _ = self.0.send(Request::Rule(rule));
    }

    /// End any boost before the program closes. Waits for it.
    pub fn stop(&self) {
        let (done, wait) = channel();
        if self.0.send(Request::Stop(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(8));
        }
    }
}

fn read_token(variant: &str) -> Option<String> {
    let token = std::fs::read_to_string(token_file(variant)?).ok()?;
    Some(token.trim().to_string()).filter(|token| !token.is_empty())
}

fn driver(variant: &str) -> Option<Driver> {
    let client = Client::new(ADDRESS, read_token(variant)?);
    Some(Driver::new(client, marker_file(variant)?, Box::new(systemd_timer)))
}

/// Start the fan thread, if the user has given EdgeMon a token.
pub fn spawn<F>(variant: &str, changed: F) -> Option<Remote>
where
    F: Fn(FanState) + Send + 'static,
{
    let mut driver = driver(variant)?;
    let (sender, requests) = channel();
    std::thread::spawn(move || {
        driver.check();
        if let Err(error) = driver.recover() {
            eprintln!("edgemon: could not undo an earlier fan boost: {error}");
        }
        let (mut last, mut watching) = (None, true);
        loop {
            // Often while the strip shows; now and then while hidden, but only if
            // there is no answer yet or the automatic boost is on.
            let every = if driver.ready() && watching { REFRESH } else { RETRY };
            let wanted = watching || !driver.ready() || driver.fans.rule.is_some();
            if wanted && driver.checked.elapsed() >= every {
                driver.check();
            }
            let now = Instant::now();
            driver.step(now);
            let state = driver.state(now);
            if last.as_ref() != Some(&state) {
                changed(state.clone());
                last = Some(state);
            }
            // Wake often only while there is something to watch.
            let wait = if driver.boosting {
                Duration::from_secs(1)
            } else if !driver.ready() {
                RETRY
            } else if watching {
                REFRESH
            } else {
                Duration::from_secs(3600)
            };
            match requests.recv_timeout(wait) {
                Ok(Request::Toggle(length)) => {
                    if driver.boosting {
                        driver.fans.cancel();
                    } else {
                        // A Boost Mode may have been saved since the last look.
                        driver.check();
                        driver.fans.boost(Instant::now(), length);
                    }
                }
                Ok(Request::Pick(uid)) => {
                    let picked = match uid {
                        Some(uid) => driver.pick(&uid),
                        None => driver.pick_next(),
                    };
                    driver.refused = picked.is_err();
                    if let Err(error) = picked {
                        eprintln!("edgemon: could not switch the fan Mode: {error}");
                    }
                }
                Ok(Request::Watch(showing)) => {
                    watching = showing;
                    if showing {
                        driver.check();
                    }
                }
                Ok(Request::Reading(value)) => driver.reading = value,
                Ok(Request::Rule(rule)) => {
                    driver.fans.rule =
                        rule.map(|(on_at, off_at)| Rule { on_at, off_at, hold: RULE_HOLD });
                }
                Ok(Request::Stop(done)) => {
                    driver.fans.cancel();
                    if driver.boosting {
                        if let Err(error) = driver.end() {
                            eprintln!("edgemon: could not end the fan boost: {error}");
                        }
                    }
                    let _ = done.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Some(Remote(sender))
}

/// `--fan-restore`: what the safety timer runs.
pub fn restore(variant: &str) -> Result<(), String> {
    let marker: Option<PathBuf> = marker_file(variant);
    if !marker.as_deref().is_some_and(Path::exists) {
        return Ok(());
    }
    let mut driver = driver(variant).ok_or("no CoolerControl token")?;
    // The timer that started this has already gone.
    driver.timer = Box::new(|_| {});
    driver.recover()
}

#[cfg(test)]
#[path = "coolercontrol_tests.rs"]
mod tests;
