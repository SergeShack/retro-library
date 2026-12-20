package app.retrolibrary.companion

import android.content.Context
import android.os.Environment
import java.io.File

/** Finds where ROMs and RetroArch data live on this handheld, and remembers user overrides. */
object Paths {
    private const val PREFS = "paths"

    /** Internal storage plus any SD card roots. */
    fun storageRoots(ctx: Context): List<File> {
        val roots = LinkedHashSet<File>()
        roots += Environment.getExternalStorageDirectory()
        ctx.getExternalFilesDirs(null).filterNotNull().forEach { f ->
            val p = f.absolutePath
            val i = p.indexOf("/Android/")
            if (i > 0) roots += File(p.substring(0, i))
        }
        return roots.toList()
    }

    private fun detectRoms(ctx: Context): File {
        for (root in storageRoots(ctx)) for (n in listOf("ROMs", "Roms", "roms", "ROMS", "Games")) {
            val f = File(root, n)
            if (f.isDirectory) return f
        }
        return File(Environment.getExternalStorageDirectory(), "ROMs")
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
        val ra = File(Environment.getExternalStorageDirectory(), "RetroArch")
        val cfg = retroArchCfg(ra)
        return VirtualFs.Config(
            romsRoot = detectRoms(ctx),
            savesDir = raDir(ra, cfg, "savefile_directory", "saves"),
            statesDir = raDir(ra, cfg, "savestate_directory", "states"),
            biosDir = raDir(ra, cfg, "system_directory", "system"),
            drasticDir = File(Environment.getExternalStorageDirectory(), "DraStic"),
            gbaDs = File(Environment.getExternalStorageDirectory(), "GBA DS").isDirectory,
            azaharDir = VirtualFs.findAzahar(storageRoots(ctx)),
            pspDir = VirtualFs.findPsp(storageRoots(ctx)),
        )
    }

    fun load(ctx: Context): VirtualFs.Config {
        val d = detect(ctx)
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        fun f(key: String, def: File) = p.getString(key, null)?.takeIf { it.isNotBlank() }?.let { File(it) } ?: def
        return VirtualFs.Config(f("roms", d.romsRoot), f("saves", d.savesDir), f("states", d.statesDir), f("bios", d.biosDir),
            f("drastic", d.drasticDir!!), d.gbaDs, f("azahar", d.azaharDir ?: File("")), f("psp", d.pspDir ?: File("")))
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
