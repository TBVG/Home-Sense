// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

/** What the sensor knows at one moment. `readings` use real router addresses; `noisy` uses scrambled names. */
class Snapshot(
    val readings: List<Pair<String, Float>>,
    val noisy: List<String>,
    val flagged: Int,
    val usable: Int,
    /** 0 unknown, 1 nothing unusual, 2 movement (this phone's own links alone). */
    val wifi: Int,
    val fastReason: String,
)

/**
 * Everything the phone does with Wi-Fi readings, without any Android classes so that it can be tested on a computer.
 * The service feeds it readings and asks for a snapshot every two seconds.
 */
class SensorEngine(minFastSamples: Int = 8) {
    val fast = FastStore(minFastSamples)
    val live = LiveStore()
    private val learner = Learner()
    private var lastRssi = Int.MIN_VALUE
    private var lastBssid = ""
    private var lastPushMs = 0L

    /**
     * The connected router's signal. Android refreshes it only every second or two and repeats the old value in between,
     * which would look like a perfectly quiet link. So a reading is taken when the value changes, or at least every 2.5 s.
     */
    fun onConnected(nowMs: Long, bssid: String, rssi: Int) {
        if (rssi != lastRssi || bssid != lastBssid || nowMs - lastPushMs >= HEARTBEAT_MS) {
            fast.push(nowMs, rssi.toFloat(), bssid)
            lastRssi = rssi
            lastBssid = bssid
            lastPushMs = nowMs
        }
    }

    fun onScan(obs: List<Obs>) = live.push(obs)

    fun tick(nowMs: Long, key: LinkKey): Snapshot {
        val ev = if (fast.size > 0) fast.evidence(nowMs) else null
        val readings = linkReadings(live, fast, ev, nowMs)
        learner.observe(readings.map { key.routerId(it.first) to it.second })
        val flagged = readings.count { it.second >= Z_FLAG }
        val usable = readings.size
        // the same rule the computers use for a group of links: at least 2 disturbed, and at least a fifth of all
        val wifi = when {
            flagged >= 2 && flagged.toFloat() / usable >= 0.2f -> 2
            usable >= 2 -> 1
            else -> 0
        }
        return Snapshot(readings, learner.noisy(), flagged, usable, wifi, ev?.reason ?: "no quick readings yet")
    }

    companion object {
        const val HEARTBEAT_MS = 2500L
    }
}
