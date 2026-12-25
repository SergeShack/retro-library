package app.retrolibrary.companion

import android.content.Context
import android.os.Build
import android.os.Environment
import android.os.storage.StorageManager
import java.io.File

/** Finds where ROMs and RetroArch data live on this handheld, and remembers user overrides. */
object Paths {
    private const val PREFS = "paths"

    /** Internal storage first, then SD cards and USB drives. */
    fun storageRoots(ctx: Context): List<File> {
        val roots = LinkedHashSet<File>()
        roots += Environment.getExternalStorageDirectory()
        if (Build.VERSION.SDK_INT >= 30) {
            ctx.getSystemService(StorageManager::class.java)?.storageVolumes?.forEach { v -> v.directory?.let { roots += it } }
        }
        ctx.getExternalFilesDirs(null).filterNotNull().forEach { f ->
            val p = f.absolutePath
            val i = p.indexOf("/Android/")
            if (i > 0) roots += File(p.substring(0, i))
        }
        // Some handhelds report the card in none of the above.
        roots += VirtualFs.volumes(File("/storage"))
        return roots.filter { it.isDirectory }.distinctBy { it.absolutePath }
    }

    private fun retroArchCfg(base: File): Map<String, String> {
        val cfg = File(base, "retroarch.cfg")
        if (!cfg.isFile) return emptyMap()
        return try {
            cfg.readLines().mapNotNull { line ->
                val i = line.indexOf('=')
                if (i <= 0) null else line.substring(0, i).trim() to line.substring(i + 1).trim().trim('"')
            }.toMap()
        } catch (_: Exception) { emptyMap() }
    }

    private fun raDir(base: File, cfg: Map<String, String>, key: String, def: String): File {
        val v = cfg[key]
        return if (v != null && v.startsWith("/") && v != "default") File(v) else File(base, def)
    }

    fun detect(ctx: Context): VirtualFs.Config {
        val storages = storageRoots(ctx)
        val internal = Environment.getExternalStorageDirectory()
        val roms = VirtualFs.findRoms(storages)
        val ra = VirtualFs.findRetroArch(storages) ?: File(internal, "RetroArch")
        val cfg = retroArchCfg(ra)
        return VirtualFs.Config(
            romsRoot = roms.firstOrNull() ?: File(internal, "ROMs"),
            savesDir = raDir(ra, cfg, "savefile_directory", "saves"),
            statesDir = raDir(ra, cfg, "savestate_directory", "states"),
            biosDir = raDir(ra, cfg, "system_directory", "system"),
            drasticDir = VirtualFs.findOn(storages, "DraStic") ?: File(internal, "DraStic"),
            gbaDs = VirtualFs.findOn(storages, "GBA DS") != null,
            azaharDir = VirtualFs.findAzahar(storages),
            pspDir = VirtualFs.findPsp(storages),
            moreRoms = roms.drop(1),
        )
    }

    fun load(ctx: Context): VirtualFs.Config {
        val d = detect(ctx)
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        fun f(key: String, def: File) = p.getString(key, null)?.takeIf { it.isNotBlank() }?.let { File(it) } ?: def
        return VirtualFs.Config(f("roms", d.romsRoot), f("saves", d.savesDir), f("states", d.statesDir), f("bios", d.biosDir),
            f("drastic", d.drasticDir!!), d.gbaDs, f("azahar", d.azaharDir ?: File("")), f("psp", d.pspDir ?: File("")),
            // Folders typed or picked by hand are the main one; the others found still count.
            (listOf(d.romsRoot) + d.moreRoms).filter { !it.absolutePath.equals(f("roms", d.romsRoot).absolutePath, ignoreCase = true) })
    }

    fun save(ctx: Context, c: VirtualFs.Config) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString("roms", c.romsRoot.absolutePath)
            .putString("saves", c.savesDir.absolutePath)
            .putString("states", c.statesDir.absolutePath)
            .putString("bios", c.biosDir.absolutePath)
            .putString("drastic", c.drasticDir?.absolutePath)
            .putString("azahar", c.azaharDir?.absolutePath)
            .putString("psp", c.pspDir?.absolutePath)
            .apply()
    }

    fun reset(ctx: Context) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply()
    }
}
