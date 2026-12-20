package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class AzaharTest {
    @get:Rule val tmp = TemporaryFolder()

    private val id = "00040000001BFB00"
    private val zeros = "0".repeat(32)
    private val titles = "Azahar/sdmc/Nintendo 3DS/$zeros/$zeros/title"
    private val data = "$titles/00040000/001bfb00/data"

    private fun put(path: String, body: String = "x"): File =
        File(tmp.root, path).apply { parentFile!!.mkdirs(); writeText(body); setLastModified(1_000_000) }

    private fun fs(azahar: String? = "Azahar") = VirtualFs(VirtualFs.Config(
        File(tmp.root, "Games"), File(tmp.root, "RA/saves"), File(tmp.root, "RA/states"), File(tmp.root, "RA/system"),
        azaharDir = azahar?.let { File(tmp.root, it) }))

    private fun rel(f: File?) = f?.relativeTo(tmp.root)?.invariantSeparatorsPath

    @Test fun savesAndStatesAreListedByTitle() {
        put("$data/00000001/profile0/samus.bmssv", "metroid"); put("$data/00000001.metadata")
        put("$titles/00040000/001bfb00/content/00000000.tmd")
        put("$titles/00040000/000d6b00/content/x.app") // installed, never saved
        put("Azahar/states/$id.01.cst"); put("Azahar/states/readme.txt")
        val f = fs()
        assertEquals(listOf("3DS"), f.list("saves")!!.map { it.name })
        assertEquals(listOf("saves/3DS/$id"), f.list("saves/3DS")!!.map { it.path })
        assertEquals(listOf("00000001" to true, "00000001.metadata" to false), f.list("saves/3DS/$id")!!.map { it.name to it.dir })
        val e = f.list("saves/3DS/$id/00000001/profile0")!!.single()
        assertEquals("saves/3DS/$id/00000001/profile0/samus.bmssv", e.path)
        assertEquals(7L to 1000L, e.size to e.mtime)
        assertEquals("metroid", f.real(e.path)!!.readText())
        assertEquals(listOf("states/3DS/$id.01.cst"), f.list("states/3DS")!!.map { it.path })
    }

    @Test fun writingGoesToTheSameFolders() {
        put("$data/00000001.metadata")
        val f = fs()
        assertEquals("$data/00000001/new/a.sav", rel(f.real("saves/3DS/$id/00000001/new/a.sav", true)))
        assertEquals("Azahar/states/$id.02.cst", rel(f.real("states/3DS/$id.02.cst", true)))
        // A title that is not there yet.
        assertEquals("$titles/00040000/00033600/data/00000001/z", rel(f.real("saves/3DS/0004000000033600/00000001/z", true)))
        assertTrue(f.mkdir("saves/3DS/$id/00000001/new")); assertTrue(File(tmp.root, "$data/00000001/new").isDirectory)
        assertEquals(data, rel(f.places("saves", "3DS", id).first.single().file))
        assertEquals(VirtualFs.Del.OK, f.delete("saves/3DS/$id/00000001.metadata"))
    }

    @Test fun nothingElseOfAzaharCanBeReached() {
        put("$titles/00040000/001bfb00/content/00000000.tmd"); put("Azahar/config/config.ini"); put("$data/00000001.metadata")
        val f = fs()
        for (p in listOf("saves/3DS", "saves/3DS/$id", "saves/3DS/config/config.ini", "saves/3DS/0005000000000000/x", "states/3DS/config.ini", "states/3DS/a/$id.01.cst"))
            assertNull(p, f.real(p, true))
        assertThrows(VirtualFs.BadPath::class.java) { f.real("saves/3DS/$id/../content/00000000.tmd") }
        assertEquals(VirtualFs.Del.REFUSED, f.delete("saves/3DS/$id"))
    }

    @Test fun withoutAzaharItSaysSo() {
        put("Games/3ds/Metroid.cia"); File(tmp.root, "Empty").mkdirs()
        for (a in listOf(null, "Empty", "Missing")) {
            val f = fs(a)
            assertNull(f.list("saves/3DS")); assertNull(f.list("states/3DS")); assertEquals(emptyList<String>(), f.list("saves")!!.map { it.name })
            assertNull(f.real("saves/3DS/$id/00000001/a", true)); assertFalse(f.mkdir("saves/3DS/$id/00000001"))
            val (p, note) = f.places("saves", "3DS", id)
            assertTrue(p.isEmpty()); assertTrue(note!!.contains("sdmc"))
        }
        assertEquals("Games/3ds/New.cia", rel(fs(null).real("roms/3DS/New.cia", true)))
    }

    @Test fun findsTheFolderInUse() {
        put("Azahar/config/config.ini"); put("Games/3ds/log/azahar_log.txt")
        assertNull(VirtualFs.findAzahar(listOf(tmp.root)))
        File(tmp.root, "Citra/sdmc/Nintendo 3DS").mkdirs(); put("Citra/log/azahar_log.txt")
        assertEquals("Citra", rel(VirtualFs.findAzahar(listOf(tmp.root))))
        File(tmp.root, "Emu/Azahar/sdmc/Nintendo 3DS").mkdirs(); put("Emu/Azahar/log/azahar_log.txt").setLastModified(9_000_000)
        assertEquals("Emu/Azahar", rel(VirtualFs.findAzahar(listOf(File(tmp.root, "none"), tmp.root))))
    }
}
