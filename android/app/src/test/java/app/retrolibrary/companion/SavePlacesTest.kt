package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class SavePlacesTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun put(path: String, body: String = "x", time: Long = 1_000_000): File =
        File(tmp.root, path).apply { parentFile!!.mkdirs(); writeText(body); setLastModified(time) }

    private fun fs(drastic: Boolean = false, gbaDs: Boolean = false) = VirtualFs(VirtualFs.Config(
        File(tmp.root, "Games"), File(tmp.root, "RA/saves"), File(tmp.root, "RA/states"), File(tmp.root, "RA/system"),
        if (drastic) File(tmp.root, "DraStic").apply { mkdirs() } else null, gbaDs))

    private fun rel(f: File) = f.relativeTo(tmp.root).invariantSeparatorsPath

    @Test fun newSaveGoesToTheCoreFolderOfItsSystem() {
        put("Games/gba/Metroid.gba"); put("Games/gba/Zelda.gba"); put("Games/gb/Mario.gb")
        put("RA/saves/VBA Next/Metroid.srm"); put("RA/saves/Gambatte/Mario.srm")
        val f = fs()
        val (p, note) = f.places("saves", "Game Boy Advance", "Zelda")
        assertNull(note)
        assertEquals(listOf("RA/saves/VBA Next/Zelda.srm"), p.map { rel(it.file) })
        // PUT ends up in the same file the plan showed.
        assertEquals("RA/saves/VBA Next/Zelda.srm", rel(f.real("saves/Game Boy Advance/Zelda.srm", true)!!))
        assertEquals("RA/states/VBA Next/Zelda.state", rel(f.places("states", "Game Boy Advance", "Zelda").first[0].file))
    }

    @Test fun unknownCoreIsReportedNotGuessed() {
        put("Games/snes/Chrono.sfc"); put("RA/saves/Gambatte/Mario.srm")
        val (p, note) = fs().places("saves", "SNES", "Chrono")
        assertTrue(p.isEmpty()); assertNotNull(note)
    }

    @Test fun flatRetroArchFolder() {
        put("Games/snes/Chrono.sfc"); File(tmp.root, "RA/saves").mkdirs()
        assertEquals(listOf("RA/saves/Chrono.srm"), fs().places("saves", "SNES", "Chrono").first.map { rel(it.file) })
    }

    @Test fun gbaDsReadsNextToTheRom() {
        put("Games/gba/Metroid.gba"); put("Games/gba/Metroid.sav", "new", 2_000_000); put("Games/gba/Zelda.gba")
        put("RA/saves/VBA Next/Metroid.srm", "old")
        val f = fs(gbaDs = true)
        assertEquals(listOf("RA/saves/VBA Next/Zelda.srm", "Games/gba/Zelda.sav"), f.places("saves", "Game Boy Advance", "Zelda").first.map { rel(it.file) })
        assertEquals("Games/gba/Zelda.sav", rel(f.real("saves/Game Boy Advance/Zelda.sav", true)!!))
        val l = f.list("saves/Game Boy Advance")!!
        assertEquals(listOf("Metroid.sav", "Metroid.srm"), l.map { it.name })
        assertEquals(listOf(2000L, 1000L), l.map { it.mtime })
        assertEquals("new", f.real(l[0].path)!!.readText())
    }

    @Test fun statesNextToTheRoms() {
        put("Games/gba/Rebelstar (USA).gba"); put("Games/gba/Zelda.gba"); put("Games/gba/Metroid/Metroid.gba")
        put("Games/gba/Rebelstar (USA).state1", "one"); put("Games/gba/Rebelstar (USA).state.auto"); put("Games/gba/Metroid/Metroid.state2.png")
        put("Games/gba/Metroid/Metroid.srm", "card"); put("Games/gba/.media/Zelda.state1"); put("Games/gba/Other.txt")
        put("RA/states/mGBA/Zelda.state", "old", 500_000)
        val f = fs()
        assertEquals(listOf("Metroid.state2.png", "Rebelstar (USA).state.auto", "Rebelstar (USA).state1", "Zelda.state"), f.list("states/Game Boy Advance")!!.map { it.name })
        assertEquals(listOf("Metroid.srm"), f.list("saves/Game Boy Advance")!!.map { it.name })
        assertEquals("one", f.real("states/Game Boy Advance/Rebelstar (USA).state1")!!.readText())
        // What goes back lands where RetroArch looks.
        assertEquals("Games/gba/Metroid/Metroid.state3", rel(f.real("states/Game Boy Advance/Metroid.state3", true)!!))
        assertEquals("Games/gba/Metroid/Metroid.state.auto.png", rel(f.real("states/Game Boy Advance/Metroid.state.auto.png", true)!!))
        assertEquals("Games/gba/Metroid/Metroid.state", rel(f.places("states", "Game Boy Advance", "Metroid").first[0].file))
        assertEquals("Games/gba/Zelda.srm", rel(f.places("saves", "Game Boy Advance", "Zelda").first[0].file))
    }

    @Test fun retroArchsOwnFolderWhenItWasUsedLast() {
        put("Games/gba/Zelda.gba"); put("Games/gba/Zelda.state1"); put("RA/states/mGBA/Zelda.state2", "new", 2_000_000)
        assertEquals("RA/states/mGBA/Zelda.state3", rel(fs().real("states/Game Boy Advance/Zelda.state3", true)!!))
    }

    @Test fun newestCopyWins() {
        put("Games/gba/Metroid.gba")
        put("RA/saves/mGBA/Metroid.srm", "new", 3_000_000); put("RA/saves/VBA Next/Metroid.srm", "old", 2_000_000)
        assertEquals("new", fs().real("saves/Game Boy Advance/Metroid.srm")!!.readText())
    }

    @Test fun drastic() {
        put("Games/nds/Pokemon.nds")
        assertEquals(listOf("DraStic/backup/Pokemon.dsv"), fs(drastic = true).places("saves", "NDS", "Pokemon").first.map { rel(it.file) })
    }
}
