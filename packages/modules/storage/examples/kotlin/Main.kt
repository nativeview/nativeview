package io.github.nativeview.storage.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.StorageClient
import io.github.nativeview.hybrid.StorageDirectConstants

/**
 * Minimal wire [NvTransport] so this example runs standalone on desktop JVM.
 * In a NativeView app, pass `JniNvTransport(runtimeHandle)` or call `StorageClient.create()`.
 */
private class InMemoryStorageTransport : NvTransport {
    private val store = HashMap<String, HashMap<String, ByteArray>>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val r = WireCodec.Reader(request)
        val ns = r.readStr()
        val keyHex = r.readBytes().joinToString("") { "%02x".format(it) }
        return when (methodId) {
            StorageDirectConstants.METHOD_GET -> {
                r.requireEnd()
                val v = store[ns]?.get(keyHex) ?: return byteArrayOf(0)
                ByteArray(1 + v.size).also { it[0] = 1; System.arraycopy(v, 0, it, 1, v.size) }
            }
            StorageDirectConstants.METHOD_PUT -> {
                val v = r.readBytes(); r.requireEnd()
                store.getOrPut(ns) { HashMap() }[keyHex] = v.copyOf()
                ByteArray(0)
            }
            StorageDirectConstants.METHOD_DELETE -> {
                r.requireEnd()
                val removed = store[ns]?.remove(keyHex) != null
                WireCodec.Writer().apply { putBool(removed) }.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    NvServiceRegistry.setDefaultTransport(InMemoryStorageTransport())
    // #region quickstart
    val key = "session:theme".toByteArray(Charsets.UTF_8)
    val value = "dark".toByteArray(Charsets.UTF_8)

    val (loaded, deleted, afterDelete) = StorageClient().use { storage ->
        storage.put("prefs", key, value)
        val loaded = storage.get("prefs", key)

        val deleted = storage.delete("prefs", key)
        val afterDelete = storage.get("prefs", key)
        Triple(loaded, deleted, afterDelete)
    }
    // #endregion quickstart

    val found = checkNotNull(loaded)
    check(found.contentEquals(value))
    check(deleted)
    check(afterDelete == null)
    println("Kotlin StorageClient example passed: ${String(found, Charsets.UTF_8)}")
}
