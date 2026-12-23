// SPDX-License-Identifier: AGPL-3.0-or-later
//! Combining the Wi-Fi links of several devices, and learning which routers are noisy.
//!
//! A "link" is one router as heard by one device. Routers are identified by opaque numbers (the scrambled names
//! sent between devices). Thresholds are unvalidated design choices.

use std::collections::{BTreeMap, HashMap, HashSet};

/// A link at or above this disturbance level (0..1) counts as disturbed.
pub const DISTURBED: f32 = 0.5;
/// Share of all links that must be disturbed before the team calls it movement.
const MIN_FRACTION: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub router: u64,
    pub level: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// Fewer than two devices have usable links.
    Alone,
    Quiet,
    /// Only one router is changing, and every device that hears it sees the change.
    RouterFault,
    Moving,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Team {
    pub verdict: Verdict,
    pub devices: usize,
    pub links: usize,
    pub disturbed: usize,
}

/// `devices` holds the links of each device, this one included.
pub fn judge(devices: &[Vec<Link>], ignored: &HashSet<u64>) -> Team {
    // per router: (devices hearing it, devices seeing it disturbed)
    let mut routers: HashMap<u64, (usize, usize)> = HashMap::new();
    let (mut n_dev, mut links, mut disturbed) = (0, 0, 0);
    for d in devices {
        // one vote per router per device
        let mut own: BTreeMap<u64, f32> = BTreeMap::new();
        for l in d.iter().filter(|l| !ignored.contains(&l.router)) {
            let e = own.entry(l.router).or_insert(0.0);
            *e = e.max(l.level);
        }
        if own.is_empty() {
            continue;
        }
        n_dev += 1;
        for (r, level) in own {
            let e = routers.entry(r).or_default();
            e.0 += 1;
            links += 1;
            if level >= DISTURBED {
                e.1 += 1;
                disturbed += 1;
            }
        }
    }
    let changing: Vec<&(usize, usize)> = routers.values().filter(|r| r.1 > 0).collect();
    let verdict = if n_dev < 2 {
        Verdict::Alone
    } else if changing.len() == 1 && changing[0].0 >= 2 && changing[0].0 == changing[0].1 {
        Verdict::RouterFault
    } else if disturbed >= 2 && disturbed as f32 >= MIN_FRACTION * links as f32 {
        Verdict::Moving
    } else {
        Verdict::Quiet
    };
    Team { verdict, devices: n_dev, links, disturbed }
}

/// Observations needed before a router can be called noisy.
const MIN_SEEN: u32 = 120;
/// Counts are halved at this size, so a router that calms down is forgiven.
const MAX_SEEN: u32 = 400;
const MAX_ROUTERS: usize = 256;

/// Learns routers that keep changing while everything else is calm (a phone hotspot, for example).
#[derive(Default, Debug, Clone)]
pub struct Noise {
    /// router -> (observations, observations in which it changed alone)
    pub counts: HashMap<u64, (u32, u32)>,
}

impl Noise {
    /// Call once per fresh scan with this device's links and the routers other devices currently see disturbed.
    pub fn observe(&mut self, own: &[Link], others_disturbed: &HashSet<u64>) {
        // With fewer than three routers there is no way to tell a noisy router from someone moving.
        if own.len() < 3 {
            return;
        }
        let mut all: HashSet<u64> = others_disturbed.clone();
        all.extend(own.iter().filter(|l| l.level >= DISTURBED).map(|l| l.router));
        for l in own {
            if self.counts.len() >= MAX_ROUTERS && !self.counts.contains_key(&l.router) {
                continue;
            }
            // routers already known to be noisy must not hide another noisy router
            let alone = l.level >= DISTURBED && all.iter().all(|r| *r == l.router || self.is_noisy(*r));
            let c = self.counts.entry(l.router).or_default();
            c.0 += 1;
            c.1 += alone as u32;
            if c.0 >= MAX_SEEN {
                *c = (c.0 / 2, c.1 / 2);
            }
        }
    }

    pub fn is_noisy(&self, router: u64) -> bool {
        self.counts.get(&router).map_or(false, |(seen, alone)| *seen >= MIN_SEEN && *alone * 5 >= *seen * 2)
    }

    pub fn noisy(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self.counts.keys().copied().filter(|r| self.is_noisy(*r)).collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(levels: &[(u64, f32)]) -> Vec<Link> {
        levels.iter().map(|(router, level)| Link { router: *router, level: *level }).collect()
    }

    #[test]
    fn several_links_together_is_movement() {
        let t = judge(&[dev(&[(1, 0.9), (2, 0.0)]), dev(&[(1, 0.0), (3, 0.8)])], &HashSet::new());
        assert_eq!((t.verdict, t.disturbed, t.links), (Verdict::Moving, 2, 4));
    }

    #[test]
    fn one_link_is_not_movement() {
        let t = judge(&[dev(&[(1, 0.9), (2, 0.0)]), dev(&[(1, 0.0), (2, 0.0)])], &HashSet::new());
        assert_eq!(t.verdict, Verdict::Quiet);
    }

    #[test]
    fn one_router_changing_everywhere_is_a_router_fault() {
        let t = judge(&[dev(&[(1, 0.9), (2, 0.0)]), dev(&[(1, 0.9), (2, 0.0)]), dev(&[(1, 0.7), (3, 0.0)])], &HashSet::new());
        assert_eq!(t.verdict, Verdict::RouterFault);
    }

    #[test]
    fn a_single_device_is_alone_and_ignored_routers_do_not_vote() {
        assert_eq!(judge(&[dev(&[(1, 0.9), (2, 0.9)])], &HashSet::new()).verdict, Verdict::Alone);
        let ignored: HashSet<u64> = [3].into();
        let t = judge(&[dev(&[(1, 0.0), (3, 0.9)]), dev(&[(2, 0.0), (3, 0.9), (1, 0.9)])], &ignored);
        assert_eq!((t.verdict, t.disturbed), (Verdict::Quiet, 1));
    }

    #[test]
    fn a_router_that_changes_alone_becomes_noisy_and_can_recover() {
        let mut n = Noise::default();
        let noisy = dev(&[(1, 0.9), (2, 0.0), (3, 0.0)]);
        let calm = dev(&[(1, 0.0), (2, 0.0), (3, 0.0)]);
        for _ in 0..MIN_SEEN {
            n.observe(&noisy, &HashSet::new());
        }
        assert_eq!(n.noisy(), vec![1]);
        for _ in 0..1000 {
            n.observe(&calm, &HashSet::new());
        }
        assert!(n.noisy().is_empty());
    }

    #[test]
    fn people_moving_do_not_make_routers_noisy() {
        let mut n = Noise::default();
        for _ in 0..200 {
            n.observe(&dev(&[(1, 0.9), (2, 0.9), (3, 0.0)]), &HashSet::new());
        }
        assert!(n.noisy().is_empty());
    }
}
