package app.retrolibrary.companion

import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.net.HttpURLConnection
import java.net.Socket
import java.net.URI
import java.net.URLEncoder

/** The server over real HTTP on a free local port, with a temporary folder as the handheld. */
class HareServerTest {
    @get:Rule val tmp = TemporaryFolder()
    private lateinit var server: HareServer
    private var cookie: String? = null

    private object Apps : HareServer.AppSource {
        override fun list() = listOf(HareServer.AppSource.App("com.game", "Say \"Hi\"", true, "1.0", 5))
        override fun iconPng(pkg: String) = if (pkg == "com.game") byteArrayOf(1, 2, 3) else null
    }

    private val log = java.util.concurrent.CopyOnWriteArrayList<String>()

    private fun start(apps: HareServer.AppSource? = Apps) {
        File(tmp.root, "ROMs/snes").mkdirs()
        server = HareServer(VirtualFs(VirtualFs.Config(File(tmp.root, "ROMs"), File(tmp.root, "RA/saves"), File(tmp.root, "RA/states"), File(tmp.root, "RA/system"))), "4321", apps) { log += it }
        server.start(listOf(0))
    }

    private class Reply(val code: Int, val bytes: ByteArray, val cookie: String?) { val text get() = String(bytes) }

    private fun ask(method: String, api: String, p: String = "", body: ByteArray? = null): Reply {
        val c = URI("http://127.0.0.1:${server.port}/api/$api?p=${URLEncoder.encode(p, "UTF-8")}").toURL().openConnection() as HttpURLConnection
        c.requestMethod = method
        cookie?.let { c.setRequestProperty("Cookie", it) }
        if (body != null || method != "GET") {
            c.doOutput = true
            c.setFixedLengthStreamingMode(body?.size ?: 0)
            c.outputStream.use { it.write(body ?: ByteArray(0)) }
        }
        val s = if (c.responseCode < 400) c.inputStream else c.errorStream
        return Reply(c.responseCode, s?.readBytes() ?: ByteArray(0), c.getHeaderField("Set-Cookie"))
    }

    private fun login() { cookie = ask("POST", "auth", body = "4321".toByteArray()).cookie!!.substringBefore(';') }

    @Before fun setUp() = start()
    @After fun tearDown() = server.stop()

    @Test fun nothingWithoutThePin() {
        File(tmp.root, "ROMs/snes/a.sfc").writeText("rom")
        for ((method, api) in listOf("GET" to "list", "GET" to "file", "PUT" to "file", "POST" to "delete", "POST" to "mkdir", "GET" to "apps", "GET" to "appicon", "GET" to "saveplace"))
            assertEquals("$method $api", 401, ask(method, api, "roms/SNES/a.sfc").code)
        assertTrue(File(tmp.root, "ROMs/snes/a.sfc").exists())
        val wrong = ask("POST", "auth", body = "0000".toByteArray())
        assertEquals(401, wrong.code); assertNull(wrong.cookie)
        assertEquals(400, ask("POST", "auth", body = ByteArray(65)).code)
        cookie = "hare=guess"
        assertEquals(401, ask("GET", "list", "roms").code)
        // The app recognises the companion before logging in.
        assertTrue(ask("GET", "info").text.contains("\"kind\":\"retrolibrary-companion\""))
    }

    @Test fun tellsHowMuchRoomThereIs() {
        login()
        val r = ask("GET", "space")
        assertEquals(200, r.code)
        assertTrue(r.text, Regex("""\{"volumes":\[\{"name":"Internal storage","free":\d+,"total":\d+}]}""").matches(r.text))
    }

    @Test fun aFileThatCannotBeWrittenSaysWhy() {
        login()
        // Something is in the way of the .part file. Its content must survive.
        val inTheWay = File(tmp.root, "ROMs/snes/b.sfc.part/keep").apply { parentFile!!.mkdirs(); writeText("x") }
        val r = ask("PUT", "file", "roms/SNES/b.sfc", ByteArray(3_000_000))
        assertEquals(500, r.code)
        assertTrue(r.text, r.text.startsWith("cannot write: (Is a directory)") && r.text.contains("MB free"))
        assertTrue(log.toString(), log.any { it.startsWith("Cannot write ") && "b.sfc" in it })
        assertTrue(inTheWay.exists())
        assertEquals(200, ask("PUT", "file", "roms/SNES/c.sfc", "ok".toByteArray()).code)
    }

    @Test fun aCallThisAndroidDoesNotHaveLosesOnlyTheRequest() {
        server.stop()
        start(object : HareServer.AppSource {
            override fun list(): List<HareServer.AppSource.App> = throw NoSuchMethodError("readNBytes")
            override fun iconPng(pkg: String): ByteArray? = null
        })
        login()
        assertThrows(java.io.IOException::class.java) { ask("GET", "apps") }
        assertTrue(log.toString(), log.any { "readNBytes" in it })
        assertEquals(200, ask("GET", "list", "roms").code)
    }

    @Test fun uploadsListsDownloadsAndDeletes() {
        login()
        val rom = ByteArray(200_000) { (it % 251).toByte() }
        assertEquals(200, ask("PUT", "file", "roms/SNES/Pokémon & \"Co\".sfc".replace("\"", "'"), rom).code)
        val name = "Pokémon & 'Co'.sfc"
        assertArrayEquals(rom, File(tmp.root, "ROMs/snes/$name").readBytes())
        assertEquals(listOf(name), File(tmp.root, "ROMs/snes").list()!!.toList()) // no .part left
        val list = ask("GET", "list", "roms/SNES").text
        assertTrue(list, list.contains("\"name\":\"$name\",\"path\":\"roms/SNES/$name\",\"dir\":false,\"size\":200000"))
        assertArrayEquals(rom, ask("GET", "file", "roms/SNES/$name").bytes)
        assertEquals(200, ask("PUT", "file", "roms/SNES/$name", "v2".toByteArray()).code)
        assertEquals("v2", ask("GET", "file", "roms/SNES/$name").text)
        assertEquals(200, ask("POST", "delete", "roms/SNES/$name").code)
        assertEquals(404, ask("POST", "delete", "roms/SNES/$name").code)
        assertEquals(404, ask("GET", "file", "roms/SNES/$name").code)
    }

    @Test fun brokenUploadLeavesTheOldFile() {
        login()
        val f = File(tmp.root, "ROMs/snes/a.sfc").apply { writeText("old") }
        Socket("127.0.0.1", server.port).use {
            it.getOutputStream().write("PUT /api/file?p=roms/SNES/a.sfc HTTP/1.1\r\nCookie: $cookie\r\nContent-Length: 1000\r\n\r\nhalf".toByteArray())
            it.getOutputStream().flush()
            it.shutdownOutput()
            assertEquals(-1, it.getInputStream().read()) // dropped without an answer
        }
        assertEquals("old", f.readText())
        assertEquals(listOf("a.sfc"), f.parentFile!!.list()!!.toList())
        // Chunked uploads are refused, like on TortOS.
        Socket("127.0.0.1", server.port).use {
            it.getOutputStream().write("PUT /api/file?p=roms/SNES/a.sfc HTTP/1.1\r\nCookie: $cookie\r\nTransfer-Encoding: chunked\r\n\r\n".toByteArray())
            assertTrue(it.getInputStream().bufferedReader().readLine().contains(" 411 "))
        }
        assertEquals("old", f.readText())
    }

    @Test fun staysInsideItsFolders() {
        login()
        File(tmp.root, "secret.txt").writeText("x")
        for (p in listOf("../secret.txt", "roms/../../secret.txt", "roms\\..\\..\\secret.txt", "saves/../secret.txt")) {
            assertEquals(p, 400, ask("GET", "file", p).code)
            assertEquals(p, 400, ask("POST", "delete", p).code)
            assertEquals(p, 400, ask("PUT", "file", p, ByteArray(1)).code)
        }
        assertEquals(404, ask("GET", "file", "secret.txt").code)
        assertEquals(400, ask("PUT", "file", "secret.txt", ByteArray(1)).code)
        assertEquals("x", File(tmp.root, "secret.txt").readText())
    }

    @Test fun foldersAreDeletedOnlyWhenEmpty() {
        login()
        assertEquals(200, ask("POST", "mkdir", "roms/SNES/discs").code)
        assertEquals(200, ask("POST", "mkdir", "roms/SNES/discs").code)
        File(tmp.root, "ROMs/snes/discs/1.bin").writeText("x")
        assertEquals(409, ask("POST", "delete", "roms/SNES/discs").code)
        File(tmp.root, "ROMs/snes/discs/1.bin").delete()
        assertEquals(200, ask("POST", "delete", "roms/SNES/discs").code)
        for (p in listOf("", "roms", "saves", "saves/SNES")) assertEquals(p, 400, ask("POST", "delete", p).code)
    }

    @Test fun aWholeSystemAtOnce() {
        assertEquals(401, ask("GET", "tree", "roms/SNES").code)
        login()
        File(tmp.root, "ROMs/snes/Say \"Hi\"").mkdirs()
        File(tmp.root, "ROMs/snes/Say \"Hi\"/a.sfc").apply { writeText("rom"); setLastModified(1_700_000_000_000) }
        assertEquals("{\"files\":[{\"path\":\"SNES/Say \\\"Hi\\\"/a.sfc\",\"size\":3,\"mtime\":1700000000}],\"unread\":[]}", ask("GET", "tree", "roms/SNES").text)
        assertEquals(404, ask("GET", "tree", "roms").code)
        assertEquals(400, ask("GET", "tree", "roms/../x").code)
    }

    @Test fun androidGames() {
        login()
        assertEquals("[{\"package\":\"com.game\",\"label\":\"Say \\\"Hi\\\"\",\"game\":true,\"version\":\"1.0\",\"installed\":5}]", ask("GET", "apps").text)
        assertArrayEquals(byteArrayOf(1, 2, 3), ask("GET", "appicon", "com.game").bytes)
        assertEquals(404, ask("GET", "appicon", "com.other").code)
        server.stop(); start(apps = null); login()
        assertEquals(404, ask("GET", "apps").code)
    }

    @Test fun savePlaceMatchesWhereAnUploadGoes() {
        login()
        File(tmp.root, "ROMs/snes/Chrono.sfc").writeText("rom")
        File(tmp.root, "RA/saves/Snes9x").mkdirs(); File(tmp.root, "RA/saves/Snes9x/Chrono.srm").writeText("old")
        val place = ask("GET", "saveplace", "saves/SNES/Chrono").text
        assertTrue(place, place.contains("\"app\":\"RetroArch\"") && place.contains("\"exists\":true,\"size\":3") && place.contains("\"note\":null"))
        assertEquals(200, ask("PUT", "file", "saves/SNES/Chrono.srm", "new!".toByteArray()).code)
        assertEquals("new!", File(tmp.root, "RA/saves/Snes9x/Chrono.srm").readText())
        assertEquals(400, ask("GET", "saveplace", "roms/SNES/Chrono").code)
        assertEquals(400, ask("GET", "saveplace", "saves/SNES").code)
    }
}
