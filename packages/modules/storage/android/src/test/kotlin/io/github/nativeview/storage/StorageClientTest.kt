package io.github.nativeview.storage

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.StorageClient
import io.github.nativeview.hybrid.StorageDirectConstants
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

internal object StorageRuntimeBridge {
    @JvmStatic external fun nativeRegister(regOpsPtr: Long, regBridgePtr: Long): Long
    @JvmStatic external fun nativeUnregister(unregOpsPtr: Long, handle: Long)
}

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

/**
 * In-memory wire-level [NvTransport] implementing the Storage wire contract (`0x0018`) to test
 * generated [StorageClient] encoding, decoding, Result wrappers, and error propagation.
 */
private class MemoryStorageTransport : NvTransport {
    private val namespaces = HashMap<String, HashMap<String, ByteArray>>()
    var calls: Int = 0

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != StorageDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        calls += 1
        val r = WireCodec.Reader(request)
        val ns = r.readStr()
        val key = r.readBytes()
        if (ns.isEmpty() || ns.contains("..") || key.isEmpty()) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid arg")
        }
        val keyHex = key.joinToString("") { "%02x".format(it) }
        return when (methodId) {
            StorageDirectConstants.METHOD_GET -> {
                r.requireEnd()
                val found = namespaces[ns]?.get(keyHex) ?: return byteArrayOf(0)
                ByteArray(1 + found.size).also {
                    it[0] = 1
                    System.arraycopy(found, 0, it, 1, found.size)
                }
            }
            StorageDirectConstants.METHOD_PUT -> {
                val value = r.readBytes()
                r.requireEnd()
                namespaces.getOrPut(ns) { HashMap() }[keyHex] = value.copyOf()
                ByteArray(0)
            }
            StorageDirectConstants.METHOD_DELETE -> {
                r.requireEnd()
                val existed = namespaces[ns]?.remove(keyHex) != null
                WireCodec.Writer().apply { putBool(existed) }.toByteArray()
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
        try {
            onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), ByteArray(0))
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class StorageClientTest {
    @Test
    fun storageClientRoundTripsBinaryPayloadsNamespacesAndResultApi() {
        val tx = MemoryStorageTransport()
        StorageClient(tx).use { client ->
            val key = "theme:binary".toByteArray(Charsets.UTF_8)
            val value = byteArrayOf(0x00, 0x01, 0x7F, 0x80.toByte(), 0xFE.toByte(), 0xFF.toByte())

            assertNull(client.get("prefs", key))
            assertFalse(client.delete("prefs", key))

            client.put("prefs", key, value)
            assertArrayEquals(value, client.get("prefs", key))
            assertNull(client.get("other", key))

            val getRes = client.getResult("prefs", key)
            assertTrue(getRes.isSuccess)
            assertArrayEquals(value, getRes.getOrThrow())

            val badRes = client.putResult("prefs", ByteArray(0), value)
            assertTrue(badRes.isFailure)
            val err = badRes.exceptionOrNull() as WireCodec.DirectException
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, err.statusCode())

            assertTrue(client.delete("prefs", key))
            assertFalse(client.delete("prefs", key))
            assertNull(client.get("prefs", key))
        }
        assertTrue(tx.calls >= 8)
    }

    @Test
    fun storageClientOverLiveJniNvTransportCallsRustDirectStorageEngine() {
        val repo = findRepoRoot()
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val storagePath = System.getenv("NV_STORAGE_DYLIB")
            ?: repo?.let { File(it, "packages/modules/storage/example/cxx/ffi/target/debug/${dylibName("nv_storage_cxx_example")}").path }
        assumeTrue(
            "Set NV_ANDROID_SHELL_LIB and build storage/example/cxx/ffi to run live JniNvTransport test",
            !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !storagePath.isNullOrEmpty() && File(storagePath).isFile,
        )

        System.load(jniPath!!)
        System.load(storagePath!!)

        val regOps = NativeRuntime.registerHostOpsPtr()
        val unregOps = NativeRuntime.unregisterHostOpsPtr()
        val regBridge = NativeRuntime.registerWireBridgePtr()
        assertTrue(regOps != 0L && unregOps != 0L && regBridge != 0L)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue("NativeRuntime.create failed", handle != 0L)
        val svc = StorageRuntimeBridge.nativeRegister(regOps, regBridge)
        assertTrue("StorageRuntimeBridge.nativeRegister failed", svc != 0L)

        try {
            JniNvTransport(handle).use { tx ->
                StorageClient(tx).use { client ->
                    val key = "kotlin_jni_router_key".toByteArray(Charsets.UTF_8)
                    val value = byteArrayOf(0x00, 0xCA.toByte(), 0xFE.toByte(), 0xBA.toByte(), 0xBE.toByte(), 0x42)

                    assertNull(client.get("kotlin_ns", key))
                    client.put("kotlin_ns", key, value)
                    assertArrayEquals(value, client.get("kotlin_ns", key))
                    assertNull(client.get("other_ns", key))

                    val bad = client.putResult("../escape", key, value)
                    assertTrue(bad.isFailure)
                    val err = bad.exceptionOrNull() as WireCodec.DirectException
                    assertEquals(WireCodec.ModStatus.INVALID_ARG.code, err.statusCode())

                    assertTrue(client.delete("kotlin_ns", key))
                    assertFalse(client.delete("kotlin_ns", key))
                    assertNull(client.get("kotlin_ns", key))
                }
            }
        } finally {
            StorageRuntimeBridge.nativeUnregister(unregOps, svc)
            NativeRuntime.destroy(handle)
        }
    }
}
