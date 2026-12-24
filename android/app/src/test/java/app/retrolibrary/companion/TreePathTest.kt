package app.retrolibrary.companion

import org.junit.Assert.*
import org.junit.Test

class TreePathTest {
    private val ext = TreePath.AUTHORITY
    private val primary = "/storage/emulated/0"
    private fun path(id: String, authority: String? = ext) = TreePath.toPath(authority, id, primary)

    @Test fun internalStorageAndSdCard() {
        assertEquals("/storage/emulated/0/ROMs", path("primary:ROMs"))
        assertEquals("/storage/emulated/0/RetroArch/saves", path("primary:RetroArch/saves/"))
        assertEquals("/storage/emulated/0", path("primary:"))
        assertEquals("/storage/1234-ABCD/Games/My ROMs", path("1234-ABCD:Games/My ROMs"))
        assertEquals("/storage/0e7c-11f2", path("0e7c-11f2:"))
        assertEquals("/storage/emulated/0/Documents/PSP", path("home:PSP"))
    }

    @Test fun whatCannotBeAPath() {
        assertNull(path("primary:ROMs", "com.android.providers.media.documents"))
        assertNull(path("usb:Games"))
        assertNull(path("ROMs"))
        assertEquals("/storage/emulated/0/Download/roms", path("raw:/storage/emulated/0/Download/roms", "com.android.providers.downloads.documents"))
        assertNull(path("msd:12", "com.android.providers.downloads.documents"))
    }

    @Test fun backToTheDocumentId() {
        for (p in listOf("/storage/emulated/0/ROMs", "/storage/emulated/0", "/storage/1234-ABCD/Games/My ROMs", "/storage/1234-ABCD")) {
            val id = TreePath.toDocId(p, primary)!!
            assertEquals(p, path(id))
        }
        assertEquals("primary:ROMs", TreePath.toDocId("/storage/emulated/0/ROMs/", primary))
        assertNull(TreePath.toDocId("/data/user/0/x", primary))
        assertNull(TreePath.toDocId("/storage/emulated/0ther", primary))
    }
}
