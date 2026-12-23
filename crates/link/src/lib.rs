// SPDX-License-Identifier: AGPL-3.0-or-later
//! Linked devices: short encrypted Wi-Fi summaries shared on the home network.
//!
//! * Devices are paired by typing the same code. The code itself is never sent.
//! * A message is `"HSL1" | nonce (12) | ChaCha20-Poly1305 ciphertext`, sent by UDP on the local network.
//! * Router addresses are replaced by keyed hashes, so even a device's plain message holds no network names.
//!
//! The Android app implements the same format (`android/core`).

use chacha20poly1305::{aead::{Aead, KeyInit, Payload}, ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};

mod node;
pub use node::{Config, Node, Status};

pub const DEFAULT_PORT: u16 = 47653;
const MAGIC: &[u8; 4] = b"HSL1";
const VERSION: u8 = 1;
pub const MAX_NAME: usize = 32;
pub const MAX_LINKS: usize = 48;
pub const MAX_NOISY: usize = 32;
/// Crockford base32: no I, L, O or U, so a code is easy to read out and type.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LEN: usize = 20;

/// A new random pairing code (100 bits), grouped as `XXXXX-XXXXX-XXXXX-XXXXX`.
pub fn new_code() -> String {
    let mut b = [0u8; CODE_LEN];
    OsRng.fill_bytes(&mut b);
    group(&b.iter().map(|x| ALPHABET[(x % 32) as usize] as char).collect::<String>())
}

fn group(c: &str) -> String {
    c.as_bytes().chunks(5).map(|p| String::from_utf8_lossy(p).into_owned()).collect::<Vec<_>>().join("-")
}

/// Accepts a typed code (any case, with or without dashes) and returns it in the standard form.
pub fn parse_code(typed: &str) -> Option<String> {
    let c: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            u => u,
        })
        .collect();
    (c.len() == CODE_LEN && c.bytes().all(|b| ALPHABET.contains(&b))).then(|| group(&c))
}

/// Keys derived from a pairing code.
#[derive(Clone)]
pub struct Keys {
    message: [u8; 32],
    names: [u8; 32],
}

impl Keys {
    /// `None` if the code is not a valid pairing code.
    pub fn from_code(code: &str) -> Option<Self> {
        let c = parse_code(code)?.replace('-', "");
        let d = |label: &str| -> [u8; 32] { Sha256::new().chain_update(label).chain_update(c.as_bytes()).finalize().into() };
        Some(Self { message: d("homesense-link-v1/key"), names: d("homesense-link-v1/names") })
    }

    /// The scrambled name of a router. Addresses that differ only in the last hex digit (the 2.4 and 5 GHz radios
    /// of one box, usually) count as the same router.
    pub fn router_id(&self, bssid: &str) -> u64 {
        let mut b = bssid.to_ascii_lowercase();
        b.pop();
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.names).expect("any key length works");
        m.update(b.as_bytes());
        u64::from_be_bytes(m.finalize().into_bytes()[..8].try_into().unwrap())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkReport {
    pub router: u64,
    /// Disturbance, 0 (calm) to 255 (clearly disturbed).
    pub level: u8,
    pub rssi: i8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub device: u64,
    pub sent_ms: u64,
    pub name: String,
    pub links: Vec<LinkReport>,
    pub noisy: Vec<u64>,
}

impl Report {
    fn encode(&self) -> Vec<u8> {
        let mut name = self.name.as_str();
        while name.len() > MAX_NAME {
            name = &name[..name.char_indices().last().map_or(0, |(i, _)| i)];
        }
        let mut o = vec![VERSION];
        o.extend(self.device.to_be_bytes());
        o.extend(self.sent_ms.to_be_bytes());
        o.push(name.len() as u8);
        o.extend(name.as_bytes());
        o.push(self.links.len().min(MAX_LINKS) as u8);
        for l in self.links.iter().take(MAX_LINKS) {
            o.extend(l.router.to_be_bytes());
            o.push(l.level);
            o.push(l.rssi as u8);
        }
        o.push(self.noisy.len().min(MAX_NOISY) as u8);
        for n in self.noisy.iter().take(MAX_NOISY) {
            o.extend(n.to_be_bytes());
        }
        o
    }

    fn decode(mut b: &[u8]) -> Option<Self> {
        fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (a, rest) = (b.get(..n)?, b.get(n..)?);
            *b = rest;
            Some(a)
        }
        fn u8_(b: &mut &[u8]) -> Option<u8> {
            take(b, 1).map(|a| a[0])
        }
        fn u64_(b: &mut &[u8]) -> Option<u64> {
            take(b, 8).map(|a| u64::from_be_bytes(a.try_into().unwrap()))
        }
        if u8_(&mut b)? != VERSION {
            return None;
        }
        let (device, sent_ms) = (u64_(&mut b)?, u64_(&mut b)?);
        let n = u8_(&mut b)? as usize;
        if n > MAX_NAME {
            return None;
        }
        let name = String::from_utf8(take(&mut b, n)?.to_vec()).ok()?;
        let n = u8_(&mut b)? as usize;
        if n > MAX_LINKS {
            return None;
        }
        let links = (0..n).map(|_| Some(LinkReport { router: u64_(&mut b)?, level: u8_(&mut b)?, rssi: u8_(&mut b)? as i8 })).collect::<Option<_>>()?;
        let n = u8_(&mut b)? as usize;
        if n > MAX_NOISY {
            return None;
        }
        let noisy = (0..n).map(|_| u64_(&mut b)).collect::<Option<_>>()?;
        b.is_empty().then_some(Self { device, sent_ms, name, links, noisy })
    }

    pub fn seal(&self, keys: &Keys) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let ct = ChaCha20Poly1305::new(Key::from_slice(&keys.message))
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: &self.encode(), aad: MAGIC })
            .expect("encrypting a short message cannot fail");
        [&MAGIC[..], &nonce, &ct].concat()
    }

    /// Looks like one of our messages (possibly sealed with a different code).
    pub fn is_message(packet: &[u8]) -> bool {
        packet.len() >= 4 + 12 + 16 && &packet[..4] == MAGIC
    }

    /// `None` if it is not a message, was changed on the way, or was sealed with a different code.
    pub fn open(keys: &Keys, packet: &[u8]) -> Option<Self> {
        if !Self::is_message(packet) {
            return None;
        }
        let plain = ChaCha20Poly1305::new(Key::from_slice(&keys.message))
            .decrypt(Nonce::from_slice(&packet[4..16]), Payload { msg: &packet[16..], aad: MAGIC })
            .ok()?;
        Self::decode(&plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        Report { device: 7, sent_ms: 1_700_000_000_000, name: "Kitchen é".into(), links: vec![LinkReport { router: 42, level: 200, rssi: -61 }], noisy: vec![9] }
    }

    #[test]
    fn codes_are_random_and_forgiving_to_type() {
        let c = new_code();
        assert_eq!(c.len(), 23);
        assert_ne!(c, new_code());
        assert_eq!(parse_code(&c.to_lowercase().replace('-', " ")), Some(c));
        assert_eq!(parse_code("oil00-00000-00000-00000").unwrap(), "01100-00000-00000-00000");
        assert_eq!(parse_code("short"), None);
        assert_eq!(parse_code("UUUUU-UUUUU-UUUUU-UUUUU"), None);
    }

    #[test]
    fn round_trip_and_rejection() {
        let keys = Keys::from_code(&new_code()).unwrap();
        let r = sample();
        let p = r.seal(&keys);
        assert_eq!(Report::open(&keys, &p), Some(r));
        assert_eq!(Report::open(&Keys::from_code(&new_code()).unwrap(), &p), None);
        for i in 0..p.len() {
            let mut bad = p.clone();
            bad[i] ^= 1;
            assert_eq!(Report::open(&keys, &bad), None, "byte {i}");
        }
        assert_eq!(Report::open(&keys, &p[..20]), None);
    }

    #[test]
    fn malformed_plain_text_is_refused_without_panicking() {
        let good = sample().encode();
        for n in 0..good.len() {
            assert_eq!(Report::decode(&good[..n]), None);
        }
        assert!(Report::decode(&[good, vec![0]].concat()).is_none());
        assert!(Report::decode(&[1; 300]).is_none());
    }

    #[test]
    fn long_names_are_cut_on_a_character_boundary() {
        let r = Report { name: "é".repeat(40), ..sample() };
        assert_eq!(Report::decode(&r.encode()).unwrap().name, "é".repeat(16));
    }

    #[test]
    fn router_names_are_scrambled_per_code() {
        let (a, b) = (Keys::from_code(&new_code()).unwrap(), Keys::from_code(&new_code()).unwrap());
        assert_eq!(a.router_id("AA:BB:CC:00:11:20"), a.router_id("aa:bb:cc:00:11:21"));
        assert_ne!(a.router_id("aa:bb:cc:00:11:20"), a.router_id("aa:bb:cc:00:11:30"));
        assert_ne!(a.router_id("aa:bb:cc:00:11:20"), b.router_id("aa:bb:cc:00:11:20"));
    }
}
