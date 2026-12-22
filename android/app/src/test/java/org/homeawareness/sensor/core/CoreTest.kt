// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Random
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Checks the phone's link code against packets made by the real Rust implementation (resources/vectors.txt, made with
 * `cargo run -p link --example android_interop -- gen`) and against the JDK's own ChaCha20-Poly1305.
 */
class InteropTest {
    private val lines: List<Pair<String, String>> = InteropTest::class.java.getResourceAsStream("/vectors.txt")!!.bufferedReader().readLines()
        .filter { it.isNotBlank() }.map { it.substringBefore(' ') to it.substringAfter(' ') }

    private fun one(k: String) = lines.first { it.first == k }.second
    private val key = LinkKey.fromCode(one("code"))!!
    private val now = 1_700_000_000_000L
    private val me = ByteArray(8) { 9 }

    @Test fun pairingCodeMatchesRust() {
        assertEquals(one("hex"), Crypto.hex(key.bytes))
        assertEquals(one("code"), key.toCode())
        // typed in lower case, with spaces and without dashes
        assertEquals(one("hex"), Crypto.hex(LinkKey.fromCode(one("code").replace("-", " ").lowercase())!!.bytes))
    }

    @Test fun badCodesAreRefused() {
        assertNull(LinkKey.fromCode(""))
        assertNull(LinkKey.fromCode("AAAA-BBBB"))
        val c = one("code")
        val damaged = (if (c[0] == 'A') 'B' else 'A') + c.substring(1)
        assertNull(LinkKey.fromCode(damaged))
        assertNull(LinkKey.fromCode(c.replace('A', '1')))
    }

    @Test fun routerNamesMatchRust() {
        for ((_, v) in lines.filter { it.first == "rid" }) {
            val (bssid, id) = v.split(' ')
            assertEquals("router $bssid", id, key.routerId(bssid))
        }
        assertEquals(key.routerId("aa:bb:cc:dd:ee:01"), key.routerId("  AA:BB:CC:DD:EE:01 "))
    }

    @Test fun rustPacketsAreOpened() {
        for (name in listOf("status", "links")) {
            val r = LinkCodec(key, me).decode(Crypto.unhex(one("packet_$name")), now, HashMap())
            assertTrue("$name: " + (r as? Decoded.Err)?.reason, r is Decoded.Ok)
            assertEquals(one("json_$name"), (r as Decoded.Ok).json)
            assertEquals("0102030405060708", Crypto.hex(r.sender))
        }
    }

    @Test fun replayStaleOwnWrongKeyAndTamperingAreRefused() {
        val pkt = Crypto.unhex(one("packet_status"))
        val codec = LinkCodec(key, me)
        val last = HashMap<String, Long>()
        assertTrue(codec.decode(pkt, now, last) is Decoded.Ok)
        assertEquals("replay", (codec.decode(pkt, now, last) as Decoded.Err).reason)
        assertEquals("stale", (codec.decode(pkt, now + 200_000, HashMap()) as Decoded.Err).reason)
        assertEquals("own packet", (LinkCodec(key, Crypto.unhex("0102030405060708")).decode(pkt, now, HashMap()) as Decoded.Err).reason)
        val other = LinkKey(ByteArray(32) { 1 })
        assertEquals("cannot decrypt", (LinkCodec(other, me).decode(pkt, now, HashMap()) as Decoded.Err).reason)
        val bad = pkt.copyOf(); bad[40] = (bad[40].toInt() xor 1).toByte()
        assertEquals("cannot decrypt", (codec.decode(bad, now, HashMap()) as Decoded.Err).reason)
        val badHeader = pkt.copyOf(); badHeader[3] = (badHeader[3].toInt() xor 1).toByte()
        assertEquals("cannot decrypt", (codec.decode(badHeader, now, HashMap()) as Decoded.Err).reason)
        assertTrue(codec.decode(ByteArray(10), now, HashMap()) is Decoded.Err)
        assertTrue(codec.decode(ByteArray(1500), now, HashMap()) is Decoded.Err)
    }

    @Test fun ourPacketsRoundTripAndAreSmall() {
        val a = LinkCodec(key, ByteArray(8) { 5 })
        val b = LinkCodec(key, ByteArray(8) { 6 })
        val json = Messages.status("Phone", 1)
        val pkt = a.encode(77, now, json)
        val r = b.decode(pkt, now, HashMap()) as Decoded.Ok
        assertEquals(json, r.json)
        val readings = (0 until 100).map { "aa:bb:cc:dd:${it / 16}:${it % 16}" to it * 0.37f - 5f }
        val big = a.encode(78, now, Messages.wifiLinks(key, readings, (0 until 40).map { "%08x".format(it) }))
        assertTrue("packet is ${big.size} bytes", big.size <= LinkCodec.MAX_PACKET)
    }

    @Test fun chachaPolyMatchesTheJdk() {
        val rnd = Random(42)
        for (len in listOf(0, 1, 15, 16, 17, 63, 64, 65, 127, 128, 129, 300)) {
            for (aadLen in listOf(0, 9, 16, 33)) {
                val k = ByteArray(32).also { rnd.nextBytes(it) }
                val n = ByteArray(12).also { rnd.nextBytes(it) }
                val aad = ByteArray(aadLen).also { rnd.nextBytes(it) }
                val p = ByteArray(len).also { rnd.nextBytes(it) }
                val c = Cipher.getInstance("ChaCha20-Poly1305")
                c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(k, "ChaCha20"), IvParameterSpec(n))
                c.updateAAD(aad)
                val expected = c.doFinal(p)
                val ours = ChaCha20Poly1305.seal(k, n, aad, p)
                assertEquals("len=$len aad=$aadLen", Crypto.hex(expected), Crypto.hex(ours))
                assertEquals(Crypto.hex(p), Crypto.hex(ChaCha20Poly1305.open(k, n, aad, expected)!!))
            }
        }
    }

    @Test fun rfc8439Example() {
        // RFC 8439 section 2.8.2
        val k = ByteArray(32) { (0x80 + it).toByte() }
        val n = Crypto.unhex("070000004041424344454647")
        val aad = Crypto.unhex("50515253c0c1c2c3c4c5c6c7")
        val p = "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".toByteArray()
        val out = ChaCha20Poly1305.seal(k, n, aad, p)
        assertEquals("d31a8d34648e60db7b86afbc53ef7ec2", Crypto.hex(out.copyOfRange(0, 16)))
        assertEquals("1ae10b594f09e26a7e902ecbd0600691", Crypto.hex(out.copyOfRange(out.size - 16, out.size)))
    }
}

class MessagesTest {
    private val key = LinkKey(ByteArray(32) { (it * 7 + 3).toByte() })

    @Test fun statusHasTheFieldsOtherDevicesExpect() {
        val s = Messages.status("Hall \"1\"", 2)
        assertTrue(s.startsWith("{\"t\":\"Status\",\"name\":\"Hall \\\"1\\\"\",\"wifi\":2,\"sound\":0,\"who\":\"unknown\""))
        assertTrue(s.contains("\"armed\":false"))
    }

    @Test fun wifiLinksIsScrambledRoundedSortedAndCapped() {
        val readings = listOf("aa:bb:cc:dd:ee:01" to 3.44f, "aa:bb:cc:dd:ee:02" to 0.2f, "aa:bb:cc:dd:ee:03" to Float.NaN)
        val j = Messages.wifiLinks(key, readings, listOf(key.routerId("00:11:22:33:44:55"), "zz"))
        assertFalse(j.contains("aa:bb"))
        assertTrue(j.startsWith("{\"t\":\"WifiLinks\",\"links\":[{\"id\":\"${key.routerId("aa:bb:cc:dd:ee:01")}\",\"z\":3.4},{\"id\":\"${key.routerId("aa:bb:cc:dd:ee:02")}\",\"z\":0.2}]"))
        assertTrue(j.endsWith("\"noisy\":[\"${key.routerId("00:11:22:33:44:55")}\"]}"))
        val many = Messages.wifiLinks(key, (0 until 50).map { "aa:bb:cc:dd:ee:%02x".format(it) to it.toFloat() }, emptyList())
        assertEquals(Messages.MAX_LINKS, Regex("\"id\"").findAll(many).count())
        assertTrue(many.contains("\"z\":49.0"))
    }
}

class AnalysisTest {
    /** The same hand-made series as `logic_check_fast_link` in crates/analysis/src/fast.rs. */
    @Test fun fastLinkMatchesTheRustTest() {
        val quiet = { i: Long -> -50f + floatArrayOf(0f, 1f, 0f, -1f, 0f)[(i % 5).toInt()] * 0.5f }
        val s = FastStore()
        for (i in 0 until 3000L) s.push(1_000_000 + i * 500, quiet(i), "aa")
        val now = 1_000_000 + 3000L * 500
        val e = s.evidence(now)
        assertTrue("quiet: usable=${e.usable} flagged=${e.flagged} z=${e.z}", e.usable && !e.flagged)
        val s2 = FastStore()
        for (i in 0 until 3000L) s2.push(1_000_000 + i * 500, if (i >= 2940) -50f + (if (i % 2 == 0L) 3f else -3f) else quiet(i), "aa")
        assertTrue(s2.evidence(now).flagged)
        val s3 = FastStore()
        for (i in 0 until 600L) s3.push(1_000_000 + i * 500, quiet(i), "aa")
        assertFalse(s3.evidence(1_000_000 + 600L * 500).usable)
    }

    /** The same hand-made series as `logic_check_ap_disturbance` in crates/analysis/src/monitor.rs. */
    @Test fun scanLinksMatchTheRustTest() {
        val now = 40 * 60_000L
        val store = LiveStore()
        fun series(mean: Float, swingRecent: Float): List<Obs> {
            val o = mutableListOf<Obs>()
            var t = now - 31 * 60_000
            var i = 0
            while (t <= now) {
                val sw = if (t + 60_000 > now) swingRecent else 1f
                o.add(Obs("", 0, t)); o.removeAt(o.size - 1)
                o.add(Obs("x", Math.round(mean + (if (i % 2 == 0) sw / 2 else -sw / 2)), t))
                t += 5_000; i++
            }
            return o
        }
        // feed each network as its own scans (rounding to whole dBm as Android does)
        val loud = series(-50f, 8f).map { Obs("loud", it.rssi, it.stampMs) }
        val calm = series(-55f, 1f).map { Obs("calm", it.rssi, it.stampMs) }
        val weak = series(-95f, 8f).map { Obs("weak", it.rssi, it.stampMs) }
        for (i in loud.indices) store.push(listOf(loud[i], calm[i], weak[i]))
        val d = apDisturbance(store, now).toMap()
        assertTrue("$d", d["loud"]!! >= 2.5f)
        assertTrue("$d", d["calm"]!! < 2f)
        assertFalse(d.containsKey("weak"))
    }

    @Test fun cachedScanResultsAreNotCountedTwice() {
        val store = LiveStore()
        store.push(listOf(Obs("a", -50, 10_000)))
        store.push(listOf(Obs("a", -50, 10_000)))
        store.push(listOf(Obs("a", -51, 10_900)))
        store.push(listOf(Obs("a", -52, 12_000)))
        assertEquals(2, store.aps["a"]!!.size)
    }

    @Test fun learnerCallsAlwaysDisturbedRoutersNoisyAfterFiveMinutes() {
        val l = Learner()
        for (i in 0 until Learner.NOISY_MIN_SAMPLES - 1) l.observe(listOf("00000001" to 5f, "00000002" to 0.1f, "00000003" to if (i % 10 == 0) 4f else 0.2f))
        assertTrue(l.noisy().isEmpty())
        l.observe(listOf("00000001" to 5f, "00000002" to 0.1f, "00000003" to 0.2f))
        assertEquals(listOf("00000001"), l.noisy())
    }

    /** A phone sees a quiet connected link for 15 minutes (values change every second or two), then a person moves nearby. */
    @Test fun engineFlagsMovementOnTheConnectedLink() {
        val key = LinkKey(ByteArray(32) { it.toByte() })
        val e = SensorEngine()
        val rnd = Random(7)
        var t = 1_000_000L
        var snap = e.tick(t, key)
        repeat(15 * 60 * 2) { // 15 minutes, polled every 500 ms
            // about every 1.3 s Android reports a value that wobbles by up to 1 dB; polled every 500 ms
            val phase = (it * 500L) / 1300
            e.onConnected(t, "aa:bb:cc:dd:ee:01", -52 + (if (phase % 3 == 0L) 1 else 0) - (if (phase % 5 == 0L) 1 else 0))
            t += 500
            if (it % 4 == 3) snap = e.tick(t, key)
        }
        assertTrue("still learning: ${snap.fastReason}", snap.fastReason.isEmpty())
        assertEquals(1, snap.usable)
        assertTrue("quiet link flagged, z=${snap.readings}", snap.flagged == 0)
        // 40 s of a person walking between phone and router: the signal swings by several dB every second or so
        repeat(80) {
            e.onConnected(t, "aa:bb:cc:dd:ee:01", -52 + (if (rnd.nextBoolean()) 6 else -6) + rnd.nextInt(3))
            t += 500
            if (it % 4 == 3) snap = e.tick(t, key)
        }
        assertEquals("disturbed link should be flagged: ${snap.readings}", 1, snap.flagged)
    }

    @Test fun movementNeedsTwoDisturbedLinks() {
        val key = LinkKey(ByteArray(32) { it.toByte() })
        val e = SensorEngine()
        assertEquals(0, e.tick(0, key).wifi) // nothing heard
    }
}

class LinkNodeTest {
    private val key = LinkKey(ByteArray(32) { (it + 1).toByte() })

    @Test fun peersMustBeOnTheLocalNetwork() {
        assertEquals(47321, parsePeer("192.168.1.20").getOrThrow().port)
        assertEquals(5000, parsePeer("10.0.0.5:5000").getOrThrow().port)
        assertTrue(parsePeer("127.0.0.1").isSuccess)
        assertTrue(parsePeer("[::1]:5000").isSuccess)
        assertTrue(parsePeer("172.16.4.4").isSuccess)
        assertTrue(parsePeer("8.8.8.8").isFailure)
        assertTrue(parsePeer("172.32.0.1").isFailure)
        assertTrue(parsePeer("10.0.0.5:abc").isFailure)
    }

    @Test fun twoNodesTalkOverLoopbackAndLearnEachOther() {
        val a = LinkNode(key, 47571, listOf("127.0.0.1:47572", "8.8.8.8"))
        val b = LinkNode(key, 47572, emptyList())
        a.start(); b.start()
        try {
            assertEquals(1, a.badPeers.size)
            a.send(Messages.status("A", 1))
            val gotB = waitFor { b.poll() }
            assertNotNull("B should hear A", gotB)
            assertTrue(gotB!!.json.contains("\"name\":\"A\""))
            assertEquals(1, b.learnedPeers)
            b.send(Messages.status("B", 2))
            val gotA = waitFor { a.poll() }
            assertNotNull("A should hear B (B learned A's address)", gotA)
            assertTrue(gotA!!.json.contains("\"name\":\"B\""))
        } finally {
            a.stop(); b.stop()
        }
    }

    @Test fun aNodeWithAnotherKeyHearsNothing() {
        val a = LinkNode(key, 47573, listOf("127.0.0.1:47574"))
        val b = LinkNode(LinkKey(ByteArray(32) { 9 }), 47574, emptyList())
        a.start(); b.start()
        try {
            a.send(Messages.status("A", 1))
            assertNull(waitFor(1500) { b.poll() })
            assertEquals(0, b.learnedPeers)
        } finally {
            a.stop(); b.stop()
        }
    }

    private fun <T> waitFor(ms: Long = 5000, f: () -> T?): T? {
        val end = System.currentTimeMillis() + ms
        while (System.currentTimeMillis() < end) {
            f()?.let { return it }
            Thread.sleep(50)
        }
        return null
    }
}
