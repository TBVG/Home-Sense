// SPDX-License-Identifier: AGPL-3.0-or-later
package homesense.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import homesense.core.parseCode

class MainActivity : Activity() {
    private lateinit var status: TextView
    private val handler = Handler(Looper.getMainLooper())
    private val refresh = object : Runnable {
        override fun run() {
            status.text = SensorService.statusLine
            handler.postDelayed(this, 1000)
        }
    }

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        val settings = Settings(this)
        val name = EditText(this).apply { hint = "name of this phone"; setText(settings.name) }
        val code = EditText(this).apply { hint = "pairing code from the computer"; setText(settings.code ?: "") }
        status = TextView(this)
        val start = Button(this).apply { text = "Start sensing" }
        val stop = Button(this).apply { text = "Stop" }
        start.setOnClickListener {
            val parsed = parseCode(code.text.toString())
            when {
                parsed == null -> code.error = "20 letters and digits"
                checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) != PackageManager.PERMISSION_GRANTED -> askPermissions()
                else -> {
                    settings.code = parsed
                    settings.name = name.text.toString().take(32)
                    // restart, so that a new code takes effect
                    stopService(Intent(this, SensorService::class.java))
                    startForegroundService(Intent(this, SensorService::class.java))
                }
            }
        }
        stop.setOnClickListener { stopService(Intent(this, SensorService::class.java)) }
        val note = TextView(this).apply {
            text = "Keep the phone plugged in and in one place. Location must be on: Android requires it for Wi-Fi scans. " +
                "Android also limits how often apps may scan. For faster sensing, turn off Wi-Fi scan throttling in Developer options."
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 96, 48, 48)
            listOf(name, code, start, stop, status, note).forEach { addView(it) }
        })
        askPermissions()
    }

    private fun askPermissions() {
        val wanted = mutableListOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)
        if (Build.VERSION.SDK_INT >= 33) wanted += Manifest.permission.POST_NOTIFICATIONS
        requestPermissions(wanted.toTypedArray(), 1)
    }

    override fun onResume() { super.onResume(); handler.post(refresh) }
    override fun onPause() { handler.removeCallbacks(refresh); super.onPause() }
}
