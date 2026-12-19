package io.github.nativeview.icons

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.IconIdParts
import io.github.nativeview.hybrid.IconPackBuildInput
import io.github.nativeview.hybrid.IconPackInfo
import io.github.nativeview.hybrid.IconSourceEntry
import io.github.nativeview.hybrid.IconsClient
import io.github.nativeview.hybrid.IconsDirectConstants
import io.github.nativeview.hybrid.MemoryPressure
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private const val SEARCH_SVG =
    """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"""
private const val ARROW_SVG =
    """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"""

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

private class LocalIconsWireTransport : NvTransport {
    private var nextId = 1L
    private val openRegs = mutableSetOf<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != IconsDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            IconsDirectConstants.METHOD_CREATE_REGISTRY -> {
                val id = nextId++
                openRegs.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_DESTROY_REGISTRY -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (!openRegs.remove(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            IconsDirectConstants.METHOD_IS_DIRECTIONAL_NAME -> {
                val name = String(request, Charsets.UTF_8)
                w.putBool(name.endsWith("-right") || name.endsWith("-left"))
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_SPLIT_ID -> {
                val full = String(request, Charsets.UTF_8)
                val idx = full.indexOf(':')
                if (idx <= 0 || idx == full.length - 1) {
                    w.putBool(false)
                } else {
                    w.putBool(true)
                    IconIdParts(full.substring(0, idx), full.substring(idx + 1)).encodeWire(w)
                }
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_INSPECT_PACK -> {
                IconPackInfo("lucide", "ISC", "Lucide", "0.460.0", 2, true).encodeWire(w)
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
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class IconsClientTest {
    @Test
    fun iconsClientWireCodecAndHandleLifecycleRoundTrips() {
        IconsClient(LocalIconsWireTransport()).use { client ->
            assertTrue(client.isDirectionalName("arrow-right"))
            assertFalse(client.isDirectionalName("search"))
            assertEquals(IconIdParts("lucide", "search"), client.splitId("lucide:search"))
            assertNull(client.splitId("invalid"))

            val reg = client.createRegistry()
            reg.close()
            assertThrows(Exception::class.java) { reg.close() }
        }
    }

    @Test
    fun iconsClientOverLiveJniNvTransportCallsRustDirectIconsEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_ICONS_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_icons")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build icons` to run live JniNvTransport test",
        )

        IconsModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                IconsClient(tx).use { client ->
                    val pack = client.buildPack(
                        IconPackBuildInput(
                            prefix = "lucide",
                            licenseSpdx = "ISC",
                            author = "Lucide Contributors",
                            version = "0.460.0",
                            includeNames = true,
                            icons = listOf(
                                IconSourceEntry("search", SEARCH_SVG, 0),
                                IconSourceEntry("arrow-right", ARROW_SVG, 1),
                            ),
                        ),
                    )
                    assertTrue(pack.size > 56)

                    val info = client.inspectPack(pack)
                    assertEquals("lucide", info.prefix)
                    assertEquals(2, info.iconCount)
                    assertTrue(info.hasNames)

                    client.createRegistry().use { reg ->
                        client.mountPack(reg, pack)
                        assertEquals(listOf("arrow-right", "search"), client.listPackNames(reg, "lucide").sorted())
                        assertEquals(listOf("search"), client.suggest(reg, "lucide", "serch", 3))

                        val resolved = client.resolve(reg, "lucide:arrow-right", 24f, 24f, 0x38BDF8FF.toInt())
                        assertNotNull(resolved)
                        assertTrue(resolved!!.mirrorRtl)
                        assertTrue(resolved.svgWords.isNotEmpty())
                        assertTrue(resolved.inlineSvg.contains("#38bdf8"))

                        assertNull(client.resolve(reg, "lucide:missing", 24f, 24f, null))
                        assertEquals(0, client.trimMemory(reg, MemoryPressure.Moderate))
                        assertEquals(1, client.trimMemory(reg, MemoryPressure.Critical))
                    }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
