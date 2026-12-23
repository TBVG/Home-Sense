// SPDX-License-Identifier: AGPL-3.0-or-later
//! `home-sensor`: lets a spare computer join as a Wi-Fi sensor. No window, nothing stored.

use analysis::{team::Verdict, wifi::LiveStore};
use link::{Config, Node, Status};
use std::time::{Duration, Instant, SystemTime};

const HELP: &str = "home-sensor: join a spare computer to Home awareness as a Wi-Fi sensor.

Usage: home-sensor [--name NAME] [--code-file FILE] [--port N] [--peer IP:PORT]...

The pairing code is shown in the app under Settings > Linked devices. It is read from --code-file,
else from the HOMESENSE_CODE environment variable, else typed when asked.";

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

struct Args {
    name: String,
    code_file: Option<String>,
    config: Config,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let host = std::env::var("HOSTNAME").ok().or_else(|| std::env::var("COMPUTERNAME").ok()).or_else(|| std::fs::read_to_string("/etc/hostname").ok());
    let name = host.map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "sensor".into());
    let mut a = Args { name, code_file: None, config: Config::from_env() };
    while let Some(k) = it.next() {
        if k == "--help" || k == "-h" {
            return Ok(None);
        }
        let mut value = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--name" => a.name = value()?,
            "--code-file" => a.code_file = Some(value()?),
            "--port" => a.config.port = value()?.parse().map_err(|_| "--port needs a number".to_string())?,
            "--peer" => a.config.peers.push(value()?.parse().map_err(|_| "--peer needs IP:PORT".to_string())?),
            _ => return Err(format!("unknown option {k}")),
        }
    }
    Ok(Some(a))
}

fn read_code(file: Option<&str>) -> Result<String, String> {
    let raw = if let Some(f) = file {
        std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}"))?
    } else if let Ok(c) = std::env::var("HOMESENSE_CODE") {
        c
    } else {
        eprintln!("Pairing code:");
        let mut s = String::new();
        std::io::stdin().read_line(&mut s).map_err(|e| e.to_string())?;
        s
    };
    link::parse_code(raw.trim()).ok_or("that is not a pairing code (20 letters and digits)".into())
}

fn describe(s: &Status) -> String {
    let team = match s.team.verdict {
        Verdict::Alone => "waiting for usable readings from a second device".to_string(),
        Verdict::Quiet => "quiet".into(),
        Verdict::RouterFault => "one router changing everywhere (ignored)".into(),
        Verdict::Moving => "MOVEMENT".into(),
    };
    let mut t = format!("{} other device(s); links {}/{} disturbed; {team}", s.peers.len(), s.team.disturbed, s.team.links);
    if s.ignored > 0 {
        t += &format!("; ignoring {} noisy router(s)", s.ignored);
    }
    if s.foreign {
        t += "; heard a device using a different code";
    }
    if s.clock_skew {
        t += "; a device's clock differs by over 2 minutes";
    }
    if let Some(e) = &s.send_error {
        t += &format!("; cannot send ({e})");
    }
    t
}

fn run(a: Args) -> Result<(), String> {
    let code = read_code(a.code_file.as_deref())?;
    let mut node = Node::open(&code, &a.name, &a.config).map_err(|e| format!("cannot use UDP port {}: {e}", a.config.port))?;
    let mut scanner = scanner::default_scanner();
    println!("Sensing as \"{}\" with {}. Press Ctrl+C to stop.", a.name, scanner.backend_name());
    let mut store = LiveStore::default();
    let (mut next_scan, mut shown) = (Instant::now(), String::new());
    loop {
        if Instant::now() >= next_scan {
            match scanner.scan() {
                Ok(v) => store.push(&v),
                Err(e) => eprintln!("Wi-Fi: {e}"),
            }
            next_scan = Instant::now() + scanner.min_interval();
        }
        let line = describe(&node.tick(&store, now_ms(), true));
        if line != shown {
            println!("{line}");
            shown = line;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn main() {
    let result = match parse(std::env::args().skip(1)) {
        Ok(Some(a)) => run(a),
        Ok(None) => {
            println!("{HELP}");
            Ok(())
        }
        Err(e) => Err(format!("{e}\n\n{HELP}")),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
