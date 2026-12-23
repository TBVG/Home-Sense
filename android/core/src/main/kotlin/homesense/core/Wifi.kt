// SPDX-License-Identifier: AGPL-3.0-or-later
// Kotlin twin of analysis::{wifi, monitor::link_weights, team}. Change both together.
package homesense.core

import kotlin.math.abs

private const val KEEP_MS = 40 * 60_000L
private const val SAME_MEASUREMENT_MS = 1500L
const val RECENT_MS = 60_000L
private const val BASE_MS = 30 * 60_000L
private const val MIN_USEFUL_RSSI = -88f

data class Sample(val atMs: Long, val rssi: Float)

class LiveStore {
    val aps = HashMap<String, ArrayDeque<Sample>>()
    var scans = 0L
        private set

    fun beginScan() { scans++ }

    fun add(bssid: String, rssi: Int, stampMs: Long) {
        val s = aps.getOrPut(bssid) { ArrayDeque() }
        if (s.isEmpty() || stampMs > s.last().atMs + SAME_MEASUREMENT_MS) s.addLast(Sample(stampMs, rssi.toFloat()))
        while (s.isNotEmpty() && s.first().atMs + KEEP_MS < stampMs) s.removeFirst()
    }

    private fun diffs(s: List<Sample>) = s.zipWithNext { a, b -> abs(b.rssi - a.rssi) }

    /** Disturbance per access point, 0..1. [recentMs] is longer on phones whose scans are throttled. */
    fun linkWeights(nowMs: Long, recentMs: Long = RECENT_MS): Map<String, Float> {
        val out = HashMap<String, Float>()
        for ((bssid, s) in aps) {
            val recent = s.filter { it.atMs + recentMs >= nowMs }
            val base = s.filter { it.atMs + recentMs < nowMs && it.atMs + BASE_MS >= nowMs }
            val dr = diffs(recent)
            val db = diffs(base).sorted()
            if (dr.size < 2 || db.size < 8) continue
            if (base.fold(0f) { a, x -> a + x.rssi } / base.size < MIN_USEFUL_RSSI) continue
            val aRecent = dr.sum() / dr.size
            val n = db.size
            val median = if (n % 2 == 1) db[n / 2] else (db[n / 2 - 1] + db[n / 2]) / 2f
            out[bssid] = if (aRecent < 1.5f) 0f else ((aRecent / maxOf(median, 1f) - 1f) / 2f).coerceIn(0f, 1f)
        }
        return out
    }
}

const val DISTURBED = 0.5f
private const val MIN_FRACTION = 0.25f

data class Link(val router: Long, val level: Float)
enum class Verdict { ALONE, QUIET, ROUTER_FAULT, MOVING }
data class Team(val verdict: Verdict, val devices: Int, val links: Int, val disturbed: Int)

fun judge(devices: List<List<Link>>, ignored: Set<Long>): Team {
    val routers = HashMap<Long, IntArray>() // hearing, disturbed
    var nDev = 0; var links = 0; var disturbed = 0
    for (d in devices) {
        val own = HashMap<Long, Float>()
        d.filter { it.router !in ignored }.forEach { own[it.router] = maxOf(own[it.router] ?: 0f, it.level) }
        if (own.isEmpty()) continue
        nDev++
        for ((r, level) in own) {
            val e = routers.getOrPut(r) { IntArray(2) }
            e[0]++; links++
            if (level >= DISTURBED) { e[1]++; disturbed++ }
        }
    }
    val changing = routers.values.filter { it[1] > 0 }
    val verdict = when {
        nDev < 2 -> Verdict.ALONE
        changing.size == 1 && changing[0][0] >= 2 && changing[0][0] == changing[0][1] -> Verdict.ROUTER_FAULT
        disturbed >= 2 && disturbed >= MIN_FRACTION * links -> Verdict.MOVING
        else -> Verdict.QUIET
    }
    return Team(verdict, nDev, links, disturbed)
}

/** Learns routers that keep changing while everything else is calm. */
class Noise {
    private val counts = HashMap<Long, IntArray>() // observations, changed alone

    fun observe(own: List<Link>, othersDisturbed: Set<Long>) {
        if (own.size < 3) return
        val all = othersDisturbed + own.filter { it.level >= DISTURBED }.map { it.router }
        for (l in own) {
            if (counts.size >= 256 && l.router !in counts) continue
            val alone = l.level >= DISTURBED && all.all { it == l.router || isNoisy(it) }
            val c = counts.getOrPut(l.router) { IntArray(2) }
            c[0]++
            if (alone) c[1]++
            if (c[0] >= 400) { c[0] /= 2; c[1] /= 2 }
        }
    }

    fun isNoisy(router: Long) = counts[router]?.let { it[0] >= 120 && it[1] * 5 >= it[0] * 2 } ?: false
    fun noisy() = counts.keys.filter { isNoisy(it) }.sorted()
}
