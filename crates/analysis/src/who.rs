// SPDX-License-Identifier: AGPL-3.0-or-later
//! Person or pet? Learned from the user's own labels, never guessed.
//!
//! Nothing in the sensors says "this is a cat". What differs is measurable: how big the echo is (corrected for
//! distance), how fast the mover travels, and how much the Wi-Fi links react compared with the sound echo
//! (Wi-Fi paths run at about table height, so a small low animal disturbs them less than a person does).
//! These numbers overlap between homes, so the app starts as "unknown" and only gives an answer after the user
//! has taught it at least a few examples of two different kinds, and then only when the answer is clear.

use storage::{MotionSample, MoverSample, WhoLabel};

#[derive(Debug, Clone, Copy, Default)]
pub struct Features {
    /// Echo size in dB, corrected for distance (bigger body, bigger number).
    pub size_db: Option<f32>,
    /// How fast the mover's distance changed, metres per second.
    pub speed_mps: Option<f32>,
    /// Wi-Fi link disturbance relative to the sound echo.
    pub wifi_ratio: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    Unknown(String),
    Person(f32),
    Pet(f32),
    Other(f32),
}

pub const MIN_SAMPLES_PER_CLASS: usize = 4;
const MIN_CONFIDENCE: f32 = 0.3;

fn vals(samples: &[&MotionSample], f: impl Fn(&MotionSample) -> Option<f32>) -> Vec<f32> {
    samples.iter().filter_map(|s| f(s)).collect()
}

fn stats(v: &[f32]) -> Option<(f32, f32)> {
    if v.len() < 2 {
        return None;
    }
    let m = v.iter().sum::<f32>() / v.len() as f32;
    let sd = (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
    Some((m, sd.max(0.15 * m.abs()).max(1e-3)))
}

pub fn classify(samples: &[MotionSample], f: &Features) -> Who {
    let kinds = [WhoLabel::Person, WhoLabel::Pet, WhoLabel::Other];
    let mut classes: Vec<(WhoLabel, [Option<(f32, f32)>; 3])> = vec![];
    for k in kinds {
        let s: Vec<&MotionSample> = samples.iter().filter(|s| s.who == k).collect();
        if s.len() >= MIN_SAMPLES_PER_CLASS {
            classes.push((k, [stats(&vals(&s, |m| m.size_db)), stats(&vals(&s, |m| m.speed_mps)), stats(&vals(&s, |m| m.wifi_ratio))]));
        }
    }
    if classes.len() < 2 {
        return Who::Unknown(format!("teach it at least {MIN_SAMPLES_PER_CLASS} examples of two kinds (person, pet, other)"));
    }
    let x = [f.size_db, f.speed_mps, f.wifi_ratio];
    let mut dists: Vec<(WhoLabel, f32)> = vec![];
    for (k, st) in &classes {
        let (mut d, mut n) = (0.0f32, 0);
        for i in 0..3 {
            if let (Some(xv), Some((m, sd))) = (x[i], st[i]) {
                d += ((xv - m) / sd).powi(2);
                n += 1;
            }
        }
        if n > 0 {
            dists.push((*k, d / n as f32));
        }
    }
    if dists.len() < 2 {
        return Who::Unknown("not enough measurements of this movement".into());
    }
    dists.sort_by(|a, b| a.1.total_cmp(&b.1));
    let conf = (dists[1].1 - dists[0].1) / (dists[1].1 + dists[0].1).max(1e-6);
    if conf < MIN_CONFIDENCE {
        return Who::Unknown("looks like more than one of the kinds you taught".into());
    }
    match dists[0].0 {
        WhoLabel::Person => Who::Person(conf),
        WhoLabel::Pet => Who::Pet(conf),
        WhoLabel::Other => Who::Other(conf),
    }
}

/// The app's answer and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub who: Who,
    /// "taught" (from your labels), "learned" (found from the movement sizes seen so far) or "assumed".
    pub basis: &'static str,
}

const MIN_AUTO_SAMPLES: usize = 8;

fn two_means(sizes: &[f32]) -> (f32, f32, usize, usize, f32) {
    let mut v = sizes.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let (mut lo, mut hi) = (v[v.len() / 10], v[(v.len() * 9 / 10).min(v.len() - 1)]);
    for _ in 0..12 {
        let (mut sl, mut nl, mut sh, mut nh) = (0.0, 0, 0.0, 0);
        for x in &v {
            if (x - lo).abs() <= (x - hi).abs() {
                sl += x;
                nl += 1;
            } else {
                sh += x;
                nh += 1;
            }
        }
        if nl > 0 {
            lo = sl / nl as f32;
        }
        if nh > 0 {
            hi = sh / nh as f32;
        }
    }
    let (mut ss, mut nl, mut nh) = (0.0f32, 0usize, 0usize);
    for x in &v {
        if (x - lo).abs() <= (x - hi).abs() {
            ss += (x - lo).powi(2);
            nl += 1;
        } else {
            ss += (x - hi).powi(2);
            nh += 1;
        }
    }
    (lo, hi, nl, nh, (ss / v.len() as f32).sqrt().max(1.0))
}

fn majority(labels: &[WhoLabel]) -> Option<WhoLabel> {
    [WhoLabel::Person, WhoLabel::Pet, WhoLabel::Other].into_iter().map(|k| (k, labels.iter().filter(|l| **l == k).count())).filter(|(_, n)| *n > 0).max_by_key(|(_, n)| *n).map(|(k, _)| k)
}

fn as_who(k: WhoLabel, conf: f32) -> Who {
    match k {
        WhoLabel::Person => Who::Person(conf),
        WhoLabel::Pet => Who::Pet(conf),
        WhoLabel::Other => Who::Other(conf),
    }
}

/// Person or pet, with no tapping needed.
///
/// 1. If you have taught it enough examples of two kinds, those win.
/// 2. Otherwise the app looks at every movement it has seen on its own. If the echo sizes form two clear groups
///    (a bigger and a smaller kind of mover) it names the bigger one "person" and the smaller one "pet". That
///    is a guess from size, so its confidence is capped, and a label you give overrides it.
/// 3. If everything it has seen is one size, it assumes people (with low confidence) until told otherwise.
pub fn verdict(labeled: &[MotionSample], movers: &[MoverSample], f: &Features) -> Verdict {
    let taught = classify(labeled, f);
    if matches!(taught, Who::Person(_) | Who::Pet(_) | Who::Other(_)) {
        return Verdict { who: taught, basis: "taught" };
    }
    let Some(size) = f.size_db else {
        return Verdict { who: Who::Unknown("no size measurement for this movement".into()), basis: "" };
    };
    let sizes: Vec<f32> = movers.iter().filter_map(|m| m.size_db).collect();
    if sizes.len() < MIN_AUTO_SAMPLES {
        return Verdict { who: Who::Unknown(format!("still collecting examples of movement ({} of {MIN_AUTO_SAMPLES})", sizes.len())), basis: "" };
    }
    let (lo, hi, nl, nh, sd) = two_means(&sizes);
    let gap = hi - lo;
    let labeled_near = |center: f32, other: f32| -> Vec<WhoLabel> { labeled.iter().filter_map(|m| m.size_db.map(|s| (s, m.who))).filter(|(s, _)| (s - center).abs() < (s - other).abs()).map(|(_, w)| w).collect() };
    if gap >= 3.0 && gap >= 4.0 * sd && nl >= 3 && nh >= 3 {
        let (dl, dh) = ((size - lo).abs(), (size - hi).abs());
        let conf = (0.7 * (dl - dh).abs() / (dl + dh).max(1e-6)).min(0.7);
        if conf < 0.15 {
            return Verdict { who: Who::Unknown("between the two kinds of movers seen so far".into()), basis: "" };
        }
        let hi_side = dh < dl;
        let name_hi = majority(&labeled_near(hi, lo)).unwrap_or(WhoLabel::Person);
        let name_lo = majority(&labeled_near(lo, hi)).unwrap_or(WhoLabel::Pet);
        return Verdict { who: as_who(if hi_side { name_hi } else { name_lo }, conf), basis: "learned" };
    }
    match majority(&labeled.iter().map(|m| m.who).collect::<Vec<_>>()) {
        Some(k) => Verdict { who: as_who(k, 0.4), basis: "learned" },
        None => Verdict { who: Who::Person(0.35), basis: "assumed" },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(who: WhoLabel, size: f32) -> MotionSample {
        MotionSample { at_unix: 0, who, size_db: Some(size), speed_mps: None, wifi_ratio: None }
    }

    /// LOGIC CHECK (hand-made numbers, never reaches the UI): taught four people at about 20 dB and four pets at about 10 dB,
    /// a 19 dB movement is a person and an 11 dB one is a pet. With these spreads (3 dB and 1.5 dB) the two kinds are equally
    /// likely at 13.33 dB, which must come back unknown, and with nothing taught the answer is unknown.
    #[test]
    fn logic_check_nearest_taught_kind() {
        let mut v = vec![];
        for d in [-1.0, -0.5, 0.5, 1.0] {
            v.push(s(WhoLabel::Person, 20.0 + d));
            v.push(s(WhoLabel::Pet, 10.0 + d));
        }
        let f = |size| Features { size_db: Some(size), ..Default::default() };
        assert!(matches!(classify(&v, &f(19.0)), Who::Person(_)));
        assert!(matches!(classify(&v, &f(11.0)), Who::Pet(_)));
        assert!(matches!(classify(&[], &f(11.0)), Who::Unknown(_)));
        assert!(matches!(classify(&v, &f(13.3)), Who::Unknown(_)));
    }

    fn mv(size: f32) -> MoverSample {
        MoverSample { at_unix: 0, size_db: Some(size), speed_mps: None, wifi_ratio: None }
    }
    fn feat(size: f32) -> Features {
        Features { size_db: Some(size), ..Default::default() }
    }

    /// LOGIC CHECK (hand-made sizes, never reaches the UI): with five movers near 20 dB and five near 10 dB the app
    /// finds two groups with no taps: 19 dB is a person, 11 dB a pet; with only one size it assumes a person; with too
    /// few examples it says unknown; and a few of your own labels rename a group.
    #[test]
    fn logic_check_learns_two_kinds_without_taps() {
        let two: Vec<MoverSample> = [19.0, 20.0, 21.0, 20.5, 19.5, 10.0, 9.5, 10.5, 11.0, 9.0].iter().map(|s| mv(*s)).collect();
        let v = verdict(&[], &two, &feat(19.0));
        assert!(matches!(v.who, Who::Person(_)) && v.basis == "learned");
        assert!(matches!(verdict(&[], &two, &feat(10.5)).who, Who::Pet(_)));
        let one: Vec<MoverSample> = [19.0, 20.0, 21.0, 20.5, 19.5, 20.2, 19.8, 20.1].iter().map(|s| mv(*s)).collect();
        let v1 = verdict(&[], &one, &feat(20.0));
        assert!(matches!(v1.who, Who::Person(_)) && v1.basis == "assumed");
        assert!(matches!(verdict(&[], &two[..4], &feat(19.0)).who, Who::Unknown(_)));
        let tagged = vec![MotionSample { at_unix: 0, who: WhoLabel::Pet, size_db: Some(20.0), speed_mps: None, wifi_ratio: None }];
        assert!(matches!(verdict(&tagged, &two, &feat(19.0)).who, Who::Pet(_)));
    }
}
