package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class PpssppTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun put(path: String, body: String = "x"): File =
        File(tmp.root, path).apply { parentFile!!.mkdirs(); writeText(body); setLastModified(1_000_000) }

    private fun fs(psp: String? = "Games/psp/PSP", roms: File = File(tmp.root, "Games")) = VirtualFs(VirtualFs.Config(
        roms, File(tmp.root, "RA/saves"), File(tmp.root, "RA/states"), File(tmp.root, "RA/system"),
        pspDir = psp?.let { File(tmp.root, it) }))

    private fun rel(f: File?) = f?.relativeTo(tmp.root)?.invariantSeparatorsPath

    /** As on a Retroid: PPSSPP was given the ROM folder itself. */
    private fun retroid() {
        put("Games/psp/Ridge Racer 2.iso"); put("Games/psp/PSP/SYSTEM/ppsspp.ini"); put("Games/psp/PSP/SAVEDATA/.nomedia")
        put("Games/psp/PSP/SAVEDATA/UCES00422000/DATA.BIN", "medievil"); put("Games/psp/PSP/SAVEDATA/UCES00422000/PARAM.SFO")
        for (n in listOf("UCES00422_1.00_0.ppst", "UCES00422_1.00_0.jpg", "UCES00422_1.00_0.undo.ppst", "load_undo.ppst", ".nomedia"))
            put("Games/psp/PSP/PPSSPP_STATE/$n")
    }

    @Test fun listsSavesAndStates() {
        retroid()
        val f = fs()
        assertEquals(listOf("PSP"), f.list("saves")!!.map { it.name })
        assertEquals(listOf("saves/PSP/UCES00422000" to true), f.list("saves/PSP")!!.map { it.path to it.dir })
        assertEquals(listOf("DATA.BIN", "PARAM.SFO"), f.list("saves/PSP/UCES00422000")!!.map { it.name })
        assertEquals("medievil", f.real("saves/PSP/UCES00422000/DATA.BIN")!!.readText())
        assertEquals(listOf("UCES00422_1.00_0.jpg", "UCES00422_1.00_0.ppst"), f.list("states/PSP")!!.map { it.name })
        assertEquals("Games/psp/Ridge Racer 2.iso", rel(f.real("roms/PSP/Ridge Racer 2.iso")))
    }

    @Test fun writesWhereThePlanSays() {
        retroid()
        val f = fs()
        assertEquals("Games/psp/PSP/SAVEDATA", rel(f.places("saves", "PSP", "UCES00422").first.single().file))
        assertTrue(f.mkdir("saves/PSP/UCES00422001"))
        assertTrue(File(tmp.root, "Games/psp/PSP/SAVEDATA/UCES00422001").isDirectory)
        assertEquals("Games/psp/PSP/SAVEDATA/UCES00422001/DATA.BIN", rel(f.real("saves/PSP/UCES00422001/DATA.BIN", true)))
        assertEquals("Games/psp/PSP/PPSSPP_STATE/UCES00422_1.00_3.ppst", rel(f.real("states/PSP/UCES00422_1.00_3.ppst", true)))
    }

    @Test fun nothingElseOfPpssppCanBeReached() {
        retroid()
        val f = fs()
        for (p in listOf("saves/PSP", "saves/PSP/UCES00422000", "saves/PSP/SYSTEM/ppsspp.ini", "saves/PSP/.nomedia/x",
                "states/PSP/ppsspp.ini", "states/PSP/a/UCES00422_1.00_0.ppst"))
            assertNull(p, f.real(p, true))
        assertThrows(VirtualFs.BadPath::class.java) { f.real("saves/PSP/UCES00422000/../../SYSTEM/ppsspp.ini") }
        assertFalse(f.mkdir("saves/PSP/SYSTEM"))
    }

    @Test fun withoutPpssppItSaysSo() {
        put("Games/psp/Ridge Racer 2.iso")
        val f = fs(null)
        assertNull(f.list("saves/PSP")); assertNull(f.list("states/PSP"))
        assertNull(f.real("saves/PSP/UCES00422000/A", true)); assertFalse(f.mkdir("saves/PSP/UCES00422000"))
        assertTrue(f.places("saves", "PSP", "UCES00422").second!!.contains("SAVEDATA"))
    }

    @Test fun memstickIsNotTheRomFolder() {
        // ROM folders right on the card, next to PPSSPP's own PSP folder.
        put("PSP/SAVEDATA/UCES00422000/DATA.BIN")
        val f = fs("PSP", tmp.root)
        assertNull(f.romDir("PSP"))
        assertNotEquals("PSP", rel(f.real("roms/PSP/New.iso", true)!!.parentFile))
    }

    @Test fun findsTheFolderInUse() {
        put("Games/psp/Ridge Racer 2.iso")
        assertNull(VirtualFs.findPsp(listOf(tmp.root)))
        retroid()
        assertEquals("Games/psp/PSP", rel(VirtualFs.findPsp(listOf(tmp.root))))
        put("PSP/SAVEDATA/x"); put("PSP/SYSTEM/ppsspp.ini").setLastModified(9_000_000)
        assertEquals("PSP", rel(VirtualFs.findPsp(listOf(tmp.root))))
    }
}
