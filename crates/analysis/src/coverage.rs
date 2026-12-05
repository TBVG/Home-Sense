// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which parts of the home one computer can watch.
//!
//! Wi-Fi movement is only seen near the invisible line between a router and this computer, and sound only a few
//! metres around the computer. This turns that into a picture: a number from 0 (blind) to 1 (watched) for each
//! square of the floor. The widths are assumptions, not measurements, so the picture is a guide and not a promise.

use crate::aploc::ApFit;

/// How far from the line to a router a moving person still disturbs it (metres). A guess.
pub const LINK_HALF_WIDTH_M: f32 = 0.8;
/// How far the sound reaches (metres). From the sound tests, a person is seen up to about this far.
pub const SOUND_REACH_M: f32 = 3.5;
/// A fitted router further than this from a firm position has too uncertain a line to count fully.
const CELL_M: f32 = 0.5;

pub struct Grid {
    pub x0: f32,
    pub y0: f32,
    pub cell: f32,
    pub nx: usize,
    pub ny: usize,
    pub v: Vec<f32>,
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let l2 = abx * abx + aby * aby;
    let t = if l2 < 1e-6 { 0.0 } else { (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / l2).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * abx).hypot(p.1 - a.1 - t * aby)
}

/// Coverage of `region` (x0, x1, y0, y1) for a computer at `laptop`.
pub fn grid(laptop: (f32, f32), fits: &[ApFit], region: (f32, f32, f32, f32), sound: bool) -> Grid {
    let (x0, x1, y0, y1) = region;
    let nx = (((x1 - x0) / CELL_M).ceil() as usize).max(1);
    let ny = (((y1 - y0) / CELL_M).ceil() as usize).max(1);
    let mut v = vec![0.0f32; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let p = (x0 + (i as f32 + 0.5) * CELL_M, y0 + (j as f32 + 0.5) * CELL_M);
            let mut best = 0.0f32;
            for f in fits {
                // a router whose position is uncertain counts as the average over the positions that fit as well
                let points: Vec<(f32, f32)> = if f.cands.is_empty() { vec![(f.x, f.y)] } else { f.cands.clone() };
                let c = points.iter().map(|a| (-0.5 * (dist_to_segment(p, *a, laptop) / (LINK_HALF_WIDTH_M / 2.0 + 0.2)).powi(2)).exp()).sum::<f32>() / points.len() as f32;
                best = best.max(c);
            }
            if sound {
                let d = (p.0 - laptop.0).hypot(p.1 - laptop.1);
                best = best.max(((SOUND_REACH_M + 0.5 - d) / 1.0).clamp(0.0, 1.0));
            }
            v[j * nx + i] = best;
        }
    }
    Grid { x0, y0, cell: CELL_M, nx, ny, v }
}

impl Grid {
    /// Watched where either grid is watched. Both must cover the same region.
    pub fn union_with(&mut self, other: &Grid) {
        if self.v.len() == other.v.len() {
            for (a, b) in self.v.iter_mut().zip(&other.v) {
                *a = a.max(*b);
            }
        }
    }

    /// Share (0 to 100) of the squares inside `area` (x0, x1, y0, y1) that are watched at least half as well as the best case.
    pub fn watched_percent(&self, area: (f32, f32, f32, f32)) -> f32 {
        let (mut n, mut w) = (0usize, 0usize);
        for j in 0..self.ny {
            for i in 0..self.nx {
                let (x, y) = (self.x0 + (i as f32 + 0.5) * self.cell, self.y0 + (j as f32 + 0.5) * self.cell);
                if x >= area.0 && x <= area.1 && y >= area.2 && y <= area.3 {
                    n += 1;
                    if self.v[j * self.nx + i] >= 0.5 {
                        w += 1;
                    }
                }
            }
        }
        if n == 0 { 0.0 } else { w as f32 / n as f32 * 100.0 }
    }

    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (i, j) = (((x - self.x0) / self.cell).floor(), ((y - self.y0) / self.cell).floor());
        if i < 0.0 || j < 0.0 || i as usize >= self.nx || j as usize >= self.ny {
            return 0.0;
        }
        self.v[j as usize * self.nx + i as usize]
    }
}

/// The candidate computer position (from `candidates`) that watches the largest share of `area`, with that share.
pub fn best_spot(candidates: &[(f32, f32)], fits: &[ApFit], region: (f32, f32, f32, f32), area: (f32, f32, f32, f32)) -> Option<((f32, f32), f32)> {
    candidates.iter().map(|c| (*c, grid(*c, fits, region, true).watched_percent(area))).max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(x: f32, y: f32) -> ApFit {
        ApFit { bssid: "r".into(), ssid: None, x, y, exponent: 2.5, rmse_db: 1.0, radius_m: 0.5, spots: 10, cands: vec![] }
    }

    /// MATH CHECK (hand-made geometry): cells on the line to a router and near the computer count as watched, far corners do not,
    /// and moving the computer to the middle watches more than leaving it in a corner.
    #[test]
    fn math_check_coverage_geometry() {
        let area = (0.0, 12.0, 0.0, 8.0);
        let g = grid((1.0, 1.0), &[fit(11.0, 1.0)], area, true);
        assert!(g.at(6.0, 1.0) > 0.9, "on the line");
        assert!(g.at(6.0, 5.0) < 0.1, "off the line, beyond sound");
        assert!(g.at(2.0, 2.0) > 0.9, "near the computer, by sound");
        assert!(g.at(11.0, 7.0) < 0.1);
        let corner = g.watched_percent(area);
        let mid = grid((6.0, 4.0), &[fit(11.0, 1.0)], area, true).watched_percent(area);
        assert!(mid > corner, "{mid} vs {corner}");
        let (best, pct) = best_spot(&[(1.0, 1.0), (6.0, 4.0)], &[fit(11.0, 1.0)], area, area).unwrap();
        assert_eq!(best, (6.0, 4.0));
        assert!((pct - mid).abs() < 1e-3);
    }
}
