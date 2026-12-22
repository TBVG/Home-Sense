// SPDX-License-Identifier: AGPL-3.0-or-later
package org.homeawareness.sensor

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.text.InputType
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.homeawareness.sensor.core.LinkKey

/** One screen: the pairing code, a name, the address of your main computer, and a start/stop button. */
class MainActivity : Activity() {
    private lateinit var prefs: Prefs
    private lateinit var codeEdit: EditText
    private lateinit var nameEdit: EditText
    private lateinit var peersEdit: EditText
    private lateinit var startStop: Button
    private lateinit var statusView: TextView
    private lateinit var problemView: TextView
    private val handler = Handler(Looper.getMainLooper())
    private val refresh = object : Runnable {
        override fun run() {
            refreshStatus()
            handler.postDelayed(this, 1000)
        }
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    private fun label(text: String, bold: Boolean = false) = TextView(this).apply {
        this.text = text
        textSize = if (bold) 18f else 14f
        if (bold) setTypeface(typeface, android.graphics.Typeface.BOLD)
        setPadding(0, dp(12), 0, dp(4))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(24), dp(16), dp(24))
        }
        col.addView(label("Home Sensor", bold = true))
        col.addView(TextView(this).apply {
            text = "Adds this phone to your linked devices. It shares short, encrypted Wi-Fi summaries on your home network. " +
                "It uses no microphone and no camera, and nothing leaves your home network."
        })

        col.addView(label("Pairing code (from the main app)"))
        codeEdit = EditText(this).apply {
            setText(prefs.code)
            hint = "XXXX-XXXX-XXXX-..."
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
        }
        col.addView(codeEdit)

        col.addView(label("Name shown in the main app"))
        nameEdit = EditText(this).apply {
            setText(prefs.name)
            hint = "Phone"
            inputType = InputType.TYPE_CLASS_TEXT
        }
        col.addView(nameEdit)

        col.addView(label("Address of your main computer (one per line)"))
        peersEdit = EditText(this).apply {
            setText(prefs.peersText)
            hint = "192.168.1.20"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            minLines = 2
        }
        col.addView(peersEdit)

        startStop = Button(this).apply { setOnClickListener { onStartStop() } }
        col.addView(startStop)

        col.addView(Button(this).apply {
            text = "Allow running in the background"
            setOnClickListener { askForBackground() }
        })

        problemView = TextView(this).apply {
            setTextColor(0xFFB00020.toInt())
            setPadding(0, dp(12), 0, 0)
        }
        col.addView(problemView)
        statusView = TextView(this).apply { setPadding(0, dp(12), 0, 0) }
        col.addView(statusView)

        setContentView(ScrollView(this).apply { addView(col) })
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    override fun onResume() {
        super.onResume()
        handler.post(refresh)
    }

    override fun onPause() {
        handler.removeCallbacks(refresh)
        super.onPause()
    }

    private fun refreshStatus() {
        startStop.text = if (SensorState.running) "Stop" else "Start"
        statusView.text = SensorState.text
        problemView.text = SensorState.problem ?: ""
    }

    private fun onStartStop() {
        if (SensorState.running) {
            stopService(Intent(this, SensorService::class.java))
            SensorState.running = false
            SensorState.text = "Not running."
            refreshStatus()
            return
        }
        if (LinkKey.fromCode(codeEdit.text.toString()) == null) {
            SensorState.problem = "That pairing code is not right. Check it for typing mistakes."
            refreshStatus()
            return
        }
        if (peersEdit.text.toString().isBlank()) {
            SensorState.problem = "Type the address of your main computer. It is shown in the main app, or in your router's list of devices."
            refreshStatus()
            return
        }
        prefs.code = codeEdit.text.toString().trim()
        prefs.name = nameEdit.text.toString().trim()
        prefs.peersText = peersEdit.text.toString()
        val needed = mutableListOf<String>()
        if (checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) != PackageManager.PERMISSION_GRANTED) needed.add(Manifest.permission.ACCESS_FINE_LOCATION)
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) needed.add(Manifest.permission.POST_NOTIFICATIONS)
        if (needed.isEmpty()) startSensor() else requestPermissions(needed.toTypedArray(), REQUEST_PERMISSIONS)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_PERMISSIONS) return
        if (checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED) {
            startSensor()
        } else {
            SensorState.problem = "Location permission is needed: Android treats Wi-Fi signal strength as location. Allow \"Precise\" location and try again."
            refreshStatus()
        }
    }

    private fun startSensor() {
        SensorState.problem = null
        SensorState.text = "Starting..."
        startForegroundService(Intent(this, SensorService::class.java))
        refreshStatus()
    }

    private fun askForBackground() {
        val pm = getSystemService(POWER_SERVICE) as PowerManager
        if (!pm.isIgnoringBatteryOptimizations(packageName)) {
            startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
        } else {
            SensorState.problem = null
            SensorState.text = "Already allowed to run in the background.\n" + SensorState.text
            refreshStatus()
        }
    }

    companion object {
        private const val REQUEST_PERMISSIONS = 1
    }
}
