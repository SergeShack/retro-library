package app.retrolibrary.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * New versions of this app, from the same releases on GitHub as the desktop app (tools/latest.py).
 * Android installs one only over an app signed with the same key, and only after the user agrees.
 */
object Updates {
    private const val RELEASES = "https://github.com/SergeShack/retro-library/releases"

    private class Found(val version: String, val url: String, val size: Long, val sha256: String)

    @Volatile private var found: Found? = null
    @Volatile var busy = false; private set

    /** What the button says; empty when there is nothing new. */
    fun label(): String {
        val f = found ?: return ""
        return if (busy) "Downloading ${f.version}…" else "Update to ${f.version}"
    }

    /** Asks GitHub once. A handheld without internet just gets no button. */
    fun look(c: Context) {
        val app = c.applicationContext
        Thread({
            try {
                val latest = JSONObject(open("$RELEASES/latest/download/latest.json").inputStream.use { it.readBytes().decodeToString() })
                val f = latest.getJSONObject("files").getJSONObject("android")
                val here = app.packageManager.getPackageInfo(app.packageName, 0)
                @Suppress("DEPRECATION")
                val code = if (Build.VERSION.SDK_INT >= 28) here.longVersionCode else here.versionCode.toLong()
                found = if (f.getLong("code") <= code) null else Found(f.getString("version"),
                    "$RELEASES/download/v${latest.getString("version")}/${f.getString("name")}", f.getLong("size"), f.getString("sha256"))
                ServerService.listener?.invoke()
            } catch (_: Exception) {}
        }, "updates").start()
    }

    fun install(c: Context) {
        val f = found ?: return
        val app = c.applicationContext
        if (busy) return
        if (!app.packageManager.canRequestPackageInstalls()) {
            say("Allow this app to install updates, come back and tap Update again")
            try {
                c.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${app.packageName}")))
            } catch (_: Exception) {
                say("This handheld has no such setting. Install the .apk from the release page: $RELEASES")
            }
            return
        }
        busy = true
        say("Downloading ${f.version}")
        Thread({
            try { download(app, f) } catch (e: Exception) { say("Update failed: ${e.message}") }
            busy = false
            ServerService.listener?.invoke()
        }, "update").start()
    }

    /** Writes the file straight into the system's installer and hands it over only when it is whole. */
    private fun download(app: Context, f: Found) {
        val installer = app.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(app.packageName)
        params.setSize(f.size)
        val id = installer.createSession(params)
        var ok = false
        try {
            installer.openSession(id).use { session ->
                val sha = MessageDigest.getInstance("SHA-256")
                session.openWrite("companion.apk", 0, f.size).use { out ->
                    open(f.url).inputStream.use { src ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = src.read(buf)
                            if (n < 0) break
                            sha.update(buf, 0, n)
                            out.write(buf, 0, n)
                        }
                    }
                    session.fsync(out)
                }
                val got = sha.digest().joinToString("") { "%02x".format(it) }
                if (!got.equals(f.sha256, ignoreCase = true)) throw Exception("the download is damaged, try again")
                // The system fills in what happened, so the intent has to stay changeable.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                session.commit(PendingIntent.getBroadcast(app, id, Intent(app, UpdateResult::class.java), flags).intentSender)
                ok = true
            }
        } finally {
            if (!ok) installer.abandonSession(id)
        }
    }

    private fun open(url: String): HttpURLConnection {
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 10_000
        c.readTimeout = 30_000
        if (c.responseCode != 200) throw Exception("GitHub answered ${c.responseCode}")
        return c
    }

    fun say(s: String) = ServerService.addLog(s)
}

/**
 * A new version is installed. Android closed the app for that and does not let it open itself again,
 * so this offers to: the server is off until then.
 */
class Updated : BroadcastReceiver() {
    companion object {
        private const val CHANNEL = "updates"
        private const val NOTE_ID = 2

        fun clear(c: Context) = c.getSystemService(NotificationManager::class.java).cancel(NOTE_ID)
    }

    override fun onReceive(c: Context, i: Intent) {
        if (i.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val nm = c.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Updates", NotificationManager.IMPORTANCE_DEFAULT))
        val open = PendingIntent.getActivity(c, 2, Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE)
        nm.notify(NOTE_ID, Notification.Builder(c, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("Updated to ${HareServer.VERSION}")
            .setContentText("Tap to open Retro Library Companion")
            .setContentIntent(open)
            .setAutoCancel(true)
            .build())
    }
}

/** The installer asks the user first, then says how it went. After a success this app is closed. */
class UpdateResult : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        when (i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val ask = i.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                c.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            PackageInstaller.STATUS_SUCCESS -> Unit
            PackageInstaller.STATUS_FAILURE_ABORTED -> Updates.say("Update cancelled")
            else -> Updates.say("Update failed: ${i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}")
        }
    }
}
