package io.github.nativeview.storage.example

import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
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
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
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
    // #region quickstart
    // Pass `JniNvTransport(runtimeHandle)` on Android/JVM to call the Rust WAL engine,
    // or `StorageClient.create()` when linking the storage JNI library directly.
    StorageClient(InMemoryStorageTransport()).use { storage ->
        val key = "session:theme".toByteArray(Charsets.UTF_8)
        val value = "dark".toByteArray(Charsets.UTF_8)

        storage.put("prefs", key, value)
        val loaded = storage.get("prefs", key)
        check(loaded != null && loaded.contentEquals(value))

        val deleted = storage.delete("prefs", key)
        check(deleted)
        check(storage.get("prefs", key) == null)
        // #endregion quickstart
        println("Kotlin StorageClient example passed: ${String(loaded, Charsets.UTF_8)}")
    }
}
