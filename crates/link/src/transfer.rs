// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sending a larger piece of data (the house plan) in small encrypted packets, over a connection that may lose some.
//! The data is compressed and cut into pieces. The receiver asks for the pieces it is missing until it has them all.

use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use std::io::{Read, Write};

pub const CHUNK_BYTES: usize = 700;
/// Refuse offers that are unreasonably large.
pub const MAX_CHUNKS: u32 = 4000;
const MAX_UNPACKED: u64 = 32 * 1024 * 1024;

fn fnv(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(B64[(n >> 18) as usize & 63] as char);
        o.push(B64[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    o
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let b: Vec<u8> = s.bytes().collect();
    if b.len() % 4 != 0 {
        return None;
    }
    for q in b.chunks(4) {
        let v = |c: u8| B64.iter().position(|x| *x == c).map(|p| p as u32);
        let (a, b2) = (v(q[0])?, v(q[1])?);
        let c = if q[2] == b'=' { None } else { Some(v(q[2])?) };
        let d = if q[3] == b'=' { None } else { Some(v(q[3])?) };
        let n = a << 18 | b2 << 12 | c.unwrap_or(0) << 6 | d.unwrap_or(0);
        out.push((n >> 16) as u8);
        if c.is_some() {
            out.push((n >> 8) as u8);
        }
        if d.is_some() {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Compress and cut `data` into pieces. Returns the pieces and a check value for the whole.
pub fn pack(data: &[u8]) -> (Vec<Vec<u8>>, String) {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
    let _ = e.write_all(data);
    let z = e.finish().unwrap_or_default();
    let check = fnv(&z);
    (z.chunks(CHUNK_BYTES).map(|c| c.to_vec()).collect(), check)
}

/// Collects pieces until the whole thing is there.
pub struct Assembler {
    pub rev: u64,
    check: String,
    parts: Vec<Option<Vec<u8>>>,
}

impl Assembler {
    pub fn new(rev: u64, total: u32, check: String) -> Option<Assembler> {
        if total == 0 || total > MAX_CHUNKS {
            return None;
        }
        Some(Assembler { rev, check, parts: vec![None; total as usize] })
    }
    pub fn add(&mut self, idx: u32, data: Vec<u8>) {
        if let Some(p) = self.parts.get_mut(idx as usize) {
            if data.len() <= CHUNK_BYTES {
                *p = Some(data);
            }
        }
    }
    pub fn missing(&self, max: usize) -> Vec<u32> {
        self.parts.iter().enumerate().filter(|(_, p)| p.is_none()).map(|(i, _)| i as u32).take(max).collect()
    }
    pub fn have(&self) -> usize {
        self.parts.iter().filter(|p| p.is_some()).count()
    }
    pub fn total(&self) -> usize {
        self.parts.len()
    }
    /// The unpacked data once every piece is here and the check matches. None if pieces are missing or damaged.
    pub fn finish(&self) -> Option<Vec<u8>> {
        let mut z = Vec::new();
        for p in &self.parts {
            z.extend_from_slice(p.as_ref()?);
        }
        if fnv(&z) != self.check {
            return None;
        }
        let mut out = Vec::new();
        DeflateDecoder::new(&z[..]).take(MAX_UNPACKED).read_to_end(&mut out).ok()?;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MATH CHECK (no network): data survives pack, loss of some pieces, asking again, and unpack; damage is noticed.
    #[test]
    fn math_check_transfer_with_losses() {
        let data: Vec<u8> = (0..200_000u32).map(|i| ((i * 7 + i / 13) % 251) as u8).collect();
        let (chunks, check) = pack(&data);
        assert!(chunks.iter().all(|c| c.len() <= CHUNK_BYTES));
        let mut a = Assembler::new(5, chunks.len() as u32, check.clone()).unwrap();
        // the first pass loses every third piece
        for (i, c) in chunks.iter().enumerate() {
            if i % 3 != 0 {
                a.add(i as u32, c.clone());
            }
        }
        assert!(a.finish().is_none());
        assert!(!a.missing(10).is_empty());
        // ask again until complete
        for _ in 0..5 {
            for i in a.missing(100) {
                a.add(i, chunks[i as usize].clone());
            }
        }
        assert_eq!(a.finish().unwrap(), data);
        // a damaged piece is caught by the check
        let mut bad = Assembler::new(5, chunks.len() as u32, check).unwrap();
        for (i, c) in chunks.iter().enumerate() {
            let mut c = c.clone();
            if i == 2 {
                c[0] ^= 1;
            }
            bad.add(i as u32, c);
        }
        assert!(bad.finish().is_none());
        assert!(Assembler::new(1, 0, String::new()).is_none() && Assembler::new(1, MAX_CHUNKS + 1, String::new()).is_none());
    }

    /// MATH CHECK: base64 round-trips for every length.
    #[test]
    fn math_check_base64() {
        for n in 0..40 {
            let d: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(b64_decode(&b64_encode(&d)).unwrap(), d);
        }
        assert!(b64_decode("abc").is_none());
    }
}
