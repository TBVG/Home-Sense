// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

import java.io.ByteArrayOutputStream
import java.math.BigInteger
import java.security.MessageDigest
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

object Crypto {
    fun hmacSha256(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        for (p in parts) mac.update(p)
        return mac.doFinal()
    }

    fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it.toInt() and 0xFF) }

    fun unhex(s: String): ByteArray {
        require(s.length % 2 == 0) { "odd hex length" }
        return ByteArray(s.length / 2) { s.substring(2 * it, 2 * it + 2).toInt(16).toByte() }
    }
}

/**
 * ChaCha20-Poly1305 as in RFC 8439, written out here so it works on every Android version and behaves exactly like the
 * Rust side. Packets are tiny, so the simple BigInteger arithmetic for Poly1305 is fast enough.
 */
object ChaCha20Poly1305 {
    private fun le32(b: ByteArray, o: Int): Int =
        (b[o].toInt() and 0xFF) or ((b[o + 1].toInt() and 0xFF) shl 8) or ((b[o + 2].toInt() and 0xFF) shl 16) or ((b[o + 3].toInt() and 0xFF) shl 24)

    private fun quarter(x: IntArray, a: Int, b: Int, c: Int, d: Int) {
        x[a] += x[b]; x[d] = Integer.rotateLeft(x[d] xor x[a], 16)
        x[c] += x[d]; x[b] = Integer.rotateLeft(x[b] xor x[c], 12)
        x[a] += x[b]; x[d] = Integer.rotateLeft(x[d] xor x[a], 8)
        x[c] += x[d]; x[b] = Integer.rotateLeft(x[b] xor x[c], 7)
    }

    private fun block(key: ByteArray, counter: Int, nonce: ByteArray): ByteArray {
        val st = IntArray(16)
        st[0] = 0x61707865; st[1] = 0x3320646e; st[2] = 0x79622d32; st[3] = 0x6b206574
        for (i in 0 until 8) st[4 + i] = le32(key, i * 4)
        st[12] = counter
        for (i in 0 until 3) st[13 + i] = le32(nonce, i * 4)
        val w = st.copyOf()
        repeat(10) {
            quarter(w, 0, 4, 8, 12); quarter(w, 1, 5, 9, 13); quarter(w, 2, 6, 10, 14); quarter(w, 3, 7, 11, 15)
            quarter(w, 0, 5, 10, 15); quarter(w, 1, 6, 11, 12); quarter(w, 2, 7, 8, 13); quarter(w, 3, 4, 9, 14)
        }
        val out = ByteArray(64)
        for (i in 0 until 16) {
            val v = w[i] + st[i]
            out[4 * i] = v.toByte(); out[4 * i + 1] = (v ushr 8).toByte(); out[4 * i + 2] = (v ushr 16).toByte(); out[4 * i + 3] = (v ushr 24).toByte()
        }
        return out
    }

    private fun xorStream(key: ByteArray, nonce: ByteArray, data: ByteArray): ByteArray {
        val out = ByteArray(data.size)
        var counter = 1
        var i = 0
        while (i < data.size) {
            val ks = block(key, counter++, nonce)
            val n = minOf(64, data.size - i)
            for (j in 0 until n) out[i + j] = (data[i + j].toInt() xor ks[j].toInt()).toByte()
            i += 64
        }
        return out
    }

    private val P = BigInteger.ONE.shiftLeft(130).subtract(BigInteger.valueOf(5))
    private val TWO128 = BigInteger.ONE.shiftLeft(128)
    private val CLAMP = BigInteger("0ffffffc0ffffffc0ffffffc0fffffff", 16)

    private fun leToBig(b: ByteArray, off: Int, len: Int): BigInteger = BigInteger(1, ByteArray(len) { b[off + len - 1 - it] })

    private fun poly1305(key: ByteArray, msg: ByteArray): ByteArray {
        val r = leToBig(key, 0, 16).and(CLAMP)
        val s = leToBig(key, 16, 16)
        var acc = BigInteger.ZERO
        var i = 0
        while (i < msg.size) {
            val n = minOf(16, msg.size - i)
            val n1 = leToBig(msg, i, n).add(BigInteger.ONE.shiftLeft(8 * n))
            acc = acc.add(n1).multiply(r).mod(P)
            i += 16
        }
        val v = acc.add(s).mod(TWO128)
        return ByteArray(16) { v.shiftRight(8 * it).and(BigInteger.valueOf(255)).toInt().toByte() }
    }

    private fun macData(aad: ByteArray, ct: ByteArray): ByteArray {
        val o = ByteArrayOutputStream()
        o.write(aad); o.write(ByteArray((16 - aad.size % 16) % 16))
        o.write(ct); o.write(ByteArray((16 - ct.size % 16) % 16))
        val lens = ByteArray(16)
        for (i in 0 until 8) {
            lens[i] = (aad.size.toLong() ushr (8 * i)).toByte()
            lens[8 + i] = (ct.size.toLong() ushr (8 * i)).toByte()
        }
        o.write(lens)
        return o.toByteArray()
    }

    private fun tag(key: ByteArray, nonce: ByteArray, aad: ByteArray, ct: ByteArray): ByteArray =
        poly1305(block(key, 0, nonce).copyOfRange(0, 32), macData(aad, ct))

    /** Returns ciphertext followed by the 16-byte tag. */
    fun seal(key: ByteArray, nonce: ByteArray, aad: ByteArray, plain: ByteArray): ByteArray {
        require(key.size == 32 && nonce.size == 12)
        val ct = xorStream(key, nonce, plain)
        return ct + tag(key, nonce, aad, ct)
    }

    /** `null` when the tag does not match (wrong key, damaged or changed packet). */
    fun open(key: ByteArray, nonce: ByteArray, aad: ByteArray, sealed: ByteArray): ByteArray? {
        if (key.size != 32 || nonce.size != 12 || sealed.size < 16) return null
        val ct = sealed.copyOfRange(0, sealed.size - 16)
        val got = sealed.copyOfRange(sealed.size - 16, sealed.size)
        if (!MessageDigest.isEqual(got, tag(key, nonce, aad, ct))) return null
        return xorStream(key, nonce, ct)
    }
}
