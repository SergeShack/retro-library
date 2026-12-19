package app.retrolibrary.companion

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.io.File

class MainActivity : Activity() {
    private lateinit var addr: TextView
    private lateinit var pin: TextView
    private lateinit var toggle: Button
    private lateinit var access: Button
    private lateinit var logView: TextView
    private val fields = LinkedHashMap<String, EditText>()

    private val bg = Color.rgb(0x16, 0x19, 0x1d)
    private val steel = Color.rgb(0xb8, 0xc0, 0xc8)
    private val amber = Color.rgb(0xe8, 0xa3, 0x3d)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = dp(16)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            setBackgroundColor(bg)
        }
        col.addView(label("RETRO LIBRARY COMPANION", 13f, steel).apply { letterSpacing = 0.15f })
        col.addView(label("In Retro Library, open the console pill, pick a TortOS-type console and enter:", 14f, steel).apply {
            setPadding(0, dp(8), 0, dp(8))
        })
        addr = label("—", 30f, Color.WHITE).apply { typeface = Typeface.MONOSPACE }
        pin = label("", 30f, amber).apply { typeface = Typeface.MONOSPACE }
        col.addView(addr); col.addView(pin)

        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dp(12), 0, dp(12)) }
        toggle = Button(this).apply { setOnClickListener { toggleServer() } }
        access = Button(this).apply { text = "Allow file access"; setOnClickListener { askAccess() } }
        row.addView(toggle); row.addView(access)
        col.addView(row)

        col.addView(label("FOLDERS", 13f, steel).apply { setPadding(0, dp(8), 0, dp(4)) })
        val cfg = Paths.load(this)
        for ((key, title, value) in listOf(
            Triple("roms", "ROMs (one folder per system)", cfg.romsRoot),
            Triple("saves", "RetroArch saves", cfg.savesDir),
            Triple("states", "RetroArch states", cfg.statesDir),
            Triple("bios", "RetroArch system / BIOS", cfg.biosDir),
        )) {
            col.addView(label(title, 12f, steel))
            val e = EditText(this).apply {
                setText(value.absolutePath)
                setTextColor(Color.WHITE)
                textSize = 14f
                isSingleLine = true
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            }
            fields[key] = e
            col.addView(e)
        }
        val prow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        prow.addView(Button(this).apply { text = "Save folders"; setOnClickListener { saveFolders() } })
        prow.addView(Button(this).apply { text = "Detect again"; setOnClickListener { redetect() } })
        col.addView(prow)

        col.addView(label("LOG", 13f, steel).apply { setPadding(0, dp(12), 0, dp(4)) })
        logView = label("", 12f, steel).apply { typeface = Typeface.MONOSPACE }
        col.addView(logView)

        setContentView(ScrollView(this).apply { setBackgroundColor(bg); addView(col) })

        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        if (Build.VERSION.SDK_INT < 30) requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE,
            Manifest.permission.WRITE_EXTERNAL_STORAGE), 2)
    }

    override fun onResume() {
        super.onResume()
        ServerService.listener = { runOnUiThread { refresh() } }
        // Start right away once files are reachable: that is what the app is for.
        if (hasAccess() && ServerService.server == null) startServer()
        refresh()
    }

    override fun onPause() {
        ServerService.listener = null
        super.onPause()
    }

    private fun hasAccess(): Boolean =
        if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
        else checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == android.content.pm.PackageManager.PERMISSION_GRANTED

    private fun askAccess() {
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
            } catch (_: Exception) {
                startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            }
        } else {
            requestPermissions(arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE), 2)
        }
    }

    private fun startServer() {
        val i = Intent(this, ServerService::class.java)
        if (Build.VERSION.SDK_INT >= 26) startForegroundService(i) else startService(i)
    }

    private fun toggleServer() {
        if (ServerService.server != null) {
            startService(Intent(this, ServerService::class.java).setAction(ServerService.ACTION_STOP))
        } else {
            if (!hasAccess()) { askAccess(); return }
            startServer()
        }
    }

    private fun restartIfRunning() {
        if (ServerService.server != null) {
            stopService(Intent(this, ServerService::class.java))
            addr.postDelayed({ startServer() }, 400)
        }
    }

    private fun saveFolders() {
        Paths.save(this, VirtualFs.Config(
            File(fields["roms"]!!.text.toString().trim()),
            File(fields["saves"]!!.text.toString().trim()),
            File(fields["states"]!!.text.toString().trim()),
            File(fields["bios"]!!.text.toString().trim()),
        ))
        ServerService.addLog("Folders saved")
        restartIfRunning()
    }

    private fun redetect() {
        Paths.reset(this)
        val c = Paths.detect(this)
        fields["roms"]!!.setText(c.romsRoot.absolutePath)
        fields["saves"]!!.setText(c.savesDir.absolutePath)
        fields["states"]!!.setText(c.statesDir.absolutePath)
        fields["bios"]!!.setText(c.biosDir.absolutePath)
        ServerService.addLog("Folders detected again")
        restartIfRunning()
    }

    private fun refresh() {
        val s = ServerService.server
        if (s == null) {
            addr.text = "Server is off"
            pin.text = ""
            toggle.text = "Start"
        } else {
            addr.text = ServerService.address() ?: "No Wi-Fi"
            pin.text = "PIN  ${s.pin}"
            toggle.text = "Stop"
        }
        access.visibility = if (hasAccess()) View.GONE else View.VISIBLE
        val missing = fields.filter { (_, e) -> !File(e.text.toString().trim()).isDirectory }.keys
        val warn = if (missing.isEmpty()) "" else "Folder not found: ${missing.joinToString()}\n\n"
        logView.text = warn + synchronized(ServerService.log) { ServerService.log.joinToString("\n") }
    }

    private fun label(t: String, size: Float, color: Int) = TextView(this).apply {
        text = t; textSize = size; setTextColor(color); gravity = Gravity.START
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()
}
