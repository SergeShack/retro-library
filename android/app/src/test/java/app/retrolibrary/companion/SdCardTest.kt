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
}
