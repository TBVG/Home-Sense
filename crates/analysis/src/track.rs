// SPDX-License-Identifier: AGPL-3.0-or-later
//! Following movement over time.
//!
//! Each second the app gets a fresh guess of where the movement is (a cloud of map cells). One guess is noisy: it can
//! wander by a metre or two, and now and then it jumps somewhere unrelated. A person cannot do that, so the tracker
//! keeps what it believed a second ago, lets it spread by how far a person can walk in a second, and then keeps the
//! part the new guess agrees with. Steady evidence sharpens the track, a single stray guess barely moves it, and
//! evidence that keeps pointing somewhere else moves it there within a few seconds.
//!
//! Nothing is invented: with no guess for a few seconds the track is dropped.

use std::collections::HashMap;

const CELL: f32 = 0.5;
/// The tracker advances once per second, the same rate at which new evidence arrives.
const STEP_MS: u64 = 1000;
/// Not called for this long: forget the track and start again.
const MAX_GAP_MS: u64 = 6000;
/// No guess for this long: the track is dropped.
const HOLD_MS: u64 = 4000;
/// How far (m/s) the position is allowed to drift between guesses.
const SPEED_MPS: f32 = 0.9;
/// A cell the new guess does not cover keeps this share of its weight, so one stray guess cannot erase the track.
const FLOOR: f32 = 0.15;
/// Share of the new guess mixed in as a possible new track, so evidence that moves elsewhere can take over.
const BIRTH: f32 = 0.02;
/// Cells with less than this share are dropped.
const KEEP: f32 = 0.01;

#[derive(Debug, Clone)]
pub struct Track {
    /// (x, y, share), shares sum to 1.
    pub cells: Vec<(f32, f32, f32)>,
    pub cx: f32,
    pub cy: f32,
    /// RMS spread around the centre, metres.
    pub spread_m: f32,
}

#[derive(Default)]
pub struct Tracker {
    p: HashMap<(i32, i32), f32>,
    last_ms: Option<u64>,
    last_obs_ms: u64,
    out: Option<Track>,
}

fn key(x: f32, y: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (y / CELL).floor() as i32)
}

fn centre(k: (i32, i32)) -> (f32, f32) {
    ((k.0 as f32 + 0.5) * CELL, (k.1 as f32 + 0.5) * CELL)
}

fn normalise(m: &mut HashMap<(i32, i32), f32>) -> bool {
    let s: f32 = m.values().sum();
    if !(s.is_finite() && s > 0.0) {
        m.clear();
        return false;
    }
    m.values_mut().for_each(|v| *v /= s);
    true
}

fn diffuse(p: &mut HashMap<(i32, i32), f32>, sigma: f32) {
    if sigma < 0.2 || p.is_empty() {
        return;
    }
    let r = ((2.0 * sigma / CELL).ceil() as i32).clamp(1, 4);
    let mut kernel: Vec<(i32, i32, f32)> = vec![];
    for dx in -r..=r {
        for dy in -r..=r {
            let d2 = ((dx * dx + dy * dy) as f32) * CELL * CELL;
            kernel.push((dx, dy, (-d2 / (2.0 * sigma * sigma)).exp()));
        }
    }
    let ks: f32 = kernel.iter().map(|k| k.2).sum();
    let mut out: HashMap<(i32, i32), f32> = HashMap::with_capacity(p.len() * 4);
    for (k, v) in p.iter() {
        for (dx, dy, w) in &kernel {
            *out.entry((k.0 + dx, k.1 + dy)).or_default() += v * w / ks;
        }
    }
    *p = out;
}

impl Tracker {
    pub fn clear(&mut self) {
        self.p.clear();
        self.last_ms = None;
        self.last_obs_ms = 0;
        self.out = None;
    }

    /// Call as often as you like with the newest guess (`None` when there is none). The track only advances once per
    /// second; in between, the last result is returned again.
    pub fn step(&mut self, now_ms: u64, obs: Option<&[(f32, f32, f32)]>) -> Option<&Track> {
        match self.last_ms {
            Some(t) if now_ms.saturating_sub(t) < STEP_MS => return self.out.as_ref(),
            Some(t) if now_ms.saturating_sub(t) > MAX_GAP_MS => self.clear(),
            _ => {}
        }
        let dt = self.last_ms.map_or(1.0, |t| now_ms.saturating_sub(t) as f32 / 1000.0).min(3.0);
        self.last_ms = Some(now_ms);

        let mut o: HashMap<(i32, i32), f32> = HashMap::new();
        for (x, y, s) in obs.unwrap_or(&[]) {
            if x.is_finite() && y.is_finite() && s.is_finite() && *s > 0.0 {
                *o.entry(key(*x, *y)).or_default() += s;
            }
        }
        let have_obs = normalise(&mut o);
        if have_obs {
            self.last_obs_ms = now_ms;
        } else if now_ms.saturating_sub(self.last_obs_ms) > HOLD_MS {
            self.clear();
            return None;
        }

        diffuse(&mut self.p, SPEED_MPS * dt);
        if have_obs {
            if self.p.is_empty() {
                self.p = o;
            } else {
                for (k, s) in &o {
                    *self.p.entry(*k).or_default() += BIRTH * s;
                }
                let omax = o.values().cloned().fold(0.0f32, f32::max);
                for (k, v) in self.p.iter_mut() {
                    *v *= FLOOR + (1.0 - FLOOR) * o.get(k).copied().unwrap_or(0.0) / omax;
                }
            }
        }
        if !normalise(&mut self.p) {
            self.out = None;
            return None;
        }
        self.p.retain(|_, v| *v >= KEEP);
        if !normalise(&mut self.p) {
            self.out = None;
            return None;
        }
        let cells: Vec<(f32, f32, f32)> = self.p.iter().map(|(k, v)| {
            let (x, y) = centre(*k);
            (x, y, *v)
        }).collect();
        let (cx, cy) = (cells.iter().map(|c| c.0 * c.2).sum::<f32>(), cells.iter().map(|c| c.1 * c.2).sum::<f32>());
        let spread_m = cells.iter().map(|c| c.2 * ((c.0 - cx).powi(2) + (c.1 - cy).powi(2))).sum::<f32>().sqrt();
        self.out = Some(Track { cells, cx, cy, spread_m });
        self.out.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(cx: f32, cy: f32, sigma: f32) -> Vec<(f32, f32, f32)> {
        let mut v = vec![];
        let r = (2.5 * sigma / CELL).ceil() as i32;
        let (bx, by) = key(cx, cy);
        for i in -r..=r {
            for j in -r..=r {
                let (x, y) = centre((bx + i, by + j));
                v.push((x, y, (-((x - cx).powi(2) + (y - cy).powi(2)) / (2.0 * sigma * sigma)).exp()));
            }
        }
        let s: f32 = v.iter().map(|c| c.2).sum();
        v.iter().map(|c| (c.0, c.1, c.2 / s)).collect()
    }

    fn centre_of(c: &[(f32, f32, f32)]) -> (f32, f32) {
        (c.iter().map(|a| a.0 * a.2).sum(), c.iter().map(|a| a.1 * a.2).sum())
    }

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 11) as f32 / (1u64 << 53) as f32).max(1e-7)
        }
        fn normal(&mut self) -> f32 {
            (-2.0 * self.f().ln()).sqrt() * (std::f32::consts::TAU * self.f()).cos()
        }
    }

    /// Walk a simulated person through a 10 m room for two minutes and return the RMS position error (metres) of the raw
    /// guesses and of the tracked position. Every second the guess is the true spot plus 1.2 m of noise, and 15 % of
    /// the time it is a wild miss anywhere in the room. With `pauses` the person stands still every other 10 seconds.
    fn walk(speed: f32, pauses: bool) -> (f32, f32) {
        let mut rng = Rng(0x9E3779B97F4A7C15);
        let mut tr = Tracker::default();
        let (mut raw_sq, mut trk_sq, mut n) = (0.0f32, 0.0f32, 0u32);
        let mut dist = 0.0f32;
        for t in 0..120u64 {
            if !pauses || (t / 10) % 2 == 0 {
                dist += speed;
            }
            let along = dist % 12.0;
            let x = 2.0 + if along < 6.0 { along } else { 12.0 - along };
            let y = 5.0 + 1.5 * (0.2 * dist / speed.max(0.1) * 0.5).sin();
            let (gx, gy) = if rng.f() < 0.15 { (rng.f() * 10.0, rng.f() * 10.0) } else { (x + 1.2 * rng.normal(), y + 1.2 * rng.normal()) };
            let obs = blob(gx, gy, 1.0);
            let est = tr.step(1_000_000 + 1000 * t, Some(&obs)).expect("a track");
            if t >= 5 {
                let (rx, ry) = centre_of(&obs);
                raw_sq += (rx - x).powi(2) + (ry - y).powi(2);
                trk_sq += (est.cx - x).powi(2) + (est.cy - y).powi(2);
                n += 1;
            }
        }
        ((raw_sq / n as f32).sqrt(), (trk_sq / n as f32).sqrt())
    }

    /// SIMULATION (made-up numbers, never reaches the UI): someone pottering about at home, 0.3 m/s with pauses. The
    /// tracked position must be clearly closer to the truth than the raw guesses.
    #[test]
    fn simulation_slow_movement_tracking_beats_raw_guesses() {
        let (raw, trk) = walk(0.3, true);
        println!("slow, with pauses: position error (RMS metres): raw guesses {raw:.2}   tracked {trk:.2}");
        assert!(trk < 0.8 * raw, "raw {raw:.2}, tracked {trk:.2}");
    }

    /// SIMULATION: continuous brisk walking, 0.8 m/s. Here the tracker lags behind and there is little to gain from
    /// smoothing, so the requirement is only that it is not much worse than the raw guesses.
    #[test]
    fn simulation_brisk_walking_not_much_worse() {
        let (raw, trk) = walk(0.8, false);
        println!("brisk walking: position error (RMS metres): raw guesses {raw:.2}   tracked {trk:.2}");
        assert!(trk < 1.25 * raw, "raw {raw:.2}, tracked {trk:.2}");
    }

    /// LOGIC CHECK: a person standing still at (5, 5). One stray guess far away barely moves the track; guesses that keep
    /// pointing to the new spot (8, 5) take the track there within a few seconds.
    #[test]
    fn logic_check_stray_guess_ignored_but_real_move_followed() {
        let mut tr = Tracker::default();
        let mut now = 2_000_000;
        for _ in 0..8 {
            now += 1000;
            tr.step(now, Some(&blob(5.0, 5.0, 0.8)));
        }
        now += 1000;
        let after_stray = tr.step(now, Some(&blob(1.0, 9.0, 0.8))).unwrap().clone();
        assert!(((after_stray.cx - 5.0).powi(2) + (after_stray.cy - 5.0).powi(2)).sqrt() < 1.0, "one stray guess moved the track to {:.1},{:.1}", after_stray.cx, after_stray.cy);
        let mut last = after_stray;
        for _ in 0..6 {
            now += 1000;
            last = tr.step(now, Some(&blob(8.0, 5.0, 0.8))).unwrap().clone();
        }
        assert!(((last.cx - 8.0).powi(2) + (last.cy - 5.0).powi(2)).sqrt() < 1.0, "track did not follow to {:.1},{:.1}", last.cx, last.cy);
    }

    /// LOGIC CHECK: with no guess the track survives a short gap, is dropped after a few seconds, and calling more often
    /// than once a second repeats the last result instead of counting the same evidence twice.
    #[test]
    fn logic_check_gaps_and_rate() {
        let mut tr = Tracker::default();
        assert!(tr.step(3_000_000, None).is_none());
        let first = tr.step(3_001_000, Some(&blob(4.0, 4.0, 0.8))).unwrap().clone();
        let again = tr.step(3_001_400, Some(&blob(9.0, 9.0, 0.8))).unwrap().clone();
        assert_eq!((first.cx, first.cy), (again.cx, again.cy), "a call within the same second must not change the track");
        assert!(tr.step(3_003_000, None).is_some(), "a short gap keeps the track");
        assert!(tr.step(3_007_000, None).is_none(), "a long gap drops it");
    }
}
