package app.retrolibrary.companion

import android.Manifest
import android.app.AppOpsManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.os.Process

/** May the companion see the files on the handheld? Without it Android still shows the folders, but hides the games in them. */
object Access {
    /** What the switch "All files access" in the settings says; before Android 11, the storage permission. */
    fun granted(ctx: Context): Boolean =
        if (Build.VERSION.SDK_INT >= 30) mode(ctx) == AppOpsManager.MODE_ALLOWED
        else ctx.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED

    /**
     * Enough to start the server. On GammaOS the server started with the switch off, so isExternalStorageManager()
     * alone proves nothing; another system may have it the other way round. Either will do here, and the screen
     * warns when [granted] is false.
     */
    fun canStart(ctx: Context): Boolean = granted(ctx) || (Build.VERSION.SDK_INT >= 30 && Environment.isExternalStorageManager())

    fun describe(ctx: Context): String = "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}), file access: " +
        if (Build.VERSION.SDK_INT >= 30) "switch ${if (granted(ctx)) "on" else "off"} (mode ${mode(ctx)}), storage manager ${Environment.isExternalStorageManager()}"
        else if (granted(ctx)) "on" else "off"

    private fun mode(ctx: Context): Int =
        if (Build.VERSION.SDK_INT < 30) AppOpsManager.MODE_DEFAULT
        else try {
            ctx.getSystemService(AppOpsManager::class.java)
                .unsafeCheckOpNoThrow("android:manage_external_storage", Process.myUid(), ctx.packageName)
        } catch (_: Exception) { AppOpsManager.MODE_DEFAULT }
}
