// SPDX-License-Identifier: AGPL-3.0-or-later
//! Helper for checking other implementations of the link protocol (such as the Android app) against this one.
//!
//!   cargo run -p link --example android_interop -- gen
//!       prints a fixed test key and packets made by this implementation
//!   echo <packet hex> | cargo run -p link --example android_interop -- check <pairing code> <now in unix ms>
//!       opens packets (one hex line each) with this implementation and prints the message or the reason for refusing
//!   cargo run -p link --example android_interop -- listen <pairing code> <port> <seconds> [peer address...]
//!       runs a real link node for a while and prints every message it receives

use link::{decode, encode, wifi_links_msg, Key, Msg, Node, Status};
use std::collections::HashMap;
use std::io::BufRead;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gen") => {
            let mut k = [0u8; 32];
            for (i, b) in k.iter_mut().enumerate() {
                *b = (i * 7 + 3) as u8;
            }
            let key = Key(k);
            println!("code {}", key.to_code());
            println!("hex {}", key.to_hex());
            for b in ["AA:BB:CC:DD:EE:01", "aa:bb:cc:dd:ee:01", "00:11:22:33:44:55", "f4:6d:04:9a:b2:7c"] {
                println!("rid {b} {}", key.router_id(b));
            }
            let sender = [1u8, 2, 3, 4, 5, 6, 7, 8];
            let status = Msg::Status(Status { name: "Kitchen \"laptop\"".into(), wifi: 2, sound: 1, who: "person".into(), place: "near the door".into(), armed: true, covered_pct: Some(61.0), plan: Some("abc".into()), pos: Some((0, 1.0, 2.0)), ring_m: Some(2.5) });
            let links = wifi_links_msg(&key, &[("aa:bb:cc:dd:ee:01".into(), 3.44), ("aa:bb:cc:dd:ee:02".into(), 0.2)], &[key.router_id("00:11:22:33:44:55")]);
            for (name, msg) in [("status", status), ("links", links)] {
                println!("json_{name} {}", serde_json::to_string(&msg).unwrap());
                println!("packet_{name} {}", hex(&encode(&key, sender, 1000, 1_700_000_000_000, &msg)));
            }
        }
        Some("check") => {
            let key = Key::from_code(&args[1]).expect("a valid pairing code");
            let now: u64 = args[2].parse().expect("now in ms");
            for line in std::io::stdin().lock().lines() {
                let line = line.unwrap();
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match decode(&key, [9u8; 8], &unhex(line), now, &mut HashMap::new()) {
                    Ok((_, msg)) => println!("ok {}", serde_json::to_string(&msg).unwrap()),
                    Err(e) => println!("err {e:?}"),
                }
            }
        }
        Some("listen") => {
            let key = Key::from_code(&args[1]).expect("a valid pairing code");
            let port: u16 = args[2].parse().unwrap();
            let secs: u64 = args[3].parse().unwrap();
            let node = Node::start(key, port, &args[4..]).expect("node starts");
            let start = std::time::Instant::now();
            while start.elapsed().as_secs() < secs {
                while let Some(r) = node.try_recv() {
                    println!("{}", serde_json::to_string(&r.msg).unwrap());
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        _ => eprintln!("usage: android_interop gen | check <code> <now_ms> | listen <code> <port> <seconds> [peers...]"),
    }
}
