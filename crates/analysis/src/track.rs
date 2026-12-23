// SPDX-License-Identifier: AGPL-3.0-or-later
//! Smoothing the movement cloud over time.
//!
//! The drawn cloud is a running average of the recent probability maps. A single stray estimate only shifts it a
//! little; estimates that keep pointing at a new place move it there. There is deliberately no prediction of where a
//! walker is heading.

use std::collections::BTreeMap;

/// How quickly new evidence takes over, in seconds.
const TAU_S: f32 = 4.0;
/// No single step counts for more than this much time.
const MAX_STEP_S: f32 = 1.0;
/// After this long with no evidence the old position is forgotten.
const FORGET_MS: u64 = 10_000;

#[derive(Debug, Clone)]
pub struct Smoothed {
    /// (x, y, share) of the cells worth drawing; shares sum to 1.
    pub cells: Vec<(f32, f32, f32)>,
    pub cx: f32,
    pub cy: f32,
    pub spread_m: f32,
}

#[derive(Default)]
pub struct Tracker {
    belief: BTreeMap<(i32, i32), f32>,
    last_ms: u64,
}

impl Tracker {
    pub fn reset(&mut self) {
        self.belief.clear();
    }

    pub fn update(&mut self, now_ms: u64, cells: &[(f32, f32, f32)]) -> Option<Smoothed> {
        let total: f32 = cells.iter().map(|c| c.2).sum();
        if !(total > 0.0) {
            return None;
        }
        let gap = now_ms.saturating_sub(self.last_ms);
        let alpha = if self.belief.is_empty() || gap > FORGET_MS {
            self.belief.clear();
            1.0
        } else {
            1.0 - (-(gap as f32 / 1000.0).min(MAX_STEP_S) / TAU_S).exp()
        };
        self.last_ms = now_ms;
        for p in self.belief.values_mut() {
            *p *= 1.0 - alpha;
        }
        // cells sit on a fine grid (centimetres), so the same place gets the same key even if the area shifts
        for (x, y, p) in cells {
            *self.belief.entry(((x * 100.0).round() as i32, (y * 100.0).round() as i32)).or_insert(0.0) += alpha * p / total;
        }
        self.belief.retain(|_, p| *p > 1e-5);
        let sum: f32 = self.belief.values().sum();
        let max = self.belief.values().fold(0.0f32, |a, b| a.max(*b));
        let mut out: Vec<(f32, f32, f32)> = self.belief.iter().filter(|(_, p)| **p >= 0.05 * max).map(|((x, y), p)| (*x as f32 / 100.0, *y as f32 / 100.0, *p / sum)).collect();
        let kept: f32 = out.iter().map(|c| c.2).sum();
        out.iter_mut().for_each(|c| c.2 /= kept);
        let cx: f32 = out.iter().map(|c| c.0 * c.2).sum();
        let cy: f32 = out.iter().map(|c| c.1 * c.2).sum();
        let spread_m = out.iter().map(|c| ((c.0 - cx).powi(2) + (c.1 - cy).powi(2)) * c.2).sum::<f32>().sqrt();
        Some(Smoothed { cells: out, cx, cy, spread_m })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [(f32, f32, f32); 1] = [(1.0, 1.0, 1.0)];
    const B: [(f32, f32, f32); 1] = [(9.0, 1.0, 1.0)];

    fn run(t: &mut Tracker, from_ms: u64, secs: u64, cells: &[(f32, f32, f32)]) -> Smoothed {
        (1..=secs * 2).map(|i| t.update(from_ms + i * 500, cells).unwrap()).last().unwrap()
    }

    #[test]
    fn one_stray_guess_barely_moves_it() {
        let mut t = Tracker::default();
        run(&mut t, 0, 10, &A);
        let s = t.update(10_500, &B).unwrap();
        assert!(s.cx < 2.0, "{}", s.cx);
    }

    #[test]
    fn steady_evidence_moves_it() {
        let mut t = Tracker::default();
        run(&mut t, 0, 10, &A);
        let s = run(&mut t, 10_000, 20, &B);
        assert!(s.cx > 8.8, "{}", s.cx);
    }

    #[test]
    fn a_long_gap_starts_again() {
        let mut t = Tracker::default();
        run(&mut t, 0, 5, &A);
        assert_eq!(t.update(60_000, &B).unwrap().cx, 9.0);
        assert!(t.update(61_000, &[]).is_none());
    }
}
