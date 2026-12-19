package io.github.nativeview.assets

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AssetPayload
import io.github.nativeview.hybrid.AssetSourceConfig
import io.github.nativeview.hybrid.AssetsClient
import io.github.nativeview.hybrid.AssetsDirectConstants
import kotlinx.coroutines.runBlocking
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File
import java.nio.file.Files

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

private class LocalAssetsWireTransport : NvTransport {
    private var nextId = 1L
    private val openSources = mutableSetOf<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != AssetsDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            AssetsDirectConstants.METHOD_OPEN_SOURCE -> {
                val id = nextId++
                openSources.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            AssetsDirectConstants.METHOD_CLOSE_SOURCE -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (!openSources.remove(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            AssetsDirectConstants.METHOD_VALIDATE_REL_PATH -> {
                val path = String(request, Charsets.UTF_8)
                if (path.contains("..")) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "traversal")
                }
                ByteArray(0)
            }
            AssetsDirectConstants.METHOD_ASSET_WEB_URL -> {
                val r = WireCodec.Reader(request)
                val uri = r.readStr()
                val base = if (r.readBool()) r.readStr() else "assets/"
                r.requireEnd()
                if (!uri.startsWith("asset://")) {
                    byteArrayOf(0)
                } else {
                    byteArrayOf(1) + (base + uri.removePrefix("asset://").replace(" ", "%20")).toByteArray()
                }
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
        val w = WireCodec.Writer()
        AssetPayload("hello-async".toByteArray(), "text/plain").encodeWire(w)
        onComplete.onComplete(0, w.toByteArray())
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class AssetsClientTest {
    @Test
    fun assetsClientWireCodecAndHandleLifecycleRoundTrips(): Unit = runBlocking {
        AssetsClient(LocalAssetsWireTransport()).use { client ->
            client.validateRelPath("icons/logo.png")
            assertThrows(Exception::class.java) { client.validateRelPath("../secret.txt") }
            assertEquals("assets/icons/a%20b.png", client.assetWebUrl("asset://icons/a b.png", null))
            assertNull(client.assetWebUrl("https://example.com/a.png", null))

            val src = client.openSource(AssetSourceConfig())
            val asyncPayload = client.loadAsync(src, "asset://icons/hello.txt", 0)
            assertEquals("hello-async", String(asyncPayload.bytes))
            src.close()
            assertThrows(Exception::class.java) { src.close() }
            Unit
        }
    }

    @Test
    fun assetsClientOverLiveJniNvTransportCallsRustDirectAssetsEngine(): Unit = runBlocking {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_ASSETS_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_assets")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build assets` to run live JniNvTransport test",
        )

        AssetsModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        val tmpDir = Files.createTempDirectory("nv_assets_kt_client").toFile()
        try {
            val iconsDir = File(tmpDir, "icons")
            iconsDir.mkdirs()
            File(iconsDir, "hello.txt").writeText("hello-assets-kotlin")

            JniNvTransport(handle).use { tx ->
                AssetsClient(tx).use { client ->
                    client.validateRelPath("icons/hello.txt")
                    assertEquals("assets/icons/a%20b.png", client.assetWebUrl("asset://icons/a b.png", null))

                    client.openSource(AssetSourceConfig(rootDir = tmpDir.path, maxAssetBytes = 1024)).use { src ->
                        val loaded = client.load(src, "asset://icons/hello.txt", 0)
                        assertEquals("text/plain", loaded.mimeHint)
                        assertEquals("hello-assets-kotlin", String(loaded.bytes))

                        val asyncLoaded = client.loadAsync(src, "asset://icons/hello.txt", 0)
                        assertEquals("hello-assets-kotlin", String(asyncLoaded.bytes))
                    }
                }
            }
        } finally {
            tmpDir.deleteRecursively()
            NativeRuntime.destroy(handle)
        }
    }
}
