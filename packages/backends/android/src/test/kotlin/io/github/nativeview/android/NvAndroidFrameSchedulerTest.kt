package io.github.nativeview.android

import android.os.Handler
import android.os.Looper
import android.view.View
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.time.Duration

/** Robolectric behavioral tests for Android's Choreographer + Handler [NvAndroidFrameScheduler]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvAndroidFrameSchedulerTest {
    @Test
    fun routesNextFrameAfterMsAndIdleCancel() {
        val main = Handler(Looper.getMainLooper())
        val scheduler = NvAndroidFrameScheduler(main)
        var runs = 0
        val tick = Runnable { runs++ }

        // AFTER_MS fires after its delay when not cancelled.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 50, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20))
        assertEquals(0, runs)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(40))
        assertEquals(1, runs)

        // IDLE cancels a pending AFTER_MS callback before it fires.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 50, scheduler, tick)
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        assertEquals(1, runs)

        // NEXT_FRAME posts a Choreographer frame callback that actually fires on the next frame.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertEquals(2, runs)

        // IDLE cancels a pending NEXT_FRAME Choreographer callback before it fires.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertEquals(2, runs)
    }

    @Test
    fun detachCancelsPendingTicks() {
        var cancelCalls = 0
        val backend = object : NvAndroidViewSurface.SurfaceBackend {
            override fun setFrameListener(listener: NvAndroidViewSurface.SurfaceBackend.FrameListener?) {}
            override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {}
            override fun attachApp(libraryPath: String?, carryState: Boolean): Int = NvRuntimeAbi.STATUS_OK
            override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int = NvRuntimeAbi.STATUS_OK
            override fun detachApp(): Int = NvRuntimeAbi.STATUS_OK
            override fun pair(uri: String?, token: String?): Int = NvRuntimeAbi.STATUS_OK
            override fun unpair(): Int = NvRuntimeAbi.STATUS_OK
            override fun isPaired(): Boolean = false
            override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NvRuntimeAbi.STATUS_OK
            override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = NvRuntimeAbi.STATUS_OK
            override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun drainEmittedEvents(): ByteArray? = null
            override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int, out: FloatArray?): Int = NvRuntimeAbi.STATUS_UNSUPPORTED
            override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int): SurfaceMeasure? = null
            override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
            override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun render(): Boolean = false
            override fun cancelPendingTicks() { cancelCalls++ }
            override fun lastError(): String = ""
            override fun runtimeSurface(): RuntimeSurface? = null
            override fun send(writer: FrameHost.EventWriter?): Int = NvRuntimeAbi.STATUS_OK
            override fun dispatchesSynchronously(): Boolean = true
            override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
            override fun pressHit(x: Float, y: Float): Long = 0L
            override fun focusTraverse(cur: Int, dir: Int, flags: Int, outTarget: IntArray?, outFlags: IntArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun resource(id: Int): ByteBuffer? = null
            override fun resourceKind(): Key64 = Key64.of(0L)
            override fun close() {}
        }
        val surface = NvAndroidViewSurface(RuntimeEnvironment.getApplication(), 1, backend)
        surface.onDetachedFromWindow()
        assertEquals(1, cancelCalls)
    }

    @Test
    fun adpfHintBurstLifecycleReportsWorkAndTearsDownOnIdle() {
        val main = Handler(Looper.getMainLooper())
        val burstTransitions = mutableListOf<Boolean>()
        val reportedWorkNs = mutableListOf<Long>()
        val spy = object : NvAndroidFrameScheduler.FrameHintBridge {
            override fun setBurstActive(highRate: Boolean, targetFrameNanos: Long) {
                burstTransitions.add(highRate)
            }
            override fun reportWorkDurationNanos(actualWorkNanos: Long) {
                reportedWorkNs.add(actualWorkNanos)
            }
        }
        val scheduler = NvAndroidFrameScheduler(main, spy)

        // Multi-frame NEXT_FRAME burst: 3 frames keep hint session open with zero churn,
        // report positive work duration for every frame, then tear down immediately on idle.
        var frames = 0
        lateinit var tick: Runnable
        tick = Runnable {
            frames++
            if (frames < 3) {
                RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
            } else {
                RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, scheduler, tick)
            }
        }
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
        assertEquals(listOf(true), burstTransitions)

        repeat(4) { shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20)) }
        assertEquals(3, frames)
        assertEquals(3, reportedWorkNs.size)
        assertTrue(reportedWorkNs.all { it >= 1L })
        assertEquals(listOf(true, false), burstTransitions)

        // NEXT_FRAME cancelled by AFTER_MS immediately tears down the burst session.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
        assertEquals(listOf(true, false, true), burstTransitions)
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 50, scheduler, Runnable {})
        assertEquals(listOf(true, false, true, false), burstTransitions)
    }

    @Test
    fun refreshRateBudgetAndContextBoundSchedulerOnSdk34() {
        assertEquals(16_666_666L, NvAndroidFrameScheduler.targetFrameNanosForRefreshRate(60f))
        assertEquals(8_333_333L, NvAndroidFrameScheduler.targetFrameNanosForRefreshRate(120f))
        assertEquals(NvAndroidFrameScheduler.DEFAULT_FRAME_BUDGET_NANOS, NvAndroidFrameScheduler.targetFrameNanosForRefreshRate(0f))
        assertEquals(NvAndroidFrameScheduler.DEFAULT_FRAME_BUDGET_NANOS, NvAndroidFrameScheduler.targetFrameNanosForRefreshRate(Float.NaN))
        assertEquals(1_000_000L, NvAndroidFrameScheduler.targetFrameNanosForRefreshRate(2000f))

        val app = RuntimeEnvironment.getApplication()
        val main = Handler(Looper.getMainLooper())
        val scheduler = NvAndroidFrameScheduler(main, app)
        scheduler.attachFrameRateTarget(View(app))
        var ran = 0
        scheduler.postNextFrame { ran++ }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertEquals(1, ran)
        scheduler.cancel()
    }
}
