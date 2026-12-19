package io.github.nativeview.tv

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FocusDirection
import io.github.nativeview.hybrid.FocusOutcome
import io.github.nativeview.hybrid.RemoteAction
import io.github.nativeview.hybrid.RemoteInput
import io.github.nativeview.hybrid.SpatialFocusNode
import io.github.nativeview.hybrid.SpatialRect
import io.github.nativeview.hybrid.TextInputContext
import io.github.nativeview.hybrid.TvClient
import io.github.nativeview.hybrid.TvDirectConstants
import io.github.nativeview.hybrid.TvOverscanInsets
import io.github.nativeview.hybrid.WebKeyInput
import io.github.nativeview.hybrid.WebTvPlatform
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("mac") -> "lib$stem.dylib"
        os.contains("win") -> "$stem.dll"
        else -> "lib$stem.so"
    }
}

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun makeNode(id: Int, x: Float, y: Float, groupId: Int = 0) = SpatialFocusNode(
    id = id,
    rect = SpatialRect(x, y, 200f, 120f),
    groupId = groupId,
    disabled = false,
    trapsFocus = false,
    nextUp = 0,
    nextDown = 0,
    nextLeft = 0,
    nextRight = 0,
)

private class LocalTvWireTransport : NvTransport {
    private var focused: Int? = null
    private val nodes = mutableListOf<SpatialFocusNode>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            TvDirectConstants.METHOD_REGISTER_NODES -> {
                val r = WireCodec.Reader(request)
                val n = r.readU32()
                repeat(n) { nodes.add(SpatialFocusNode.decodeWire(r)) }
                r.requireEnd()
                ByteArray(0)
            }
            TvDirectConstants.METHOD_SET_FOCUS -> {
                val r = WireCodec.Reader(request)
                val id = r.readU32(); r.requireEnd()
                val ok = nodes.any { it.id == id }
                if (ok) focused = id
                w.putBool(ok)
                w.toByteArray()
            }
            TvDirectConstants.METHOD_HANDLE_INPUT -> {
                val r = WireCodec.Reader(request)
                val inp = RemoteInput.decodeWire(r)
                r.requireEnd()
                val out: FocusOutcome = when (inp.action) {
                    RemoteAction.MoveRight -> {
                        val next = nodes.firstOrNull { it.id != focused && it.rect.x > 0f }
                        if (next != null) { focused = next.id; FocusOutcome.Moved(next.id) } else FocusOutcome.Blocked
                    }
                    else -> FocusOutcome.Action(inp.action)
                }
                out.encodeWire(w)
                w.toByteArray()
            }
            TvDirectConstants.METHOD_OVERSCAN_FOR_VIEWPORT -> {
                val r = WireCodec.Reader(request)
                val width = r.readF32(); val height = r.readF32(); val ratio = r.readF32()
                r.requireEnd()
                TvOverscanInsets(height * ratio, width * ratio, height * ratio, width * ratio).encodeWire(w)
                w.toByteArray()
            }
            TvDirectConstants.METHOD_CLEAR -> {
                nodes.clear(); focused = null
                ByteArray(0)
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

class TvClientTest {
    @Test
    fun tvClientWireCodecAndTaggedFocusOutcomeRoundTrip() {
        TvClient(LocalTvWireTransport()).use { client ->
            client.registerNodes(listOf(makeNode(1, 0f, 0f), makeNode(2, 240f, 0f)))
            assertTrue(client.setFocus(1))
            assertEquals(
                FocusOutcome.Moved(2),
                client.handleInput(RemoteInput(RemoteAction.MoveRight, 1_000_000L, false)),
            )
            assertEquals(
                FocusOutcome.Action(RemoteAction.Select),
                client.handleInput(RemoteInput(RemoteAction.Select, 1_100_000L, false)),
            )
            val insets = client.overscanForViewport(960f, 540f, 0.05f)
            assertEquals(48f, insets.left)
            assertEquals(27f, insets.top)
            client.clear()
        }
    }

    @Test
    fun tvClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_TV_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_tv")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build tv` to run live JniNvTransport test",
        )

        TvModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 960f, 540f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                TvClient(tx).use { client ->
                    client.clear()
                    client.registerNodes(listOf(makeNode(1, 0f, 0f, 10), makeNode(2, 240f, 0f, 20)))
                    assertTrue(client.setFocus(1))
                    assertEquals(
                        FocusOutcome.Moved(2),
                        client.handleInput(RemoteInput(RemoteAction.MoveRight, 1_000_000L, false)),
                    )
                    assertEquals(
                        FocusOutcome.Throttled,
                        client.handleInput(RemoteInput(RemoteAction.MoveRight, 1_005_000L, true)),
                    )
                    assertEquals(
                        FocusOutcome.Blocked,
                        client.handleInput(RemoteInput(RemoteAction.MoveRight, 2_000_000L, false)),
                    )
                    assertEquals(1, client.moveFocus(FocusDirection.Left))
                    assertEquals(
                        RemoteAction.Back,
                        client.mapWebTvKey(
                            WebTvPlatform.Tizen,
                            WebKeyInput("Unidentified", "", 10009, false, false, TextInputContext.None),
                        ),
                    )
                    client.clear()
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
