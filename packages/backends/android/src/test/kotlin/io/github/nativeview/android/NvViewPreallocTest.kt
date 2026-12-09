package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.app.Activity
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.ContextWrapper
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import android.view.View
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.IdlePreallocPlanner.Kind
import io.github.nativeview.host.IdlePreallocPlanner.PreallocBudget
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.host.generated.NvViewPreallocPolicy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/** Robolectric unit tests for Android idle-time native view preallocation & lifecycle safety. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvViewPreallocTest : RendererTestBase() {
    private open class MinimalSurfaceBackend : NvAndroidViewSurface.SurfaceBackend {
        var listener: NvAndroidViewSurface.SurfaceBackend.FrameListener? = null
        override fun setFrameListener(listener: NvAndroidViewSurface.SurfaceBackend.FrameListener?) { this.listener = listener }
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
    fun idleSlicesFillUpToPolicyBudgetAndFirstFrameEpochChangePreservesPool() {
        val maxContainers = NvViewPreallocPolicy.PREALLOC_MAX_CONTAINERS
        val maxTexts = NvViewPreallocPolicy.PREALLOC_MAX_TEXTS
        val maxScrolls = NvViewPreallocPolicy.PREALLOC_MAX_SCROLLS
        val maxSlice = NvViewPreallocPolicy.PREALLOC_MAX_ITEMS_PER_SLICE
        val expectedTotal = maxContainers + maxTexts + maxScrolls

        val pool = renderer.prealloc()
        pool.drain()
        assertEquals(0, pool.totalPooled())

        var slices = 0
        while (pool.planner().needsPrealloc() && slices < 64) {
            val allocated = pool.runIdleSlice()
            assertTrue("slice cap respected", allocated in 1..maxSlice)
            slices++
        }
        assertEquals(expectedTotal, pool.totalPooled())
        assertEquals(maxContainers, pool.pooledCount(Kind.CONTAINER))
        assertEquals(maxTexts, pool.pooledCount(Kind.TEXT))
        assertEquals(maxScrolls, pool.pooledCount(Kind.SCROLL))
        assertEquals(0, pool.runIdleSlice())

        // First-frame scene with epoch = 1 triggers clear() before applyAll(); pristine pool MUST survive!
        // Scene: 3 containers (2, 4, 8) + 1 scroll content box + 3 texts (3, 5, 7) + 1 vertical scroll (6),
        // plus ownText on parent container 2 via nv.text to exercise NvViewStyle.syncOwnText pooling.
        pool.resetStats()
        val s = scene(frameId = 1L, epoch = 1)
        val textTable = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(textTable, 2, NvTables.Text.TEXT, "Own box text")
        apply(s)
        assertEquals("epoch change must not wipe prealloc pool", 0, pool.poolMisses())
        assertEquals("4 containers + 4 texts (incl. ownText) + 1 scroll acquired", 9, pool.poolHits())
        assertEquals(expectedTotal - 9, pool.totalPooled())
        assertNotNull(view(s, 2))
        assertNotNull(view(s, 3))
        assertNotNull(view(s, 6))
    }

    @Test
    fun tightFrameSlackOverrunCooldownAnd120HzBudgetPreventJank() {
        var nowNs = 1_000_000_000L
        val minSlack = NvViewPreallocPolicy.PREALLOC_MIN_IDLE_SLACK_NS
        val maxSlice = NvViewPreallocPolicy.PREALLOC_MAX_ITEMS_PER_SLICE
        val pool = NvViewPreallocPool(
            context,
            PreallocBudget(4, 4, 2, minSlack, maxSlice),
            { nowNs },
        )

        // 1. 60 Hz tight slack (non-overrun frame leaving < minIdleSlackNs).
        pool.setFrameBudgetNs(16_666_666L)
        pool.onFrameStart()
        nowNs += 14_000_000L
        pool.onFrameEnd()
        assertEquals(0, pool.runIdleSlice())
        assertEquals(0, pool.totalPooled())

        // 2. Overrun frame (20ms > 16.67ms budget): immediately after frame end, cooldown blocks allocation!
        nowNs += 20_000_000L
        pool.onFrameStart()
        nowNs += 20_000_000L
        pool.onFrameEnd()
        nowNs += 100_000L
        assertEquals("overrun frame must not allocate immediately after end", 0, pool.runIdleSlice())
        nowNs += 10_000_000L
        assertEquals("still inside 1-frame overrun cooldown", 0, pool.runIdleSlice())
        nowNs += 8_000_000L
        assertEquals("allocates once quiet frame budget passes", maxSlice, pool.runIdleSlice())

        // 3. 120 Hz budget (8.33ms): 6ms frame work leaves 2.33ms < 3ms -> blocked.
        pool.setFrameBudgetNs(8_333_333L)
        pool.onFrameStart()
        nowNs += 6_000_000L
        pool.onFrameEnd()
        assertEquals("120Hz tight frame blocks prealloc", 0, pool.runIdleSlice())
        nowNs += 3_000_000L
        assertEquals("120Hz idle resumes after window", maxSlice, pool.runIdleSlice())
        pool.destroy()
    }

    @Test
    fun trimMemoryPausesAndForegroundReturnResumesNonCriticalPressure() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val nonCriticalLevels = intArrayOf(
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW,
            ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN,
            ComponentCallbacks2.TRIM_MEMORY_BACKGROUND,
        )
        for (level in nonCriticalLevels) {
            val surface = NvAndroidViewSurface(activity, 10, MinimalSurfaceBackend())
            activity.setContentView(surface)
            val pool = surface.renderer().prealloc()
            assertTrue(pool.runIdleSlice() > 0)
            assertTrue(pool.totalPooled() > 0)

            assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(level))
            assertEquals("trim level $level drains pool", 0, pool.totalPooled())
            assertFalse("trim level $level unregisters IdleHandler", pool.isIdleRegistered())
            assertTrue("trim level $level pauses planner", pool.planner().isPaused())
            assertEquals("paused pool skips idle prealloc", 0, pool.runIdleSlice())

            // Returning to foreground automatically resumes non-critical background/moderate pressure.
            surface.onWindowVisibilityChanged(View.VISIBLE)
            assertFalse("foreground resumes trim level $level", pool.planner().isPaused())
            assertTrue("foreground re-arms IdleHandler", pool.isIdleRegistered())
            assertTrue(pool.runIdleSlice() > 0)
            surface.destroy()
        }

        // Critical pressure stays paused on foreground visibility change until explicitly resumed.
        val criticalSurface = NvAndroidViewSurface(activity, 11, MinimalSurfaceBackend())
        activity.setContentView(criticalSurface)
        val criticalPool = criticalSurface.renderer().prealloc()
        assertTrue(criticalPool.runIdleSlice() > 0)
        assertEquals(NvRuntimeAbi.STATUS_OK, criticalSurface.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL))
        assertTrue(criticalPool.planner().isPaused())
        criticalSurface.onWindowVisibilityChanged(View.VISIBLE)
        assertTrue("critical pressure stays paused until explicit resume", criticalPool.planner().isPaused())
        criticalSurface.resumePreallocAfterMemoryPressure()
        assertFalse(criticalPool.planner().isPaused())
        assertTrue(criticalPool.runIdleSlice() > 0)
        criticalSurface.destroy()
    }

    @Test
    fun idleHandlerFiresOnlyWhenAttachedAndConfigChangeDrainsStaleViews() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val scopedCtx = ContextWrapper(activity)
        val surface = NvAndroidViewSurface(scopedCtx, 42, MinimalSurfaceBackend())
        val pool = surface.renderer().prealloc()

        // Constructor must NOT register IdleHandler before attach (prevents leaking unattached Activities).
        assertFalse("unattached surface must not arm IdleHandler", pool.isIdleRegistered())
        assertFalse(pool.isAttached())

        // Attaching to window arms IdleHandler; main looper idle MUST fire it with zero manual fallback!
        activity.setContentView(surface)
        assertTrue("attached surface arms IdleHandler", pool.isAttached())
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue("IdleHandler truly populated pool on main looper idle", pool.totalPooled() > 0)
        assertTrue(pool.hasContext())

        // Configuration change (dark mode / density / locale) drains stale pooled views & re-arms.
        val cfg = Configuration(activity.resources.configuration)
        cfg.uiMode = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        surface.onConfigurationChanged(cfg)
        assertEquals("onConfigurationChanged drains stale views", 0, pool.totalPooled())
        assertTrue("attached surface re-arms IdleHandler after config change", pool.isIdleRegistered())

        // Repopulate via real IdleHandler turn, then verify onFontScaleChanged also drains stale views.
        Handler(Looper.getMainLooper()).post {}
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue("IdleHandler repopulated pool after config change", pool.totalPooled() > 0)
        surface.onFontScaleChanged(1.35f)
        assertEquals("onFontScaleChanged drains stale views", 0, pool.totalPooled())
        assertTrue(pool.isIdleRegistered())

        // Detach drains pooled views and unregisters IdleHandler.
        surface.onDetachedFromWindow()
        assertEquals(0, pool.totalPooled())
        assertFalse(pool.isIdleRegistered())
        assertFalse(pool.isAttached())

        // Destroy drains pool, unregisters handler, and nulls Context reference.
        surface.destroy()
        assertEquals(0, pool.totalPooled())
        assertFalse(pool.isIdleRegistered())
        assertFalse("destroy releases Context reference", pool.hasContext())
        assertEquals(0, pool.runIdleSlice())
    }

    @Test
    fun reentrantDestroyDuringOnFrameAndLateApplyNeverThrowNpe() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val backend = MinimalSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 55, backend)
        activity.setContentView(surface)
        val pool = surface.renderer().prealloc()
        pool.drain()

        // Component that re-entrantly destroys the surface mid-reconcile.
        surface.registerComponent(object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = NvTables.Text.KEY
            override fun clear() {}
            override fun mount(
                context: Context, nodeId: Int, subtag: Int, scene: SceneReader,
                table: TableReader, host: FrameHost, density: Float,
            ): View {
                surface.destroy()
                return View(context)
            }
            override fun sync(
                view: View, nodeId: Int, scene: SceneReader, table: TableReader,
                host: FrameHost, density: Float, full: Boolean,
            ) {}
            override fun unmount(view: View, nodeId: Int) {}
        })

        val s = scene(frameId = 1L, epoch = 1)
        backend.listener!!.onFrame(s.reader(), backend)
        backend.listener!!.afterFrame(backend)
        assertTrue(surface.isDestroyed)
        assertFalse(pool.hasContext())

        // Direct late acquire after destroy falls back to non-null renderer context without NPE.
        assertNotNull(pool.acquireBox(activity))
        assertNotNull(pool.acquireText(activity))
        assertNotNull(pool.acquireScroll(activity))
    }

    @Test
    fun mainThreadAssertionsAndOffThreadDrainBounceSafely() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val surface = NvAndroidViewSurface(activity, 77, MinimalSurfaceBackend())
        activity.setContentView(surface)
        val pool = surface.renderer().prealloc()
        assertTrue(pool.runIdleSlice() > 0)

        val err = AtomicReference<Throwable?>()
        val latch = CountDownLatch(1)
        Thread {
            try {
                try {
                    pool.runIdleSlice()
                    err.set(AssertionError("expected IllegalStateException for off-thread runIdleSlice"))
                } catch (_: IllegalStateException) {}
                try {
                    pool.acquireBox(activity)
                    err.set(AssertionError("expected IllegalStateException for off-thread acquireBox"))
                } catch (_: IllegalStateException) {}
                // Off-thread memory pressure bounces cleanly onto main Handler without crashing.
                surface.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_BACKGROUND)
            } catch (t: Throwable) {
                err.set(t)
            } finally {
                latch.countDown()
            }
        }.start()
        assertTrue(latch.await(5, TimeUnit.SECONDS))
        if (err.get() != null) throw err.get()!!

        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("bounced off-thread trim drained pool on main", 0, pool.totalPooled())
        assertTrue(pool.planner().isPaused())
        surface.destroy()
    }
}
