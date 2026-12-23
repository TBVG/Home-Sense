// SPDX-License-Identifier: AGPL-3.0-or-later
//! Real UDP sockets on this machine, hand-made Wi-Fi series.

use analysis::team::Verdict;
use analysis::wifi::LiveStore;
use link::{new_code, Config, Keys, Node, Report};
use scanner::Observation;
use std::net::UdpSocket;
use std::time::Duration;

const NOW: u64 = 1_000_231_000;

/// 24 scans: routers alternate by 1 dB, and the disturbed ones by 6 dB in the last 4.
fn store(routers: &[&str], disturbed: &[&str]) -> LiveStore {
    let mut st = LiveStore::default();
    for k in 0..24u64 {
        let obs: Vec<Observation> = routers
            .iter()
            .map(|b| {
                let swing = if k >= 20 && disturbed.contains(b) { 6 } else { 1 };
                Observation { bssid: b.to_string(), ssid: None, rssi_dbm: Some(-50 + if k % 2 == 0 { 0 } else { swing }), frequency_mhz: None, channel: None, age_ms: None, stamp_ms: Some(1_000_000_000 + k * 10_000), read_at: std::time::SystemTime::now() }
            })
            .collect();
        st.push(&obs);
    }
    st
}

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn pair(code_a: &str, code_b: &str) -> (Node, Node) {
    let (a, b) = (free_port(), free_port());
    let cfg = |port, peer: u16| Config { port, peers: vec![([127, 0, 0, 1], peer).into()], broadcast: false };
    (Node::open(code_a, "a", &cfg(a, b)).unwrap(), Node::open(code_b, "b", &cfg(b, a)).unwrap())
}

fn settle() {
    std::thread::sleep(Duration::from_millis(50));
}

#[test]
fn two_devices_agree_on_movement_and_stop_hearing_each_other_after_a_new_code() {
    let code = new_code();
    let (mut a, mut b) = pair(&code, &code);
    let sa = store(&["r1:00", "r2:00", "r3:00"], &["r1:00"]);
    let sb = store(&["r1:00", "r2:00", "r3:00"], &["r2:00"]);
    a.tick(&sa, NOW, true);
    settle();
    let at_b = b.tick(&sb, NOW + 10, true);
    assert_eq!(at_b.peers, vec!["a".to_string()]);
    assert_eq!((at_b.team.devices, at_b.team.disturbed, at_b.team.verdict), (2, 2, Verdict::Moving));
    settle();
    assert_eq!(a.tick(&sa, NOW + 20, true).team.verdict, Verdict::Moving);
    // silence: the peer drops out
    let later = a.tick(&sa, NOW + 40_000, true);
    assert!(later.peers.is_empty());

    let (mut a, mut b) = pair(&new_code(), &code);
    a.tick(&sa, NOW, true);
    settle();
    let at_b = b.tick(&sb, NOW + 10, true);
    assert!(at_b.peers.is_empty() && at_b.foreign);
}

#[test]
fn a_paused_device_sends_nothing() {
    let code = new_code();
    let (mut a, mut b) = pair(&code, &code);
    let s = store(&["r1:00"], &[]);
    a.tick(&s, NOW, false);
    settle();
    assert!(b.tick(&s, NOW + 10, true).peers.is_empty());
}

#[test]
fn replayed_and_badly_timed_messages_are_ignored() {
    let code = new_code();
    let port = free_port();
    let mut n = Node::open(&code, "n", &Config { port, peers: vec![], broadcast: false }).unwrap();
    let keys = Keys::from_code(&code).unwrap();
    let out = UdpSocket::bind("127.0.0.1:0").unwrap();
    let st = LiveStore::default();
    let report = |sent_ms| Report { device: 1, sent_ms, name: "x".into(), links: vec![], noisy: vec![] }.seal(&keys);
    let send = |p: &[u8]| {
        out.send_to(p, ("127.0.0.1", port)).unwrap();
        settle();
    };
    send(&report(NOW - 500_000));
    let s = n.tick(&st, NOW, true);
    assert!(s.peers.is_empty() && s.clock_skew);
    let p = report(NOW);
    send(&p);
    assert_eq!(n.tick(&st, NOW, true).peers.len(), 1);
    // the same recording, long after the peer went quiet
    send(&p);
    assert!(n.tick(&st, NOW + 60_000, true).peers.is_empty());
}
