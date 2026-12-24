package app.retrolibrary.companion

/**
 * The system folder picker answers with a document id such as "primary:ROMs" (internal storage)
 * or "1234-ABCD:Games" (an SD card), not a path. The companion works with paths, so it turns one into the other.
 */
object TreePath {
    const val AUTHORITY = "com.android.externalstorage.documents"

    /** The path of a folder picked in external storage, or null when it is not one this can tell. */
    fun toPath(authority: String?, docId: String, primary: String): String? {
        if (authority == "com.android.providers.downloads.documents" && docId.startsWith("raw:/")) return docId.removePrefix("raw:").trimEnd('/')
        if (authority != AUTHORITY) return null
        val volume = docId.substringBefore(':', "")
        val rest = docId.substringAfter(':', "").trim('/')
        val base = when {
            volume == "primary" -> primary.trimEnd('/')
            volume == "home" -> primary.trimEnd('/') + "/Documents"
            Regex("[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}").matches(volume) -> "/storage/$volume"
            else -> return null
        }
        return if (rest.isEmpty()) base else "$base/$rest"
    }

    /** The document id of a path, to open the picker there: the reverse of [toPath]. */
    fun toDocId(path: String, primary: String): String? {
        val p = path.trimEnd('/')
        val root = primary.trimEnd('/')
        if (p == root || p.startsWith("$root/")) return "primary:" + p.removePrefix(root).trimStart('/')
        val m = Regex("/storage/([0-9A-Fa-f]{4}-[0-9A-Fa-f]{4})(/.*)?").matchEntire(p) ?: return null
        return m.groupValues[1] + ":" + m.groupValues[2].trimStart('/')
    }
}
