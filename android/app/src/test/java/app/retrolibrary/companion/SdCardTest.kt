package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** A handheld with internal storage and an SD card, as /storage lays them out. */
class SdCardTest {
    @get:Rule val tmp = TemporaryFolder()

    private val storage get() = File(tmp.root, "storage")
    private val internal get() = File(storage, "emulated/0")
    private val sd get() = File(storage, "1234-ABCD")
    private fun put(f: File, path: String, body: String = "x") = File(f, path).apply { parentFile!!.mkdirs(); writeText(body) }
    private fun storages() = listOf(internal.apply { mkdirs() }) + VirtualFs.volumes(storage)
    private fun fs(): VirtualFs {
        val roms = VirtualFs.findRoms(storages())
        return VirtualFs(VirtualFs.Config(roms.first(), File(internal, "RetroArch/saves"), File(internal, "RetroArch/states"),
            File(internal, "RetroArch/system"), moreRoms = roms.drop(1)))
    }

    @Test fun findsTheCard() {
        File(storage, "self/primary").mkdirs()
        sd.mkdirs()
        assertEquals(listOf("1234-ABCD"), VirtualFs.volumes(storage).map { it.name })
    }

    @Test fun gamesOnlyOnTheCard() {
        // The launcher made an empty ROMs folder inside: the games are on the card all the same.
        File(internal, "ROMs/snes").mkdirs()
        put(sd, "ROMs/snes/Chrono.sfc"); put(sd, "ROMs/psx/Epic/Epic.cue")
        val roms = VirtualFs.findRoms(storages())
        assertEquals(listOf(File(sd, "ROMs")), roms)
        val f = fs()
        assertEquals(listOf("SNES", "PlayStation"), f.list("roms")!!.map { it.name })
        assertEquals(listOf("Chrono.sfc"), f.list("roms/SNES")!!.map { it.name })
        assertEquals(File(sd, "ROMs/psx/Epic/Epic.cue"), f.real("roms/PlayStation/Epic/Epic.cue"))
        // A new game goes to the card too.
        assertEquals(File(sd, "ROMs/snes/Zelda.sfc"), f.real("roms/SNES/Zelda.sfc", forWrite = true))
    }

    @Test fun aWholeSystemAtOnce() {
        put(internal, "ROMs/psx/Epic/Epic.cue", "sheet"); put(internal, "ROMs/psx/Epic/discs/one/Epic 1.bin"); put(internal, "ROMs/psx/Epic/discs/one/deeper/no.bin")
        put(internal, "ROMs/psx/Both.chd", "internal"); put(internal, "ROMs/psx/.media/Both.png"); put(internal, "ROMs/psx/New.chd.part")
        put(sd, "Roms/PSX/Both.chd", "card"); put(sd, "Roms/PSX/Card.chd"); put(sd, "Roms/PSX/Epic/other.cue")
        val f = fs()
        val t = f.tree("roms/PlayStation")!!
        assertEquals(listOf("PlayStation/Both.chd" to 8L, "PlayStation/Card.chd" to 1L, "PlayStation/Epic/Epic.cue" to 5L, "PlayStation/Epic/discs/one/Epic 1.bin" to 1L),
            t.files.map { it.path to it.size }.sortedBy { it.first })
        assertTrue(t.files.all { it.mtime > 0 } && t.unread.isEmpty())
        // The same files as folder by folder.
        fun walk(p: String, depth: Int): List<String> = f.list(p)!!.filter { !it.name.startsWith(".") }.flatMap { if (!it.dir) listOf(it.path) else if (depth < 3) walk(it.path, depth + 1) else emptyList() }
        assertEquals(walk("roms/PlayStation", 0).sorted(), t.files.map { "roms/${it.path}" }.sorted())
        assertTrue(f.tree("roms/SNES")!!.files.isEmpty())
        for (p in listOf("roms", "roms/Nonsense", "saves/PlayStation", "roms/PlayStation/Epic")) assertNull(p, f.tree(p))
    }

    @Test fun aListedSaveIsTheFileThatWasListed() {
        put(internal, "ROMs/snes/Chrono.sfc")
        val old = put(internal, "RetroArch/saves/Snes9x/Chrono.srm", "old").apply { setLastModified(1_000_000_000_000) }
        val new = put(internal, "RetroArch/saves/bsnes/Chrono.srm", "newer").apply { setLastModified(1_600_000_000_000) }
        val f = fs()
        assertEquals(new, f.real("saves/SNES/Chrono.srm"))
        assertEquals(listOf(5L), f.list("saves/SNES")!!.map { it.size })
        assertEquals(new, f.real("saves/SNES/Chrono.srm"))
        // Gone since: the other one counts, as without a list.
        assertEquals(VirtualFs.Del.OK, f.delete("saves/SNES/Chrono.srm"))
        assertTrue(!new.exists() && old.exists())
        assertEquals(old, f.real("saves/SNES/Chrono.srm"))
        assertEquals(old, f.real("saves/SNES/Chrono.srm", forWrite = true))
    }

    @Test fun aSystemsFolderIsFoundAgainAfterAnUpload() {
        put(internal, "ROMs/snes/Chrono.sfc")
        val f = fs()
        assertEquals(listOf("SNES"), f.list("roms")!!.map { it.name })
        f.real("roms/Genesis/Sonic.md", forWrite = true)!!.apply { parentFile!!.mkdirs(); writeText("x") }
        assertEquals(listOf("SNES", "Genesis").sorted(), f.list("roms")!!.map { it.name }.sorted())
        assertEquals(listOf("Genesis/Sonic.md"), f.tree("roms/Genesis")!!.files.map { it.path })
    }

    @Test fun gamesOnBoth() {
        put(internal, "ROMs/snes/Chrono.sfc"); put(internal, "ROMs/gba/Quest.gba")
        put(sd, "Roms/SNES/Mario.sfc"); put(sd, "Roms/SNES/Chrono.sfc", "the card's copy"); put(sd, "Roms/psx/Epic/Epic.cue"); put(sd, "Roms/psx/Epic/Epic.bin")
        put(internal, "RetroArch/saves/Mario.srm"); put(internal, "RetroArch/saves/Epic.srm")
        val f = fs()
        assertEquals(listOf("SNES", "PlayStation", "Game Boy Advance"), f.list("roms")!!.map { it.name })
        assertEquals(listOf("Chrono.sfc", "Mario.sfc"), f.list("roms/SNES")!!.map { it.name })
        assertEquals("x", f.real("roms/SNES/Chrono.sfc")!!.readText())
        assertEquals(File(sd, "Roms/SNES/Mario.sfc"), f.real("roms/SNES/Mario.sfc"))
        // Saves of games on the card are found, and so is what a game brought along.
        assertEquals(listOf("Mario.srm"), f.list("saves/SNES")!!.map { it.name })
        assertEquals(listOf("Epic.srm"), f.list("saves/PlayStation")!!.map { it.name })
        assertEquals(listOf("Epic.bin", "Epic.cue"), f.list("roms/PlayStation/Epic")!!.map { it.name })
        // Sending a game again replaces it where it is; a new one goes to the main folder.
        assertEquals(File(sd, "Roms/SNES/Mario.sfc.part"), f.real("roms/SNES/Mario.sfc.part", forWrite = true))
        assertEquals(File(sd, "Roms/psx/Epic/Epic.cue"), f.real("roms/PlayStation/Epic/Epic.cue", forWrite = true))
        assertEquals(File(internal, "ROMs/snes/Zelda.sfc"), f.real("roms/SNES/Zelda.sfc", forWrite = true))
        assertEquals(File(internal, "ROMs/psx/Ridge.cue"), f.real("roms/PlayStation/Ridge.cue", forWrite = true))
        assertEquals(VirtualFs.Del.OK, f.delete("roms/SNES/Mario.sfc"))
        assertFalse(File(sd, "Roms/SNES/Mario.sfc").exists())
    }

    @Test fun systemsAtTheTopOfTheCard() {
        put(internal, "ROMS/snes/systeminfo.txt"); put(internal, "PSP/SAVEDATA/ULUS10041/DATA.BIN")
        put(sd, "gba/Quest.gba"); put(sd, "GBC/Crystal.zip"); put(sd, "Android/data/x"); put(sd, "DCIM/photo.jpg")
        assertEquals(listOf(sd), VirtualFs.findRoms(storages()))
        val f = fs()
        assertEquals(listOf("Game Boy Color", "Game Boy Advance"), f.list("roms")!!.map { it.name })
        assertEquals(listOf("Quest.gba"), f.list("roms/Game Boy Advance")!!.map { it.name })
        assertEquals(File(sd, "gba/New.gba"), f.real("roms/Game Boy Advance/New.gba", forWrite = true))
        assertEquals(listOf("Games in ${sd.path}: GBC 1, gba 1"), f.describe())
        // Games in both places are shown together.
        put(internal, "ROMS/snes/Chrono.zip")
        assertEquals(listOf(sd, File(internal, "ROMS")), VirtualFs.findRoms(storages()))
        assertEquals(listOf("SNES", "Game Boy Color", "Game Boy Advance"), fs().list("roms")!!.map { it.name })
    }

    @Test fun thePspFolderOfPpssppIsNoGames() {
        put(internal, "PSP/SAVEDATA/ULUS10041/DATA.BIN"); put(internal, "ROMs/readme.txt")
        assertEquals(listOf(File(internal, "ROMs")), VirtualFs.findRoms(storages()))
        assertEquals(listOf("No games by system in ${File(internal, "ROMs").path}. There: readme.txt. Files visible: yes"), fs().describe())
    }

    @Test fun aNamedFolderComesBeforeTheTopOfACard() {
        put(sd, "gba/Quest.gba"); put(sd, "Games/snes/Chrono.sfc")
        assertEquals(listOf(File(sd, "Games"), sd), VirtualFs.findRoms(storages()))
    }

    @Test fun foldersWithoutFilesLookHidden() {
        File(internal, "ROMS/gba/Quest").mkdirs()
        assertTrue(fs().looksHidden())
        assertEquals(listOf("No games by system in ${File(internal, "ROMS").path}. There: snes. Files visible: no"),
            run { File(internal, "ROMS/gba").deleteRecursively(); File(internal, "ROMS/snes").mkdirs(); fs().describe() })
        put(internal, "ROMS/snes/Chrono.sfc")
        assertFalse(fs().looksHidden())
    }

    @Test fun anEmptyFolderDoesNotHideTheOther() {
        File(sd, "ROMs/megadrive").mkdirs(); put(sd, "ROMs/genesis/Sonic.md")
        assertEquals(listOf("Sonic.md"), fs().list("roms/Genesis")!!.map { it.name })
        assertEquals(File(sd, "ROMs/genesis/New.md"), fs().real("roms/Genesis/New.md", forWrite = true))
    }

    @Test fun aPickedSystemFolderMeansTheOneAbove() {
        fun above(p: String) = VirtualFs.aboveSystem(p).replace('\\', '/')
        assertEquals("/storage/0118-0480", above("/storage/0118-0480/gba"))
        assertEquals("/storage/emulated/0/ROMS", above("/storage/emulated/0/ROMS/GBC"))
        assertEquals("/storage/emulated/0/ROMS", above("/storage/emulated/0/ROMS/Game Boy Advance"))
        assertEquals("/storage/emulated/0/ROMS", above("/storage/emulated/0/ROMS"))
        put(sd, "gba/Quest.gba"); put(sd, "psx/Epic/Epic.cue"); File(sd, "Stuff").mkdirs()
        assertEquals(sd.path, VirtualFs.aboveSystem(File(sd, "gba").path))
        assertEquals("a game's own folder is no system", sd.path, VirtualFs.aboveSystem(File(sd, "psx").path))
        assertEquals(File(sd, "Stuff").path, VirtualFs.aboveSystem(File(sd, "Stuff").path))
    }

    @Test fun aPickedFolderWithSystemsInsideStays() {
        put(sd, "Arcade/gba/Quest.gba"); put(sd, "Arcade/snes/Chrono.sfc")
        assertEquals(File(sd, "Arcade").path, VirtualFs.aboveSystem(File(sd, "Arcade").path))
    }

    @Test fun emulatorsOnTheCard() {
        put(sd, "RetroArch/retroarch.cfg", "savefile_directory = \"/x\"\n")
        File(sd, "DraStic").mkdirs(); File(sd, "GBA DS").mkdirs()
        val s = storages()
        assertEquals(File(sd, "RetroArch"), VirtualFs.findRetroArch(s))
        assertEquals(File(sd, "DraStic"), VirtualFs.findOn(s, "DraStic"))
        assertNotNull(VirtualFs.findOn(s, "GBA DS"))
        put(internal, "RetroArch/retroarch.cfg").setLastModified(System.currentTimeMillis() + 60_000)
        assertEquals("the one used last", File(internal, "RetroArch"), VirtualFs.findRetroArch(s))
    }

    @Test fun nothingAnywhere() {
        File(internal, "Games").mkdirs()
        assertEquals(listOf(File(internal, "Games")), VirtualFs.findRoms(storages()))
        File(internal, "Games").delete()
        assertTrue(VirtualFs.findRoms(storages()).isEmpty())
    }

    @Test fun roomOnTheCardAndInside() {
        put(internal, "ROMs/snes/Inside.sfc")
        put(sd, "ROMs/snes/Card.sfc"); put(sd, "ROMs/psx/Card.chd")
        val f = fs()
        // New games go to the first one.
        assertEquals(listOf("SD card", "Internal storage"), f.volumes().map { it.name })
        assertTrue(f.volumes().all { it.total > 0 && it.free in 1..it.total })
        assertEquals(mapOf("Card.sfc" to 0, "Inside.sfc" to 1), f.tree("roms/SNES")!!.files.associate { it.name to it.volume })
        // Without a card there is one, also while the folder for saves is not made yet.
        val inside = File(internal, "ROMs")
        assertEquals(listOf("Internal storage"), VirtualFs(VirtualFs.Config(inside, File(internal, "no/saves"), inside, inside)).volumes().map { it.name })
    }
}
