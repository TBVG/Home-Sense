// SPDX-License-Identifier: AGPL-3.0-or-later
//! home-sensor: a small program with no window that adds one more device to your linked devices.
//!
//! It reads the Wi-Fi signals this computer can hear, works out how disturbed each link looks, and sends short
//! summaries (never raw signal values or router names) to your other devices, encrypted with your pairing code.
//! The main app combines them with its own readings, which widens the area that is watched. It uses no microphone
//! and no speaker, and it does nothing else.
//!
//! Use it on an old laptop or a mini PC that stays at home. Example:
//!   home-sensor --code "<pairing code>" --name "Hall" --peer 192.168.1.20

use analysis::{fast::FastStore, monitor, wifi::LiveStore, wifiteam::Learner};
use link::{Key, Msg, Node, Status};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const USAGE: &str = "home-sensor: share this computer's Wi-Fi readings with your linked devices

Usage: home-sensor --code <pairing code> [--name <device name>] [--port <port>] [--peer <ip[:port]>]...

  --code   the pairing code from your main app (or set HOME_SENSOR_CODE)
  --name   how this device is shown in the main app (default: Sensor)
  --port   port to listen on (default: 47321)
  --peer   address of another of your devices on this network; repeat for several.
           One side is enough: the other learns this device's address when it hears from it.
  --help   show this text";

#[derive(Debug, PartialEq)]
struct Args {
    code: String,
    name: String,
    port: u16,
    peers: Vec<String>,
}

fn parse_args(args: impl Iterator<Item = String>, env_code: Option<String>) -> Result<Args, String> {
    let mut out = Args { code: env_code.unwrap_or_default(), name: "Sensor".into(), port: 47321, peers: vec![] };
    let mut it = args;
    while let Some(a) = it.next() {
        let mut value = |what: &str| it.next().ok_or_else(|| format!("{what} needs a value"));
        match a.as_str() {
            "--code" => out.code = value("--code")?,
            "--name" => out.name = value("--name")?,
            "--port" => out.port = value("--port")?.parse().map_err(|_| "--port must be a number between 1024 and 65000".to_string())?,
            "--peer" => out.peers.push(value("--peer")?),
            "--help" | "-h" => return Err(USAGE.into()),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    if !(1024..=65000).contains(&out.port) {
        return Err("--port must be a number between 1024 and 65000".into());
    }
    if out.code.trim().is_empty() {
        return Err(format!("a pairing code is needed\n\n{USAGE}"));
    }
    if out.name.trim().is_empty() {
        out.name = "Sensor".into();
    }
    Ok(out)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The short status other devices show for this one: Wi-Fi movement yes or no, and nothing else.
fn status_for(name: &str, movement: &monitor::Movement) -> Status {
    let wifi = match movement {
        monitor::Movement::Moving(_) => 2,
        monitor::Movement::NoUnusualVariation(_) => 1,
        _ => 0,
    };
    Status { name: name.to_string(), wifi, sound: 0, who: "unknown".into(), ..Default::default() }
}

fn main() {
    let args = match parse_args(std::env::args().skip(1), std::env::var("HOME_SENSOR_CODE").ok()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let Some(key) = Key::from_code(&args.code) else {
        eprintln!("That pairing code is not right. Copy it again from the main app (Settings, Link my other devices).");
        std::process::exit(2);
    };
    let node = match Node::start(key.clone(), args.port, &args.peers) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("Could not start: {e}");
            std::process::exit(1);
        }
    };
    for b in &node.bad_peers {
        eprintln!("{b}");
    }
    println!("home-sensor \"{}\" listening on port {}. Press Ctrl+C to stop.", args.name, node.port);

    let live = Arc::new(Mutex::new(LiveStore::default()));
    let fast = Arc::new(Mutex::new(FastStore::new()));
    let last_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // full scans of every network the OS can see (the OS limits how often)
    {
        let (live, err) = (live.clone(), last_error.clone());
        std::thread::spawn(move || {
            let mut scanner = scanner::default_scanner();
            let mut last: Option<Instant> = None;
            loop {
                if last.map_or(true, |t| t.elapsed() >= scanner.min_interval()) {
                    last = Some(Instant::now());
                    match scanner.scan() {
                        Ok(v) => {
                            live.lock().unwrap().push(&v);
                            *err.lock().unwrap() = None;
                        }
                        Err(e) => *err.lock().unwrap() = Some(e.to_string()),
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }
    // quick readings of the router this computer is connected to, about twice a second
    {
        let fast = fast.clone();
        std::thread::spawn(move || {
            let mut scanner = scanner::default_scanner();
            loop {
                if let Ok(Some(o)) = scanner.link_sample() {
                    if let (Some(st), Some(r)) = (o.stamp_ms, o.rssi_dbm) {
                        fast.lock().unwrap().push(st, r as f32, &o.bssid);
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    let mut learner = Learner::default();
    let mut shown_error: Option<String> = None;
    let mut rounds = 0u32;
    loop {
        std::thread::sleep(Duration::from_secs(2));
        while node.try_recv().is_some() {} // other devices' messages are not needed here
        let now = now_ms();
        let (readings, movement) = {
            let (live, fast) = (live.lock().unwrap(), fast.lock().unwrap());
            let evidence = (fast.len() > 0).then(|| fast.evidence_with(now, 2.5, 1.15));
            (monitor::link_readings(&live, &fast, evidence.as_ref(), now), monitor::movement_with_fast(&live, &fast, now, 2.5, 1.15))
        };
        let ids: Vec<(String, f32)> = readings.iter().map(|(b, z)| (key.router_id(b), *z)).collect();
        learner.observe(&ids);
        node.send(Msg::Status(status_for(&args.name, &movement)));
        if !readings.is_empty() {
            node.send(link::wifi_links_msg(&key, &readings, &learner.noisy()));
        }
        let err = last_error.lock().unwrap().clone();
        if err != shown_error {
            if let Some(e) = &err {
                eprintln!("Wi-Fi problem: {e}");
            }
            shown_error = err;
        }
        rounds += 1;
        if rounds % 15 == 1 {
            let disturbed = readings.iter().filter(|(_, z)| *z >= analysis::wifiteam::Z_FLAG).count();
            println!("sharing {} Wi-Fi links ({} disturbed), {} noisy router(s) learned", readings.len(), disturbed, learner.noisy().len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> impl Iterator<Item = String> {
        v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter()
    }

    /// LOGIC CHECK: options are read, a code from the environment is used when none is given, and mistakes are refused.
    #[test]
    fn logic_check_args() {
        let a = parse_args(args(&["--code", "ABC", "--name", "Hall", "--port", "50000", "--peer", "192.168.1.20", "--peer", "192.168.1.21:5000"]), None).unwrap();
        assert_eq!(a, Args { code: "ABC".into(), name: "Hall".into(), port: 50000, peers: vec!["192.168.1.20".into(), "192.168.1.21:5000".into()] });
        let b = parse_args(args(&[]), Some("FROMENV".into())).unwrap();
        assert_eq!((b.code.as_str(), b.name.as_str(), b.port), ("FROMENV", "Sensor", 47321));
        assert!(parse_args(args(&[]), None).is_err(), "a code is required");
        assert!(parse_args(args(&["--code", "A", "--port", "80"]), None).is_err(), "port out of range");
        assert!(parse_args(args(&["--code", "A", "--port", "x"]), None).is_err());
        assert!(parse_args(args(&["--code"]), None).is_err(), "missing value");
        assert!(parse_args(args(&["--code", "A", "--bogus"]), None).is_err());
    }

    /// LOGIC CHECK: the status says only whether the Wi-Fi sees movement, under the name given.
    #[test]
    fn logic_check_status() {
        let s = status_for("Hall", &monitor::Movement::Moving(0.8));
        assert_eq!((s.name.as_str(), s.wifi, s.sound, s.armed), ("Hall", 2, 0, false));
        assert_eq!(status_for("Hall", &monitor::Movement::NoUnusualVariation(0.1)).wifi, 1);
        assert_eq!(status_for("Hall", &monitor::Movement::Unknown("learning".into())).wifi, 0);
    }
}
