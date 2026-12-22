// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor

/** What the service tells the screen. Plain fields, read about once a second. */
object SensorState {
    @Volatile var running = false
    @Volatile var text = "Not running."
    @Volatile var problem: String? = null

    fun fail(message: String) {
        running = false
        problem = message
        text = "Stopped."
    }
}
