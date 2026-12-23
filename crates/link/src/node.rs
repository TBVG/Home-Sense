// SPDX-License-Identifier: AGPL-3.0-or-later
//! One linked device: sends its own summary, collects the others' and applies the team rule.

use crate::{Keys, LinkReport, Report, DEFAULT_PORT};
use analysis::team::{judge, Link, Noise, Team, DISTURBED};
use analysis::wifi::LiveStore;
use rand::{rngs::OsRng, RngCore};
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

const SEND_EVERY_MS: u64 = 5_000;
/// A device not heard from for this long no longer takes part.
const STALE_MS: u64 = 20_000;
/// Largest accepted difference between two devices' clocks. It also limits how long a recorded message stays usable.
const MAX_SKEW_MS: u64 = 120_000;
const MAX_PEERS: usize = 32;

#[derive(Debug, Clone)]
pub struct Config {
    /// UDP port to listen on and broadcast to.
    pub port: u16,
    /// Extra addresses to send to, for networks that block broadcast.
    pub peers: Vec<SocketAddr>,
    pub broadcast: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { port: DEFAULT_PORT, peers: vec![], broadcast: true }
    }
}

impl Config {
    /// Defaults, overridden by `HOMESENSE_LINK_PORT` and `HOMESENSE_LINK_PEERS` (comma separated `ip:port`).
    pub fn from_env() -> Self {
        let mut c = Self::default();
        if let Some(p) = std::env::var("HOMESENSE_LINK_PORT").ok().and_then(|v| v.parse().ok()) {
            c.port = p;
        }
        if let Ok(v) = std::env::var("HOMESENSE_LINK_PEERS") {
            c.peers = v.split(',').filter_map(|a| a.trim().parse().ok()).collect();
        }
        c
    }
}

#[derive(Debug, Clone)]
pub struct Status {
    pub team: Team,
    /// Names of the other devices heard recently.
    pub peers: Vec<String>,
    /// Routers ignored because this or another device found them noisy.
    pub ignored: usize,
    /// Messages recently heard that this code cannot open (another code, or damaged).
    pub foreign: bool,
    /// A paired device's clock differs too much for its messages to be accepted.
    pub clock_skew: bool,
    pub send_error: Option<String>,
}

struct Peer {
    report: Report,
    heard_ms: u64,
}

pub struct Node {
    keys: Keys,
    device: u64,
    name: String,
    socket: UdpSocket,
    targets: Vec<SocketAddr>,
    peers: HashMap<u64, Peer>,
    pub noise: Noise,
    last_send_ms: u64,
    last_scan: u64,
    foreign_ms: Option<u64>,
    skew_ms: Option<u64>,
    send_error: Option<String>,
}

impl Node {
    pub fn open(code: &str, name: &str, config: &Config) -> io::Result<Self> {
        let keys = Keys::from_code(code).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a valid pairing code"))?;
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, config.port))?;
        socket.set_nonblocking(true)?;
        let mut targets = config.peers.clone();
        if config.broadcast {
            socket.set_broadcast(true)?;
            targets.push((Ipv4Addr::BROADCAST, config.port).into());
        }
        Ok(Self { keys, device: OsRng.next_u64(), name: name.into(), socket, targets, peers: HashMap::new(), noise: Noise::default(), last_send_ms: 0, last_scan: 0, foreign_ms: None, skew_ms: None, send_error: None })
    }

    /// This device's links: one per router, the most disturbed (then strongest) of its radios.
    fn own_links(&self, store: &LiveStore, now_ms: u64) -> Vec<LinkReport> {
        let mut by: HashMap<u64, LinkReport> = HashMap::new();
        for (bssid, w) in analysis::monitor::link_weights(store, now_ms) {
            let rssi = store.aps.get(&bssid).and_then(|s| s.samples.back()).map_or(-100.0, |s| s.1);
            let new = LinkReport { router: self.keys.router_id(&bssid), level: (w * 255.0).round() as u8, rssi: rssi.clamp(-127.0, 0.0) as i8 };
            let old = by.entry(new.router).or_insert_with(|| new.clone());
            if (new.level, new.rssi) > (old.level, old.rssi) {
                *old = new;
            }
        }
        let mut v: Vec<LinkReport> = by.into_values().collect();
        v.sort_by(|a, b| b.rssi.cmp(&a.rssi).then(a.router.cmp(&b.router)));
        v.truncate(crate::MAX_LINKS);
        v
    }

    fn receive(&mut self, now_ms: u64) {
        let mut buf = [0u8; 2048];
        // bounded, so a flood cannot hang the caller; read errors such as an ICMP "port unreachable" are skipped
        for _ in 0..256 {
            let n = match self.socket.recv_from(&mut buf) {
                Ok((n, _)) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => continue,
            };
            let Some(r) = Report::open(&self.keys, &buf[..n]) else {
                if Report::is_message(&buf[..n]) {
                    self.foreign_ms = Some(now_ms);
                }
                continue;
            };
            if r.device == self.device {
                continue;
            }
            if r.sent_ms.abs_diff(now_ms) > MAX_SKEW_MS {
                self.skew_ms = Some(now_ms);
                continue;
            }
            // only newer messages count, so a recorded one cannot be replayed
            if self.peers.get(&r.device).map_or(false, |p| r.sent_ms <= p.report.sent_ms) {
                continue;
            }
            if self.peers.len() < MAX_PEERS || self.peers.contains_key(&r.device) {
                self.peers.insert(r.device, Peer { report: r, heard_ms: now_ms });
            }
        }
    }

    /// Call often. `sensing` false (paused, or Wi-Fi sensing off) means nothing is sent or learned.
    pub fn tick(&mut self, store: &LiveStore, now_ms: u64, sensing: bool) -> Status {
        self.receive(now_ms);
        // a silent peer is kept (for replay protection) until its last message is too old to be accepted anyway
        self.peers.retain(|_, p| now_ms.saturating_sub(p.report.sent_ms) <= MAX_SKEW_MS + STALE_MS);
        let fresh: Vec<&Report> = self.peers.values().filter(|p| now_ms.saturating_sub(p.heard_ms) <= STALE_MS).map(|p| &p.report).collect();

        let own = if sensing { self.own_links(store, now_ms) } else { vec![] };
        let as_links = |v: &[LinkReport]| v.iter().map(|l| Link { router: l.router, level: l.level as f32 / 255.0 }).collect::<Vec<_>>();
        let own_links = as_links(&own);
        let mut devices = vec![own_links.clone()];
        devices.extend(fresh.iter().map(|r| as_links(&r.links)));

        if sensing && store.scans != self.last_scan {
            self.last_scan = store.scans;
            let others: HashSet<u64> = devices[1..].iter().flatten().filter(|l| l.level >= DISTURBED).map(|l| l.router).collect();
            self.noise.observe(&own_links, &others);
        }
        let mut ignored: HashSet<u64> = self.noise.noisy().into_iter().collect();
        ignored.extend(fresh.iter().flat_map(|r| r.noisy.iter().copied()));

        let mut names: Vec<String> = fresh.iter().map(|r| r.name.clone()).collect();
        names.sort();
        let team = judge(&devices, &ignored);

        if sensing && now_ms.saturating_sub(self.last_send_ms) >= SEND_EVERY_MS {
            self.last_send_ms = now_ms;
            let report = Report { device: self.device, sent_ms: now_ms, name: self.name.clone(), links: own, noisy: self.noise.noisy() };
            let packet = report.seal(&self.keys);
            let mut error = None;
            let mut sent = 0;
            for t in &self.targets {
                match self.socket.send_to(&packet, t) {
                    Ok(_) => sent += 1,
                    Err(e) => error = Some(format!("{t}: {e}")),
                }
            }
            self.send_error = if sent == 0 { error } else { None };
        }
        let recent = |t: Option<u64>| t.map_or(false, |t| now_ms.saturating_sub(t) <= STALE_MS);
        Status { team, peers: names, ignored: ignored.len(), foreign: recent(self.foreign_ms), clock_skew: recent(self.skew_ms), send_error: self.send_error.clone() }
    }
}
