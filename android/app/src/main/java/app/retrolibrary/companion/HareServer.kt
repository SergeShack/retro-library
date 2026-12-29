package app.retrolibrary.companion

import java.io.BufferedInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.net.URLDecoder
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/**
 * A small HTTP server speaking the Over The Hare API that Retro Library already uses for TortOS:
 * POST /api/auth (body = PIN) sets cookie `hare`; then /api/list, /api/file (GET/PUT),
 * /api/mkdir, /api/delete, all with ?p=<path>. Plus GET /api/info, /api/saveplace and
 * /api/tree?p=roms/<System>, every file of a system at once.
 *
 * Pure JVM (no Android classes), so it runs in desktop tests too.
 */
class HareServer(
    private val fs: VirtualFs,
    val pin: String,
    private val apps: AppSource? = null,
    private val log: (String) -> Unit = {},
) {
    /** Installed Android apps (games), served on /api/apps and /api/appicon. */
    interface AppSource {
        data class App(val pkg: String, val label: String, val game: Boolean, val version: String, val installed: Long)
        fun list(): List<App>
        fun iconPng(pkg: String): ByteArray?
    }

    private var socket: ServerSocket? = null
    private val pool = Executors.newCachedThreadPool()
    private val tokens = ConcurrentHashMap.newKeySet<String>()
    private val rnd = SecureRandom()
    @Volatile var port: Int = 0; private set

    companion object {
        const val VERSION = "0.5.16"
        fun newPin(): String = (SecureRandom().nextInt(9000) + 1000).toString()
    }

    /** Tries the given ports in order; returns the one bound. */
    fun start(ports: List<Int>): Int {
        var last: Exception? = null
        for (p in ports) {
            try {
                val ss = ServerSocket()
                ss.reuseAddress = true
                ss.bind(InetSocketAddress(p))
                socket = ss
                port = ss.localPort
                Thread({ acceptLoop(ss) }, "hare-accept").apply { isDaemon = true }.start()
                return port
            } catch (e: Exception) {
                last = e
            }
        }
        throw last ?: IllegalStateException("no port")
    }

    fun stop() {
        try { socket?.close() } catch (_: Exception) {}
        socket = null
        pool.shutdownNow()
    }

    private fun acceptLoop(ss: ServerSocket) {
        while (!ss.isClosed) {
            val c = try { ss.accept() } catch (_: SocketException) { break } catch (_: Exception) { continue }
            pool.execute { handle(c) }
        }
    }

    private class Req(val method: String, val api: String, val query: Map<String, String>,
                      val headers: Map<String, String>, val body: InputStream) {
        val length: Long get() = headers["content-length"]?.trim()?.toLongOrNull() ?: 0
        fun cookie(name: String): String? = headers["cookie"]?.split(';')?.map { it.trim() }
            ?.firstOrNull { it.startsWith("$name=") }?.substringAfter('=')
    }

    private fun readLine(inp: InputStream): String? {
        val sb = StringBuilder()
        while (true) {
            val b = inp.read()
            if (b < 0) return if (sb.isEmpty()) null else sb.toString()
            if (b == '\n'.code) return sb.toString().trimEnd('\r')
            sb.append(b.toChar())
            if (sb.length > 16384) throw IllegalStateException("line too long")
        }
    }

    private fun parseQuery(q: String): Map<String, String> = q.split('&').filter { it.isNotEmpty() }.associate {
        val k = it.substringBefore('=')
        val v = it.substringAfter('=', "")
        URLDecoder.decode(k, "UTF-8") to URLDecoder.decode(v, "UTF-8")
    }

    private fun handle(c: Socket) {
        c.use { sock ->
            sock.soTimeout = 60_000
            val inp = BufferedInputStream(sock.getInputStream(), 65536)
            val out = sock.getOutputStream()
            try {
                while (true) {
                    val line = readLine(inp) ?: return
                    if (line.isEmpty()) continue
                    val parts = line.split(' ')
                    if (parts.size < 2) return
                    val target = parts[1]
                    val headers = HashMap<String, String>()
                    while (true) {
                        val h = readLine(inp) ?: return
                        if (h.isEmpty()) break
                        val i = h.indexOf(':')
                        if (i > 0) headers[h.substring(0, i).trim().lowercase()] = h.substring(i + 1).trim()
                    }
                    val req = Req(parts[0].uppercase(), target.substringBefore('?'),
                        parseQuery(target.substringAfter('?', "")), headers, inp)
                    val keep = route(req, out)
                    out.flush()
                    if (!keep || headers["connection"].equals("close", true)) return
                }
            } catch (_: Exception) {
                // client went away or sent garbage; nothing to answer
            } catch (e: Error) {
                // Out of memory, or something this Android does not have: lose the request, not the app.
                log("Request failed: $e")
            }
        }
    }

    /** Reads and discards a request body we do not use. */
    private fun drain(r: Req) {
        var left = r.length
        val buf = ByteArray(8192)
        while (left > 0) {
            val n = r.body.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
            if (n < 0) break
            left -= n
        }
    }

    private fun send(out: OutputStream, code: Int, type: String, body: ByteArray, extra: List<String> = emptyList()): Boolean {
        val reason = when (code) { 200 -> "OK"; 400 -> "Bad Request"; 401 -> "Unauthorized"; 404 -> "Not Found"
            405 -> "Method Not Allowed"; 409 -> "Conflict"; 411 -> "Length Required"; else -> "Error" }
        val head = StringBuilder("HTTP/1.1 $code $reason\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\n")
        extra.forEach { head.append(it).append("\r\n") }
        head.append("\r\n")
        out.write(head.toString().toByteArray())
        out.write(body)
        return true
    }

    private fun text(out: OutputStream, code: Int, msg: String, extra: List<String> = emptyList()) =
        send(out, code, "text/plain; charset=utf-8", msg.toByteArray(), extra)

    private fun json(out: OutputStream, s: String) = send(out, 200, "application/json", s.toByteArray())

    private fun q(s: String): String {
        val sb = StringBuilder("\"")
        for (ch in s) when {
            ch == '"' -> sb.append("\\\"")
            ch == '\\' -> sb.append("\\\\")
            ch < ' ' -> sb.append(String.format("\\u%04x", ch.code))
            else -> sb.append(ch)
        }
        return sb.append('"').toString()
    }

    private fun route(r: Req, out: OutputStream): Boolean {
        if (r.api == "/api/info") {
            drain(r)
            return json(out, "{\"kind\":\"retrolibrary-companion\",\"version\":${q(VERSION)},\"apps\":${apps != null}}")
        }
        if (r.api == "/api/auth" && r.method == "POST") {
            if (r.length > 64) { drain(r); return text(out, 400, "bad pin") }
            // Not readNBytes: Android has it only since 13, and before that the call takes the whole app down.
            val sent = ByteArray(r.length.toInt())
            var got = 0
            while (got < sent.size) {
                val n = r.body.read(sent, got, sent.size - got)
                if (n < 0) break
                got += n
            }
            val body = String(sent, 0, got).trim()
            if (body != pin) { log("Wrong PIN attempt"); return text(out, 401, "wrong pin") }
            val bytes = ByteArray(16).also { rnd.nextBytes(it) }
            val token = bytes.joinToString("") { "%02x".format(it) }
            tokens += token
            log("Retro Library connected")
            return text(out, 200, "ok", listOf("Set-Cookie: hare=$token; Path=/; HttpOnly"))
        }
        val cookie = r.cookie("hare")
        if (cookie == null || cookie !in tokens) { drain(r); return text(out, 401, "login first") }

        val p = r.query["p"] ?: ""
        try {
            return when (r.api) {
                "/api/list" -> {
                    drain(r)
                    val list = fs.list(p) ?: return text(out, 404, "not found")
                    val entries = list.joinToString(",") {
                        "{\"name\":${q(it.name)},\"path\":${q(it.path)},\"dir\":${it.dir},\"size\":${it.size},\"mtime\":${it.mtime}}"
                    }
                    json(out, "{\"path\":${q(VirtualFs.segments(p).joinToString("/"))},\"entries\":[$entries]}")
                }
                "/api/tree" -> {
                    drain(r)
                    val t = fs.tree(p) ?: return text(out, 404, "not found")
                    val files = t.files.joinToString(",") { "{\"path\":${q(it.path)},\"size\":${it.size},\"mtime\":${it.mtime}${if (it.volume > 0) ",\"volume\":${it.volume}" else ""}}" }
                    val unread = t.unread.joinToString(",") { "{\"path\":${q(it.first)},\"why\":${q(it.second)}}" }
                    json(out, "{\"files\":[$files],\"unread\":[$unread]}")
                }
                "/api/space" -> {
                    drain(r)
                    val volumes = fs.volumes().joinToString(",") { "{\"name\":${q(it.name)},\"free\":${it.free},\"total\":${it.total}}" }
                    json(out, "{\"volumes\":[$volumes]}")
                }
                "/api/file" -> when (r.method) {
                    "GET" -> { drain(r); getFile(p, out) }
                    "PUT" -> putFile(r, p, out)
                    else -> { drain(r); text(out, 405, "method") }
                }
                "/api/saveplace" -> { // p = saves/<system>/<rom stem> or states/...
                    drain(r)
                    val seg = VirtualFs.segments(p)
                    if (seg.size != 3 || seg[0] !in listOf("saves", "states")) return text(out, 400, "bad path")
                    val (places, note) = fs.places(seg[0], seg[1], seg[2])
                    val items = places.joinToString(",") {
                        "{\"name\":${q(it.name)},\"app\":${q(it.app)},\"dest\":${q(it.file.path)},\"exists\":${it.file.isFile}," +
                            "\"size\":${it.file.length()},\"mtime\":${it.file.lastModified() / 1000}}"
                    }
                    json(out, "{\"places\":[$items],\"note\":${note?.let { q(it) } ?: "null"}}")
                }
                "/api/apps" -> {
                    drain(r)
                    val src = apps ?: return text(out, 404, "no apps here")
                    val items = src.list().joinToString(",") {
                        "{\"package\":${q(it.pkg)},\"label\":${q(it.label)},\"game\":${it.game}," +
                            "\"version\":${q(it.version)},\"installed\":${it.installed}}"
                    }
                    json(out, "[$items]")
                }
                "/api/appicon" -> {
                    drain(r)
                    val png = apps?.iconPng(p) ?: return text(out, 404, "no icon")
                    send(out, 200, "image/png", png)
                }
                "/api/mkdir" -> { drain(r); if (fs.mkdir(p)) text(out, 200, "ok") else text(out, 400, "cannot") }
                "/api/delete" -> {
                    drain(r)
                    when (fs.delete(p)) {
                        VirtualFs.Del.OK -> { log("Deleted $p"); text(out, 200, "ok") }
                        VirtualFs.Del.MISSING -> text(out, 404, "not there")
                        VirtualFs.Del.NOT_EMPTY -> text(out, 409, "folder not empty")
                        VirtualFs.Del.REFUSED -> text(out, 400, "refused")
                    }
                }
                else -> { drain(r); text(out, 404, "no such api") }
            }
        } catch (e: VirtualFs.BadPath) {
            return text(out, 400, "bad path")
        }
    }

    private fun getFile(p: String, out: OutputStream): Boolean {
        val f = fs.real(p)
        if (f == null || !f.isFile) return text(out, 404, "not found")
        val head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: ${f.length()}\r\n\r\n"
        out.write(head.toByteArray())
        f.inputStream().use { it.copyTo(out, 65536) }
        return true
    }

    private fun putFile(r: Req, p: String, out: OutputStream): Boolean {
        if (r.headers["content-length"] == null) return text(out, 411, "need Content-Length") .let { false }
        // The body has to be read even when it is refused, or it would be taken for the next request.
        val f = try { fs.real(p, forWrite = true) } catch (e: VirtualFs.BadPath) { drain(r); throw e }
        if (f == null) { drain(r); return text(out, 400, "cannot write there") }
        f.parentFile?.mkdirs()
        val tmp = File(f.parentFile, f.name + ".part")
        var left = r.length
        val buf = ByteArray(65536)
        // A file that cannot be written must not end the connection: the PC would only see it break.
        var failed: IOException? = null
        val o = try { tmp.outputStream() } catch (e: IOException) { failed = e; null }
        try {
            while (left > 0) {
                val n = r.body.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                if (n < 0) break
                if (failed == null) try { o?.write(buf, 0, n) } catch (e: IOException) { failed = e }
                left -= n
            }
        } finally {
            try { o?.close() } catch (e: IOException) { failed = failed ?: e }
        }
        failed?.let { e ->
            val free = f.parentFile?.usableSpace ?: 0
            if (tmp.isFile) tmp.delete()
            // The PC shows the first 200 characters: the reason must not be lost behind a long path.
            val why = e.message.orEmpty().removePrefix(tmp.path).trim(' ', ':')
            val full = "ENOSPC" in why || "No space left" in why
            log("Cannot write ${f.path}: $why, ${free shr 20} MB free")
            return text(out, if (full) 507 else 500, "cannot write: $why, ${free shr 20} MB free")
        }
        if (left > 0) { tmp.delete(); return false }
        if (f.exists() && !f.delete()) { tmp.delete(); return text(out, 409, "cannot replace") }
        if (!tmp.renameTo(f)) { tmp.delete(); return text(out, 409, "cannot rename") }
        log("Received ${f.name}")
        return text(out, 200, "ok")
    }
}
