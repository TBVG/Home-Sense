<!-- SPDX-License-Identifier: Apache-2.0 -->
# Link protocol (version 1)

This description is licensed under the Apache License 2.0 (see `LICENSE-APACHE-2.0.txt` in this folder). Anyone may build compatible devices from it. The code of this project that implements it is under the AGPL.

This is how devices that you own talk to each other when you turn on "Link my other devices". It is written down so that
other kinds of device, such as a small sensor board or a phone app, can join later. No phone or sensor app is built yet.

## Rules
- Local network only. Addresses that are not private, loopback or link-local are refused, in both directions.
- Off by default. You turn it on per house and pair each device yourself.
- Nothing goes to a server. There is no cloud, no account and no relay.
- Only short summaries are sent, never raw Wi-Fi or sound measurements.

## Pairing
One device makes a random 256-bit key. It shows the key as a pairing code: 52 letters and digits (A-Z, 2-7) plus 2
check characters, in groups of four with dashes. You type the code on your other devices. The check characters catch typing
mistakes. Keep the code private: anyone who has it can read and send link messages.

## Transport
UDP datagrams, default port 47321. Each datagram is at most 1400 bytes. You give each device the address of one or more
others. A device also remembers any address that sends it a valid packet, so only one side has to know the other.

## Packet
```
byte 0        version (1)
bytes 1..8    sender id (8 random bytes, chosen at start)
bytes 9..20   nonce (12 random bytes)
bytes 21..    ChaCha20-Poly1305 ciphertext and 16-byte tag
```
- Key: the shared 32-byte key. Associated data: bytes 0..8 (version and sender id).
- Plaintext: `counter` (u64, big endian), `sent_at` (u64, milliseconds since 1970, big endian), then a JSON message.
- `counter` must rise with every packet from one sender. A sender uses `max(last + 1, now in ms)`, so it also survives a restart.

## A receiver must
1. Drop anything that is too short, too long, or from a non-local address.
2. Drop its own sender id.
3. Decrypt and check the tag. Drop on failure.
4. Drop packets whose `sent_at` differs from its own clock by more than 120 seconds.
5. Drop packets whose `counter` is not higher than the highest it has seen from that sender.
6. Drop more than 100 packets per second.

## Messages (JSON, field `t` names the type)
```
{"t":"Status","name":"Kitchen laptop","wifi":2,"sound":1,"who":"person","place":"near the sofa on Ground","armed":true,"covered_pct":61.0,"plan":"3fa9c0d27b11a604","pos":[0,4.5,7.0],"ring_m":2.6}
{"t":"Alert","name":"Kitchen laptop","kind":"sound-motion","summary":"Motion detected near the computer","confidence":0.8}
{"t":"Arm","grace_secs":20}
{"t":"Disarm"}
```
- `wifi` and `sound`: 0 unknown, 1 nothing unusual, 2 movement.
- `who`: "person", "pet", "other" or "unknown".
- `plan`: a fingerprint of the house plan (floors, walls, furniture, doors, windows rounded to 10 cm). Devices work as a team only when it matches.
- `pos`: floor level, x and y in metres of this device's computer on that plan.
- `ring_m`: sound distance in metres to something moving, when this device hears it.
- A device that receives two or more `ring_m` values from devices on the same floor and plan crosses the distance circles to find the place. Two circles cross in two places, so a third device, the edge of the mapped home or the Wi-Fi estimate is needed to pick one.
- A device sends `Status` about every 2 seconds, and `Alert` when it raises an alert. `Arm` and `Disarm` are sent when you
  arm or disarm Away mode and the "share arming" setting is on.

## Sharing the house plan
A device with a newer plan offers it, and other devices that are behind ask for it. Larger data is sent in pieces:
```
{"t":"SyncOffer","rev":1733300000000,"fp":"3fa9c0d27b11a604","chunks":42,"check":"9a1c0f5e2b7d4a10"}
{"t":"SyncWant","rev":1733300000000,"missing":[]}            (empty list = send everything)
{"t":"SyncChunk","rev":1733300000000,"idx":7,"data":"<base64>"}
```
- The plan is JSON, compressed with deflate, cut into pieces of 700 bytes. `check` is a 64-bit FNV hash of the compressed bytes.
- `rev` is the time of the last edit in milliseconds. A device only asks for an offer whose `rev` is higher than its own. A plan with no walls, furniture or openings is never offered or taken.
- A sender answers a `SyncWant` for its current `rev` at about 30 pieces per second. A receiver asks again for missing pieces every 3 seconds.
- The plan holds floors (name, level), walls, furniture, openings (kind, position, label) and the sender's own Wi-Fi spots, marked with the sender's name. It does not hold the sender's computer position, door training, sound scans or learned sizes.
- A receiver refuses more than 4000 pieces, and unpacks at most 32 MB.

## What this does not do
- It does not hide that devices are talking. Anyone on your network can see that packets are sent, but not what is in them.
- A flood of packets can use up the 100 per second limit and delay real ones. It cannot make a device accept a fake one.
- It does not hold a combined map. Each device keeps its own map of the house.
