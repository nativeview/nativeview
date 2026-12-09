
package io.github.nativeview.hybrid

fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it.toInt() and 0xFF) }

class Vault : HybridNoteVaultHost {
    private val m = HashMap<String, String>()
    override fun putNote(surfaceToken: Long, key: String, body: String) { m[key] = body }
    override fun getNote(surfaceToken: Long, key: String): String? = m[key]
    override fun deleteNote(surfaceToken: Long, key: String): Boolean = m.remove(key) != null
    override fun echoRecord(surfaceToken: Long, rec: BatchRecord): BatchRecord = rec
    override fun flushSync(surfaceToken: Long) {}
    override fun syncRemote(surfaceToken: Long, requestId: Long, token: String, onDone: (Int, Int?) -> Unit) {
        onDone(0, 0)
    }
}

fun main() {
    val mb = DesktopMenuBatch()
        .createSubmenu(0, 10, "File")
        .addItem(10, 11, MenuItemKind.Checkable, "Save ✓")
        .setItemChecked(11, true)
        .setRect(10, MenuRect(listOf(1.0f, 2.5f, 100.0f, 200.0f), 7))

    val rec = BatchRecord("rec", listOf(10, 20, 30), "hi 🌍", listOf(1, 2, 3, 4))
    val vb = NoteVaultBatch()
    vb.putNote("k1", "val1")
    vb.getNote("k1")
    vb.deleteNote("missing")
    vb.echoRecord(rec)

    val kb = BatchKvBatch()
    kb.put("a", byteArrayOf(0xDE.toByte(), 0xAD.toByte()))
    kb.get("a")
    kb.incCounter(5L)
    kb.sumVec(listOf(1, 2, 3), listOf(10, 20, 30, 40))
    kb.echoRecord(rec)

    val rep = Vault().executeBatch(0L, vb.batchBytes())
    println("MENU_REQ=${hex(mb.batchBytes())}")
    println("VAULT_REQ=${hex(vb.batchBytes())}")
    println("KV_REQ=${hex(kb.batchBytes())}")
    println("VAULT_REP=${hex(rep)}")
}
