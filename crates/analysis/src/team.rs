// SPDX-License-Identifier: AGPL-3.0-or-later
//! Linked devices working as a team on one shared house plan.
//!
//! One device's sound gives only a distance, so the person could be anywhere on a circle around it. Two devices on the same
//! floor give two circles, and the person is where they cross. Two circles cross in two places, so a second clue is
//! needed to pick one: a third device, the edge of the mapped home, or the Wi-Fi estimate. Without one the answer is
//! reported as ambiguous.

use storage::Floor;

pub struct Ring {
    pub x: f32,
    pub y: f32,
    pub range: f32,
}

pub struct Fix {
    pub x: f32,
    pub y: f32,
    pub spread_m: f32,
    /// Two separate places fit equally well.
    pub ambiguous: bool,
    pub devices: usize,
    /// (x, y, share of probability), shares sum to 1.
    pub cells: Vec<(f32, f32, f32)>,
}

const STEP: f32 = 0.25;

/// Combine sound distances from several devices. `allowed` is the mapped area, `prior` is an optional (x, y, spread) from Wi-Fi.
pub fn fuse(rings: &[Ring], region: (f32, f32, f32, f32), allowed: Option<(f32, f32, f32, f32)>, prior: Option<(f32, f32, f32)>) -> Option<Fix> {
    if rings.len() < 2 {
        return None;
    }
    let sig: Vec<f32> = rings.iter().map(|r| 0.3 + 0.08 * r.range).collect();
    let (x0, x1, y0, y1) = region;
    let (nx, ny) = ((((x1 - x0) / STEP).ceil() as usize).max(1), (((y1 - y0) / STEP).ceil() as usize).max(1));
    let mut cells: Vec<(f32, f32, f32)> = Vec::new(); // (x, y, chi-square)
    let mut best = f32::MAX;
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (x0 + (i as f32 + 0.5) * STEP, y0 + (j as f32 + 0.5) * STEP);
            if let Some((a0, a1, b0, b1)) = allowed {
                if x < a0 || x > a1 || y < b0 || y > b1 {
                    continue;
                }
            }
            let mut chi: f32 = rings.iter().zip(&sig).map(|(r, s)| (((x - r.x).hypot(y - r.y) - r.range) / s).powi(2)).sum();
            if let Some((px, py, ps)) = prior {
                chi += ((x - px).hypot(y - py) / ps.max(0.8)).powi(2);
            }
            best = best.min(chi);
            cells.push((x, y, chi));
        }
    }
    // the circles must agree with each other, otherwise they are about different things
    if cells.is_empty() || best > 3.0 * rings.len() as f32 + 3.0 {
        return None;
    }
    let mut kept: Vec<(f32, f32, f32)> = cells.into_iter().map(|c| (c.0, c.1, (-0.5 * (c.2 - best)).exp())).filter(|c| c.2 >= 0.05).collect();
    let total: f32 = kept.iter().map(|c| c.2).sum();
    for c in kept.iter_mut() {
        c.2 /= total;
    }
    let mean = |v: &[(f32, f32, f32)]| {
        let w: f32 = v.iter().map(|c| c.2).sum();
        let (cx, cy) = (v.iter().map(|c| c.0 * c.2).sum::<f32>() / w, v.iter().map(|c| c.1 * c.2).sum::<f32>() / w);
        (cx, cy, (v.iter().map(|c| ((c.0 - cx).powi(2) + (c.1 - cy).powi(2)) * c.2).sum::<f32>() / w).sqrt(), w)
    };
    // two places? start from the best cell and the cell furthest from it that still fits, then split cells between the two
    let top = kept.iter().fold(kept[0], |a, c| if c.2 > a.2 { *c } else { a });
    let far = kept.iter().fold(top, |a, c| if (c.0 - top.0).hypot(c.1 - top.1) > (a.0 - top.0).hypot(a.1 - top.1) { *c } else { a });
    let mut ambiguous = false;
    let (mut ax, mut ay, mut bx, mut by) = (top.0, top.1, far.0, far.1);
    if (far.0 - top.0).hypot(far.1 - top.1) > 1.5 {
        for _ in 0..6 {
            let (mut a, mut b): (Vec<_>, Vec<_>) = (vec![], vec![]);
            for c in &kept {
                if (c.0 - ax).hypot(c.1 - ay) <= (c.0 - bx).hypot(c.1 - by) { a.push(*c) } else { b.push(*c) }
            }
            if a.is_empty() || b.is_empty() {
                break;
            }
            let (ma, mb) = (mean(&a), mean(&b));
            (ax, ay, bx, by) = (ma.0, ma.1, mb.0, mb.1);
        }
        let (mut wa, mut wb) = (0.0, 0.0);
        for c in &kept {
            if (c.0 - ax).hypot(c.1 - ay) <= (c.0 - bx).hypot(c.1 - by) { wa += c.2 } else { wb += c.2 }
        }
        // two places only when there is a real gap between them, not when one wide blob is cut in half
        let (mut ca, mut cb): (Vec<(f32, f32)>, Vec<(f32, f32)>) = (vec![], vec![]);
        for c in &kept {
            if (c.0 - ax).hypot(c.1 - ay) <= (c.0 - bx).hypot(c.1 - by) { ca.push((c.0, c.1)) } else { cb.push((c.0, c.1)) }
        }
        let gap = ca.iter().map(|p| cb.iter().map(|q| (p.0 - q.0).hypot(p.1 - q.1)).fold(f32::MAX, f32::min)).fold(f32::MAX, f32::min);
        ambiguous = gap > 1.0 && wa.min(wb) >= 0.25;
    }
    let (cx, cy, sp, _) = mean(&kept);
    Some(Fix { x: cx, y: cy, spread_m: sp, ambiguous, devices: rings.len(), cells: kept })
}

/// A short fingerprint of a house plan (floors, walls, furniture, doors and windows, rounded to 10 cm), so linked devices
/// can tell whether they are using the same plan. Spots and Wi-Fi readings are left out because every device has its own.
pub fn plan_fingerprint(floors: &[Floor]) -> String {
    let mut items: Vec<String> = vec![];
    for f in floors {
        let q = |v: f32| (v * 10.0).round() as i64;
        items.push(format!("F{}", f.level));
        for w in &f.walls {
            let (a, b) = ((q(w.a.0), q(w.a.1)), (q(w.b.0), q(w.b.1)));
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            items.push(format!("W{}:{:?}{:?}", f.level, a, b));
        }
        for o in &f.objects {
            items.push(format!("O{}:{:?}:{}:{}", f.level, o.kind, q(o.x), q(o.y)));
        }
        for o in &f.openings {
            items.push(format!("P{}:{:?}:{}:{}", f.level, o.kind, q(o.x), q(o.y)));
        }
    }
    items.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    for s in &items {
        for b in s.bytes().chain(std::iter::once(b'|')) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rings(person: (f32, f32), devs: &[(f32, f32)]) -> Vec<Ring> {
        devs.iter().map(|d| Ring { x: d.0, y: d.1, range: (person.0 - d.0).hypot(person.1 - d.1) }).collect()
    }

    /// MATH CHECK (hand-made geometry): three devices find a person exactly; two devices find two places unless the edge of the
    /// home rules one out; rings that cannot meet are refused.
    #[test]
    fn math_check_team_rings() {
        let region = (-2.0, 12.0, -6.0, 12.0);
        let person = (3.0, 4.0);
        let three = fuse(&rings(person, &[(0.0, 0.0), (8.0, 0.0), (4.0, 10.0)]), region, None, None).unwrap();
        assert!(!three.ambiguous);
        assert!((three.x - 3.0).abs() < 0.4 && (three.y - 4.0).abs() < 0.4, "{} {}", three.x, three.y);
        let two = fuse(&rings(person, &[(0.0, 0.0), (8.0, 0.0)]), region, None, None).unwrap();
        assert!(two.ambiguous, "two circles cross in two places");
        let walled = fuse(&rings(person, &[(0.0, 0.0), (8.0, 0.0)]), region, Some((-1.0, 11.0, -0.5, 11.0)), None).unwrap();
        assert!(!walled.ambiguous && (walled.y - 4.0).abs() < 0.5, "{} {}", walled.x, walled.y);
        let hinted = fuse(&rings(person, &[(0.0, 0.0), (8.0, 0.0)]), region, None, Some((3.0, 3.0, 2.0))).unwrap();
        assert!(!hinted.ambiguous && hinted.y > 0.0);
        let far = vec![Ring { x: 0.0, y: 0.0, range: 1.0 }, Ring { x: 20.0, y: 0.0, range: 1.0 }];
        assert!(fuse(&far, region, None, None).is_none(), "rings that cannot meet");
        assert!(fuse(&rings(person, &[(0.0, 0.0)]), region, None, None).is_none(), "one ring is not enough");
    }

    /// MATH CHECK: the plan fingerprint ignores order and tiny differences, and notices a moved wall.
    #[test]
    fn math_check_plan_fingerprint() {
        use storage::UserWall;
        let mk = |walls: Vec<UserWall>| Floor { id: "x".into(), name: "G".into(), level: 0, spots: vec![], openings: vec![], room_scans: vec![], objects: vec![], walls, computer: None };
        let w = |a: (f32, f32), b: (f32, f32)| UserWall { id: "w".into(), a, b };
        let f1 = mk(vec![w((0.0, 0.0), (5.0, 0.0)), w((5.0, 0.0), (5.0, 4.0))]);
        let f2 = mk(vec![w((5.0, 4.0), (5.0, 0.0)), w((0.0, 0.01), (5.0, 0.0))]);
        let f3 = mk(vec![w((0.0, 0.0), (5.5, 0.0)), w((5.0, 0.0), (5.0, 4.0))]);
        assert_eq!(plan_fingerprint(&[f1.clone()]), plan_fingerprint(&[f2]));
        assert_ne!(plan_fingerprint(&[f1]), plan_fingerprint(&[f3]));
    }
}
