// SPDX-License-Identifier: AGPL-3.0-or-later
//! Test packets for checking other implementations of the link format.
//!
//! `cargo run -p link --example android_interop`                 prints a test code, router ids and a sealed packet
//! `cargo run -p link --example android_interop -- open <hex>`   opens a packet made with the same test code
//! `cargo run -p link --example android_interop -- listen <port>` waits for one packet over UDP and prints it

use link::{Keys, LinkReport, Report};

const CODE: &str = "01234-56789-ABCDE-FGHJK";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn show(r: Option<Report>) {
    match r {
        Some(r) => {
            println!("device={:016x}\nsent_ms={}\nname={}", r.device, r.sent_ms, r.name);
            for l in r.links {
                println!("link={:016x},{},{}", l.router, l.level, l.rssi);
            }
            for n in r.noisy {
                println!("noisy={n:016x}");
            }
        }
        None => {
            println!("cannot open");
            std::process::exit(1);
        }
    }
}

fn main() {
    let keys = Keys::from_code(CODE).unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["open", h] => {
            let b: Option<Vec<u8>> = (0..h.len()).step_by(2).map(|i| h.get(i..i + 2).and_then(|p| u8::from_str_radix(p, 16).ok())).collect();
            show(b.and_then(|b| Report::open(&keys, &b)));
        }
        ["listen", port] => {
            let s = std::net::UdpSocket::bind(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(30))).unwrap();
            println!("listening");
            let mut buf = [0u8; 2048];
            let n = s.recv(&mut buf).expect("no packet arrived");
            show(Report::open(&keys, &buf[..n]));
        }
        // stdin lines "scan" or "<bssid> <rssi> <stamp>"; prints the same numbers the Kotlin core should
        ["weights", now] => {
            let mut st = analysis::wifi::LiveStore::default();
            let mut batch: Vec<scanner::Observation> = vec![];
            for line in std::io::stdin().lines().map(Result::unwrap).chain(["scan".to_string()]) {
                if line == "scan" {
                    if !batch.is_empty() {
                        st.push(&std::mem::take(&mut batch));
                    }
                    continue;
                }
                let f: Vec<&str> = line.split(' ').collect();
                batch.push(scanner::Observation { bssid: f[0].into(), ssid: None, rssi_dbm: f[1].parse().ok(), frequency_mhz: None, channel: None, age_ms: None, stamp_ms: f[2].parse().ok(), read_at: std::time::SystemTime::now() });
            }
            let mut w: Vec<_> = analysis::monitor::link_weights(&st, now.parse().unwrap()).into_iter().collect();
            w.sort_by(|a, b| a.0.cmp(&b.0));
            for (b, x) in w {
                println!("{b} {}", (x * 255.0).round() as u8);
            }
        }
        _ => {
            println!("code={CODE}");
            for b in ["aa:bb:cc:dd:ee:f0", "12:34:56:78:9A:BC"] {
                println!("router={b},{:016x}", keys.router_id(b));
            }
            let r = Report {
                device: 0x0102030405060708,
                sent_ms: 1_700_000_000_000,
                name: "Rust ✓".into(),
                links: vec![LinkReport { router: keys.router_id("aa:bb:cc:dd:ee:f0"), level: 200, rssi: -47 }, LinkReport { router: u64::MAX, level: 0, rssi: -88 }],
                noisy: vec![keys.router_id("12:34:56:78:9A:BC")],
            };
            println!("packet={}", hex(&r.seal(&keys)));
        }
    }
}
