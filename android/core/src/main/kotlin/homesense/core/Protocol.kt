// SPDX-License-Identifier: AGPL-3.0-or-later
// Kotlin twin of crates/link/src/lib.rs. Change both together.
package homesense.core

import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

const val DEFAULT_PORT = 47653
const val MAX_NAME = 32
const val MAX_LINKS = 48
const val MAX_NOISY = 32
private const val VERSION = 1
private const val ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
private val MAGIC = "HSL1".toByteArray()

/** Accepts a typed code (any case, with or without dashes) and returns it in the standard form. */
fun parseCode(typed: String): String? {
    val c = typed.filterNot { it.isWhitespace() || it == '-' }.map {
        when (val u = if (it in 'a'..'z') it - 32 else it) { 'O' -> '0'; 'I', 'L' -> '1'; else -> u }
    }.joinToString("")
    return if (c.length == 20 && c.all { it in ALPHABET }) c.chunked(5).joinToString("-") else null
}

class Keys private constructor(private val message: ByteArray, private val names: ByteArray) {
    companion object {
        fun fromCode(code: String): Keys? {
            val c = parseCode(code)?.replace("-", "") ?: return null
            fun d(label: String) = MessageDigest.getInstance("SHA-256").digest((label + c).toByteArray())
            return Keys(d("homesense-link-v1/key"), d("homesense-link-v1/names"))
        }
    }

    /** Addresses that differ only in the last hex digit count as the same router. */
    fun routerId(bssid: String): Long {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(names, "HmacSHA256"))
        val h = mac.doFinal(bssid.lowercase().dropLast(1).toByteArray())
        return h.take(8).fold(0L) { a, b -> (a shl 8) or (b.toLong() and 0xff) }
    }

    internal fun cipher(mode: Int, nonce: ByteArray): Cipher {
        // Android and desktop Java name this algorithm differently
        val c = runCatching { Cipher.getInstance("ChaCha20/Poly1305/NoPadding") }.getOrElse { Cipher.getInstance("ChaCha20-Poly1305") }
        c.init(mode, SecretKeySpec(message, "ChaCha20"), IvParameterSpec(nonce))
        c.updateAAD(MAGIC)
        return c
    }
}

data class LinkReport(val router: Long, val level: Int, val rssi: Int)

data class Report(val device: Long, val sentMs: Long, val name: String, val links: List<LinkReport>, val noisy: List<Long>) {
    private fun encode(): ByteArray {
        var n = name
        while (n.toByteArray().size > MAX_NAME) n = n.dropLast(if (n.last().isLowSurrogate()) 2 else 1)
        val bytes = ByteArrayOutputStream()
        val o = DataOutputStream(bytes)
        o.writeByte(VERSION); o.writeLong(device); o.writeLong(sentMs)
        o.writeByte(n.toByteArray().size); o.write(n.toByteArray())
        o.writeByte(minOf(links.size, MAX_LINKS))
        for (l in links.take(MAX_LINKS)) { o.writeLong(l.router); o.writeByte(l.level); o.writeByte(l.rssi) }
        o.writeByte(minOf(noisy.size, MAX_NOISY))
        noisy.take(MAX_NOISY).forEach { o.writeLong(it) }
        return bytes.toByteArray()
    }

    fun seal(keys: Keys): ByteArray {
        val nonce = ByteArray(12).also { SecureRandom().nextBytes(it) }
        return MAGIC + nonce + keys.cipher(Cipher.ENCRYPT_MODE, nonce).doFinal(encode())
    }

    companion object {
        fun isMessage(p: ByteArray) = p.size >= 4 + 12 + 16 && p.copyOfRange(0, 4).contentEquals(MAGIC)

        /** Null if it is not a message, was changed, or was sealed with a different code. */
        fun open(keys: Keys, p: ByteArray): Report? {
            if (!isMessage(p)) return null
            return runCatching {
                val plain = keys.cipher(Cipher.DECRYPT_MODE, p.copyOfRange(4, 16)).doFinal(p, 16, p.size - 16)
                decode(plain)
            }.getOrNull()
        }

        private fun decode(plain: ByteArray): Report? {
            val i = DataInputStream(plain.inputStream()) // reading past the end throws
            if (i.readUnsignedByte() != VERSION) return null
            val device = i.readLong()
            val sent = i.readLong()
            val nameLen = i.readUnsignedByte()
            if (nameLen > MAX_NAME) return null
            val name = ByteArray(nameLen).also { i.readFully(it) }.decodeToString(throwOnInvalidSequence = true)
            val nl = i.readUnsignedByte()
            if (nl > MAX_LINKS) return null
            val links = List(nl) { LinkReport(i.readLong(), i.readUnsignedByte(), i.readByte().toInt()) }
            val nn = i.readUnsignedByte()
            if (nn > MAX_NOISY) return null
            val noisy = List(nn) { i.readLong() }
            return if (i.available() == 0) Report(device, sent, name, links, noisy) else null
        }
    }
}
