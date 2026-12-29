package app.retrolibrary.companion

import java.io.File

/**
 * Presents the handheld's folders in the same layout as a TortOS card, so Retro Library
 * can talk to it exactly like to Over The Hare:
 *
 *   roms/<System>/...    -> <roms root>/<snes|psx|...>/...  (whatever folder name already exists)
 *   saves/<System>/x.srm -> RetroArch saves folder (flat or one folder deeper), filtered to that system's ROMs
 *   states/<System>/x.state1 -> RetroArch states folder, same idea
 *   bios/...             -> RetroArch system folder
 *   saves/3DS/<title id>/... -> Azahar: sdmc/Nintendo 3DS/<id0>/<id1>/title/<high>/<low>/data/...
 *   states/3DS/<title id>.<slot>.cst -> Azahar's states folder
 *   saves/PSP/<disc id><name>/... -> PPSSPP: PSP/SAVEDATA/..., states/PSP/<disc id>_... -> PSP/PPSSPP_STATE
 *
 *   saves/ScummVM/<target>.s01 -> the folder ScummVMsaves next to the games, once ScummVM is told to save there
 *
 * Pure JVM on purpose: it is unit-tested on a desktop JVM.
 */
class VirtualFs(private val cfg: Config) {

    data class Config(
        val romsRoot: File, val savesDir: File, val statesDir: File, val biosDir: File,
        /** DraStic's folder (Nintendo DS saves live there instead of RetroArch). */
        val drasticDir: File? = null,
        /** The GBA DS emulator is installed: it reads <rom>.sav next to the ROM. */
        val gbaDs: Boolean = false,
        /** Azahar's user folder, the one with sdmc inside (Nintendo 3DS saves). */
        val azaharDir: File? = null,
        /** PPSSPP's PSP folder, the one with SAVEDATA inside. */
        val pspDir: File? = null,
        /** More ROM folders, e.g. on the SD card besides internal storage. New games go to [romsRoot]. */
        val moreRoms: List<File> = emptyList(),
    )

    data class Entry(val name: String, val path: String, val dir: Boolean, val size: Long, val mtime: Long = 0,
                     /** Where it is, counted as in [volumes]. Only [tree] tells. */ val volume: Int = 0)

    /** The memory inside or a card, in bytes. */
    class Volume(val name: String, val free: Long, val total: Long)

    /** A file an emulator here reads its save from. */
    data class Place(val name: String, val app: String, val file: File)

    /** Everything in a system's ROM folder; [unread] are folders that did not open, and why. */
    class Tree(val files: List<Entry>, val unread: List<Pair<String, String>>)

    class BadPath(msg: String) : Exception(msg)

    companion object {
        /** TortOS folder name -> folder names launchers on Android use (ES-DE, Retroid, Daijisho...). */
        val ALIASES: LinkedHashMap<String, List<String>> = linkedMapOf(
            "Pico-8" to listOf("pico8", "pico-8"),
            "Arcade" to listOf("arcade", "mame", "fbneo", "fba"),
            "NES" to listOf("nes", "famicom", "fc"),
            "Master System" to listOf("mastersystem", "sms", "master system"),
            "Game Boy" to listOf("gb", "gameboy", "game boy"),
            "Genesis" to listOf("megadrive", "genesis", "md"),
            "TurboGrafx-16" to listOf("pcengine", "tg16", "pce", "turbografx16"),
            "Game Gear" to listOf("gamegear", "gg", "game gear"),
            "Neo Geo" to listOf("neogeo"),
            "SNES" to listOf("snes", "sfc", "superfamicom"),
            "Sega CD" to listOf("segacd", "megacd", "sega cd"),
            "32X" to listOf("sega32x", "32x"),
            "Saturn" to listOf("saturn", "segasaturn"),
            "PlayStation" to listOf("psx", "ps1", "ps", "playstation"),
            "Nintendo 64" to listOf("n64", "nintendo64"),
            "Neo Geo Pocket" to listOf("ngp"),
            "Game Boy Color" to listOf("gbc", "gameboycolor"),
            "Neo Geo Pocket Color" to listOf("ngpc"),
            "Dreamcast" to listOf("dreamcast", "dc"),
            "Game Boy Advance" to listOf("gba", "gameboyadvance"),
            "NDS" to listOf("nds", "ds", "nintendods"),
            "3DS" to listOf("3ds", "n3ds", "nintendo3ds"),
            "PSP" to listOf("psp", "playstationportable"),
            "Atari 2600" to listOf("atari2600", "2600", "a2600", "atarivcs"),
            "ScummVM" to listOf("scummvm", "scummvmgames", "scumm"),
        )

        private const val N3DS = "3DS"
        private const val PSP = "PSP"
        /** Games here are folders. ScummVM keeps their saves in its own memory, where no other app gets, unless it has another Save Path. */
        private const val SCUMMVM = "ScummVM"
        /** Their emulators keep saves by the game's id; RetroArch has nothing of theirs. */
        private val BY_ID = setOf(N3DS, PSP)
        private val PSP_SAVE = Regex("[A-Z]{4}\\d{5}.*")
        private val PSP_STATE = Regex("[A-Z]{4}\\d{5}_[^_]*_\\d+\\.(ppst|jpg)")
        private val TITLE = Regex("0004[0-9A-Fa-f]{12}")
        private val CST = Regex("0004[0-9A-Fa-f]{12}\\.\\d\\d\\.cst")
        private val ID = Regex("[0-9A-Fa-f]{32}")
        /** What RetroArch's cores call battery saves, clocks and memory cards; anything else next to a ROM is no save. */
        private val SAVE_TYPES = setOf("sav", "srm", "rtc", "eep", "sra", "fla", "mpk", "bkr", "bcr", "smpc", "mcr")

        /** How deep Retro Library looks inside a system's folder: "Game/discs/Game 1.cue". */
        private const val TREE_DEPTH = 3
        /** A ScummVM game is all that is in its folder. */
        private const val SCUMMVM_DEPTH = 12
        /** How long what was found on the card counts, in nanoseconds. Someone can copy games there at any time. */
        private const val KEEP = 5_000_000_000
        /** The names of the games count for longer: a backup asks for those of every system, and reading them all takes a while. */
        private const val KEEP_STEMS = 30_000_000_000
        private const val KEEP_LISTED = 300_000_000_000

        private fun isMemstick(d: File) = File(d, "SAVEDATA").isDirectory || File(d, "PPSSPP_STATE").isDirectory

        private fun dirs(f: File) = f.listFiles()?.filter { it.isDirectory && it.name != "Android" && !it.name.startsWith(".") } ?: emptyList()

        /** PPSSPP makes a PSP folder inside whatever folder it was given: /PSP, /Games/psp/PSP... The one used last wins. */
        fun findPsp(storages: List<File>): File? =
            storages.flatMap { dirs(it) }.flatMap { listOf(it) + dirs(it) }
                .flatMap { listOfNotNull(it.takeIf { d -> d.name.equals(PSP, true) }, File(it, PSP)) }
                .filter { isMemstick(it) }.maxByOrNull { File(it, "SYSTEM/ppsspp.ini").lastModified() }

        private fun hasSdmc(d: File) = File(d, "sdmc/Nintendo 3DS").isDirectory

        /**
         * The user folder is wherever the owner put it when Azahar (or Citra, Lime3DS...) first started.
         * Looks at the top of each storage and one folder deeper; the one used last wins.
         */
        fun findAzahar(storages: List<File>): File? {
            return storages.flatMap { dirs(it) }.flatMap { listOf(it) + dirs(it) }.filter { hasSdmc(it) }
                .maxByOrNull { File(it, "log/azahar_log.txt").lastModified() }
        }

        /** Names launchers give the ROM folder, in any case: to Android "ROMs" and "ROMS" are the same folder. */
        private val ROM_FOLDERS = listOf("roms", "games")

        /** Does this system's folder hold anything? ES-DE puts a systeminfo.txt in every one it makes. */
        private fun entries(d: File): List<String> = d.list()?.filter { !it.startsWith(".") && !it.equals("systeminfo.txt", true) } ?: emptyList()

        /** Volumes in /storage besides internal storage: SD cards and USB drives ("1234-ABCD"). */
        fun volumes(storage: File): List<File> =
            storage.listFiles()?.filter { it.isDirectory && it.name != "emulated" && it.name != "self" && it.canRead() }
                ?.sortedBy { it.name } ?: emptyList()

        // PPSSPP's own PSP folder is no folder of games.
        private fun hasRoms(d: File) = dirs(d).count { s -> !isMemstick(s) && ALIASES.values.any { it.any { a -> a.equals(s.name, true) } } && entries(s).isNotEmpty() }

        /**
         * ROM folders on every storage. The one with games of the most systems comes first:
         * new games go there. An empty folder counts only when there is nothing else.
         * On some cards the systems' folders are right at the top, with no folder around them.
         */
        fun findRoms(storages: List<File>): List<File> {
            val found = storages.flatMap { s -> dirs(s).filter { it.name.lowercase() in ROM_FOLDERS }.sortedBy { ROM_FOLDERS.indexOf(it.name.lowercase()) } }
                .distinctBy { it.canonicalPath }
            val full = (found + storages).distinctBy { it.canonicalPath }.filter { hasRoms(it) > 0 }.sortedByDescending { hasRoms(it) }
            return full.ifEmpty { found.take(1) }
        }

        /** The first storage that has this folder. */
        fun findOn(storages: List<File>, name: String): File? = storages.map { File(it, name) }.firstOrNull { it.isDirectory }

        /** RetroArch's folder with its retroarch.cfg; the one used last wins. */
        fun findRetroArch(storages: List<File>): File? =
            storages.map { File(it, "RetroArch") }.filter { File(it, "retroarch.cfg").isFile }.maxByOrNull { File(it, "retroarch.cfg").lastModified() }

        /**
         * The folder with the systems' folders, when one of those was picked instead. Android's picker does not
         * give the top of a card, so for games lying there this is the only way to choose it.
         * A folder that has systems' folders inside is right as it is, whatever its name. One that cannot be read goes by its name.
         */
        fun aboveSystem(path: String): String {
            val f = File(path)
            val inside = f.listFiles()?.any { it.isDirectory && isSystem(it.name) } ?: false
            return if (isSystem(f.name) && !inside) f.parent ?: path else path
        }

        private fun isSystem(folder: String) = ALIASES.any { (name, aliases) -> (aliases + name).any { it.equals(folder, ignoreCase = true) } }

        private val VOLUME = Regex("^.*?/storage/(emulated/\\d+|self/primary|[^/]+)")

        /** The top of the storage a folder is on, "/storage/1234-ABCD". Any other place counts as internal storage. */
        private fun volumeOf(f: File): String? = VOLUME.find(f.absolutePath)?.value

        private fun isCard(top: String?) = top != null && !top.contains("/storage/emulated/") && !top.endsWith("/storage/self/primary")

        fun stem(name: String): String = name.substringBeforeLast('.', name)

        fun segments(path: String): List<String> {
            val parts = path.replace('\\', '/').split('/').filter { it.isNotEmpty() && it != "." }
            if (parts.any { it == ".." }) throw BadPath("bad path")
            return parts
        }
    }

    private fun systemOf(name: String): String? = ALIASES.keys.firstOrNull { it.equals(name, ignoreCase = true) }

    private val romRoots: List<File> = (listOf(cfg.romsRoot) + cfg.moreRoms).distinctBy { it.absolutePath }

    private class Kept(val at: Long, val dir: File?)
    private val romDirCache = java.util.concurrent.ConcurrentHashMap<Pair<File, String>, Kept>()

    /** Kept for a few seconds: finding it lists the whole ROM folder and the system's, and every request asks for it. */
    private fun romDirIn(root: File, system: String): File? {
        val now = System.nanoTime()
        romDirCache[root to system]?.let { if (now - it.at < KEEP) return it.dir }
        return findRomDir(root, system).also { romDirCache[root to system] = Kept(now, it) }
    }

    /** Something here is about to change, or has. */
    private fun forget() { stemCache.clear(); romDirCache.clear(); listed.clear() }

    /** Which file each name in the last lists of saves and states was. Finding one again looks through all folders, and a backup asks for each. */
    private val listed = java.util.concurrent.ConcurrentHashMap<String, Pair<Long, File>>()

    private fun wasListed(path: String): File? = listed[path]?.takeIf { System.nanoTime() - it.first < KEEP_LISTED }?.second?.takeIf { it.isFile }

    private fun findRomDir(root: File, system: String): File? {
        // PPSSPP's own PSP folder can lie right in the ROMs folder; it holds no games.
        val names = (root.listFiles() ?: return null).filter { it.isDirectory && !(system == PSP && isMemstick(it)) }
        val own = ((ALIASES[system] ?: emptyList()) + system).mapNotNull { a -> names.firstOrNull { it.name.equals(a, ignoreCase = true) } }
        // Launchers make a folder for every name (genesis and megadrive): an empty one must not hide the games.
        return own.firstOrNull { entries(it).isNotEmpty() } ?: own.firstOrNull()
    }

    /** A folder on each storage that has games or saves. The first is where new games go. */
    private val volumeDirs: List<File> = (romRoots + cfg.savesDir).distinctBy { volumeOf(it).takeIf(::isCard) }

    fun volumes(): List<Volume> = volumeDirs.map { d ->
        val there = generateSequence(d) { it.parentFile }.first { it.exists() || it.parentFile == null }
        Volume(if (isCard(volumeOf(d))) "SD card" else "Internal storage", there.usableSpace, there.totalSpace)
    }

    private fun volumeIndex(f: File): Int = volumeDirs.indexOfFirst { volumeOf(it).takeIf(::isCard) == volumeOf(f).takeIf(::isCard) }.coerceAtLeast(0)

    /** What was found in each ROM folder, for the log: without it an empty list on the PC says nothing. */
    fun describe(): List<String> = romRoots.map { root ->
        val full = ALIASES.keys.mapNotNull { romDirIn(root, it) }.map { it.name to entries(it).size }.filter { it.second > 0 }
        if (full.isNotEmpty()) "Games in ${root.path}: ${full.joinToString { "${it.first} ${it.second}" }}"
        else {
            val there = root.list()?.sortedBy { it.lowercase() } ?: emptyList()
            "No games by system in ${root.path}. " + (if (there.isEmpty()) "It looks empty."
                else "There: ${there.take(8).joinToString()}${if (there.size > 8) "…" else ""}. Files visible: ${if (seesFiles(root)) "yes" else "no"}")
        }
    } + listOfNotNull(scummvmSaves()?.let { "ScummVM saves in ${it.path}" })

    /** Folders without a single file in them: either there is nothing yet, or Android hides the files. */
    fun looksHidden(): Boolean = romRoots.any { dirs(it).isNotEmpty() } && romRoots.none { seesFiles(it) }

    private fun seesFiles(d: File, depth: Int = 2): Boolean {
        val (folders, files) = (d.listFiles() ?: return false).partition { it.isDirectory }
        return files.isNotEmpty() || depth > 0 && folders.any { it.name != "Android" && seesFiles(it, depth - 1) }
    }

    /** Existing ROM folders of a system, the main ROM folder's first. */
    fun romDirs(system: String): List<File> = romRoots.mapNotNull { romDirIn(it, system) }

    /** Existing ROM folder of a system, or null. */
    fun romDir(system: String): File? = romDirs(system).firstOrNull()

    /** The ROM folder of a system that has this file or folder, or null. */
    private fun romDirWith(system: String, name: String): File? = romDirs(system).firstOrNull { File(it, name).exists() }

    private fun romDirForWrite(system: String): File =
        romDirIn(cfg.romsRoot, system) ?: File(cfg.romsRoot, (ALIASES[system] ?: listOf(system)).first { !isMemstick(File(cfg.romsRoot, it)) }).also { it.mkdirs(); forget() }

    private fun systemsWithRoms(): List<String> = ALIASES.keys.filter { romDir(it) != null }

    private val stemCache = java.util.concurrent.ConcurrentHashMap<String, Pair<Long, Set<String>>>()

    /** Stems of every ROM of one system. Kept for a while: one backup asks for them for every file. */
    private fun romStems(system: String): Set<String> {
        val now = System.nanoTime()
        stemCache[system]?.let { (at, stems) -> if (now - at < KEEP_STEMS) return stems }
        return readStems(system).also { stemCache[system] = now to it }
    }

    /** Top level and one folder deeper, e.g. multi-disc sets. */
    private fun readStems(system: String): Set<String> {
        val out = HashSet<String>()
        for (dir in romDirs(system)) dir.listFiles()?.forEach { f ->
            if (f.isFile && !f.name.startsWith(".")) out += stem(f.name)
            else if (f.isDirectory && !f.name.startsWith(".")) f.listFiles()?.forEach { g -> if (g.isFile) out += stem(g.name) }
        }
        return out
    }

    /** Files in a RetroArch folder: flat ones, and ones a folder deeper (sort-by-core / by-content-dir). */
    private fun raFiles(root: File): List<File> {
        val out = ArrayList<File>()
        root.listFiles()?.forEach { f ->
            if (f.isFile) out += f
            else if (f.isDirectory) f.listFiles()?.forEach { g -> if (g.isFile) out += g }
        }
        return out
    }

    /** "Game (USA)" of "Game (USA).state.auto.png" and of "Game (USA).srm". */
    private fun gameOf(kind: String, sys: String, file: String): String {
        val marker = if (kind == "states") ".state" else "."
        val stems = romStems(sys)
        return generateSequence(file.lastIndexOf(marker)) { file.lastIndexOf(marker, it - 1) }.takeWhile { it > 0 }.map { file.substring(0, it) }.firstOrNull { it in stems } ?: stem(file)
    }

    private fun owns(kind: String, file: String, stems: Set<String>, ds: Boolean = false): Boolean {
        if (file.endsWith(".part")) return false
        // DraStic: backup/<stem>.dsv, savestates/<stem>_<n>.dss
        val marker = if (kind == "states") (if (ds) "_" else ".state") else "."
        // Longest stem first is not needed: any ROM that owns it is enough for the filter.
        var i = file.indexOf(marker)
        while (i > 0) {
            if (file.substring(0, i) in stems) return true
            i = file.indexOf(marker, i + 1)
        }
        return false
    }

    /**
     * Games of two systems can have the same file name (Tetris on NES and on Game Boy). Drops the files
     * lying in a folder that only holds saves of other systems; what cannot be told apart stays.
     */
    private fun withoutOthers(kind: String, sys: String, files: List<File>): List<File> {
        if (files.isEmpty() || usesDrastic(sys)) return files
        val others = systemsWithRoms().filter { it != sys && it !in BY_ID && it != SCUMMVM && !usesDrastic(it) }.flatMapTo(HashSet()) { romStems(it) }
        val shared = files.filter { owns(kind, it.name, others) }.toSet()
        if (shared.isEmpty()) return files
        val own = romStems(sys)
        fun dirs(stems: Set<String>, not: Set<String>) = listOf("saves", "states").flatMapTo(HashSet()) { k ->
            raFiles(raRoot(k)).filter { it.parentFile != raRoot(k) && owns(k, it.name, stems) && !owns(k, it.name, not) }
                .map { it.parentFile!!.name }
        }
        val foreign = dirs(others, own) - dirs(own, others)
        return files.filter { it !in shared || it.parentFile == raRoot(kind, sys) || it.parentFile!!.name !in foreign }
    }

    private fun azahar(): File? = cfg.azaharDir?.takeIf { hasSdmc(it) }

    /** .../title, or null without Azahar. The two folders above it are all zeros unless taken from a real 3DS. */
    private fun titles(): File? {
        var d = File(azahar() ?: return null, "sdmc/Nintendo 3DS")
        repeat(2) {
            d = d.listFiles()?.filter { it.isDirectory && ID.matches(it.name) }?.maxByOrNull { it.lastModified() } ?: File(d, "0".repeat(32))
        }
        return File(d, "title")
    }

    private fun child(d: File, name: String): File = d.listFiles()?.firstOrNull { it.name.equals(name, true) } ?: File(d, name.lowercase())

    private fun titleData(id: String): File? =
        if (!TITLE.matches(id)) null else titles()?.let { File(child(child(it, id.take(8)), id.drop(8)), "data") }

    private fun memstick(): File? = cfg.pspDir?.takeIf { isMemstick(it) }

    private fun hasApp(sys: String) = if (sys == PSP) memstick() != null else azahar() != null

    /** saves/PSP/<save folder>/<file> and states/PSP/<file>; null for anything else of PPSSPP's. */
    private fun realPsp(s: List<String>): File? {
        val root = memstick() ?: return null
        return if (s[0] == "saves") (if (s.size < 4 || !PSP_SAVE.matches(s[2])) null else s.drop(2).fold(File(root, "SAVEDATA")) { f, p -> File(f, p) })
        else if (s.size == 3 && PSP_STATE.matches(s[2])) File(root, "PPSSPP_STATE/${s[2]}")
        else null
    }

    private fun listPsp(s: List<String>): List<Entry>? {
        val root = memstick() ?: return null
        val states = s[0] == "states"
        val top = s.size == 2
        if (!top && (states || !PSP_SAVE.matches(s[2]))) return null
        val d = if (states) File(root, "PPSSPP_STATE") else s.drop(2).fold(File(root, "SAVEDATA")) { f, p -> File(f, p) }
        if (!d.isDirectory) return if (top) emptyList() else null
        return (d.listFiles() ?: return emptyList())
            .filter { if (top) it.isDirectory != states && (if (states) PSP_STATE else PSP_SAVE).matches(it.name) else !it.name.endsWith(".part") }
            .sortedBy { it.name.lowercase() }
            .map { Entry(it.name, "${s.joinToString("/")}/${it.name}", it.isDirectory, if (it.isFile) it.length() else 0, it.lastModified() / 1000) }
    }

    /** Real file for saves/3DS/... and states/3DS/...; null for the folders above a title's files and for foreign names. */
    private fun real3ds(s: List<String>): File? =
        if (s[0] == "saves") (if (s.size < 4) null else titleData(s[2])?.let { s.drop(3).fold(it) { f, p -> File(f, p) } })
        else if (s.size == 3 && CST.matches(s[2])) azahar()?.let { File(it, "states/${s[2]}") }
        else null

    private fun list3ds(s: List<String>): List<Entry>? {
        val path = s.joinToString("/")
        fun entries(files: List<File>) = files.sortedBy { it.name.lowercase() }
            .map { Entry(it.name, "$path/${it.name}", it.isDirectory, if (it.isFile) it.length() else 0, it.lastModified() / 1000) }
        if (s[0] == "states") {
            if (s.size > 2) return null
            return entries((File(azahar() ?: return null, "states").listFiles() ?: return emptyList()).filter { it.isFile && CST.matches(it.name) })
        }
        if (s.size == 2) {
            return ((titles() ?: return null).listFiles() ?: return emptyList()).flatMap { high ->
                (high.listFiles() ?: emptyArray()).filter { File(it, "data").list()?.isNotEmpty() == true }.map { (high.name + it.name).uppercase() }
            }.filter { TITLE.matches(it) }.sorted().map { Entry(it, "$path/$it", true, 0) }
        }
        val d = (if (s.size == 3) titleData(s[2]) else real3ds(s)) ?: return null
        if (!d.isDirectory) return null
        return entries((d.listFiles() ?: return emptyList()).filter { !it.name.endsWith(".part") })
    }

    /**
     * Where ScummVM was told to keep its saves: a folder ScummVMsaves among the ROMs or next to their folder.
     * Its settings are out of reach, so the folder goes by its name.
     */
    private fun scummvmSaves(): File? = romRoots.flatMap { listOfNotNull(it, it.parentFile) }.distinctBy { it.absolutePath }
        .flatMap { d -> d.listFiles()?.filter { it.isDirectory && it.name.lowercase().filter(Char::isLetterOrDigit) == "scummvmsaves" } ?: emptyList() }
        .firstOrNull()

    /** A save, not what ScummVM notes down for its cloud. */
    private fun isScummvmSave(name: String) = !name.startsWith(".") && !name.endsWith(".part") && name != "timestamps"

    private fun usesDrastic(system: String?) = system == "NDS" && cfg.drasticDir?.isDirectory == true

    /** Where saves or states of a system live: DraStic for DS when it is installed, else RetroArch. */
    private fun raRoot(kind: String, system: String? = null): File =
        if (usesDrastic(system)) File(cfg.drasticDir, if (kind == "saves") "backup" else "savestates")
        else if (kind == "saves") cfg.savesDir else cfg.statesDir

    /**
     * Saves and states kept next to the ROM: by GBA DS and melonDS, and by RetroArch when it is set to
     * write them to the content directory. The game can be in a folder of its own.
     */
    private fun sideFiles(kind: String, sys: String): List<File> {
        if (sys in BY_ID || (kind == "states" && usesDrastic(sys))) return emptyList()
        val stems = romStems(sys)
        return romDirs(sys).flatMap { raFiles(it) }.filter {
            !it.name.startsWith(".") && !it.parentFile!!.name.startsWith(".") && owns(kind, it.name, stems) &&
                (kind == "states" || it.extension.lowercase() in SAVE_TYPES)
        }
    }

    /** The folder of the game's ROM if RetroArch last wrote a file of this kind for this system next to a ROM. */
    private fun besideRom(kind: String, sys: String, stem: String): File? {
        if (usesDrastic(sys)) return null
        val side = sideFiles(kind, sys).filter { kind == "states" || it.extension.equals("srm", true) }.maxOfOrNull { it.lastModified() } ?: return null
        val stems = romStems(sys)
        val own = withoutOthers(kind, sys, raFiles(raRoot(kind)).filter { owns(kind, it.name, stems) }).maxOfOrNull { it.lastModified() } ?: 0
        if (own > side) return null
        return romDirs(sys).flatMap { listOf(it) + (it.listFiles()?.filter { d -> d.isDirectory && !d.name.startsWith(".") } ?: emptyList()) }
            .firstOrNull { d -> d.listFiles()?.any { it.isFile && stem(it.name) == stem } == true }
    }

    /**
     * Folder RetroArch uses for a system. It usually sorts saves by core ("saves/VBA Next/"), and a file
     * anywhere else is ignored, so go by where this system's files already are. Null when unknown.
     */
    private fun coreDir(kind: String, sys: String): File? {
        val root = raRoot(kind, sys)
        if (usesDrastic(sys)) return root
        val stems = romStems(sys)
        fun used(k: String): File? =
            withoutOthers(k, sys, raFiles(raRoot(k)).filter { it.parentFile != raRoot(k) && owns(k, it.name, stems) })
                .maxByOrNull { it.lastModified() }?.parentFile
        used(kind)?.let { return it }
        // Saves and states are sorted the same way.
        used(if (kind == "saves") "states" else "saves")?.let { return File(root, it.name) }
        val files = root.listFiles() ?: return root
        return if (files.none { it.isDirectory } || files.any { it.isFile && owns(kind, it.name, stems) }) root else null
    }

    private fun existing(kind: String, sys: String?, name: String): File? {
        val same = raFiles(raRoot(kind, sys)).filter { it.name == name }
        if (sys == null) return same.maxByOrNull { it.lastModified() }
        return (withoutOthers(kind, sys, same) + sideFiles(kind, sys).filter { it.name == name }).maxByOrNull { it.lastModified() }
    }

    /** Where a save (or state) of this game has to go to be picked up, and why a place is missing. */
    fun places(kind: String, system: String, stem: String): Pair<List<Place>, String?> {
        val sys = systemOf(system) ?: return emptyList<Place>() to "unknown system"
        segments(stem).let { if (it.size != 1) throw BadPath("bad name") }
        if (sys == PSP) { // the "stem" is a disc id
            val root = memstick() ?: return emptyList<Place>() to "PPSSPP's folder was not found on the handheld. Play something in PPSSPP once, then check the PPSSPP folder " +
                "in the companion app: it is called PSP, with a SAVEDATA folder inside."
            return listOf(Place(stem, "PPSSPP", File(root, if (kind == "saves") "SAVEDATA" else "PPSSPP_STATE/$stem"))) to null
        }
        if (sys == N3DS) { // the "stem" is a title id
            val root = azahar() ?: return emptyList<Place>() to "Azahar's folder was not found on the handheld. Start Azahar once, then check the Azahar folder " +
                "in the companion app: it is the one you chose in Azahar, with an sdmc folder inside."
            return listOf(Place(stem, "Azahar", titleData(stem).takeIf { kind == "saves" } ?: File(root, "states/$stem"))) to null
        }
        if (sys == SCUMMVM) {
            val dir = scummvmSaves()
            if (kind != "saves") return emptyList<Place>() to "ScummVM has no save states."
            if (dir == null) return emptyList<Place>() to "ScummVM keeps its saves in its own memory, where no other app can read them. To have them backed up, make a folder " +
                "called ScummVMsaves next to the folder of your games, and choose it in ScummVM: Global Options, Paths, Save Path. Saves made before that do not move by themselves."
            return listOf(Place(stem, "ScummVM", dir)) to null
        }
        val out = ArrayList<Place>()
        var note: String? = null
        val drastic = usesDrastic(sys)
        val name = if (kind == "states") "$stem.state" else if (drastic) "$stem.dsv" else "$stem.srm"
        val f = existing(kind, sys, name) ?: (besideRom(kind, sys, stem) ?: coreDir(kind, sys))?.let { File(it, name) }
        if (f != null) out += Place(name, if (drastic) "DraStic" else "RetroArch", f)
        else note = "RetroArch keeps saves in a folder per core and has none for this system yet. " +
            "Start any game of this system in RetroArch once, quit it, and try again."
        if (kind == "saves" && !drastic) {
            val side = (romDirs(sys).firstOrNull { d -> d.list()?.any { stem(it) == stem } == true } ?: romDir(sys))?.let { File(it, "$stem.sav") }
            if (side != null && (side.isFile || (cfg.gbaDs && sys == "Game Boy Advance")))
                out += Place(side.name, if (cfg.gbaDs && sys == "Game Boy Advance") "GBA DS" else "next to the ROM", side)
        }
        return out to note
    }

    /** Real file for a path. Null when the path is virtual (a listing only). */
    fun real(path: String, forWrite: Boolean = false): File? {
        val s = segments(path)
        if (s.isEmpty()) return null
        if (forWrite) { if (s[0] == "roms") forget() else listed.clear() }
        else wasListed(s.joinToString("/"))?.let { return it }
        return when (s[0]) {
            "roms" -> when {
                s.size == 1 -> cfg.romsRoot
                else -> {
                    val sys = systemOf(s[1])
                    // A game stays on the card it is on; an upload's .part goes next to the file it becomes.
                    val top = s.getOrNull(2)?.removeSuffix(".part")
                    val there = if (sys != null && top != null) romDirWith(sys, top) else null
                    val base = there ?: if (sys != null) (if (forWrite) romDirForWrite(sys) else romDir(sys) ?: File(cfg.romsRoot, s[1]))
                               else File(cfg.romsRoot, s[1])
                    s.drop(2).fold(base) { f, p -> File(f, p) }
                }
            }
            "bios" -> s.drop(1).fold(cfg.biosDir) { f, p -> File(f, p) }
            "saves", "states" -> if (s.size >= 2 && systemOf(s[1]) == SCUMMVM)
                (if (s[0] == "saves" && s.size == 3 && isScummvmSave(s[2].removeSuffix(".part"))) scummvmSaves()?.let { File(it, s[2]) } else null)
            else if (s.size >= 2 && systemOf(s[1]) == N3DS) real3ds(s) else if (s.size >= 2 && systemOf(s[1]) == PSP) realPsp(s) else {
                val root = raRoot(s[0], if (s.size >= 3) systemOf(s[1]) else null)
                when {
                    s.size == 1 -> root
                    s.size == 2 && systemOf(s[1]) != null -> null // virtual system folder
                    else -> {
                        val name = s.last()
                        val sys = if (s.size >= 3) systemOf(s[1]) else null
                        existing(s[0], sys, name)
                            ?: if (sys != null && s[0] == "saves" && name.endsWith(".sav", true) && romDir(sys) != null)
                                File(romDirs(sys).firstOrNull { d -> d.list()?.any { stem(it) == stem(name) } == true } ?: romDir(sys), name)
                            else File((if (sys != null && forWrite) besideRom(s[0], sys, gameOf(s[0], sys, name)) ?: coreDir(s[0], sys) else null) ?: root, name)
                    }
                }
            }
            else -> null
        }
    }

    /** Null when there is no such folder. */
    fun list(path: String): List<Entry>? {
        val s = segments(path)
        fun dir(name: String, p: String) = Entry(name, p, true, 0)
        if (s.isEmpty()) return listOf("roms", "saves", "states", "bios").map { dir(it, it) }
        if (s[0] in listOf("saves", "states")) {
            val kind = s[0]
            if (s.size == 1) return (systemsWithRoms() - BY_ID - SCUMMVM + BY_ID.filter { hasApp(it) } + listOf(SCUMMVM).filter { kind == "saves" && scummvmSaves() != null }).map { dir(it, "$kind/$it") }
            if (systemOf(s[1]) == SCUMMVM) {
                val d = (if (kind == "saves" && s.size == 2) scummvmSaves() else null) ?: return null
                return (d.listFiles() ?: return emptyList()).filter { it.isFile && isScummvmSave(it.name) }.sortedBy { it.name.lowercase() }
                    .map { Entry(it.name, "$kind/$SCUMMVM/${it.name}", false, it.length(), it.lastModified() / 1000) }
            }
            if (systemOf(s[1]) == N3DS) return list3ds(s)
            if (systemOf(s[1]) == PSP) return listPsp(s)
            if (s.size == 2) {
                val sys = systemOf(s[1]) ?: return null
                val stems = romStems(sys)
                val ds = usesDrastic(sys)
                return (withoutOthers(kind, sys, raFiles(raRoot(kind, sys)).filter { owns(kind, it.name, stems, ds) }) + sideFiles(kind, sys))
                    .sortedByDescending { it.lastModified() }
                    .distinctBy { it.name }
                    .onEach { listed["$kind/$sys/${it.name}"] = System.nanoTime() to it }
                    .map { Entry(it.name, "$kind/$sys/${it.name}", false, it.length(), it.lastModified() / 1000) }
                    .sortedBy { it.name.lowercase() }
            }
            return null
        }
        if (s[0] == "roms" && s.size == 1) return systemsWithRoms().map { dir(it, "roms/$it") }
        if (s[0] == "roms" && s.size == 2) systemOf(s[1])?.let { sys ->
            val all = romDirs(sys).takeIf { it.size > 1 } ?: return@let
            // Internal storage and the SD card together; a name on both is shown once, as the main folder has it.
            return all.flatMap { d -> d.listFiles()?.toList() ?: emptyList() }.filter { !it.name.endsWith(".part") }.distinctBy { it.name }
                .sortedWith(compareBy({ !it.isDirectory }, { it.name.lowercase() }))
                .map { Entry(it.name, "roms/${s[1]}/${it.name}", it.isDirectory, if (it.isFile) it.length() else 0, it.lastModified() / 1000) }
        }
        val d = real(path) ?: return null
        if (!d.isDirectory) return null
        val prefix = s.joinToString("/")
        return (d.listFiles() ?: return emptyList()).filter { !it.name.endsWith(".part") }
            .sortedWith(compareBy({ !it.isDirectory }, { it.name.lowercase() }))
            .map { Entry(it.name, "$prefix/${it.name}", it.isDirectory, if (it.isFile) it.length() else 0, it.lastModified() / 1000) }
    }

    /**
     * All files of roms/<System> at once, three folders deep, with paths that begin at the system. Asking for
     * every folder by itself takes minutes when each game has its own. Null when the path is no system.
     */
    fun tree(path: String): Tree? {
        val s = segments(path)
        if (s.size != 2 || s[0] != "roms") return null
        val sys = systemOf(s[1]) ?: return null
        val files = ArrayList<Entry>()
        val unread = ArrayList<Pair<String, String>>()
        val top = HashSet<String>()
        fun walk(dir: File, rel: String, depth: Int, volume: Int) {
            try {
                java.nio.file.Files.newDirectoryStream(dir.toPath()).use { all ->
                    for (p in all) {
                        val name = p.fileName.toString()
                        // The main folder's comes first when a name is on internal storage and on the card, as in [list].
                        if (name.startsWith(".") || name.endsWith(".part") || (depth == 0 && !top.add(name))) continue
                        // One question to the card for all of it: File asks again for the kind, the size and the time.
                        val a = try { java.nio.file.Files.readAttributes(p, java.nio.file.attribute.BasicFileAttributes::class.java) } catch (_: java.io.IOException) { continue }
                        if (!a.isDirectory) files += Entry(name, "$rel/$name", false, a.size(), a.lastModifiedTime().toMillis() / 1000, volume)
                        else if (depth < (if (sys == SCUMMVM) SCUMMVM_DEPTH else TREE_DEPTH)) walk(p.toFile(), "$rel/$name", depth + 1, volume)
                    }
                }
            } catch (e: java.io.IOException) {
                unread += rel to "cannot be read (${e.javaClass.simpleName})"
            } catch (e: java.nio.file.DirectoryIteratorException) {
                unread += rel to "cannot be read (${e.cause?.javaClass?.simpleName})"
            }
        }
        for (d in romDirs(sys)) walk(d, s[1], 0, volumeIndex(d))
        return Tree(files, unread)
    }

    fun mkdir(path: String): Boolean {
        val s = segments(path)
        if (s.isEmpty()) return true
        if (s[0] in listOf("saves", "states")) {
            if (s.size <= 2) return true // virtual
            if (systemOf(s[1]) == PSP) {
                val d = if (s[0] == "saves" && s.size == 3 && PSP_SAVE.matches(s[2])) memstick()?.let { File(it, "SAVEDATA/${s[2]}") } else realPsp(s)
                return d != null && (d.isDirectory || d.mkdirs())
            }
            if (systemOf(s[1]) == N3DS) return if (s[0] == "saves" && s.size == 3) titleData(s[2]) != null else real3ds(s)?.let { it.isDirectory || it.mkdirs() } ?: false
            if (systemOf(s[1]) == SCUMMVM) return false
            raRoot(s[0], systemOf(s[1])).mkdirs(); return true
        }
        val d = real(path, forWrite = true) ?: return false
        return d.isDirectory || d.mkdirs()
    }

    enum class Del { OK, MISSING, NOT_EMPTY, REFUSED }

    fun delete(path: String): Del {
        val s = segments(path)
        if (s.size < 2) return Del.REFUSED
        val f = real(path) ?: return Del.REFUSED
        if (!f.exists()) return Del.MISSING
        if (f.isDirectory && (f.list()?.isNotEmpty() == true)) return Del.NOT_EMPTY
        return if (f.delete()) Del.OK.also { forget() } else Del.REFUSED
    }
}
