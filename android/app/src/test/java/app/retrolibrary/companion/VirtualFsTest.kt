package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class VirtualFsTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun put(path: String, body: String = "x"): File = File(tmp.root, path).apply { parentFile!!.mkdirs(); writeText(body) }
    private fun fs(drastic: Boolean = false) = VirtualFs(VirtualFs.Config(
        File(tmp.root, "ROMs"), File(tmp.root, "RA/saves"), File(tmp.root, "RA/states"), File(tmp.root, "RA/system"),
        if (drastic) File(tmp.root, "DraStic").apply { mkdirs() } else null))
    private fun rel(f: File?) = f?.relativeTo(tmp.root)?.invariantSeparatorsPath
    private fun VirtualFs.names(path: String) = list(path)?.map { it.name }

    @Test fun launcherFolderNames() {
        put("ROMs/MegaDrive/Sonic.md"); put("ROMs/psx/Epic.cue"); put("ROMs/sfc/Chrono.sfc"); put("ROMs/screenshots/a.png")
        val f = fs()
        assertEquals(listOf("Genesis", "SNES", "PlayStation"), f.names("roms"))
        assertEquals(listOf("roms", "saves", "states", "bios"), f.names(""))
        assertEquals("ROMs/MegaDrive/Sonic.md", rel(f.real("roms/Genesis/Sonic.md")))
        assertEquals("roms/Genesis/Sonic.md", f.list("roms/Genesis")!!.single().path)
        assertEquals("ROMs/MegaDrive/Sonic.md", rel(f.real("roms/genesis/Sonic.md")))
        assertNull(f.list("roms/Saturn"))
        // A system without a folder gets the launcher's name for it, and only when writing.
        assertFalse(File(tmp.root, "ROMs/gba").exists())
        assertEquals("ROMs/gba/Quest.gba", rel(f.real("roms/Game Boy Advance/Quest.gba", forWrite = true)))
    }

    @Test fun atari2600() {
        assertEquals("ROMs/atari2600/Pitfall!.a26", rel(fs().real("roms/Atari 2600/Pitfall!.a26", forWrite = true)))
        put("ROMs/atari2600/Adventure.bin"); put("RA/states/Stella/Adventure.state")
        val f = fs()
        assertEquals(listOf("Atari 2600"), f.names("roms"))
        assertEquals("ROMs/atari2600/Adventure.bin", rel(f.real("roms/Atari 2600/Adventure.bin")))
        assertEquals(listOf("Adventure.state"), f.names("states/Atari 2600"))
    }

    @Test fun scummvm() {
        put("ROMs/ScummVMgames/DOTT/TENTACLE.000"); put("ROMs/ScummVMgames/DOTT/a/b/c/d/e.dat"); put("ROMs/snes/TENTACLE.sfc"); put("RA/saves/Snes9x/TENTACLE.srm")
        val f = fs()
        assertEquals(listOf("SNES", "ScummVM"), f.names("roms"))
        assertEquals(listOf("DOTT"), f.names("roms/ScummVM"))
        assertEquals(listOf("ScummVM/DOTT/TENTACLE.000", "ScummVM/DOTT/a/b/c/d/e.dat"), f.tree("roms/ScummVM")!!.files.map { it.path }.sorted())
        assertEquals("ROMs/ScummVMgames/Loom/000.LFL", rel(f.real("roms/ScummVM/Loom/000.LFL", forWrite = true)))
        // A game's files are named like anything: they have no say in whose saves these are.
        assertEquals(listOf("SNES"), f.names("saves"))
        assertNull(f.names("saves/ScummVM"))
        assertEquals(listOf("TENTACLE.srm"), f.names("saves/SNES"))
    }

    @Test fun scummvmSaves() {
        put("ROMs/ScummVMgames/DOTT/TENTACLE.000")
        val none = fs().places("saves", "ScummVM", "0")
        assertTrue(none.first.isEmpty() && none.second!!.contains("Save Path"))
        assertNull(fs().real("saves/ScummVM/tentacle.s01", forWrite = true))
        put("ROMs/ScummVMsaves/tentacle.s01", "old"); put("ROMs/ScummVMsaves/timestamps"); put("ROMs/ScummVMsaves/a.s01.part")
        val f = fs()
        assertEquals(listOf("ScummVM"), f.names("saves"))
        assertEquals(listOf("tentacle.s01"), f.names("saves/ScummVM"))
        assertEquals("ROMs/ScummVMsaves/tentacle.s01", rel(f.real("saves/ScummVM/tentacle.s01")))
        assertEquals("ROMs/ScummVMsaves/tentacle.s02.part", rel(f.real("saves/ScummVM/tentacle.s02.part", forWrite = true)))
        assertEquals("ROMs/ScummVMsaves", rel(f.places("saves", "ScummVM", "0").first.single().file))
        assertNull(f.names("states/ScummVM"))
        assertNull(f.real("saves/ScummVM/a/b", forWrite = true))
        assertTrue(f.describe().last().contains("ScummVMsaves"))
        // The folder of saves is no folder of games.
        assertEquals(listOf("ScummVM"), f.names("roms"))
        assertEquals(listOf("DOTT"), f.names("roms/ScummVM"))
        // Next to the folder of the ROMs works too.
        File(tmp.root, "ROMs/ScummVMsaves").renameTo(File(tmp.root, "ScummVM saves"))
        assertEquals(listOf("tentacle.s01"), fs().names("saves/ScummVM"))
    }

    @Test fun savesOfOneSystemOnly() {
        put("ROMs/snes/Chrono.sfc"); put("ROMs/gb/Tetris.gb")
        put("RA/saves/Snes9x/Chrono.srm"); put("RA/saves/Gambatte/Tetris.srm"); put("RA/saves/Chrono 2.srm"); put("RA/saves/Snes9x/Chrono.srm.part")
        put("RA/states/Snes9x/Chrono.state"); put("RA/states/Snes9x/Chrono.state1.png"); put("RA/states/Snes9x/Chrono.state.auto"); put("RA/states/Snes9x/Chrono.txt")
        val f = fs()
        assertEquals(listOf("Chrono.srm"), f.names("saves/SNES"))
        assertEquals(listOf("Chrono.state", "Chrono.state.auto", "Chrono.state1.png"), f.names("states/SNES"))
        assertEquals(listOf("Tetris.srm"), f.names("saves/Game Boy"))
        assertEquals(emptyList<String>(), f.names("states/Game Boy"))
    }

    @Test fun dsSavesComeFromDraStic() {
        put("ROMs/nds/Pocket.nds"); put("RA/saves/Pocket.srm")
        assertEquals(listOf("Pocket.srm"), fs().names("saves/NDS"))
        put("DraStic/backup/Pocket.dsv"); put("DraStic/backup/Other.dsv"); put("DraStic/savestates/Pocket_0.dss"); put("DraStic/savestates/Pocket_x.txt")
        val f = fs(drastic = true)
        assertEquals(listOf("Pocket.dsv"), f.names("saves/NDS"))
        assertTrue(f.names("states/NDS")!!.contains("Pocket_0.dss"))
        assertEquals("DraStic/backup/Pocket.dsv", rel(f.real("saves/NDS/Pocket.dsv")))
    }

    @Test fun sameGameNameOnTwoSystems() {
        put("ROMs/gb/Tetris.gb"); put("ROMs/nes/Tetris.nes"); put("ROMs/nes/Mario.nes"); put("ROMs/gb/Kirby.gb")
        put("RA/saves/Gambatte/Kirby.srm"); put("RA/saves/FCEUmm/Mario.srm")
        put("RA/saves/Gambatte/Tetris.srm", "game boy").setLastModified(2_000_000)
        put("RA/saves/FCEUmm/Tetris.srm", "nes").setLastModified(3_000_000)
        val f = fs()
        assertEquals("nes", f.real("saves/NES/Tetris.srm")!!.readText())
        assertEquals("game boy", f.real("saves/Game Boy/Tetris.srm")!!.readText())
        assertEquals("RA/saves/Gambatte/Tetris.srm", rel(f.places("saves", "Game Boy", "Tetris").first.single().file))
        assertEquals("RA/saves/FCEUmm/Tetris.srm", rel(f.places("saves", "NES", "Tetris").first.single().file))
    }

    @Test fun deleteRules() {
        put("ROMs/snes/Chrono.sfc"); put("RA/saves/Snes9x/Chrono.srm")
        val f = fs()
        assertEquals(VirtualFs.Del.REFUSED, f.delete("roms"))
        assertEquals(VirtualFs.Del.REFUSED, f.delete("saves/SNES"))
        assertEquals(VirtualFs.Del.NOT_EMPTY, f.delete("roms/SNES"))
        assertEquals(VirtualFs.Del.MISSING, f.delete("roms/SNES/none.sfc"))
        assertEquals(VirtualFs.Del.OK, f.delete("saves/SNES/Chrono.srm"))
        assertEquals(VirtualFs.Del.OK, f.delete("roms/SNES/Chrono.sfc"))
        assertThrows(VirtualFs.BadPath::class.java) { f.delete("roms/../x") }
    }
}
