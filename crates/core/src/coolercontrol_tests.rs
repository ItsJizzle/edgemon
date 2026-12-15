//! A pretend CoolerControl on a spare local port. No real fan is touched.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// The active Mode, and every Mode switched to.
type Server = Arc<Mutex<(String, Vec<String>)>>;

fn server(active: &str) -> (String, Server) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let state: Server = Arc::new(Mutex::new((active.into(), Vec::new())));
    let shared = state.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut allowed = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                allowed |= line.to_ascii_lowercase().starts_with("authorization: bearer secret");
            }
            let mut words = first.split_whitespace();
            let (method, path) = (words.next().unwrap(), words.next().unwrap());
            let mut state = shared.lock().unwrap();
            let body = match (method, path) {
                ("GET", "/modes") => r#"{"modes":[
                    {"uid":"s","name":"Standard","device_settings":[]},
                    {"uid":"b","name":"Boost","device_settings":[]},
                    {"uid":"k","name":"Stock","device_settings":[]}]}"#
                    .to_string(),
                // Null once settings are changed by hand.
                ("GET", "/modes-active") if state.0.is_empty() => {
                    r#"{"current_mode_uid":null}"#.to_string()
                }
                ("GET", "/modes-active") => format!(r#"{{"current_mode_uid":"{}"}}"#, state.0),
                ("POST", path) => {
                    let uid = path.trim_start_matches("/modes-active/").to_string();
                    state.1.push(uid.clone());
                    state.0 = uid;
                    String::new()
                }
                _ => String::new(),
            };
            let status = if allowed { "200 OK" } else { "401 Unauthorized" };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = reader.into_inner().write_all(reply.as_bytes());
        }
    });
    (address, state)
}

type Timers = Arc<Mutex<Vec<Option<Duration>>>>;

fn test_driver(address: &str, name: &str) -> (Driver, Timers) {
    let marker = std::env::temp_dir().join(format!("edgemon-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let timers: Timers = Arc::default();
    let seen = timers.clone();
    let client = Client::new(address, "secret".into());
    let timer = Box::new(move |after| seen.lock().unwrap().push(after));
    (Driver::new(client, marker, timer), timers)
}

#[test]
fn boost_goes_back_to_the_mode_that_was_on() {
    let (address, server) = server("k");
    let (mut driver, timers) = test_driver(&address, "back");
    let start = Instant::now();
    driver.check();
    assert!(driver.ready());
    driver.step(start);
    assert!(server.lock().unwrap().1.is_empty(), "nothing is switched unasked");

    driver.fans.boost(start, 60 * SECOND);
    driver.step(start);
    driver.step(start + SECOND);
    assert_eq!(server.lock().unwrap().0, "b");
    assert!(driver.marker.exists());
    // One safety timer, a little after the boost should end.
    assert_eq!(*timers.lock().unwrap(), [Some(75 * SECOND)]);

    driver.step(start + 60 * SECOND);
    assert_eq!(server.lock().unwrap().1, ["b", "k"]);
    assert!(!driver.marker.exists());
    assert_eq!(timers.lock().unwrap().last(), Some(&None));
}

#[test]
fn a_mode_picked_by_hand_is_left_alone() {
    let (address, server) = server("s");
    let (mut driver, _) = test_driver(&address, "hand");
    let start = Instant::now();
    driver.fans.boost(start, 60 * SECOND);
    driver.step(start);
    server.lock().unwrap().0 = "k".into();
    driver.step(start + 61 * SECOND);
    assert_eq!(server.lock().unwrap().1, ["b"]);
    assert!(!driver.boosting);
}

#[test]
fn a_boost_left_behind_by_a_crash_is_undone() {
    let (address, server) = server("b");
    let (mut driver, _) = test_driver(&address, "crash");
    driver.recover().unwrap();
    assert!(server.lock().unwrap().1.is_empty(), "no record, so not ours to undo");
    std::fs::write(&driver.marker, "k").unwrap();
    driver.recover().unwrap();
    assert_eq!(server.lock().unwrap().0, "k");
    assert!(!driver.marker.exists());
}

#[test]
fn a_bad_token_boosts_nothing() {
    let (address, server) = server("s");
    let (mut driver, _) = test_driver(&address, "token");
    driver.client.token = "wrong".into();
    driver.check();
    assert!(!driver.ready());
    driver.fans.boost(Instant::now(), 60 * SECOND);
    driver.step(Instant::now());
    assert!(!driver.boosting);
    assert!(server.lock().unwrap().1.is_empty());
}

#[test]
fn every_mode_is_listed_and_can_be_picked() {
    let (address, server) = server("s");
    let (mut driver, _) = test_driver(&address, "pick");
    driver.check();
    let state = driver.state(Instant::now());
    let names: Vec<&str> = state.modes.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Standard", "Boost", "Stock"]);
    assert_eq!(state.mode_name(), "Standard");
    assert!(state.ready && state.can_boost);

    driver.pick("k").unwrap();
    assert_eq!(driver.state(Instant::now()).mode_name(), "Stock");
    // The next one passes over Boost, which has its own button.
    driver.pick_next().unwrap();
    driver.pick_next().unwrap();
    assert_eq!(server.lock().unwrap().1, ["k", "s", "k"]);
}

#[test]
fn picking_a_mode_ends_a_boost_and_is_not_undone() {
    let (address, server) = server("s");
    let (mut driver, timers) = test_driver(&address, "over");
    let start = Instant::now();
    driver.check();
    driver.fans.rule = Some(Rule { on_at: 80.0, off_at: 70.0, hold: RULE_HOLD });
    driver.reading = Some(90.0);
    driver.step(start);
    assert!(driver.boosting);

    driver.pick("k").unwrap();
    assert!(!driver.boosting && !driver.marker.exists());
    assert_eq!(timers.lock().unwrap().last(), Some(&None));
    // Still hot, long after: the automatic rule keeps out of the way.
    driver.step(start + 600 * SECOND);
    assert_eq!(server.lock().unwrap().1, ["b", "k"]);
}

#[test]
fn a_mode_picked_in_coolercontrol_is_noticed() {
    let (address, server) = server("s");
    let (mut driver, _) = test_driver(&address, "over-there");
    driver.check();
    driver.fans.boost(Instant::now(), 60 * SECOND);
    driver.step(Instant::now());
    server.lock().unwrap().0 = "k".into();
    driver.check();
    assert_eq!(driver.state(Instant::now()).mode_name(), "Stock");
    assert!(!driver.boosting && !driver.marker.exists());
    driver.step(Instant::now());
    assert_eq!(server.lock().unwrap().1, ["b"]);
}

#[test]
fn a_boost_with_no_mode_on_goes_back_to_the_usual_one() {
    let (address, server) = server("k");
    let (mut driver, _) = test_driver(&address, "usual");
    let start = Instant::now();
    driver.check();
    // Fans changed by hand over there: CoolerControl says no Mode is on.
    server.lock().unwrap().0 = String::new();
    driver.fans.boost(start, 60 * SECOND);
    driver.step(start);
    driver.step(start + 61 * SECOND);
    assert_eq!(server.lock().unwrap().1, ["b", "k"]);
}

#[test]
fn a_switch_that_is_refused_is_reported() {
    let (address, _) = server("s");
    let (mut driver, _) = test_driver(&address, "refused");
    driver.check();
    driver.client.token = "read-only".into();
    assert!(driver.pick("k").is_err());
    assert_eq!(driver.state(Instant::now()).mode_name(), "Standard");
}
