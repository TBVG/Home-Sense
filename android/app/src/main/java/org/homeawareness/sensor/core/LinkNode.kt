// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.security.SecureRandom
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CopyOnWriteArrayList

class Received(val from: InetSocketAddress, val senderHex: String, val json: String)

/** "192.168.1.20", "192.168.1.20:47321" or a name such as "kitchen.local". Anything not on the local network is refused. */
fun parsePeer(text: String, defaultPort: Int = LinkCodec.DEFAULT_PORT): Result<InetSocketAddress> {
    val t = text.trim()
    return try {
        val (host, port) = when {
            t.startsWith("[") && t.contains("]") -> t.substring(1, t.indexOf(']')) to (t.substringAfter("]:", "").toIntOrNull() ?: defaultPort)
            t.count { it == ':' } == 1 -> t.substringBefore(':') to (t.substringAfter(':').toIntOrNull() ?: return Result.failure(IllegalArgumentException("$t: bad port")))
            else -> t to defaultPort
        }
        val addr = InetAddress.getByName(host)
        if (!isLocal(addr)) Result.failure(IllegalArgumentException("${addr.hostAddress} is not a local network address. Linking never goes over the internet."))
        else Result.success(InetSocketAddress(addr, port))
    } catch (e: Exception) {
        Result.failure(IllegalArgumentException("cannot find '$t' on this network"))
    }
}

/**
 * Sends to the given devices and listens on a port, like `Node` in the Rust link crate. Devices that send a valid packet
 * are remembered, so only one side needs to know the other's address.
 */
class LinkNode(private val key: LinkKey, val port: Int, peers: List<String>) {
    val badPeers = mutableListOf<String>()
    val senderId = ByteArray(8).also { SecureRandom().nextBytes(it) }
    private val statics = mutableListOf<InetSocketAddress>()
    private val learned = CopyOnWriteArrayList<InetSocketAddress>()
    private val outbox = ConcurrentLinkedQueue<String>()
    private val inbox = ConcurrentLinkedQueue<Received>()
    private val peerSpecs = peers
    @Volatile private var stopped = false
    private lateinit var socket: DatagramSocket
    private var thread: Thread? = null

    val learnedPeers: Int get() = learned.size

    /** Throws if the port cannot be used. */
    fun start() {
        socket = DatagramSocket(port)
        socket.soTimeout = 150
        for (p in peerSpecs) parsePeer(p).fold({ statics.add(it) }, { badPeers.add(it.message ?: p) })
        thread = Thread({ loop() }, "link-node").also { it.isDaemon = true; it.start() }
    }

    fun send(json: String) {
        outbox.add(json)
    }

    fun poll(): Received? = inbox.poll()

    fun stop() {
        stopped = true
        try { socket.close() } catch (_: Exception) {}
    }

    private fun loop() {
        val codec = LinkCodec(key, senderId)
        val last = HashMap<String, Long>()
        var counter = 0L
        val buf = ByteArray(2048)
        var windowStart = System.currentTimeMillis()
        var windowCount = 0
        while (!stopped) {
            try {
                val dp = DatagramPacket(buf, buf.size)
                socket.receive(dp)
                val now = System.currentTimeMillis()
                if (now - windowStart > 1000) { windowStart = now; windowCount = 0 }
                windowCount++
                val from = InetSocketAddress(dp.address, dp.port)
                if (windowCount <= MAX_PACKETS_PER_SEC && isLocal(dp.address)) {
                    val r = codec.decode(buf.copyOfRange(0, dp.length), now, last)
                    if (r is Decoded.Ok) {
                        if (from !in statics && from !in learned && learned.size < MAX_LEARNED_PEERS) learned.add(from)
                        if (inbox.size < 256) inbox.add(Received(from, Crypto.hex(r.sender), r.json))
                    }
                }
            } catch (_: SocketTimeoutException) {
            } catch (e: Exception) {
                if (stopped) break
            }
            while (true) {
                val msg = outbox.poll() ?: break
                val now = System.currentTimeMillis()
                counter = maxOf(counter + 1, now)
                val pkt = codec.encode(counter, now, msg)
                for (a in statics + learned) {
                    try { socket.send(DatagramPacket(pkt, pkt.size, a)) } catch (_: Exception) {}
                }
            }
        }
    }

    companion object {
        const val MAX_PACKETS_PER_SEC = 100
        const val MAX_LEARNED_PEERS = 16
    }
}
