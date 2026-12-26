package app.retrolibrary.companion

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.io.File

class MainActivity : Activity() {
    private lateinit var columns: LinearLayout
    private lateinit var led: LedBar
    private lateinit var state: TextView
    private lateinit var addr: TextView
    private lateinit var pin: TextView
    private lateinit var toggle: Button
    private lateinit var access: Button
    private lateinit var warning: TextView
    private lateinit var update: Button
    private lateinit var logView: TextView
    private val fields = LinkedHashMap<String, EditText>()
    private val fieldLabels = HashMap<String, Pair<TextView, String>>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val link = panel()
        state = title("", 12f, Ui.HINT)
        link.addView(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(title("Link", 17f, Ui.ACCENT), LinearLayout.LayoutParams(0, WRAP, 1f))
            addView(state)
        })
        link.addView(text("In Retro Library open Console, pick this handheld and enter:", 14f, Ui.HINT), gap(6))
        addr = lcdText(20f, Ui.LCD_TEXT).apply { isSingleLine = true }
        pin = lcdText(20f, Ui.ACCENT).apply { isSingleLine = true }
        link.addView(LinearLayout(this).apply {
            addView(readout("Address", addr), LinearLayout.LayoutParams(0, WRAP, 2.4f).apply { marginEnd = dp(8) })
            addView(readout("PIN", pin), LinearLayout.LayoutParams(0, WRAP, 1f))
        }, gap(10))
        led = LedBar(this)
        link.addView(led, gap(12))
        toggle = KeyButton(this, "Start", true) { toggleServer() }
        access = KeyButton(this, "Allow file access", false) { askAccess() }
        warning = text("", 14f, Ui.ERR)
        link.addView(warning, gap(12))
        link.addView(buttonRow(toggle, access), gap(12))
        update = KeyButton(this, "", true) { Updates.install(this) }
        link.addView(update, gap(12))

        val folders = panel()
        folders.addView(title("Folders", 17f, Ui.ACCENT))
        val cfg = Paths.load(this)
        for ((key, name, value) in listOf(
            Triple("roms", "ROMs (one folder per system)", cfg.romsRoot),
            Triple("saves", "RetroArch saves", cfg.savesDir),
            Triple("states", "RetroArch states", cfg.statesDir),
            Triple("bios", "RetroArch system / BIOS", cfg.biosDir),
            Triple("drastic", "DraStic (Nintendo DS saves)", cfg.drasticDir ?: File("")),
            Triple("azahar", "Azahar (Nintendo 3DS saves)", cfg.azaharDir ?: File("")),
            Triple("psp", "PPSSPP (its PSP folder)", cfg.pspDir ?: File("")),
        )) {
            val l = caption(name)
            fieldLabels[key] = l to name
            folders.addView(l, gap(10))
            val e = EditText(this).apply {
                setText(value.path)
                typeface = Ui.body(this@MainActivity)
                setTextColor(Ui.LCD_TEXT)
                textSize = 14f
                isSingleLine = true
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI
                background = LcdDrawable(resources.displayMetrics.density)
                includeFontPadding = false
                setPadding(dp(10), dp(9), dp(10), dp(9))
            }
            fields[key] = e
            val choose = KeyButton(this, "Choose…", false) { chooseFolder(key) }
            folders.addView(LinearLayout(this).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(e, LinearLayout.LayoutParams(0, WRAP, 1f).apply { marginEnd = dp(8) })
                addView(choose, LinearLayout.LayoutParams(WRAP, WRAP))
            }, gap(4))
        }
        folders.addView(buttonRow(
            KeyButton(this, "Save folders", true) { saveFolders() },
            KeyButton(this, "Detect again", false) { redetect() }), gap(12))

        val log = panel()
        log.addView(title("Log", 17f, Ui.ACCENT))
        logView = lcdText(12f, Ui.OK).apply { minLines = 4 }
        log.addView(logView, gap(8))

        columns = LinearLayout(this)
        val first = column(link, log)
        val second = column(folders)
        columns.addView(first); columns.addView(second)
        arrange(resources.configuration)

        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(LinearLayout(this@MainActivity).apply {
                gravity = Gravity.CENTER_VERTICAL
                background = SteelDrawable(resources.displayMetrics.density, 0f)
                setPadding(dp(22), dp(14), dp(22), dp(14))
                addView(title("▶ Retro Library Companion", 20f, Ui.ACCENT), LinearLayout.LayoutParams(0, WRAP, 1f))
                addView(text("v${HareServer.VERSION}", 14f, Ui.HINT), LinearLayout.LayoutParams(WRAP, WRAP).apply { marginStart = dp(12) })
            })
            addView(columns.apply { setPadding(dp(6), dp(6), dp(6), dp(6)) })
        }
        val root = FrameLayout(this).apply {
            setBackgroundColor(Ui.BG)
            addView(ScrollView(this@MainActivity).apply { isFillViewport = true; addView(page) })
        }
        if (savedInstanceState == null) root.addView(BootDoors(this).apply { open() })
        setContentView(root)
        toggle.requestFocus()

        if (savedInstanceState == null) Updates.look(this)

        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        if (Build.VERSION.SDK_INT < 30) requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE,
            Manifest.permission.WRITE_EXTERNAL_STORAGE), 2)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        arrange(newConfig)
    }

    /** Two columns when there is room (landscape handhelds), one otherwise. */
    private fun arrange(c: Configuration) {
        val wide = c.screenWidthDp >= 600
        columns.orientation = if (wide) LinearLayout.HORIZONTAL else LinearLayout.VERTICAL
        for (i in 0 until columns.childCount) columns.getChildAt(i).layoutParams =
            if (wide) LinearLayout.LayoutParams(0, WRAP, 1f) else LinearLayout.LayoutParams(MATCH, WRAP)
    }

    override fun onResume() {
        super.onResume()
        ServerService.listener = { runOnUiThread { refresh() } }
        Updated.clear(this)
        // Start right away once files are reachable: that is what the app is for.
        if (ServerService.server == null) { if (Access.canStart(this)) startServer() }
        else if (Access.granted(this) && !ServerService.hadAccess) {
            ServerService.addLog("File access is on now: looking for the folders again")
            showFolders(Paths.load(this))
            restartIfRunning()
        }
        // From Android 13 the question about notifications comes first.
        if (Build.VERSION.SDK_INT < 33) askAccessOnce()
        refresh()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 1) askAccessOnce()
    }

    /** Opens the switch in the settings by itself, the first time only. Before Android 11 the system asks. */
    private fun askAccessOnce() {
        val p = getSharedPreferences("app", MODE_PRIVATE)
        if (Build.VERSION.SDK_INT < 30 || Access.granted(this) || p.getBoolean("asked", false)) return
        p.edit().putBoolean("asked", true).apply()
        askAccess()
    }

    override fun onPause() {
        ServerService.listener = null
        super.onPause()
    }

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
            if (!Access.canStart(this)) { askAccess(); return }
            startServer()
        }
    }

    private fun restartIfRunning() {
        if (ServerService.server != null) {
            stopService(Intent(this, ServerService::class.java))
            addr.postDelayed({ startServer() }, 400)
        }
    }

    /** The system's folder picker, opened at the folder in the field when it can be. */
    private fun chooseFolder(key: String) {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
        val now = fields[key]!!.text.toString().trim()
        TreePath.toDocId(now, primary())?.let { id ->
            i.putExtra(DocumentsContract.EXTRA_INITIAL_URI, DocumentsContract.buildDocumentUri(TreePath.AUTHORITY, id))
        }
        try {
            startActivityForResult(i, PICK + fields.keys.indexOf(key))
        } catch (_: Exception) {
            Toast.makeText(this, "This handheld has no folder picker. Type the path instead.", Toast.LENGTH_LONG).show()
        }
    }

    @Deprecated("Activity result API of the platform")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val key = fields.keys.elementAtOrNull(requestCode - PICK) ?: return
        val uri = data?.data
        if (resultCode != RESULT_OK || uri == null) return
        val path = try { TreePath.toPath(uri.authority, DocumentsContract.getTreeDocumentId(uri), primary()) } catch (_: Exception) { null }
        if (path == null) {
            Toast.makeText(this, "That folder has no path the companion can use. Pick one on the internal storage or the SD card.", Toast.LENGTH_LONG).show()
            return
        }
        val use = if (key == "roms") VirtualFs.aboveSystem(path) else path
        if (use != path) {
            val why = "${File(path).name} is one system's folder. Using the folder above it: $use"
            ServerService.addLog(why)
            AlertDialog.Builder(this).setMessage("$why\n\nTap Save folders to use it.").setPositiveButton("OK", null).show()
        }
        fields[key]!!.setText(use)
        ServerService.addLog("${fieldLabels[key]!!.second}: $use. Tap Save folders to use it.")
        refresh()
    }

    private fun primary() = Environment.getExternalStorageDirectory().absolutePath

    private fun saveFolders() {
        Paths.save(this, VirtualFs.Config(
            File(fields["roms"]!!.text.toString().trim()),
            File(fields["saves"]!!.text.toString().trim()),
            File(fields["states"]!!.text.toString().trim()),
            File(fields["bios"]!!.text.toString().trim()),
            fields["drastic"]!!.text.toString().trim().takeIf { it.isNotEmpty() }?.let { File(it) },
            azaharDir = fields["azahar"]!!.text.toString().trim().takeIf { it.isNotEmpty() }?.let { File(it) },
            pspDir = fields["psp"]!!.text.toString().trim().takeIf { it.isNotEmpty() }?.let { File(it) },
        ))
        ServerService.addLog("Folders saved")
        restartIfRunning()
    }

    private fun redetect() {
        Paths.reset(this)
        showFolders(Paths.detect(this))
        ServerService.addLog("Folders detected again")
        restartIfRunning()
    }

    private fun showFolders(c: VirtualFs.Config) {
        fields["roms"]!!.setText(c.romsRoot.absolutePath)
        fields["saves"]!!.setText(c.savesDir.absolutePath)
        fields["states"]!!.setText(c.statesDir.absolutePath)
        fields["bios"]!!.setText(c.biosDir.absolutePath)
        fields["drastic"]!!.setText(c.drasticDir?.absolutePath ?: "")
        fields["azahar"]!!.setText(c.azaharDir?.absolutePath ?: "")
        fields["psp"]!!.setText(c.pspDir?.absolutePath ?: "")
    }

    private fun refresh() {
        val s = ServerService.server
        led.on = s != null
        state.text = if (s == null) "● OFF" else "● ON"
        state.setTextColor(if (s == null) Ui.HINT else Ui.OK)
        addr.text = if (s == null) "Server is off" else ServerService.address() ?: "No Wi-Fi"
        pin.text = s?.pin ?: "----"
        toggle.text = if (s == null) "Start" else "Stop"
        update.text = Updates.label()
        update.visibility = if (update.text.isEmpty()) View.GONE else View.VISIBLE
        update.isEnabled = !Updates.busy
        val granted = Access.granted(this)
        val hidden = granted && s != null && ServerService.looksHidden
        warning.text = if (!granted) "Android hides the games until file access is on. Tap Allow file access and switch it on for this app."
            else "No files can be seen in the ROM folders. If there are games in them, close this app completely and open it again. " +
                "If that does not help, tap Allow file access and switch it off and on."
        warning.visibility = if (granted && !hidden) View.GONE else View.VISIBLE
        access.visibility = warning.visibility
        for ((key, e) in fields) {
            val (l, name) = fieldLabels[key]!!
            // DraStic is optional: no warning without it.
            val dir = e.text.toString().trim()
            val found = key == "drastic" || File(dir).isDirectory || (key in listOf("azahar", "psp") && dir.isEmpty())
            l.text = if (found) name else "$name: not found"
            l.setTextColor(if (found) Ui.LABEL else Ui.ERR)
        }
        logView.text = synchronized(ServerService.log) { ServerService.log.joinToString("\n") }
    }

    private fun panel() = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        background = SteelDrawable(resources.displayMetrics.density, dp(6).toFloat())
        setPadding(dp(20), dp(16), dp(20), dp(18))
    }

    private fun column(vararg panels: View) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        for (v in panels) addView(v, LinearLayout.LayoutParams(MATCH, WRAP).apply { setMargins(dp(6), dp(6), dp(6), dp(6)) })
    }

    private fun buttonRow(vararg buttons: View) = LinearLayout(this).apply {
        for (b in buttons) addView(b, LinearLayout.LayoutParams(0, WRAP, 1f))
    }

    private fun gap(top: Int) = LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(top) }

    private fun text(t: String, size: Float, color: Int) = TextView(this).apply {
        text = t; textSize = size; setTextColor(color); typeface = Ui.body(this@MainActivity)
        setShadowLayer(1f, 0f, dp(1).toFloat(), Color.BLACK)
    }

    private fun title(t: String, size: Float, color: Int) = text(t, size, color).apply {
        typeface = Ui.title(this@MainActivity); letterSpacing = .08f; isAllCaps = true
    }

    private fun caption(t: String) = title(t, 11f, Ui.LABEL)

    private fun readout(name: String, value: TextView) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        addView(caption(name)); addView(value, gap(4))
    }

    private fun lcdText(size: Float, color: Int) = text("", size, color).apply {
        typeface = Ui.bold(this@MainActivity)
        background = LcdDrawable(resources.displayMetrics.density)
        includeFontPadding = false
        setPadding(dp(12), dp(9), dp(12), dp(9))
        setShadowLayer(dp(5).toFloat(), 0f, 0f, color and 0x66FFFFFF)
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    private companion object {
        /** Request codes of the folder picker, one per field. */
        const val PICK = 40
        const val MATCH = LinearLayout.LayoutParams.MATCH_PARENT
        const val WRAP = LinearLayout.LayoutParams.WRAP_CONTENT
    }
}
