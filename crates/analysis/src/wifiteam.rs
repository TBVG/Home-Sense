// SPDX-License-Identifier: AGPL-3.0-or-later
//! Several linked devices' Wi-Fi evidence combined into one answer.
//!
//! Each device reports, for every router it can hear, how disturbed that link looks (`z`, see `fast.rs`; 0 is normal).
//! Noise disturbs single links now and then, so one disturbed link is never enough. Movement is reported only when
//! several links are disturbed together and they make up a fair share of all links the team can see. A person moving
//! in the house disturbs many links at once; noise rarely does.
//!
//! One router misbehaving (restart, channel change) disturbs every device's link to that router but nothing else.
//! That pattern is reported as "router side" and is not counted as movement.

use std::collections::{BTreeSet, HashMap};

/// A link counts as disturbed from this level (same as the single-device rule in `fast.rs`).
pub const Z_FLAG: f32 = 2.5;
/// At least this many disturbed links are needed for movement ...
pub const MIN_FLAGGED: usize = 2;
/// ... and they must be at least this share of all links reported.
pub const MIN_SHARE: f32 = 0.2;

/// A router this device finds disturbed at least this share of the time is noisy (a phone hotspot, a neighbour's flaky router).
pub const NOISY_DUTY: f32 = 0.5;
/// Readings (one every 2 s) needed before a router can be called noisy: 5 minutes.
pub const NOISY_MIN_SAMPLES: u32 = 150;
const MAX_NOISY: usize = 32;

pub struct DeviceLinks<'a> {
    pub device: &'a str,
    /// (scrambled router name, disturbance)
    pub links: &'a [(String, f32)],
    /// Scrambled names of routers this device has learned to distrust.
    pub noisy: &'a [String],
}

/// Learns which routers cannot be trusted: a router whose link looks disturbed most of the time is not telling anyone
/// about movement in the house. One `Learner` lives on each device and is fed every 2 seconds; the devices tell each
/// other what they learned (see `combine`).
#[derive(Default)]
pub struct Learner {
    /// router name -> (share of recent readings that were disturbed, readings seen)
    duty: HashMap<String, (f32, u32)>,
}

impl Learner {
    pub fn observe(&mut self, readings: &[(String, f32)]) {
        for (id, z) in readings.iter().filter(|(_, z)| z.is_finite()) {
            let e = self.duty.entry(id.clone()).or_insert((0.0, 0));
            e.1 = e.1.saturating_add(1);
            // plain average at first, then a slow moving average (about the last 5 minutes)
            let a = 1.0 / e.1.min(NOISY_MIN_SAMPLES) as f32;
            e.0 += a * ((*z >= Z_FLAG) as u8 as f32 - e.0);
        }
        if self.duty.len() > 512 {
            self.duty.clear();
        }
    }

    pub fn noisy(&self) -> Vec<String> {
        let mut v: Vec<String> = self.duty.iter().filter(|(_, (d, n))| *n >= NOISY_MIN_SAMPLES && *d >= NOISY_DUTY).map(|(id, _)| id.clone()).collect();
        v.sort();
        v.truncate(MAX_NOISY);
        v
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeamWifi {
    pub moving: bool,
    pub flagged: usize,
    pub usable: usize,
    pub devices_flagging: usize,
    /// 0 to 1. Lower when only one device sees it, because that device's links share the same surroundings.
    pub confidence: f32,
    /// Every disturbed link is to one router while the other links are quiet: the router changed, not the house.
    pub router_side: bool,
    /// How many routers were left out because the devices have learned they are noisy.
    pub ignored_routers: usize,
}

/// A router is left out when two devices distrust it, or when every device that can hear it distrusts it.
fn ignored_routers<'a>(devs: &'a [DeviceLinks]) -> BTreeSet<&'a str> {
    let mut votes: HashMap<&str, (usize, usize)> = HashMap::new(); // (devices distrusting it, devices hearing it)
    for d in devs {
        for id in d.noisy.iter().collect::<BTreeSet<_>>() {
            votes.entry(id.as_str()).or_default().0 += 1;
        }
        for id in d.links.iter().map(|(id, _)| id).collect::<BTreeSet<_>>() {
            votes.entry(id.as_str()).or_default().1 += 1;
        }
    }
    votes.into_iter().filter(|(_, (bad, hear))| *bad >= 2 || (*bad >= 1 && *bad >= *hear)).map(|(id, _)| id).collect()
}

pub fn combine(devs: &[DeviceLinks]) -> TeamWifi {
    let ignored = ignored_routers(devs);
    let skip = |id: &String| ignored.contains(id.as_str());
    let mut usable = 0usize;
    let mut flagged = 0usize;
    let mut routers: BTreeSet<&str> = BTreeSet::new();
    let mut flagging_devices: BTreeSet<&str> = BTreeSet::new();
    let mut quiet_elsewhere = false;
    let mut all_links_to_flagged_router_flagged = true;
    // first pass: which routers are disturbed
    for d in devs {
        for (id, z) in d.links.iter().filter(|(id, z)| z.is_finite() && !skip(id)) {
            usable += 1;
            if *z >= Z_FLAG {
                flagged += 1;
                routers.insert(id);
                flagging_devices.insert(d.device);
            }
        }
    }
    // second pass: is that router the only thing disturbed, and are its links disturbed everywhere it is heard?
    if routers.len() == 1 {
        let r = *routers.iter().next().unwrap();
        for d in devs {
            for (id, z) in d.links.iter().filter(|(id, z)| z.is_finite() && !skip(id)) {
                if id == r {
                    all_links_to_flagged_router_flagged &= *z >= Z_FLAG;
                } else {
                    quiet_elsewhere = true;
                }
            }
        }
    }
    let router_side = routers.len() == 1 && flagging_devices.len() >= 2 && all_links_to_flagged_router_flagged && quiet_elsewhere;
    let share = if usable == 0 { 0.0 } else { flagged as f32 / usable as f32 };
    let moving = !router_side && flagged >= MIN_FLAGGED && share >= MIN_SHARE;
    let mut confidence = if moving { (share * 2.0).min(1.0) } else { 0.0 };
    if flagging_devices.len() < 2 {
        confidence *= 0.5;
    }
    TeamWifi { moving, flagged, usable, devices_flagging: flagging_devices.len(), confidence, router_side, ignored_routers: ignored.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(zs: &[f32]) -> Vec<(String, f32)> {
        zs.iter().enumerate().map(|(i, z)| (format!("{i:08x}"), *z)).collect()
    }

    /// LOGIC CHECK (hand-made readings): all quiet is not movement.
    #[test]
    fn logic_check_quiet() {
        let (a, b) = (links(&[0.1, 0.3, -0.2]), links(&[0.0, 0.5, 0.2]));
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &[] }, DeviceLinks { device: "B", links: &b, noisy: &[] }]);
        assert!(!r.moving && r.flagged == 0 && r.usable == 6);
    }

    /// LOGIC CHECK: one noisy link out of six is a false alarm and is not reported.
    #[test]
    fn logic_check_single_noisy_link_ignored() {
        let (a, b) = (links(&[4.0, 0.3, 0.2]), links(&[0.0, 0.5, 0.2]));
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &[] }, DeviceLinks { device: "B", links: &b, noisy: &[] }]);
        assert!(!r.moving && r.flagged == 1);
    }

    /// LOGIC CHECK: links disturbed on two devices, to different routers, is movement with good confidence.
    #[test]
    fn logic_check_two_devices_agree() {
        let (a, b) = (links(&[3.5, 0.3, 0.2]), links(&[0.0, 4.2, 0.2]));
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &[] }, DeviceLinks { device: "B", links: &b, noisy: &[] }]);
        assert!(r.moving && r.devices_flagging == 2 && r.confidence > 0.6, "{r:?}");
    }

    /// LOGIC CHECK: the same two disturbed links seen by one device alone are still movement, with half the confidence.
    #[test]
    fn logic_check_one_device_lower_confidence() {
        let (a, b) = (links(&[3.5, 4.0, 0.2]), links(&[0.0, 0.1, 0.2]));
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &[] }, DeviceLinks { device: "B", links: &b, noisy: &[] }]);
        let both = combine(&[DeviceLinks { device: "A", links: &links(&[3.5, 0.1, 0.2]), noisy: &[] }, DeviceLinks { device: "B", links: &links(&[0.0, 4.0, 0.2]), noisy: &[] }]);
        assert!(r.moving && r.devices_flagging == 1);
        assert!(r.confidence < both.confidence);
    }

    /// LOGIC CHECK: both devices see only router 0 disturbed, everything else quiet: the router changed, not the house.
    #[test]
    fn logic_check_router_side() {
        let (a, b) = (links(&[5.0, 0.1, 0.2]), links(&[6.0, 0.3, 0.1]));
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &[] }, DeviceLinks { device: "B", links: &b, noisy: &[] }]);
        assert!(!r.moving && r.router_side, "{r:?}");
    }

    /// SIMULATION (made-up numbers, never reaches the UI): 3 devices hear 4 routers each. On a quiet house every link has
    /// a 3 % chance per second of looking disturbed by noise. With a person moving, 5 links near them are disturbed 80 %
    /// of the time. Over 200 000 simulated seconds each, the team rule must raise far fewer false alarms than
    /// "any disturbed link", and still notice nearly every second of real movement.
    #[test]
    fn simulation_team_beats_single_link() {
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        let ids: Vec<String> = (0..4).map(|i| format!("{i:08x}")).collect();
        let (mut false_any, mut false_team, mut hit_any, mut hit_team) = (0u32, 0u32, 0u32, 0u32);
        const N: u32 = 200_000;
        for moving in [false, true] {
            for _ in 0..N {
                // link k (device d, router r) is "near the person" for the first 5 links when moving
                let mut all: Vec<Vec<(String, f32)>> = vec![vec![]; 3];
                for k in 0..12usize {
                    let near = moving && k < 5;
                    let disturbed = if near { rnd() < 0.8 } else { rnd() < 0.03 };
                    all[k / 4].push((ids[k % 4].clone(), if disturbed { 3.5 } else { 0.2 }));
                }
                let devs: Vec<DeviceLinks> = all.iter().enumerate().map(|(i, l)| DeviceLinks { device: ["A", "B", "C"][i], links: l, noisy: &[] }).collect();
                let team = combine(&devs).moving;
                let any = all.iter().flatten().any(|(_, z)| *z >= Z_FLAG);
                match (moving, any, team) {
                    (false, a, t) => { false_any += a as u32; false_team += t as u32 }
                    (true, a, t) => { hit_any += a as u32; hit_team += t as u32 }
                }
            }
        }
        let pct = |x: u32| 100.0 * x as f32 / N as f32;
        println!("false alarms: any-link {:.2} %  team {:.2} %   |   movement noticed: any-link {:.1} %  team {:.1} %", pct(false_any), pct(false_team), pct(hit_any), pct(hit_team));
        assert!(pct(false_team) < 1.0, "team false alarms too high");
        assert!(pct(false_any) > 20.0 * pct(false_team));
        assert!(pct(hit_team) > 90.0, "team misses too much movement");
    }

    /// LOGIC CHECK: a router disturbed all the time is learned as noisy after 5 minutes of readings; a quiet one and one
    /// that is only disturbed now and then are not; nothing is called noisy too early.
    #[test]
    fn logic_check_learner() {
        let mut l = Learner::default();
        for i in 0..(NOISY_MIN_SAMPLES - 1) {
            l.observe(&[("00000001".into(), 5.0), ("00000002".into(), 0.1), ("00000003".into(), if i % 10 == 0 { 4.0 } else { 0.2 })]);
        }
        assert!(l.noisy().is_empty(), "too early to tell");
        l.observe(&[("00000001".into(), 5.0), ("00000002".into(), 0.1), ("00000003".into(), 0.2)]);
        assert_eq!(l.noisy(), vec!["00000001".to_string()]);
    }

    /// LOGIC CHECK: a router is left out when two devices distrust it, or when the only device that hears it does; one device
    /// distrusting a router that others hear fine is not enough, because that may be that device's own surroundings.
    #[test]
    fn logic_check_ignoring_noisy_routers() {
        let hot = "000000aa".to_string();
        let with_hot = |z: f32| -> Vec<(String, f32)> { vec![(hot.clone(), z), ("00000001".into(), 0.1), ("00000002".into(), 0.2)] };
        let (a, b, c) = (with_hot(5.0), with_hot(5.0), with_hot(5.0));
        let noisy = vec![hot.clone()];
        // two of three devices distrust it: ignored, so no movement is reported
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &noisy }, DeviceLinks { device: "B", links: &b, noisy: &noisy }, DeviceLinks { device: "C", links: &c, noisy: &[] }]);
        assert!(!r.moving && r.ignored_routers == 1 && r.usable == 6, "{r:?}");
        // only one of three distrusts it: kept
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &noisy }, DeviceLinks { device: "B", links: &b, noisy: &[] }, DeviceLinks { device: "C", links: &c, noisy: &[] }]);
        assert_eq!(r.ignored_routers, 0);
        // a single device that is the only one hearing the router and distrusts it: ignored
        let r = combine(&[DeviceLinks { device: "A", links: &a, noisy: &noisy }]);
        assert_eq!(r.ignored_routers, 1);
    }

    /// SIMULATION (made-up numbers, never reaches the UI): 3 devices each hear 4 routers in a quiet house, but one router
    /// is a phone hotspot that looks disturbed 80 % of the time on every device (the other links 3 % of the time). Each
    /// device learns for 10 simulated minutes and tells the others. Over the next 100 000 simulated seconds, compare
    /// false alarms with and without what was learned.
    #[test]
    fn simulation_learning_removes_noisy_router() {
        let mut seed: u64 = 0xD1B54A32D192ED03;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        let ids: Vec<String> = (0..4).map(|i| format!("{i:08x}")).collect();
        let mut learners = [Learner::default(), Learner::default(), Learner::default()];
        let tick = |rnd: &mut dyn FnMut() -> f32| -> Vec<Vec<(String, f32)>> {
            (0..3).map(|_| ids.iter().enumerate().map(|(r, id)| (id.clone(), if rnd() < if r == 0 { 0.8 } else { 0.03 } { 3.5 } else { 0.2 })).collect()).collect()
        };
        for _ in 0..300 {
            let all = tick(&mut rnd);
            for (l, links) in learners.iter_mut().zip(&all) {
                l.observe(links);
            }
        }
        let noisy: Vec<Vec<String>> = learners.iter().map(|l| l.noisy()).collect();
        assert!(noisy.iter().all(|n| n == &vec![ids[0].clone()]), "every device should have learned the hotspot: {noisy:?}");
        let (mut without, mut with) = (0u32, 0u32);
        const N: u32 = 100_000;
        for _ in 0..N {
            let all = tick(&mut rnd);
            let names = ["A", "B", "C"];
            let plain: Vec<DeviceLinks> = all.iter().enumerate().map(|(i, l)| DeviceLinks { device: names[i], links: l, noisy: &[] }).collect();
            let taught: Vec<DeviceLinks> = all.iter().enumerate().map(|(i, l)| DeviceLinks { device: names[i], links: l, noisy: &noisy[i] }).collect();
            without += combine(&plain).moving as u32;
            with += combine(&taught).moving as u32;
        }
        let pct = |x: u32| 100.0 * x as f32 / N as f32;
        println!("false alarms with a noisy hotspot: without learning {:.1} %   with learning {:.2} %", pct(without), pct(with));
        // the "one router changed" rule already catches many hotspot cases; learning removes most of the rest
        assert!(pct(without) > 10.0, "the hotspot should cause false alarms without learning");
        assert!(pct(with) < 5.0 && pct(with) * 4.0 < pct(without), "learning should cut false alarms at least 4 times");
    }
}
