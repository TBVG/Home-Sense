// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor

import android.content.Context

/** What the person typed in. Stored privately for this app only (backups are switched off in the manifest). */
class Prefs(context: Context) {
    private val sp = context.getSharedPreferences("sensor", Context.MODE_PRIVATE)

    var code: String
        get() = sp.getString("code", "") ?: ""
        set(v) { sp.edit().putString("code", v).apply() }

    var name: String
        get() = sp.getString("name", "") ?: ""
        set(v) { sp.edit().putString("name", v).apply() }

    /** One address per line. */
    var peersText: String
        get() = sp.getString("peers", "") ?: ""
        set(v) { sp.edit().putString("peers", v).apply() }

    val peers: List<String>
        get() = peersText.lines().map { it.trim() }.filter { it.isNotEmpty() }
}
