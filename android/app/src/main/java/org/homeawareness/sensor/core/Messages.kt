// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor.core

import java.util.Locale

/** The two messages a sensor sends (see docs/LINK_PROTOCOL.md). */
object Messages {
    const val MAX_LINKS = 32

    fun escape(s: String): String {
        val o = StringBuilder()
        for (c in s) {
            when {
                c == '"' -> o.append("\\\"")
                c == '\\' -> o.append("\\\\")
                c == '\n' -> o.append("\\n")
                c == '\r' -> o.append("\\r")
                c == '\t' -> o.append("\\t")
                c.code < 0x20 -> o.append("\\u%04x".format(c.code))
                else -> o.append(c)
            }
        }
        return o.toString()
    }

    private fun validId(id: String) = id.length == 8 && id.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }

    /** `wifi`: 0 unknown, 1 nothing unusual, 2 movement. */
    fun status(name: String, wifi: Int): String =
        "{\"t\":\"Status\",\"name\":\"${escape(name)}\",\"wifi\":$wifi,\"sound\":0,\"who\":\"unknown\",\"place\":\"\",\"armed\":false," +
            "\"covered_pct\":null,\"plan\":null,\"pos\":null,\"ring_m\":null}"

    /**
     * How disturbed each Wi-Fi link looks. Router addresses are scrambled with the key, readings are rounded, and only the
     * most disturbed [MAX_LINKS] are kept. `noisy` holds already scrambled names of routers this device distrusts.
     */
    fun wifiLinks(key: LinkKey, readings: List<Pair<String, Float>>, noisy: List<String>): String {
        val links = readings
            .filter { it.second.isFinite() }
            .map { key.routerId(it.first) to Math.round(it.second.coerceIn(-10f, 50f) * 10f) / 10f }
            .sortedByDescending { it.second }
            .take(MAX_LINKS)
        val l = links.joinToString(",") { "{\"id\":\"${it.first}\",\"z\":${String.format(Locale.ROOT, "%.1f", it.second)}}" }
        val n = noisy.filter { validId(it) }.take(MAX_LINKS).joinToString(",") { "\"$it\"" }
        return "{\"t\":\"WifiLinks\",\"links\":[$l],\"noisy\":[$n]}"
    }
}
