package io.github.nativeview.motion.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.EasingCurve
import io.github.nativeview.hybrid.MotionClient
import io.github.nativeview.hybrid.MotionDirectConstants
import io.github.nativeview.hybrid.RubberBandSpec
import io.github.nativeview.hybrid.SpringSpec
import io.github.nativeview.hybrid.StaggerFrom
import kotlin.math.abs

private class LocalMotionTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            MotionDirectConstants.METHOD_SPRING_FROM_DURATION_BOUNCE -> {
                SpringSpec(157.91f, 18.85f, 1.0f, 0.01f, 0.01f).encodeWire(w)
                w.toByteArray()
            }
            MotionDirectConstants.METHOD_EVAL_EASING -> {
                val r = WireCodec.Reader(request)
                EasingCurve.decodeWire(r)
                val t = r.readF32(); r.requireEnd()
                w.putF32(t)
                w.toByteArray()
            }
            MotionDirectConstants.METHOD_COMPUTE_STAGGER -> {
                val r = WireCodec.Reader(request)
                val count = r.readU32(); val delay = r.readU32(); val start = r.readU32()
                StaggerFrom.decodeWire(r); r.requireEnd()
                val origin = (count - 1).coerceAtLeast(0) / 2.0
                w.putU32(count)
                for (i in 0 until count) {
                    w.putU32(start + kotlin.math.round(abs(i - origin) * delay).toInt())
                }
                w.toByteArray()
            }
            MotionDirectConstants.METHOD_EVAL_RUBBER_BAND -> {
                val r = WireCodec.Reader(request)
                val rb = RubberBandSpec.decodeWire(r)
                val raw = r.readF32(); val vp = r.readF32(); r.requireEnd()
                val d = maxOf(vp, rb.minViewport)
                val cAbs = rb.c * abs(raw)
                val mag = (cAbs * d) / (d + cAbs)
                w.putF32(if (raw < 0f) -mag else mag)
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
    NvServiceRegistry.setDefaultTransport(LocalMotionTransport())
    // #region quickstart
    MotionClient().use { motion ->
        val spring = motion.springFromDurationBounce(0.5f, 0.25f)
        check(spring.stiffness > 0f)

        val eased = motion.evalEasing(EasingCurve.EaseInOut, 0.5f)
        check(abs(eased - 0.5f) < 1e-3f)

        val delays = motion.computeStagger(5, 40, 0, StaggerFrom.Center)
        check(delays == listOf(80, 40, 0, 40, 80))

        val resisted = motion.evalRubberBand(RubberBandSpec(0.55f, 200f), 100f, 400f)
        check(resisted > 0f && resisted < 100f)
        // #endregion quickstart
        println("Kotlin MotionClient example passed: resisted=$resisted")
    }
}
