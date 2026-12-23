// SPDX-License-Identifier: AGPL-3.0-or-later
package homesense.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.net.wifi.WifiManager
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import homesense.core.LiveStore
import homesense.core.Node
import homesense.core.RECENT_MS
import homesense.core.Verdict
import kotlin.concurrent.thread

/** Scans Wi-Fi and shares summaries while a notification is showing. */
class SensorService : Service() {
    companion object {
        @Volatile var statusLine = "Not running."
    }

    @Volatile private var running = false
    private var worker: Thread? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val channel = NotificationChannel("sensing", "Sensing", NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val note = Notification.Builder(this, "sensing")
            .setContentTitle("HomeSense is sensing")
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setOngoing(true)
            .build()
        try {
            startForeground(1, note)
        } catch (e: SecurityException) {
            statusLine = "Location permission is needed."
            stopSelf()
            return START_NOT_STICKY
        }
        if (worker == null) {
            running = true
            worker = thread { sense() }
        }
        return START_STICKY
    }

    private fun sense() {
        val settings = Settings(this)
        val code = settings.code ?: run { statusLine = "No pairing code."; stopSelf(); return }
        val wifi = applicationContext.getSystemService(WifiManager::class.java)
        val multicast = wifi.createMulticastLock("homesense").apply { acquire() }
        val awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "homesense:sensing").apply { acquire() }
        try {
            Node(code, settings.name).use { node ->
                val store = LiveStore()
                var lastRequest = 0L
                var newest = 0L
                var gap = 0L
                while (running) {
                    val now = System.currentTimeMillis()
                    if (now - lastRequest >= 5_000) {
                        lastRequest = now
                        @Suppress("DEPRECATION") wifi.startScan() // may be refused by throttling
                    }
                    try {
                        val bootMs = SystemClock.elapsedRealtime()
                        val results = wifi.scanResults
                        val latest = results.maxOfOrNull { it.timestamp / 1000 } ?: 0L
                        if (latest > newest + 1500) {
                            if (newest > 0) gap = latest - newest
                            newest = latest
                            store.beginScan()
                            results.forEach { store.add(it.BSSID, it.level, now - (bootMs - it.timestamp / 1000)) }
                        }
                        // throttled phones deliver a scan every 30 s or so: judge "recent" over a longer window
                        val window = if (gap > 20_000) 2 * RECENT_MS else RECENT_MS
                        val s = node.tick(store, now, true, window)
                        val team = when (s.team.verdict) {
                            Verdict.ALONE -> "waiting for readings from two devices"
                            Verdict.QUIET -> "quiet"
                            Verdict.ROUTER_FAULT -> "one router changing everywhere (ignored)"
                            Verdict.MOVING -> "MOVEMENT"
                        }
                        statusLine = "Running: $team. Other devices: ${s.peers.joinToString().ifEmpty { "none" }}." +
                            (if (s.foreign) " A device with a different code is nearby." else "") +
                            (s.sendError?.let { " Cannot send: $it" } ?: "")
                    } catch (e: SecurityException) {
                        statusLine = "Location permission is needed."
                    }
                    Thread.sleep(500)
                }
            }
        } catch (e: Exception) {
            statusLine = "Stopped: ${e.message}"
        } finally {
            multicast.release()
            awake.release()
        }
    }

    override fun onDestroy() {
        running = false
        worker?.join(2000)
        statusLine = "Not running."
        super.onDestroy()
    }
}
