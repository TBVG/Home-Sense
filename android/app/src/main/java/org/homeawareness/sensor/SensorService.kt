// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.location.LocationManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import org.homeawareness.sensor.core.LinkCodec
import org.homeawareness.sensor.core.LinkKey
import org.homeawareness.sensor.core.LinkNode
import org.homeawareness.sensor.core.Messages
import org.homeawareness.sensor.core.Obs
import org.homeawareness.sensor.core.SensorEngine

/**
 * Runs in the background while the sensor is on. Every half second it reads the signal of the router the phone is
 * connected to, every half minute or so it asks Android for a scan of all networks, and every two seconds it sends a short
 * encrypted summary to your other devices. All the real work is in the `core` package, which is tested on a computer.
 */
class SensorService : Service() {
    @Volatile private var stopFlag = false
    private var worker: Thread? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!enterForeground()) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (worker == null) {
            stopFlag = false
            worker = Thread({ runSensor() }, "sensor-worker").also { it.start() }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        stopFlag = true
        worker = null
        try { wakeLock?.release() } catch (_: Exception) {}
        try { wifiLock?.release() } catch (_: Exception) {}
        SensorState.running = false
        if (SensorState.problem == null) SensorState.text = "Not running."
        super.onDestroy()
    }

    private fun enterForeground(): Boolean {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Home sensor", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val notification = Notification.Builder(this, CHANNEL)
            .setContentTitle("Home sensor is running")
            .setContentText("Sharing Wi-Fi readings with your other devices")
            .setSmallIcon(android.R.drawable.ic_menu_compass)
            .setContentIntent(open)
            .setOngoing(true)
            .build()
        return try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION)
            else startForeground(NOTIFICATION_ID, notification)
            true
        } catch (e: Exception) {
            SensorState.fail("Android would not let the sensor run in the background: ${e.message}")
            false
        }
    }

    private fun hasLocationPermission() = checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED

    private fun locationSwitchedOn(): Boolean {
        if (Build.VERSION.SDK_INT < 28) return true
        return getSystemService(LocationManager::class.java).isLocationEnabled
    }

    @Suppress("DEPRECATION")
    private fun runSensor() {
        val prefs = Prefs(this)
        val key = LinkKey.fromCode(prefs.code)
        if (key == null) {
            SensorState.fail("The pairing code is not right. Copy it again from the main app.")
            stopSelf()
            return
        }
        val node = LinkNode(key, LinkCodec.DEFAULT_PORT, prefs.peers)
        try {
            node.start()
        } catch (e: Exception) {
            SensorState.fail("Could not start listening on port ${LinkCodec.DEFAULT_PORT}: ${e.message}")
            stopSelf()
            return
        }
        val name = prefs.name.ifBlank { "Phone" }
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "homesensor:sensor").apply { setReferenceCounted(false); acquire() }
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "homesensor:wifi").apply { setReferenceCounted(false); acquire() }

        val engine = SensorEngine()
        val heard = HashMap<String, Long>() // other devices heard from, and when
        var lastPoll = 0L
        var lastScanStart = 0L
        var lastScanRead = 0L
        var lastSend = 0L
        var connectedNote: String? = null
        SensorState.problem = null
        SensorState.running = true
        SensorState.text = "Starting..."

        while (!stopFlag) {
            val now = System.currentTimeMillis()
            val permitted = hasLocationPermission()

            if (permitted && now - lastPoll >= 500) {
                lastPoll = now
                try {
                    val info = wifi.connectionInfo
                    val bssid = info?.bssid
                    if (info == null || bssid == null || bssid == "02:00:00:00:00:00" || info.rssi > -1 || info.rssi < -126) {
                        connectedNote = "This phone is not connected to Wi-Fi, or Android is hiding the details (is Location switched on?)."
                    } else {
                        connectedNote = null
                        engine.onConnected(now, bssid, info.rssi)
                    }
                } catch (e: Exception) {
                    connectedNote = "Could not read the Wi-Fi signal: ${e.message}"
                }
            }

            // Android only allows a few scans every couple of minutes, so ask rarely and read the answer a few times
            if (permitted && now - lastScanStart >= SCAN_EVERY_MS) {
                lastScanStart = now
                try { wifi.startScan() } catch (_: Exception) {}
            }
            if (permitted && now - lastScanRead >= 5000) {
                lastScanRead = now
                try {
                    val boot = SystemClock.elapsedRealtime()
                    val obs = wifi.scanResults.mapNotNull { r ->
                        val b = r.BSSID ?: return@mapNotNull null
                        Obs(b, r.level, minOf(now, now - (boot - r.timestamp / 1000)))
                    }
                    if (obs.isNotEmpty()) engine.onScan(obs)
                } catch (_: Exception) {}
            }

            while (true) {
                val r = node.poll() ?: break
                heard[r.senderHex] = now
            }

            if (now - lastSend >= 2000) {
                lastSend = now
                heard.entries.removeAll { now - it.value > 10_000 }
                val snap = engine.tick(now, key)
                node.send(Messages.status(name, snap.wifi))
                if (snap.readings.isNotEmpty()) node.send(Messages.wifiLinks(key, snap.readings, snap.noisy))
                SensorState.text = describe(snap.wifi, snap.usable, snap.flagged, snap.noisy.size, snap.fastReason, heard.size, node.badPeers)
                SensorState.problem = when {
                    !permitted -> "Location permission is needed to read Wi-Fi signals. Allow it in the app settings."
                    !locationSwitchedOn() -> "Switch Location on in your phone's quick settings. Android hides Wi-Fi details while it is off."
                    else -> connectedNote
                }
            }
            try { Thread.sleep(100) } catch (_: InterruptedException) { break }
        }
        node.stop()
    }

    private fun describe(wifi: Int, links: Int, disturbed: Int, noisy: Int, fastReason: String, heard: Int, badPeers: List<String>): String {
        val sees = when (wifi) {
            2 -> "movement"
            1 -> "nothing unusual"
            else -> "not sure yet"
        }
        val sb = StringBuilder()
        sb.append("This phone sees: ").append(sees).append('\n')
        sb.append("Wi-Fi links shared: ").append(links).append(" (").append(disturbed).append(" disturbed)\n")
        sb.append("Quick link: ").append(if (fastReason.isEmpty()) "ready" else fastReason).append('\n')
        if (noisy > 0) sb.append("Noisy routers ignored: ").append(noisy).append('\n')
        sb.append("Other devices heard in the last 10 s: ").append(heard)
        for (b in badPeers) sb.append("\nProblem with an address: ").append(b)
        return sb.toString()
    }

    companion object {
        private const val CHANNEL = "sensor"
        private const val NOTIFICATION_ID = 1
        /** Android allows about four scans in two minutes for an app in the foreground. */
        private const val SCAN_EVERY_MS = 32_000L
    }
}
