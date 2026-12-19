package io.github.nativeview.mediafit.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.Framing
import io.github.nativeview.hybrid.ImageFit
import io.github.nativeview.hybrid.ImagePlacement
import io.github.nativeview.hybrid.ImageSampling
import io.github.nativeview.hybrid.MediaFitClient
import io.github.nativeview.hybrid.MediaFitDirectConstants
import io.github.nativeview.hybrid.ObjectPosition
import io.github.nativeview.hybrid.ResolvedSampling
import io.github.nativeview.hybrid.ScaledDimensions
import io.github.nativeview.hybrid.ViewBox

/**
 * Minimal wire [NvTransport] so this example runs standalone on desktop JVM.
 * In a NativeView app, load `MediaFitModule` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalMediaFitTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            MediaFitDirectConstants.METHOD_COMPUTE_PLACEMENT -> {
                val r = WireCodec.Reader(request)
                val dx = r.readF32(); val dy = r.readF32(); val dw = r.readF32(); val dh = r.readF32()
                val iw = r.readF32(); val ih = r.readF32()
                val framing = Framing.decodeWire(r)
                r.requireEnd()
                val scale = maxOf(dw / iw, dh / ih)
                val fw = iw * scale; val fh = ih * scale
                val ix = dx + (dw - fw) * framing.position.x
                val iy = dy + (dh - fh) * framing.position.y
                w.putBool(true)
                ImagePlacement(
                    srcX = (dx - ix) / scale, srcY = (dy - iy) / scale,
                    srcW = dw / scale, srcH = dh / scale,
                    dstX = dx, dstY = dy, dstW = dw, dstH = dh,
                    imageX = ix, imageY = iy, imageW = fw, imageH = fh,
                ).encodeWire(w)
                w.toByteArray()
            }
            MediaFitDirectConstants.METHOD_COMPUTE_SCALED_DIMENSIONS -> {
                val r = WireCodec.Reader(request)
                val nw = r.readU32(); val nh = r.readU32(); val maxEdge = r.readU32()
                r.requireEnd()
                val dstH = ((nh.toLong() * maxEdge + nw / 2) / nw).toInt().coerceAtLeast(1)
                ScaledDimensions(maxEdge, dstH).encodeWire(w)
                w.toByteArray()
            }
            MediaFitDirectConstants.METHOD_RESOLVE_SAMPLING_MODE -> {
                val r = WireCodec.Reader(request)
                r.readU32(); val isExact = r.readBool(); val isMinifying = r.readBool()
                r.requireEnd()
                val out = if (isExact) ResolvedSampling.Nearest else if (isMinifying) ResolvedSampling.Trilinear else ResolvedSampling.Linear
                w.putU32(out.rawValue)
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
    NvServiceRegistry.setDefaultTransport(LocalMediaFitTransport())
    // #region quickstart
    MediaFitClient().use { mediaFit ->
        val framing = Framing(
            fit = ImageFit.Cover,
            position = ObjectPosition(0.5f, 0.5f),
            viewBox = ViewBox(0.0f, 0.0f, 1.0f, 1.0f),
        )
        val placement = mediaFit.computePlacement(0f, 0f, 100f, 100f, 200f, 100f, framing)
        check(placement != null && placement.srcX == 50f && placement.srcW == 100f)

        val scaled = mediaFit.computeScaledDimensions(4000, 2000, 512)
        check(scaled == ScaledDimensions(512, 256))

        val sampling = mediaFit.resolveSamplingMode(
            ImageSampling.Auto, isExact = false, isMinifying = true,
        )
        check(sampling == ResolvedSampling.Trilinear)
        // #endregion quickstart
        println("Kotlin MediaFitClient example passed: ${scaled.width}x${scaled.height}")
    }
}
