// SPDX-License-Identifier: AGPL-3.0-or-later
// Kotlin twin of crates/link/src/node.rs. Change both together.
package homesense.core

import java.io.Closeable
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.security.SecureRandom
import kotlin.math.abs
import kotlin.math.roundToInt

private const val SEND_EVERY_MS = 5_000L
private const val STALE_MS = 20_000L
private const val MAX_SKEW_MS = 120_000L

data class Status(val team: Team, val peers: List<String>, val ignored: Int, val foreign: Boolean, val clockSkew: Boolean, val sendError: String?)

class Node(
    code: String,
    private val name: String,
    port: Int = DEFAULT_PORT,
    private val peers: List<InetSocketAddress> = emptyList(),
    broadcast: Boolean = true,
) : Closeable {
    private class Peer(val report: Report, val heardMs: Long)

    private val keys = requireNotNull(Keys.fromCode(code)) { "not a valid pairing code" }
    private val device = SecureRandom().nextLong()
    private val socket = DatagramSocket(port).apply { soTimeout = 1; this.broadcast = broadcast }
    private val targets = if (broadcast) peers + InetSocketAddress(InetAddress.getByName("255.255.255.255"), port) else peers
    private val heard = HashMap<Long, Peer>()
    private val noise = Noise()
    private var lastSend = 0L
    private var lastScan = 0L
    private var foreignMs: Long? = null
    private var skewMs: Long? = null
    private var sendError: String? = null

    override fun close() = socket.close()

    private fun ownLinks(store: LiveStore, now: Long, recentMs: Long): List<LinkReport> {
        val by = HashMap<Long, LinkReport>()
        for ((bssid, w) in store.linkWeights(now, recentMs)) {
            val rssi = store.aps[bssid]?.lastOrNull()?.rssi ?: -100f
            val new = LinkReport(keys.routerId(bssid), (w * 255f).roundToInt(), rssi.coerceIn(-127f, 0f).toInt())
            val old = by[new.router]
            if (old == null || new.level > old.level || (new.level == old.level && new.rssi > old.rssi)) by[new.router] = new
        }
        return by.values.sortedWith(compareByDescending<LinkReport> { it.rssi }.thenBy { it.router.toULong() }).take(MAX_LINKS)
    }

    private fun receive(now: Long) {
        val buf = ByteArray(2048)
        repeat(256) {
            val p = DatagramPacket(buf, buf.size)
            try { socket.receive(p) } catch (e: SocketTimeoutException) { return } catch (e: java.io.IOException) { return }
            val bytes = buf.copyOf(p.length)
            val r = Report.open(keys, bytes)
            if (r == null) {
                if (Report.isMessage(bytes)) foreignMs = now
            } else if (r.device != device) {
                if (abs(r.sentMs - now) > MAX_SKEW_MS) skewMs = now
                else if (r.sentMs > (heard[r.device]?.report?.sentMs ?: Long.MIN_VALUE) && (heard.size < 32 || r.device in heard)) {
                    heard[r.device] = Peer(r, now) // only newer messages count, so none can be replayed
                }
            }
        }
    }

    fun tick(store: LiveStore, now: Long, sensing: Boolean, recentMs: Long = RECENT_MS): Status {
        receive(now)
        heard.values.removeAll { now - it.report.sentMs > MAX_SKEW_MS + STALE_MS }
        val fresh = heard.values.filter { now - it.heardMs <= STALE_MS }.map { it.report }
        val own = if (sensing) ownLinks(store, now, recentMs) else emptyList()
        fun links(v: List<LinkReport>) = v.map { Link(it.router, it.level / 255f) }
        val mine = links(own)
        val devices = listOf(mine) + fresh.map { links(it.links) }
        if (sensing && store.scans != lastScan) {
            lastScan = store.scans
            noise.observe(mine, devices.drop(1).flatten().filter { it.level >= DISTURBED }.map { it.router }.toSet())
        }
        val ignored = noise.noisy().toSet() + fresh.flatMap { it.noisy }
        if (sensing && now - lastSend >= SEND_EVERY_MS) {
            lastSend = now
            val packet = Report(device, now, name, own, noise.noisy()).seal(keys)
            var sent = 0
            var error: String? = null
            for (t in targets) {
                try { socket.send(DatagramPacket(packet, packet.size, t)); sent++ } catch (e: java.io.IOException) { error = e.message }
            }
            sendError = if (sent == 0) error else null
        }
        fun recent(t: Long?) = t != null && now - t <= STALE_MS
        return Status(judge(devices, ignored), fresh.map { it.name }.sorted(), ignored.size, recent(foreignMs), recent(skewMs), sendError)
    }
}
