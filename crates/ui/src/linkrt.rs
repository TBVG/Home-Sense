// SPDX-License-Identifier: AGPL-3.0-or-later
//! The running link with your other devices, as the app sees it. Off unless the house has it switched on.

use link::{AlertMsg, Key, LinkReading, Msg, Node, Status};
use link::transfer::{b64_decode, b64_encode, pack, Assembler};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use storage::LinkSettings;

pub struct Peer {
    pub from: SocketAddr,
    pub last: Instant,
    pub status: Option<Status>,
    /// Latest Wi-Fi link summary from this device, and when it arrived.
    pub links: Vec<LinkReading>,
    /// Routers that device has learned to distrust (scrambled names).
    pub noisy: Vec<String>,
    pub links_at: Option<Instant>,
}

#[derive(Default)]
pub struct LinkRuntime {
    node: Option<Node>,
    running_with: Option<(String, u16, Vec<String>)>,
    pub peers: BTreeMap<String, Peer>,
    pub alerts: Vec<AlertMsg>,
    pub arm_command: Option<Option<u32>>,
    last_send: Option<Instant>,
    last_links: Option<Instant>,
    /// What this device has learned about which routers cannot be trusted.
    learner: analysis::wifiteam::Learner,
    pub error: Option<String>,
    pub bad_peers: Vec<String>,
    // sharing the house plan
    local_rev: u64,
    local_fp: String,
    offer: Option<(u64, String, Vec<Vec<u8>>, String)>,
    rx: Option<Assembler>,
    rx_fp: String,
    send_queue: VecDeque<u32>,
    last_chunk: Option<Instant>,
    last_offer: Option<Instant>,
    last_want: Option<Instant>,
    /// A complete shared plan that arrived and has not been taken yet: (revision, bytes).
    pub completed: Option<(u64, Vec<u8>)>,
    /// Progress text while a plan is arriving.
    pub receiving: Option<String>,
}

impl LinkRuntime {
    /// Tell the link which plan this device has, so it can offer a newer one and ignore older offers.
    pub fn set_local(&mut self, rev: u64, fp: &str) {
        self.local_rev = rev;
        self.local_fp = fp.to_string();
    }

    /// Offer this device's plan (already turned into bytes). Offering again with the same revision does nothing.
    pub fn set_offer(&mut self, rev: u64, fp: &str, bytes: &[u8]) {
        if self.offer.as_ref().map_or(false, |o| o.0 == rev && o.1 == fp) {
            return;
        }
        let (chunks, check) = pack(bytes);
        self.offer = Some((rev, fp.to_string(), chunks, check));
        self.send_queue.clear();
    }

    pub fn clear_offer(&mut self) {
        self.offer = None;
    }

    /// Keep the plan transfer going: offer, answer requests, ask for missing pieces. Sends a limited number of packets each second.
    pub fn tick_sync(&mut self, share: bool) {
        let Some(n) = &self.node else { return };
        if !share {
            self.rx = None;
            self.receiving = None;
            self.send_queue.clear();
            return;
        }
        if let Some((rev, fp, chunks, check)) = &self.offer {
            if self.last_offer.map_or(true, |t| t.elapsed() >= Duration::from_secs(8)) {
                self.last_offer = Some(Instant::now());
                n.send(Msg::SyncOffer { rev: *rev, fp: fp.clone(), chunks: chunks.len() as u32, check: check.clone() });
            }
            // send queued pieces at about 30 per second
            let budget = self.last_chunk.map_or(5, |t| ((t.elapsed().as_millis() as u32) * 30 / 1000).min(30));
            if budget > 0 {
                self.last_chunk = Some(Instant::now());
                for _ in 0..budget {
                    let Some(i) = self.send_queue.pop_front() else { break };
                    if let Some(c) = chunks.get(i as usize) {
                        n.send(Msg::SyncChunk { rev: *rev, idx: i, data: b64_encode(c) });
                    }
                }
            }
        }
        if let Some(a) = &self.rx {
            self.receiving = Some(format!("receiving the house plan from a linked device: {} of {} pieces", a.have(), a.total()));
            if a.finish().is_some() {
            } else if self.last_want.map_or(true, |t| t.elapsed() >= Duration::from_secs(3)) {
                self.last_want = Some(Instant::now());
                n.send(Msg::SyncWant { rev: a.rev, missing: a.missing(150) });
            }
        } else {
            self.receiving = None;
        }
    }

    pub fn running(&self) -> bool {
        self.node.is_some()
    }

    pub fn running_port(&self) -> u16 {
        self.node.as_ref().map_or(0, |n| n.port)
    }

    /// Start, stop or restart the link so that it matches the settings.
    pub fn sync(&mut self, s: &LinkSettings) {
        let want = if s.enabled && Key::from_hex(&s.key_hex).is_some() { Some((s.key_hex.clone(), s.port, s.peers.clone())) } else { None };
        if want == self.running_with {
            return;
        }
        self.node = None;
        self.peers.clear();
        self.error = None;
        self.bad_peers.clear();
        self.running_with = None;
        if let Some((k, port, peers)) = want {
            match Node::start(Key::from_hex(&k).unwrap(), port, &peers) {
                Ok(n) => {
                    self.bad_peers = n.bad_peers.clone();
                    self.node = Some(n);
                    self.running_with = Some((k, port, peers));
                }
                Err(e) => self.error = Some(e),
            }
        } else if s.enabled {
            self.error = Some("Link is on, but there is no pairing code yet. Create one, or enter the code from your other device.".into());
        }
    }

    /// Read what other devices sent.
    pub fn poll(&mut self) {
        let Some(n) = &self.node else { return };
        while let Some(r) = n.try_recv() {
            let id: String = r.sender.iter().map(|b| format!("{b:02x}")).collect();
            let p = self.peers.entry(id).or_insert(Peer { from: r.from, last: Instant::now(), status: None, links: vec![], noisy: vec![], links_at: None });
            p.from = r.from;
            p.last = Instant::now();
            match r.msg {
                Msg::Status(s) => p.status = Some(s),
                Msg::WifiLinks { links, noisy } => {
                    p.links = links;
                    p.noisy = noisy;
                    p.links_at = Some(Instant::now());
                }
                Msg::Alert(a) => self.alerts.push(a),
                Msg::Arm { grace_secs } => self.arm_command = Some(Some(grace_secs)),
                Msg::Disarm => self.arm_command = Some(None),
                Msg::SyncOffer { rev, fp, chunks, check } => {
                    let _ = &fp;
                    let newer = rev > self.local_rev && self.rx.as_ref().map_or(true, |a| a.rev < rev);
                    if newer {
                        if let Some(a) = Assembler::new(rev, chunks, check) {
                            self.rx = Some(a);
                            self.rx_fp = fp;
                            self.last_want = Some(Instant::now());
                            n.send(Msg::SyncWant { rev, missing: vec![] });
                        }
                    }
                }
                Msg::SyncWant { rev, missing } => {
                    if let Some((orev, _, chunks, _)) = &self.offer {
                        if *orev == rev && self.send_queue.len() < 5000 {
                            if missing.is_empty() {
                                self.send_queue = (0..chunks.len() as u32).collect();
                            } else {
                                for i in missing.into_iter().take(200) {
                                    if !self.send_queue.contains(&i) {
                                        self.send_queue.push_back(i);
                                    }
                                }
                            }
                        }
                    }
                }
                Msg::SyncChunk { rev, idx, data } => {
                    if let (Some(a), Some(bytes)) = (self.rx.as_mut(), b64_decode(&data)) {
                        if a.rev == rev {
                            a.add(idx, bytes);
                            if let Some(done) = a.finish() {
                                self.completed = Some((rev, done));
                                self.rx = None;
                            }
                        }
                    }
                }
            }
        }
        self.peers.retain(|_, p| p.last.elapsed() < Duration::from_secs(600));
    }

    /// Tell the other devices what this one sees, every two seconds.
    pub fn send_status(&mut self, s: Status) {
        let Some(n) = &self.node else { return };
        if self.last_send.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
            self.last_send = Some(Instant::now());
            n.send(Msg::Status(s));
        }
    }

    /// Tell the other devices how disturbed this device's Wi-Fi links look, every two seconds. Router names are scrambled.
    pub fn send_wifi_links(&mut self, key: &Key, readings: &[(String, f32)]) {
        let Some(n) = &self.node else { return };
        if readings.is_empty() {
            return;
        }
        if self.last_links.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
            self.last_links = Some(Instant::now());
            let ids: Vec<(String, f32)> = readings.iter().map(|(b, z)| (key.router_id(b), *z)).collect();
            self.learner.observe(&ids);
            n.send(link::wifi_links_msg(key, readings, &self.learner.noisy()));
        }
    }

    /// This device's Wi-Fi links and those other devices sent in the last 6 seconds, combined. The number is how many
    /// devices took part (this one included).
    pub fn team_wifi(&self, key: &Key, own: &[(String, f32)]) -> (analysis::wifiteam::TeamWifi, usize) {
        let own_ids: Vec<(String, f32)> = own.iter().filter(|(_, z)| z.is_finite()).map(|(b, z)| (key.router_id(b), *z)).collect();
        let fresh: Vec<(&String, Vec<(String, f32)>, &Vec<String>)> = self
            .peers
            .iter()
            .filter(|(_, p)| p.links_at.map_or(false, |t| t.elapsed() < Duration::from_secs(6)))
            .map(|(id, p)| (id, p.links.iter().map(|l| (l.id.clone(), l.z)).collect(), &p.noisy))
            .collect();
        let own_noisy = self.learner.noisy();
        let mut devs = vec![analysis::wifiteam::DeviceLinks { device: "this device", links: &own_ids, noisy: &own_noisy }];
        for (id, l, n) in &fresh {
            devs.push(analysis::wifiteam::DeviceLinks { device: id.as_str(), links: l, noisy: n });
        }
        (analysis::wifiteam::combine(&devs), devs.len())
    }

    /// Forget everything heard from other devices (used when the pairing code is replaced).
    pub fn reset_peers(&mut self) {
        self.peers.clear();
        self.learner = Default::default();
        self.bad_peers.clear();
        self.alerts.clear();
        self.arm_command = None;
        self.rx = None;
        self.receiving = None;
        self.completed = None;
        self.send_queue.clear();
    }

    pub fn send(&self, m: Msg) {
        if let Some(n) = &self.node {
            n.send(m);
        }
    }

    /// Other devices that said they saw movement in the last 15 seconds: (name, place).
    pub fn moving_elsewhere(&self) -> Vec<(String, String)> {
        self.peers
            .values()
            .filter(|p| p.last.elapsed() < Duration::from_secs(15))
            .filter_map(|p| p.status.as_ref())
            .filter(|s| s.wifi == 2 || s.sound == 2)
            .map(|s| (s.name.clone(), s.place.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LOGIC CHECK (no network): this device sees one of two links disturbed, another device sees the other one disturbed.
    /// Alone neither has enough to say anyone is moving; together the team does. The other device's links arrive the way
    /// they travel (scrambled with the shared key), and a device that stopped reporting 10 seconds ago is not counted.
    #[test]
    fn logic_check_two_devices_each_see_a_little() {
        let key = Key::generate();
        let mut rt = LinkRuntime::default();
        let own = vec![("aa:aa:aa:aa:aa:01".to_string(), 3.2), ("aa:aa:aa:aa:aa:02".to_string(), 0.3)];
        // the other device saw the opposite: router 02 disturbed, router 01 quiet
        let Msg::WifiLinks { links, .. } = link::wifi_links_msg(&key, &[("AA:AA:AA:AA:AA:01".to_string(), 0.4), ("aa:aa:aa:aa:aa:02".to_string(), 3.6)], &[]) else { panic!() };
        let addr: SocketAddr = "192.168.1.20:47321".parse().unwrap();
        rt.peers.insert("peer".into(), Peer { from: addr, last: Instant::now(), status: None, links, noisy: vec![], links_at: Some(Instant::now()) });

        let (alone, n_alone) = LinkRuntime::default().team_wifi(&key, &own);
        assert!(n_alone == 1 && !alone.moving, "one device with one disturbed link must not call movement");

        let (team, n) = rt.team_wifi(&key, &own);
        assert_eq!(n, 2);
        assert!(team.moving && team.flagged == 2 && team.usable == 4 && team.devices_flagging == 2, "{team:?}");

        rt.peers.get_mut("peer").unwrap().links_at = Instant::now().checked_sub(Duration::from_secs(10));
        let (stale, n_stale) = rt.team_wifi(&key, &own);
        assert!(n_stale == 1 && !stale.moving, "an old report must not count");
    }
}
