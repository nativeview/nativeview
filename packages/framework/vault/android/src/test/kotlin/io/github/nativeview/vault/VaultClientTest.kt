package io.github.nativeview.vault

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.KdfParams
import io.github.nativeview.hybrid.KdfPreset
import io.github.nativeview.hybrid.VaultClient
import io.github.nativeview.hybrid.VaultDirectConstants
import kotlinx.coroutines.runBlocking
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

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

private class LocalVaultWireTransport : NvTransport {
    private var nextId = 1L
    private val openKeys = mutableSetOf<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != VaultDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            VaultDirectConstants.METHOD_GENERATE_KEY -> {
                val id = nextId++
                openKeys.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            VaultDirectConstants.METHOD_DESTROY_KEY -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (!openKeys.remove(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            VaultDirectConstants.METHOD_KDF_PARAMS -> {
                val r = WireCodec.Reader(request)
                val preset = KdfPreset.fromRaw(r.readU32())
                r.requireEnd()
                val params = when (preset) {
                    KdfPreset.Standard -> KdfParams(65536, 3, 1)
                    KdfPreset.Interactive -> KdfParams(16384, 2, 1)
                    KdfPreset.FastForTests -> KdfParams(256, 1, 1)
                }
                params.encodeWire(w)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class VaultClientTest {
    @Test
    fun vaultClientWireCodecAndHandleLifecycleRoundTrips() {
        VaultClient(LocalVaultWireTransport()).use { client ->
            assertEquals(KdfParams(256, 1, 1), client.kdfParams(KdfPreset.FastForTests))
            assertEquals(KdfParams(65536, 3, 1), client.kdfParams(KdfPreset.Standard))

            val key = client.generateKey()
            key.close()
            assertThrows(Exception::class.java) { key.close() }
        }
    }

    @Test
    fun vaultClientOverLiveJniNvTransportCallsRustDirectVaultEngine(): Unit = runBlocking {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_VAULT_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_vault")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build vault` to run live JniNvTransport test",
        )

        VaultModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                VaultClient(tx).use { client ->
                    assertEquals(KdfParams(256, 1, 1), client.kdfParams(KdfPreset.FastForTests))

                    val aad = "record:42".toByteArray()
                    val secret = "kotlin-vault-secret".toByteArray()

                    client.generateKey().use { key ->
                        val recovery = client.exportRecoveryKey(key)
                        assertTrue(recovery.startsWith("NVVK-"))

                        val envelope = client.sealWithKey(key, "notes", aad, secret)
                        assertArrayEquals(secret, client.openWithKey(key, "notes", aad, envelope))
                        assertThrows(Exception::class.java) {
                            client.openWithKey(key, "other", aad, envelope)
                        }

                        client.importRecoveryKey(recovery).use { imported ->
                            assertArrayEquals(secret, client.openWithKey(imported, "notes", aad, envelope))
                        }
                    }

                    val bundle = client.sealPortable(
                        "correct horse battery staple",
                        KdfPreset.FastForTests,
                        aad,
                        secret,
                    )
                    val plain = client.openPortable("correct horse battery staple", aad, bundle)
                    assertArrayEquals(secret, plain)
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
