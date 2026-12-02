// SPDX-License-Identifier: AGPL-3.0-or-later
//! Movement evidence from the router this computer is connected to, read about twice a second.
//!
//! Scans only arrive every 5 to 15 seconds, which is too slow to tell movement from noise. The connected link can be
//! read much faster. The app learns how jumpy this link normally is (in 30-second blocks over the last half hour)
//! and flags the last 30 seconds only when they are clearly more jumpy than the link's usual range.

use crate::median;
use std::collections::VecDeque;

const KEEP_MS: u64 = 40 * 60_000;
const BLOCK_MS: u64 = 30_000;
const MIN_SAMPLES_PER_BLOCK: usize = 20;
const MIN_BLOCKS: usize = 20;
/// How many robust standard deviations above normal counts as disturbed.
const Z_FLAG: f32 = 2.5;
/// ... and at least this many times its usual level.
const REL_FLAG: f32 = 1.15;

#[derive(Default)]
pub struct FastStore {
    samples: VecDeque<(u64, f32)>,
    pub bssid: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FastEvidence {
    /// False while the link's normal behaviour is still being learned.
    pub usable: bool,
    pub flagged: bool,
    pub z: f32,
    pub reason: String,
}

fn mean_abs_diff(v: &[f32]) -> f32 {
    if v.len() < 2 {
        return 0.0;
    }
    v.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (v.len() - 1) as f32
}

impl FastStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
        self.bssid = None;
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn push(&mut self, stamp_ms: u64, rssi: f32, bssid: &str) {
        if self.bssid.as_deref() != Some(bssid) {
            self.samples.clear(); // roamed to another access point: its history is not comparable
            self.bssid = Some(bssid.to_string());
        }
        if self.samples.back().map_or(false, |(t, _)| *t >= stamp_ms) {
            return;
        }
        self.samples.push_back((stamp_ms, rssi));
        while self.samples.front().map_or(false, |(t, _)| *t + KEEP_MS < stamp_ms) {
            self.samples.pop_front();
        }
    }

    pub fn evidence(&self, now_ms: u64) -> FastEvidence {
        self.evidence_with(now_ms, Z_FLAG, REL_FLAG)
    }

    /// Same, with the flagging thresholds given (used to test other settings).
    pub fn evidence_with(&self, now_ms: u64, z_flag: f32, rel_flag: f32) -> FastEvidence {
        let unusable = |r: String| FastEvidence { usable: false, flagged: false, z: 0.0, reason: r };
        let recent: Vec<f32> = self.samples.iter().filter(|(t, _)| *t + BLOCK_MS >= now_ms).map(|(_, r)| *r).collect();
        if recent.len() < MIN_SAMPLES_PER_BLOCK {
            return unusable(format!("waiting for fast readings ({} so far)", recent.len()));
        }
        // the link's usual jumpiness, block by block, over the time before the last 30 seconds
        let mut blocks: std::collections::BTreeMap<u64, Vec<f32>> = Default::default();
        for (t, r) in self.samples.iter().filter(|(t, _)| *t + BLOCK_MS < now_ms) {
            blocks.entry((now_ms - t) / BLOCK_MS).or_default().push(*r);
        }
        let stats: Vec<f32> = blocks.values().filter(|v| v.len() >= MIN_SAMPLES_PER_BLOCK).map(|v| mean_abs_diff(v)).collect();
        if stats.len() < MIN_BLOCKS {
            return unusable(format!("learning this link's normal behaviour ({} of {MIN_BLOCKS} half-minutes)", stats.len()));
        }
        let m = median(&mut stats.clone()).unwrap();
        let mut dev: Vec<f32> = stats.iter().map(|s| (s - m).abs()).collect();
        let mad = median(&mut dev).unwrap();
        let scale = (1.4826 * mad).max(0.15 * m).max(0.05);
        let a = mean_abs_diff(&recent);
        let z = (a - m) / scale;
        FastEvidence { usable: true, flagged: z >= z_flag && a >= rel_flag * m, z, reason: String::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LOGIC CHECK (hand-made series, never reaches the UI): 25 quiet minutes at 2 readings a second with a tiny repeating
    /// wobble. The last 30 seconds alternating by 6 dB are flagged; the same quiet pattern is not; and with only 5
    /// minutes of history the evidence is not yet usable.
    #[test]
    fn logic_check_fast_link() {
        let quiet = |i: u64| -> f32 { -50.0 + [0.0, 1.0, 0.0, -1.0, 0.0][(i % 5) as usize] * 0.5 };
        let mut s = FastStore::new();
        for i in 0..3000u64 {
            s.push(1_000_000 + i * 500, quiet(i), "aa");
        }
        let now = 1_000_000 + 3000 * 500;
        let e = s.evidence(now);
        assert!(e.usable && !e.flagged, "quiet: {:?}", e);
        let mut s2 = FastStore::new();
        for i in 0..3000u64 {
            let v = if i >= 2940 { -50.0 + if i % 2 == 0 { 3.0 } else { -3.0 } } else { quiet(i) };
            s2.push(1_000_000 + i * 500, v, "aa");
        }
        assert!(s2.evidence(now).flagged);
        let mut s3 = FastStore::new();
        for i in 0..600u64 {
            s3.push(1_000_000 + i * 500, quiet(i), "aa");
        }
        assert!(!s3.evidence(1_000_000 + 600 * 500).usable);
    }
}
