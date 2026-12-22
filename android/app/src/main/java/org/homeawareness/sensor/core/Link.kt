// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.security.SecureRandom

/** The shared key of your linked devices and everything derived from it (see docs/LINK_PROTOCOL.md). */
class LinkKey(val bytes: ByteArray) {
    init {
        require(bytes.size == 32)
    }

    /** A scrambled name for a router: the same on every paired device, unreadable to anyone else. */
    fun routerId(bssid: String): String {
        val out = Crypto.hmacSha256(bytes, "home-sense/router-id/v1\u0000".toByteArray(Charsets.UTF_8), bssid.trim().lowercase().toByteArray(Charsets.UTF_8))
        return Crypto.hex(out.copyOfRange(0, 4))
    }

    fun toCode(): String {
        val s = b32Encode(bytes + checksum(bytes))
        return s.chunked(4).joinToString("-")
    }

    companion object {
        private const val B32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"

        private fun b32Encode(data: ByteArray): String {
            val out = StringBuilder()
            var acc = 0
            var bits = 0
            for (b in data) {
                acc = (acc shl 8) or (b.toInt() and 0xFF)
                bits += 8
                while (bits >= 5) {
                    bits -= 5
                    out.append(B32[(acc ushr bits) and 31])
                }
            }
            if (bits > 0) out.append(B32[(acc shl (5 - bits)) and 31])
            return out.toString()
        }

        private fun b32Decode(s: String): ByteArray? {
            val out = ArrayList<Byte>()
            var acc = 0
            var bits = 0
            for (c in s) {
                val v = B32.indexOf(c)
                if (v < 0) return null
                acc = (acc shl 5) or v
                bits += 5
                if (bits >= 8) {
                    bits -= 8
                    out.add(((acc ushr bits) and 255).toByte())
                }
            }
            return out.toByteArray()
        }

        private fun checksum(key: ByteArray): ByteArray {
            var a = 0
            var b = 0x5A
            for (x in key) {
                val v = x.toInt() and 0xFF
                a = (a + v) and 0xFF
                b = (((b shl 1) or (b ushr 7)) and 0xFF) xor v
            }
            return byteArrayOf(a.toByte(), b.toByte())
        }

        /** `null` for a wrong or mistyped code. */
        fun fromCode(code: String): LinkKey? {
            val clean = code.filter { it in 'A'..'Z' || it in 'a'..'z' || it in '0'..'9' }.uppercase()
            val raw = b32Decode(clean) ?: return null
            if (raw.size < 34) return null
            val k = raw.copyOfRange(0, 32)
            if (!raw.copyOfRange(32, 34).contentEquals(checksum(k))) return null
            return LinkKey(k)
        }
    }
}

sealed class Decoded {
    class Ok(val sender: ByteArray, val json: String) : Decoded()
    class Err(val reason: String) : Decoded()
}

/** Builds and opens link packets: version, sender id, nonce, then the sealed counter, time and JSON message. */
class LinkCodec(private val key: LinkKey, val senderId: ByteArray) {
    private val random = SecureRandom()

    fun encode(counter: Long, atMs: Long, json: String, nonce: ByteArray = ByteArray(12).also { random.nextBytes(it) }): ByteArray {
        val plain = be64(counter) + be64(atMs) + json.toByteArray(Charsets.UTF_8)
        val aad = byteArrayOf(VERSION.toByte()) + senderId
        return aad + nonce + ChaCha20Poly1305.seal(key.bytes, nonce, aad, plain)
    }

    /** `last` remembers the highest counter seen per sender, so a recorded packet cannot be replayed. */
    fun decode(packet: ByteArray, nowMs: Long, last: MutableMap<String, Long>): Decoded {
        if (packet.size < 1 + 8 + 12 + 16 + 16 || packet.size > MAX_PACKET) return Decoded.Err("too short or too long")
        if (packet[0].toInt() != VERSION) return Decoded.Err("version")
        val sender = packet.copyOfRange(1, 9)
        if (sender.contentEquals(senderId)) return Decoded.Err("own packet")
        val plain = ChaCha20Poly1305.open(key.bytes, packet.copyOfRange(9, 21), packet.copyOfRange(0, 9), packet.copyOfRange(21, packet.size))
            ?: return Decoded.Err("cannot decrypt")
        if (plain.size < 16) return Decoded.Err("format")
        val counter = readBe64(plain, 0)
        val sent = readBe64(plain, 8)
        if (Math.abs(sent - nowMs) > MAX_AGE_MS) return Decoded.Err("stale")
        val id = Crypto.hex(sender)
        val seen = last[id]
        if (seen != null && counter <= seen) return Decoded.Err("replay")
        last[id] = counter
        return Decoded.Ok(sender, String(plain, 16, plain.size - 16, Charsets.UTF_8))
    }

    companion object {
        const val VERSION = 1
        const val MAX_PACKET = 1400
        const val MAX_AGE_MS = 120_000L
        const val DEFAULT_PORT = 47321

        fun be64(v: Long): ByteArray = ByteArray(8) { (v ushr (8 * (7 - it))).toByte() }
        fun readBe64(b: ByteArray, off: Int): Long {
            var v = 0L
            for (i in 0 until 8) v = (v shl 8) or (b[off + i].toLong() and 0xFF)
            return v
        }
    }
}

/** Linking only ever talks to devices on your own network: private, loopback and link-local addresses. */
fun isLocal(a: InetAddress): Boolean = when (a) {
    is Inet4Address -> a.isSiteLocalAddress || a.isLoopbackAddress || a.isLinkLocalAddress
    is Inet6Address -> a.isLoopbackAddress || a.isLinkLocalAddress || (a.address[0].toInt() and 0xFE) == 0xFC
    else -> false
}
