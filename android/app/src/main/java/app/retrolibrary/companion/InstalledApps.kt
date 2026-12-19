package app.retrolibrary.companion

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import java.io.ByteArrayOutputStream

/** Launchable apps on the handheld; `game` marks the ones Android files as games. */
class InstalledApps(ctx: Context) : HareServer.AppSource {
    private val app = ctx.applicationContext
    private val pm: PackageManager = app.packageManager

    override fun list(): List<HareServer.AppSource.App> {
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val seen = HashSet<String>()
        return pm.queryIntentActivities(launcher, 0).mapNotNull { ri ->
            val ai = ri.activityInfo.applicationInfo
            val pkg = ai.packageName
            if (pkg == app.packageName || !seen.add(pkg)) return@mapNotNull null
            val system = ai.flags and ApplicationInfo.FLAG_SYSTEM != 0 &&
                ai.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP == 0
            if (system) return@mapNotNull null
            @Suppress("DEPRECATION")
            val game = ai.category == ApplicationInfo.CATEGORY_GAME || ai.flags and ApplicationInfo.FLAG_IS_GAME != 0
            val info = try { pm.getPackageInfo(pkg, 0) } catch (_: Exception) { null }
            HareServer.AppSource.App(
                pkg = pkg,
                label = ri.loadLabel(pm).toString(),
                game = game,
                version = info?.versionName ?: "",
                installed = (info?.firstInstallTime ?: 0L) / 1000,
            )
        }.sortedBy { it.label.lowercase() }
    }

    override fun iconPng(pkg: String): ByteArray? = try {
        val d = pm.getApplicationIcon(pkg)
        val size = 256
        val bmp = if (d is BitmapDrawable && d.bitmap.width >= size) d.bitmap else {
            Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888).also { b ->
                val c = Canvas(b)
                d.setBounds(0, 0, size, size)
                d.draw(c)
            }
        }
        ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    } catch (_: Exception) { null }
}
