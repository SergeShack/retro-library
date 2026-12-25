package app.retrolibrary.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import java.net.Inet4Address
import java.net.NetworkInterface

/** Keeps the server alive while the screen is off or another app is in front. */
class ServerService : Service() {

    companion object {
        const val ACTION_STOP = "app.retrolibrary.companion.STOP"
        private const val CHANNEL = "server"
        private const val NOTE_ID = 1

        @Volatile var server: HareServer? = null; private set
        /** The file access was on when the server started: the folders were looked for with it. */
        @Volatile var hadAccess = false; private set
        /** There are ROM folders, but not one file to be seen in them. */
        @Volatile var looksHidden = false; private set
        val log = ArrayDeque<String>()
        var listener: (() -> Unit)? = null

        fun addLog(s: String) {
            synchronized(log) {
                val t = java.text.SimpleDateFormat("HH:mm:ss", java.util.Locale.US).format(java.util.Date())
                log.addFirst("$t  $s")
                while (log.size > 30) log.removeLast()
            }
            listener?.invoke()
        }

        fun lanAddress(): String? = try {
            NetworkInterface.getNetworkInterfaces().toList()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.inetAddresses.toList() }
                .filterIsInstance<Inet4Address>()
                .firstOrNull { it.isSiteLocalAddress }?.hostAddress
        } catch (_: Exception) { null }

        fun address(): String? {
            val s = server ?: return null
            val ip = lanAddress() ?: return null
            return if (s.port == 80) ip else "$ip:${s.port}"
        }
    }

    private var wake: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        startForegroundNote("Starting…")
        if (server == null) {
            val cfg = Paths.load(this)
            val fs = VirtualFs(cfg)
            hadAccess = Access.granted(this)
            looksHidden = false
            addLog(Access.describe(this))
            // Counting takes a while on a big card.
            Thread({
                val found = fs.describe()
                looksHidden = fs.looksHidden()
                found.asReversed().forEach { addLog(it) } // the newest line is on top
            }, "look").start()
            val s = HareServer(fs, HareServer.newPin(), InstalledApps(this)) { addLog(it) }
            try {
                s.start(listOf(8080, 8081, 8088, 0))
                server = s
                addLog("Server on port ${s.port}")
            } catch (e: Exception) {
                addLog("Cannot start: ${e.message}")
                stopSelf()
                return START_NOT_STICKY
            }
            acquireLocks()
        }
        startForegroundNote("${address() ?: "no Wi-Fi"}  ·  PIN ${server?.pin}")
        listener?.invoke()
        return START_NOT_STICKY
    }

    private fun startForegroundNote(text: String) {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Server", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, ServerService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE)
        val note = Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setContentTitle("Retro Library link is on")
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
        if (Build.VERSION.SDK_INT >= 29) startForeground(NOTE_ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        else startForeground(NOTE_ID, note)
    }

    @Suppress("DEPRECATION")
    private fun acquireLocks() {
        wake = (getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "RetroLibrary:server").apply { acquire() }
        wifi = (applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "RetroLibrary:server").apply { acquire() }
    }

    override fun onDestroy() {
        server?.stop()
        server = null
        try { wake?.release() } catch (_: Exception) {}
        try { wifi?.release() } catch (_: Exception) {}
        addLog("Server stopped")
        super.onDestroy()
    }
}
