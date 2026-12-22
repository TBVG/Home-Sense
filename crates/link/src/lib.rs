// SPDX-License-Identifier: AGPL-3.0-or-later
//! Optional link between your own devices. It is off unless you turn it on.
//!
//! - Local network only: addresses that are not private, loopback or link-local are refused, in both directions.
//! - Every packet is encrypted and signed with a key that only your paired devices have (ChaCha20-Poly1305).
//! - Packets carry a counter and a time, so a recorded packet cannot be replayed.
//! - Only short summaries are sent, never raw measurements, and nothing goes to any server.
//!
//! The wire format is described in docs/LINK_PROTOCOL.md so that other kinds of device can join later.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Key as CKey, Nonce,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime};

pub mod transfer;

pub const DEFAULT_PORT: u16 = 47321;
const VERSION: u8 = 1;
const MAX_PACKET: usize = 1400;
const MAX_AGE_MS: u64 = 120_000;
const MAX_LEARNED_PEERS: usize = 16;
const MAX_PACKETS_PER_SEC: u32 = 100;
/// Most Wi-Fi link readings one message may carry.
pub const MAX_LINKS: usize = 32;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

// ------------------------------------------------------------------ key and pairing code

#[derive(Clone, PartialEq, Eq)]
pub struct Key(pub [u8; 32]);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key(..)")
    }
}

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn b32_encode(data: &[u8]) -> String {
    let (mut out, mut acc, mut bits) = (String::new(), 0u32, 0u32);
    for b in data {
        acc = (acc << 8) | *b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn b32_decode(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0u32);
    for c in s.bytes() {
        let v = B32.iter().position(|x| *x == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 255) as u8);
        }
    }
    Some(out)
}

fn checksum(key: &[u8; 32]) -> [u8; 2] {
    let (mut a, mut b) = (0u8, 0x5Au8);
    for x in key {
        a = a.wrapping_add(*x);
        b = b.rotate_left(1) ^ *x;
    }
    [a, b]
}

impl Key {
    pub fn generate() -> Key {
        let mut k = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k);
        Key(k)
    }
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn from_hex(s: &str) -> Option<Key> {
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut k = [0u8; 32];
        for i in 0..32 {
            k[i] = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Key(k))
    }
    /// Pairing code you type on the other device: letters and digits in groups of four, with two check characters.
    pub fn to_code(&self) -> String {
        let mut raw = self.0.to_vec();
        raw.extend_from_slice(&checksum(&self.0));
        let s = b32_encode(&raw);
        s.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect::<Vec<_>>().join("-")
    }
    /// `None` for a wrong or mistyped code.
    pub fn from_code(code: &str) -> Option<Key> {
        let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
        let raw = b32_decode(&clean)?;
        if raw.len() < 34 {
            return None;
        }
        let mut k = [0u8; 32];
        k.copy_from_slice(&raw[..32]);
        if raw[32..34] != checksum(&k) {
            return None;
        }
        Some(Key(k))
    }

    /// A scrambled name for a router, the same on every paired device and unreadable to anyone else.
    /// Devices compare these instead of real router addresses, so the names and addresses of the neighbours'
    /// networks never leave the device that saw them.
    pub fn router_id(&self, bssid: &str) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("any key length is accepted");
        mac.update(b"home-sense/router-id/v1\0");
        mac.update(bssid.trim().to_ascii_lowercase().as_bytes());
        let out = mac.finalize().into_bytes();
        out[..4].iter().map(|b| format!("{b:02x}")).collect()
    }
}

// ------------------------------------------------------------------ messages

/// A short summary of what one device sees. `0` = unknown, `1` = nothing unusual, `2` = movement.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Status {
    pub name: String,
    pub wifi: u8,
    pub sound: u8,
    pub who: String,
    pub place: String,
    pub armed: bool,
    /// Share of the mapped floor area this device can watch, 0 to 100, when known.
    pub covered_pct: Option<f32>,
    /// Fingerprint of the house plan this device uses. Devices only work as a team when it matches.
    #[serde(default)]
    pub plan: Option<String>,
    /// Where this device is on the plan: floor level, x, y (metres).
    #[serde(default)]
    pub pos: Option<(i32, f32, f32)>,
    /// Sound distance (metres) to something moving, when this device hears it.
    #[serde(default)]
    pub ring_m: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AlertMsg {
    pub name: String,
    pub kind: String,
    pub summary: String,
    pub confidence: f32,
}

/// How disturbed one Wi-Fi link looks on this device. `id` is a scrambled router name (see `Key::router_id`),
/// `z` is how far above that link's own normal jumpiness it is right now (0 = normal, 2.5 or more = disturbed).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LinkReading {
    pub id: String,
    pub z: f32,
}

/// Build a `WifiLinks` message from (router address, disturbance) pairs. Addresses are scrambled here, readings are
/// rounded, and only the most disturbed `MAX_LINKS` are kept so the message always fits in one packet.
///
/// `noisy` lists routers this device has learned to distrust (their link looks disturbed most of the time, like a phone
/// hotspot or a neighbour's flaky router), already scrambled with `Key::router_id`. Other devices use it to ignore them.
pub fn wifi_links_msg(key: &Key, readings: &[(String, f32)], noisy: &[String]) -> Msg {
    let mut v: Vec<LinkReading> = readings
        .iter()
        .filter(|(_, z)| z.is_finite())
        .map(|(b, z)| LinkReading { id: key.router_id(b), z: (z.clamp(-10.0, 50.0) * 10.0).round() / 10.0 })
        .collect();
    v.sort_by(|a, b| b.z.total_cmp(&a.z));
    v.truncate(MAX_LINKS);
    Msg::WifiLinks { links: v, noisy: noisy.iter().filter(|id| valid_id(id)).take(MAX_LINKS).cloned().collect() }
}

fn valid_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn valid_links(links: &[LinkReading]) -> bool {
    links.len() <= MAX_LINKS && links.iter().all(|l| l.z.is_finite() && valid_id(&l.id))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t")]
pub enum Msg {
    Status(Status),
    /// Short Wi-Fi summary: how disturbed each of this device's links looks. Never raw signal values or router names.
    WifiLinks {
        links: Vec<LinkReading>,
        /// Scrambled names of routers this device has learned to distrust. Older devices leave it out.
        #[serde(default)]
        noisy: Vec<String>,
    },
    Alert(AlertMsg),
    Arm { grace_secs: u32 },
    Disarm,
    /// "I have a newer house plan": how many pieces, and a check value.
    SyncOffer { rev: u64, fp: String, chunks: u32, check: String },
    /// "Send me these pieces" (an empty list means all of them).
    SyncWant { rev: u64, missing: Vec<u32> },
    /// One piece of the plan, base64.
    SyncChunk { rev: u64, idx: u32, data: String },
}

#[derive(Debug, PartialEq)]
pub enum LinkError {
    TooShort,
    Version,
    Decrypt,
    Format,
    Stale,
    Replay,
    OwnPacket,
}

pub type SenderId = [u8; 8];

pub fn encode(key: &Key, sender: SenderId, counter: u64, at_ms: u64, msg: &Msg) -> Vec<u8> {
    let mut plain = counter.to_be_bytes().to_vec();
    plain.extend_from_slice(&at_ms.to_be_bytes());
    plain.extend_from_slice(&serde_json::to_vec(msg).unwrap_or_default());
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let mut aad = vec![VERSION];
    aad.extend_from_slice(&sender);
    let c = ChaCha20Poly1305::new(CKey::from_slice(&key.0));
    let ct = c.encrypt(Nonce::from_slice(&nonce), Payload { msg: &plain, aad: &aad }).unwrap_or_default();
    let mut out = aad;
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// Check and open a packet. `last` remembers the highest counter seen per sender, so replays are refused.
pub fn decode(key: &Key, own: SenderId, packet: &[u8], at_ms: u64, last: &mut HashMap<SenderId, u64>) -> Result<(SenderId, Msg), LinkError> {
    if packet.len() < 1 + 8 + 12 + 16 + 16 || packet.len() > MAX_PACKET {
        return Err(LinkError::TooShort);
    }
    if packet[0] != VERSION {
        return Err(LinkError::Version);
    }
    let mut sender = [0u8; 8];
    sender.copy_from_slice(&packet[1..9]);
    if sender == own {
        return Err(LinkError::OwnPacket);
    }
    let c = ChaCha20Poly1305::new(CKey::from_slice(&key.0));
    let plain = c.decrypt(Nonce::from_slice(&packet[9..21]), Payload { msg: &packet[21..], aad: &packet[..9] }).map_err(|_| LinkError::Decrypt)?;
    if plain.len() < 16 {
        return Err(LinkError::Format);
    }
    let counter = u64::from_be_bytes(plain[..8].try_into().unwrap());
    let sent = u64::from_be_bytes(plain[8..16].try_into().unwrap());
    if sent.abs_diff(at_ms) > MAX_AGE_MS {
        return Err(LinkError::Stale);
    }
    if last.get(&sender).map_or(false, |l| counter <= *l) {
        return Err(LinkError::Replay);
    }
    let msg: Msg = serde_json::from_slice(&plain[16..]).map_err(|_| LinkError::Format)?;
    if let Msg::WifiLinks { links, noisy } = &msg {
        if !valid_links(links) || noisy.len() > MAX_LINKS || !noisy.iter().all(|id| valid_id(id)) {
            return Err(LinkError::Format);
        }
    }
    last.insert(sender, counter);
    Ok((sender, msg))
}

// ------------------------------------------------------------------ local addresses only

pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => {
            a.is_loopback() || (a.segments()[0] & 0xffc0) == 0xfe80 || (a.segments()[0] & 0xfe00) == 0xfc00 || a.to_ipv4_mapped().map_or(false, |v| is_local(IpAddr::V4(v)))
        }
    }
}

/// "192.168.1.20" or "192.168.1.20:47321". Refuses anything that is not a local address.
pub fn parse_peer(text: &str, default_port: u16) -> Result<SocketAddr, String> {
    let t = text.trim();
    let addr = if let Ok(a) = t.parse::<SocketAddr>() {
        a
    } else if let Ok(ip) = t.parse::<IpAddr>() {
        SocketAddr::new(ip, default_port)
    } else {
        // a name such as "kitchen.local"
        let with_port = if t.contains(':') { t.to_string() } else { format!("{t}:{default_port}") };
        with_port.to_socket_addrs().map_err(|_| format!("cannot find '{t}' on this network"))?.next().ok_or_else(|| format!("cannot find '{t}'"))?
    };
    if is_local(addr.ip()) {
        Ok(addr)
    } else {
        Err(format!("{} is not a local network address. Linking never goes over the internet.", addr.ip()))
    }
}

// ------------------------------------------------------------------ the running link

pub struct Received {
    pub from: SocketAddr,
    pub sender: SenderId,
    pub msg: Msg,
}

pub struct Node {
    out: mpsc::Sender<Msg>,
    inbox: mpsc::Receiver<Received>,
    stop: Arc<AtomicBool>,
    pub port: u16,
    pub sender_id: SenderId,
    pub bad_peers: Vec<String>,
}

impl Node {
    /// Start listening on `port` and sending to `peers`. Peers that send you a valid packet are remembered, so only one
    /// side has to know the other's address.
    pub fn start(key: Key, port: u16, peers: &[String]) -> Result<Node, String> {
        let socket = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| format!("cannot listen on port {port}: {e}"))?;
        socket.set_read_timeout(Some(Duration::from_millis(150))).map_err(|e| e.to_string())?;
        let mut statics = vec![];
        let mut bad_peers = vec![];
        for p in peers {
            match parse_peer(p, DEFAULT_PORT) {
                Ok(a) => statics.push(a),
                Err(e) => bad_peers.push(format!("{p}: {e}")),
            }
        }
        let mut sender_id = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut sender_id);
        let (out_tx, out_rx) = mpsc::channel::<Msg>();
        let (in_tx, in_rx) = mpsc::sync_channel::<Received>(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            let mut learned: Vec<SocketAddr> = vec![];
            let mut last: HashMap<SenderId, u64> = HashMap::new();
            let mut counter = 0u64;
            let mut buf = [0u8; 2048];
            let (mut window_start, mut window_count) = (Instant::now(), 0u32);
            while !stop2.load(Ordering::Relaxed) {
                match socket.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        if window_start.elapsed() > Duration::from_secs(1) {
                            window_start = Instant::now();
                            window_count = 0;
                        }
                        window_count += 1;
                        if window_count <= MAX_PACKETS_PER_SEC && is_local(from.ip()) {
                            if let Ok((sender, msg)) = decode(&key, sender_id, &buf[..n], now_ms(), &mut last) {
                                if !statics.contains(&from) && !learned.contains(&from) && learned.len() < MAX_LEARNED_PEERS {
                                    learned.push(from);
                                }
                                let _ = in_tx.try_send(Received { from, sender, msg });
                            }
                        }
                    }
                    Err(_) => {}
                }
                while let Ok(msg) = out_rx.try_recv() {
                    counter = (counter + 1).max(now_ms());
                    let pkt = encode(&key, sender_id, counter, now_ms(), &msg);
                    for a in statics.iter().chain(learned.iter()) {
                        let _ = socket.send_to(&pkt, a);
                    }
                }
            }
        });
        Ok(Node { out: out_tx, inbox: in_rx, stop, port, sender_id, bad_peers })
    }

    pub fn send(&self, msg: Msg) {
        let _ = self.out.send(msg);
    }

    pub fn try_recv(&self) -> Option<Received> {
        self.inbox.try_recv().ok()
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Msg {
        Msg::Status(Status { name: "Kitchen".into(), wifi: 2, sound: 1, who: "person".into(), place: "near the door".into(), armed: true, covered_pct: Some(61.0), plan: Some("abc".into()), pos: Some((0, 1.0, 2.0)), ring_m: Some(2.5) })
    }

    /// MATH CHECK (no network): an encrypted packet opens with the right key, and not with a wrong key or after tampering.
    #[test]
    fn math_check_encrypt_roundtrip_and_tamper() {
        let (k, other) = (Key::generate(), Key::generate());
        let me = [1u8; 8];
        let pkt = encode(&k, [2u8; 8], 10, 1_000_000, &status());
        let mut last = HashMap::new();
        assert_eq!(decode(&k, me, &pkt, 1_000_000, &mut last).unwrap().1, status());
        assert_eq!(decode(&other, me, &pkt, 1_000_000, &mut HashMap::new()), Err(LinkError::Decrypt));
        let mut bad = pkt.clone();
        let n = bad.len();
        bad[n - 3] ^= 1;
        assert_eq!(decode(&k, me, &bad, 1_000_000, &mut HashMap::new()), Err(LinkError::Decrypt));
        let mut bad = pkt.clone();
        bad[3] ^= 1; // the sender id is signed too
        assert_eq!(decode(&k, me, &bad, 1_000_000, &mut HashMap::new()), Err(LinkError::Decrypt));
        assert_eq!(decode(&k, me, &pkt[..10], 1_000_000, &mut HashMap::new()), Err(LinkError::TooShort));
    }

    /// MATH CHECK: a recorded packet cannot be played again, an old one is refused, and your own packets are ignored.
    #[test]
    fn math_check_replay_stale_and_own() {
        let k = Key::generate();
        let me = [1u8; 8];
        let pkt = encode(&k, [2u8; 8], 10, 1_000_000, &status());
        let mut last = HashMap::new();
        assert!(decode(&k, me, &pkt, 1_000_000, &mut last).is_ok());
        assert_eq!(decode(&k, me, &pkt, 1_000_000, &mut last), Err(LinkError::Replay));
        let older = encode(&k, [2u8; 8], 9, 1_000_000, &status());
        assert_eq!(decode(&k, me, &older, 1_000_000, &mut last), Err(LinkError::Replay));
        let stale = encode(&k, [3u8; 8], 1, 1_000_000, &status());
        assert_eq!(decode(&k, me, &stale, 1_000_000 + 200_000, &mut HashMap::new()), Err(LinkError::Stale));
        let mine = encode(&k, me, 1, 1_000_000, &status());
        assert_eq!(decode(&k, me, &mine, 1_000_000, &mut HashMap::new()), Err(LinkError::OwnPacket));
    }

    /// MATH CHECK: pairing codes round-trip, ignore dashes and case, and catch a typing mistake.
    #[test]
    fn math_check_pairing_code() {
        let k = Key::generate();
        let code = k.to_code();
        assert_eq!(Key::from_code(&code), Some(k.clone()));
        assert_eq!(Key::from_code(&code.to_lowercase().replace('-', " ")), Some(k.clone()));
        let mut typo: Vec<char> = code.chars().collect();
        typo[0] = if typo[0] == 'A' { 'B' } else { 'A' };
        assert_eq!(Key::from_code(&typo.into_iter().collect::<String>()), None);
        assert_eq!(Key::from_code("ABCD"), None);
        assert_eq!(Key::from_hex(&k.to_hex()), Some(k));
    }

    /// MATH CHECK: only local network addresses are accepted.
    #[test]
    fn math_check_local_only() {
        assert!(parse_peer("192.168.1.5", 47321).is_ok());
        assert!(parse_peer("10.0.0.2:5000", 47321).is_ok());
        assert!(parse_peer("127.0.0.1", 47321).is_ok());
        assert!(parse_peer("8.8.8.8", 47321).is_err());
        assert!(parse_peer("1.1.1.1:47321", 47321).is_err());
        assert!(!is_local("2001:4860:4860::8888".parse().unwrap()));
        assert!(is_local("fe80::1".parse().unwrap()));
    }

    /// Two real nodes talk over this computer's loopback: one only knows the other's address, and still hears back.
    #[test]
    fn two_nodes_over_loopback() {
        let k = Key::generate();
        let a = Node::start(k.clone(), 47411, &["127.0.0.1:47412".into()]).unwrap();
        let b = Node::start(k.clone(), 47412, &[]).unwrap();
        a.send(status());
        let mut got = None;
        for _ in 0..40 {
            if let Some(r) = b.try_recv() {
                got = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(got.expect("b should hear a").msg, status());
        b.send(Msg::Disarm);
        let mut back = None;
        for _ in 0..40 {
            if let Some(r) = a.try_recv() {
                back = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(back.expect("a should hear b").msg, Msg::Disarm);
    }

    /// MATH CHECK: the scrambled router name is the same for the same key (any letter case), different for another key
    /// or another router, is 8 hex characters, and does not contain the address.
    #[test]
    fn math_check_router_id() {
        let (k, other) = (Key::generate(), Key::generate());
        let a = k.router_id("AA:BB:CC:DD:EE:01");
        assert_eq!(a, k.router_id("aa:bb:cc:dd:ee:01"));
        assert_ne!(a, k.router_id("aa:bb:cc:dd:ee:02"));
        assert_ne!(a, other.router_id("aa:bb:cc:dd:ee:01"));
        assert_eq!(a.len(), 8);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(!a.contains("aa:bb"));
    }

    /// MATH CHECK: a Wi-Fi summary survives encryption, carries only scrambled names, keeps the most disturbed links
    /// first, and even 100 readings fit in one packet.
    #[test]
    fn math_check_wifi_links_roundtrip_and_size() {
        let k = Key::generate();
        let readings: Vec<(String, f32)> = (0..100).map(|i| (format!("aa:bb:cc:dd:{:02x}:{:02x}", i / 16, i % 16), i as f32 * 0.37 - 5.0)).collect();
        let msg = wifi_links_msg(&k, &readings, &[]);
        let Msg::WifiLinks { links, .. } = &msg else { panic!("wrong kind") };
        assert_eq!(links.len(), MAX_LINKS);
        assert!(links[0].z >= links[1].z);
        let pkt = encode(&k, [3u8; 8], 5, 2_000_000, &msg);
        assert!(pkt.len() <= MAX_PACKET, "packet is {} bytes", pkt.len());
        let json = serde_json::to_string(&msg).unwrap();
        assert!(!json.contains("aa:bb"), "an address leaked: {json}");
        let mut last = HashMap::new();
        let (_, got) = decode(&k, [1u8; 8], &pkt, 2_000_000, &mut last).unwrap();
        assert_eq!(got, msg);
    }

    /// MATH CHECK: a paired-but-misbehaving device cannot send a malformed summary: too many links, a bad name or a
    /// non-number reading is refused.
    #[test]
    fn math_check_wifi_links_rejects_bad_input() {
        let k = Key::generate();
        let at = 3_000_000;
        let send = |links: Vec<LinkReading>, c: u64| {
            let pkt = encode(&k, [4u8; 8], c, at, &Msg::WifiLinks { links, noisy: vec![] });
            decode(&k, [1u8; 8], &pkt, at, &mut HashMap::new())
        };
        let ok = |i: usize| LinkReading { id: format!("{i:08x}"), z: 1.0 };
        assert!(send((0..MAX_LINKS).map(ok).collect(), 1).is_ok());
        assert_eq!(send((0..MAX_LINKS + 1).map(ok).collect(), 2).unwrap_err(), LinkError::Format);
        assert_eq!(send(vec![LinkReading { id: "not-hex!".into(), z: 1.0 }], 3).unwrap_err(), LinkError::Format);
        assert_eq!(send(vec![LinkReading { id: "0000000a".into(), z: f32::NAN }], 4).unwrap_err(), LinkError::Format);
    }

    /// MATH CHECK: after the pairing code is replaced, the old key can neither read nor send anything: a lost device that
    /// still has the old key is locked out, and the new code round-trips through its typed form.
    #[test]
    fn math_check_replaced_key_locks_out_old_key() {
        let (old, new) = (Key::generate(), Key::generate());
        assert_ne!(old.0, new.0);
        let at = 5_000_000;
        // a lost device (old key) sends: devices on the new key refuse it
        let from_lost = encode(&old, [7u8; 8], 1, at, &status());
        assert_eq!(decode(&new, [1u8; 8], &from_lost, at, &mut HashMap::new()).unwrap_err(), LinkError::Decrypt);
        // a device on the new key sends: the lost device cannot read it
        let from_new = encode(&new, [8u8; 8], 1, at, &status());
        assert_eq!(decode(&old, [1u8; 8], &from_new, at, &mut HashMap::new()).unwrap_err(), LinkError::Decrypt);
        // the new code typed on another device gives the same key, and router names match across the two
        let typed = Key::from_code(&new.to_code()).expect("code is valid");
        assert!(typed == new);
        assert_eq!(typed.router_id("aa:bb:cc:dd:ee:01"), new.router_id("aa:bb:cc:dd:ee:01"));
        assert_ne!(old.router_id("aa:bb:cc:dd:ee:01"), new.router_id("aa:bb:cc:dd:ee:01"));
    }

    /// MATH CHECK: the list of distrusted routers travels with the summary, bad names in it are refused, and a message from
    /// an older device that has no such list still reads fine.
    #[test]
    fn math_check_noisy_list() {
        let k = Key::generate();
        let at = 4_000_000;
        let noisy = vec![k.router_id("aa:bb:cc:dd:ee:09")];
        let msg = wifi_links_msg(&k, &[("aa:bb:cc:dd:ee:01".to_string(), 0.2)], &noisy);
        let pkt = encode(&k, [5u8; 8], 1, at, &msg);
        let (_, got) = decode(&k, [1u8; 8], &pkt, at, &mut HashMap::new()).unwrap();
        assert!(matches!(&got, Msg::WifiLinks { noisy: n, .. } if *n == noisy));
        let bad = Msg::WifiLinks { links: vec![], noisy: vec!["zz".into()] };
        let pkt = encode(&k, [5u8; 8], 2, at, &bad);
        assert_eq!(decode(&k, [1u8; 8], &pkt, at, &mut HashMap::new()).unwrap_err(), LinkError::Format);
        let old: Msg = serde_json::from_str(r#"{"t":"WifiLinks","links":[{"id":"0000000a","z":1.0}]}"#).unwrap();
        assert!(matches!(old, Msg::WifiLinks { noisy, .. } if noisy.is_empty()));
    }
}
