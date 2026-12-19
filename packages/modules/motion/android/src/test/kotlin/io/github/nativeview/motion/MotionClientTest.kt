package io.github.nativeview.motion

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DecaySpec
import io.github.nativeview.hybrid.EasingCurve
import io.github.nativeview.hybrid.MotionClient
import io.github.nativeview.hybrid.MotionDirectConstants
import io.github.nativeview.hybrid.RubberBandSpec
import io.github.nativeview.hybrid.SpringSpec
import io.github.nativeview.hybrid.StaggerFrom
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File
import kotlin.math.abs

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

private class LocalMotionWireTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            MotionDirectConstants.METHOD_EVAL_EASING -> {
                val r = WireCodec.Reader(request)
                EasingCurve.decodeWire(r)
                val t = r.readF32(); r.requireEnd()
                w.putF32(t)
                w.toByteArray()
            }
            MotionDirectConstants.METHOD_COMPUTE_STAGGER -> {
                val r = WireCodec.Reader(request)
                val count = r.readU32(); val delayMs = r.readU32(); val start = r.readU32()
                val from = StaggerFrom.decodeWire(r); r.requireEnd()
                val last = (count - 1).coerceAtLeast(0).toDouble()
                val origin = when (from) {
                    is StaggerFrom.First -> 0.0
                    is StaggerFrom.Last -> last
                    is StaggerFrom.Center -> last / 2.0
                    is StaggerFrom.Index -> from.value.toDouble().coerceAtMost(last)
                }
                w.putU32(count)
                for (i in 0 until count) {
                    w.putU32(start + kotlin.math.round(abs(i - origin) * delayMs).toInt())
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

class MotionClientTest {
    @Test
    fun motionClientWireCodecAndTaggedEnumsRoundTrip() {
        MotionClient(LocalMotionWireTransport()).use { client ->
            assertEquals(0.5f, client.evalEasing(EasingCurve.Linear, 0.5f))
            assertEquals(listOf(80, 40, 0, 40, 80), client.computeStagger(5, 40, 0, StaggerFrom.Center))
            val vis = client.evalRubberBand(RubberBandSpec(0.55f, 200f), 100f, 400f)
            assertTrue(vis > 0f && vis < 100f)
        }
    }

    @Test
    fun motionClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_MOTION_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_motion")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build motion` to run live JniNvTransport test",
        )

        MotionModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                MotionClient(tx).use { client ->
                    client.clear()
                    val spring: SpringSpec = client.springFromDurationBounce(0.5f, 0.25f)
                    client.animateSpring("x", spring, 0f, 100f, 0f)
                    val tick1 = client.tick(0.1f)
                    assertTrue(tick1.active && tick1.samples[0].value > 0f)
                    val end = client.tick(5.0f)
                    assertEquals(listOf("x"), end.completed)
                    assertEquals(listOf(80, 40, 0, 40, 80), client.computeStagger(5, 40, 0, StaggerFrom.Center))
                    assertTrue(client.decayProjectedDistance(DecaySpec(0.998f, 0.5f, 20000f), 1000f) > 400f)
                    client.clear()
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
