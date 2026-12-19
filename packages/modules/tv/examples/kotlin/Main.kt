package io.github.nativeview.tv.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FocusOutcome
import io.github.nativeview.hybrid.RemoteAction
import io.github.nativeview.hybrid.RemoteInput
import io.github.nativeview.hybrid.SpatialFocusNode
import io.github.nativeview.hybrid.SpatialRect
import io.github.nativeview.hybrid.TvClient
import io.github.nativeview.hybrid.TvDirectConstants
import io.github.nativeview.hybrid.TvOverscanInsets

private class LocalTvTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            TvDirectConstants.METHOD_REGISTER_NODES -> ByteArray(0)
            TvDirectConstants.METHOD_SET_FOCUS -> {
                w.putBool(true); w.toByteArray()
            }
            TvDirectConstants.METHOD_HANDLE_INPUT -> {
                val r = WireCodec.Reader(request)
                val inp = RemoteInput.decodeWire(r); r.requireEnd()
                val out: FocusOutcome = if (inp.action == RemoteAction.MoveRight) FocusOutcome.Moved(2) else FocusOutcome.Action(inp.action)
                out.encodeWire(w); w.toByteArray()
            }
            TvDirectConstants.METHOD_OVERSCAN_FOR_VIEWPORT -> {
                val r = WireCodec.Reader(request)
                val width = r.readF32(); val height = r.readF32(); val ratio = r.readF32(); r.requireEnd()
                TvOverscanInsets(height * ratio, width * ratio, height * ratio, width * ratio).encodeWire(w)
                w.toByteArray()
            }
            TvDirectConstants.METHOD_OVERSCAN_SAFE_RECT -> {
                val r = WireCodec.Reader(request)
                val ins = TvOverscanInsets.decodeWire(r)
                val width = r.readF32(); val height = r.readF32(); r.requireEnd()
                SpatialRect(ins.left, ins.top, width - ins.left - ins.right, height - ins.top - ins.bottom).encodeWire(w)
                w.toByteArray()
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
    NvServiceRegistry.setDefaultTransport(LocalTvTransport())
    // #region quickstart
    TvClient().use { tv ->
        tv.registerNodes(
            listOf(
                SpatialFocusNode(1, SpatialRect(0f, 0f, 200f, 120f), 0, false, false, 0, 0, 0, 0),
                SpatialFocusNode(2, SpatialRect(240f, 0f, 200f, 120f), 0, false, false, 0, 0, 0, 0),
            ),
        )
        check(tv.setFocus(1))

        val outcome = tv.handleInput(RemoteInput(RemoteAction.MoveRight, 1_000_000L, false))
        check(outcome == FocusOutcome.Moved(2))

        val insets = tv.overscanForViewport(960f, 540f, 0.05f)
        val safe = tv.overscanSafeRect(insets, 960f, 540f)
        check(safe.width == 864f && safe.height == 486f)
        // #endregion quickstart
        println("Kotlin TvClient example passed: safe=${safe.width}x${safe.height}")
    }
}
