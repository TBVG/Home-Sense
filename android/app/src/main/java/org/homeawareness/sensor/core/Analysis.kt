// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

// A port of crates/analysis (fast.rs, wifi.rs, the link scores in monitor.rs, and the noisy-router learner in
// wifiteam.rs). The numbers must stay the same as on the computers, or the devices would not agree.

internal fun median(v: MutableList<Float>): Float? {
    if (v.isEmpty()) return null
    v.sort()
    val n = v.size
    return if (n % 2 == 1) v[n / 2] else (v[n / 2 - 1] + v[n / 2]) / 2f
}

private fun meanAbsDiff(v: List<Float>): Float {
    if (v.size < 2) return 0f
    var s = 0f
    for (i in 1 until v.size) s += Math.abs(v[i] - v[i - 1])
    return s / (v.size - 1)
}

const val Z_FLAG = 2.5f

class FastEvidence(val usable: Boolean, val flagged: Boolean, val z: Float, val reason: String)

/**
 * Quick readings of the router this phone is connected to. A phone gets fewer readings per second than a computer, so
 * fewer readings are needed per half-minute block (`minSamplesPerBlock`); everything else is as in fast.rs.
 */
class FastStore(private val minSamplesPerBlock: Int = 20) {
    private val samples = ArrayDeque<Pair<Long, Float>>()
    var bssid: String? = null
        private set

    val size: Int get() = samples.size

    fun push(stampMs: Long, rssi: Float, bssid: String) {
        if (this.bssid != bssid) {
            samples.clear() // roamed to another access point: its history is not comparable
            this.bssid = bssid
        }
        if (samples.isNotEmpty() && samples.last().first >= stampMs) return
        samples.addLast(stampMs to rssi)
        while (samples.isNotEmpty() && samples.first().first + KEEP_MS < stampMs) samples.removeFirst()
    }

    fun evidence(nowMs: Long, zFlag: Float = Z_FLAG, relFlag: Float = REL_FLAG): FastEvidence {
        fun unusable(r: String) = FastEvidence(false, false, 0f, r)
        val recent = samples.filter { it.first + BLOCK_MS >= nowMs }.map { it.second }
        if (recent.size < minSamplesPerBlock) return unusable("waiting for readings (${recent.size} so far)")
        val blocks = sortedMapOf<Long, MutableList<Float>>()
        for ((t, r) in samples) if (t + BLOCK_MS < nowMs) blocks.getOrPut((nowMs - t) / BLOCK_MS) { mutableListOf() }.add(r)
        val stats = blocks.values.filter { it.size >= minSamplesPerBlock }.map { meanAbsDiff(it) }
        if (stats.size < MIN_BLOCKS) return unusable("learning this link's normal behaviour (${stats.size} of $MIN_BLOCKS half-minutes)")
        val m = median(stats.toMutableList())!!
        val mad = median(stats.map { Math.abs(it - m) }.toMutableList())!!
        val scale = maxOf(1.4826f * mad, 0.15f * m, 0.05f)
        val a = meanAbsDiff(recent)
        val z = (a - m) / scale
        return FastEvidence(true, z >= zFlag && a >= relFlag * m, z, "")
    }

    companion object {
        const val KEEP_MS = 40 * 60_000L
        const val BLOCK_MS = 30_000L
        const val MIN_BLOCKS = 20
        const val REL_FLAG = 1.15f
    }
}

/** One access point as seen in a scan. `stampMs` is when the OS measured it, in unix milliseconds. */
class Obs(val bssid: String, val rssi: Int, val stampMs: Long)

class LiveStore {
    val aps = HashMap<String, ArrayDeque<Pair<Long, Float>>>()
    var scans = 0L
        private set

    fun push(obs: List<Obs>) {
        scans++
        for (o in obs) {
            val s = aps.getOrPut(o.bssid) { ArrayDeque() }
            // a reading within 1.5 s of the previous one for the same network is the same cached measurement
            if (s.isEmpty() || o.stampMs > s.last().first + SAME_MEASUREMENT_MS) s.addLast(o.stampMs to o.rssi.toFloat())
            while (s.isNotEmpty() && s.first().first + KEEP_MS < o.stampMs) s.removeFirst()
        }
    }

    companion object {
        const val KEEP_MS = 40 * 60_000L
        const val SAME_MEASUREMENT_MS = 1500L
    }
}

private const val RECENT_MS = 60_000L
private const val BASE_MS = 30 * 60_000L
private const val QUANT_DB = 1f
private const val MIN_USEFUL_RSSI_DBM = -88f
private const val DISTURBED_RATIO = 2f

private fun absDiffs(s: List<Pair<Long, Float>>): MutableList<Float> {
    val o = mutableListOf<Float>()
    for (i in 1 until s.size) o.add(Math.abs(s[i].second - s[i - 1].second))
    return o
}

/** How disturbed each network from the scans looks (0 normal, 2.5 or more disturbed), as `ap_disturbance` in monitor.rs. */
fun apDisturbance(store: LiveStore, nowMs: Long): List<Pair<String, Float>> {
    val out = mutableListOf<Pair<String, Float>>()
    for ((bssid, s) in store.aps) {
        val recent = s.filter { it.first + RECENT_MS >= nowMs }
        val base = s.filter { it.first + RECENT_MS < nowMs && it.first + BASE_MS >= nowMs }
        val dr = absDiffs(recent)
        val db = absDiffs(base)
        if (dr.size < 2 || db.size < 8) continue
        val mean = base.map { it.second }.sum() / base.size
        if (mean < MIN_USEFUL_RSSI_DBM) continue
        val aRecent = dr.sum() / dr.size
        val aBase = maxOf(median(db)!!, QUANT_DB)
        var z = 2.5f * (aRecent / aBase) / DISTURBED_RATIO
        if (aRecent < 2f) z = minOf(z, 2.4f)
        out.add(bssid to z.coerceIn(0f, 20f))
    }
    return out.sortedBy { it.first }
}

/** Disturbance of every link this phone can hear: the connected router from quick readings when ready, the rest from scans. */
fun linkReadings(live: LiveStore, fast: FastStore, evidence: FastEvidence?, nowMs: Long): List<Pair<String, Float>> {
    val v = mutableListOf<Pair<String, Float>>()
    var skip: String? = null
    val b = fast.bssid
    if (evidence != null && evidence.usable && b != null) {
        v.add(b to evidence.z)
        skip = b
    }
    v.addAll(apDisturbance(live, nowMs).filter { it.first != skip })
    return v
}

/** Learns which routers cannot be trusted (disturbed most of the time), as `Learner` in wifiteam.rs. Fed with scrambled names. */
class Learner {
    private val duty = HashMap<String, Pair<Float, Int>>()

    fun observe(readings: List<Pair<String, Float>>) {
        for ((id, z) in readings) {
            if (!z.isFinite()) continue
            val (d, n0) = duty[id] ?: (0f to 0)
            val n = n0 + 1
            val a = 1f / minOf(n, NOISY_MIN_SAMPLES)
            duty[id] = (d + a * ((if (z >= Z_FLAG) 1f else 0f) - d)) to n
        }
        if (duty.size > 512) duty.clear()
    }

    fun noisy(): List<String> =
        duty.filter { it.value.second >= NOISY_MIN_SAMPLES && it.value.first >= NOISY_DUTY }.keys.sorted().take(32)

    companion object {
        const val NOISY_DUTY = 0.5f
        const val NOISY_MIN_SAMPLES = 150
    }
}
