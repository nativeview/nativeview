package io.github.nativeview.android

import android.content.ComponentCallbacks2
import android.content.ContextWrapper
import android.os.Looper
import android.widget.FrameLayout
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.IdlePreallocPlanner.Kind
import io.github.nativeview.host.IdlePreallocPlanner.PreallocBudget
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Robolectric unit tests for Android idle-time native view preallocation & trim/destroy draining. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvViewPreallocTest : RendererTestBase() {
    private class MinimalSurfaceBackend : NvAndroidViewSurface.SurfaceBackend {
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
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int, out: FloatArray): Int =
            NvRuntimeAbi.STATUS_UNSUPPORTED
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun render(): Boolean = true
        override fun lastError(): String = ""
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun send(writer: FrameHost.EventWriter?): Int = NvRuntimeAbi.STATUS_OK
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
        override fun close() {}
    }

    @Test
    fun idleSlicesFillUpToBudgetAndReconcilerReusesWithZeroMisses() {
        val pool = renderer.prealloc()
        pool.drain()
        assertEquals(0, pool.totalPooled())

        var slices = 0
        while (pool.planner().needsPrealloc() && slices < 64) {
            val allocated = pool.runIdleSlice()
            assertTrue("slice cap respected", allocated in 1..2)
            slices++
        }
        assertEquals(36, pool.totalPooled())
        assertEquals(16, pool.pooledCount(Kind.CONTAINER))
        assertEquals(16, pool.pooledCount(Kind.TEXT))
        assertEquals(4, pool.pooledCount(Kind.SCROLL))
        assertEquals(0, pool.runIdleSlice())

        // Standard scene: 3 containers (2, 4, 8) + 1 scroll content box + 3 texts (3, 5, 7) + 1 vertical scroll (6).
        pool.resetStats()
        val s = scene(frameId = 1L)
        apply(s)
        assertEquals("all mounted views served from prealloc pool", 0, pool.poolMisses())
        assertEquals("4 containers + 3 texts + 1 scroll acquired", 8, pool.poolHits())
        assertEquals(28, pool.totalPooled())
        assertNotNull(view(s, 2))
        assertNotNull(view(s, 3))
        assertNotNull(view(s, 6))
    }

    @Test
    fun tightFrameSlackPreventsJankDuringActiveBursts() {
        var nowNs = 1_000_000_000L
        val pool = NvBoxViews.PreallocPool(
            context,
            PreallocBudget(4, 4, 2, 3_000_000L, 2),
            { nowNs },
        )
        pool.setFrameBudgetNs(16_666_666L)
        pool.onFrameStart()
        // Frame work already consumed 14ms -> 2.67ms remaining < 3ms minIdleSlackNs -> allocates 0.
        nowNs += 14_000_000L
        assertEquals(0, pool.runIdleSlice())
        assertEquals(0, pool.totalPooled())

        // Once frame window passes into genuine idle, preallocation runs cleanly.
        nowNs += 10_000_000L
        assertEquals(2, pool.runIdleSlice())
        assertEquals(2, pool.totalPooled())
        pool.destroy()
    }

    @Test
    fun onTrimMemoryDrainsAndPausesAcrossLowHiddenAndBackgroundLevels() {
        val trimLevels = intArrayOf(
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW,
            ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN,
            ComponentCallbacks2.TRIM_MEMORY_BACKGROUND,
        )
        val app = RuntimeEnvironment.getApplication()
        for (level in trimLevels) {
            val surface = NvAndroidViewSurface(app, 10, MinimalSurfaceBackend())
            val pool = surface.renderer().prealloc()
            assertTrue(pool.runIdleSlice() > 0)
            assertTrue(pool.totalPooled() > 0)

            assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(level))
            assertEquals("trim level $level drains pool", 0, pool.totalPooled())
            assertFalse("trim level $level unregisters IdleHandler", pool.isIdleRegistered())
            assertTrue("trim level $level pauses planner", pool.planner().isPaused())
            assertEquals("paused pool skips idle prealloc", 0, pool.runIdleSlice())

            pool.resumeAfterMemoryPressure()
            assertTrue(pool.runIdleSlice() > 0)
            surface.destroy()
        }
    }

    @Test
    fun destroyAndDetachDrainPoolUnregisterIdleHandlerAndDropContextRef() {
        val scopedCtx = ContextWrapper(RuntimeEnvironment.getApplication())
        val surface = NvAndroidViewSurface(scopedCtx, 42, MinimalSurfaceBackend())
        val pool = surface.renderer().prealloc()

        // Pump main looper idle pass so MessageQueue.IdleHandler runs at least one slice.
        shadowOf(Looper.getMainLooper()).idle()
        if (pool.totalPooled() == 0) {
            pool.runIdleSlice()
        }
        assertTrue(pool.totalPooled() > 0)
        assertTrue(pool.hasContext())

        // Detach drains pooled views and unregisters IdleHandler.
        surface.onDetachedFromWindow()
        assertEquals(0, pool.totalPooled())
        assertFalse(pool.isIdleRegistered())

        // Re-schedule, populate, then destroy(): drains pool, unregisters handler, nulls Context ref.
        pool.scheduleIfNeeded()
        assertTrue(pool.runIdleSlice() > 0)
        surface.destroy()
        assertEquals(0, pool.totalPooled())
        assertFalse(pool.isIdleRegistered())
        assertFalse("destroy releases Context reference", pool.hasContext())
        assertEquals(0, pool.runIdleSlice())
    }
}
