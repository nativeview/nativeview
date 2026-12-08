package io.github.nativeview.android

import android.content.ContextWrapper
import android.content.res.Configuration
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View.MeasureSpec
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinTag
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicInteger

/** Robolectric unit tests for the reusable zero-Compose [NvAndroidViewSurface]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvAndroidViewSurfaceTest {
    private class FakeSurfaceBackend : NvAndroidViewSurface.SurfaceBackend {
        var activeFrameListener: NvAndroidViewSurface.SurfaceBackend.FrameListener? = null
        var emittedConsumer: RuntimeSurface.EmittedEventConsumer? = null
        var intrinsicListener: Runnable? = null
        var activeTextMeasurer: NativeRuntime.TextMeasurer? = null
        var attachedPath: String? = null
        var attachedSymbol: String? = null
        var attachedCarryState: Boolean = false
        var pairedUri: String? = null
        var pairedToken: String? = null
        var paired: Boolean = false
        var closed: Boolean = false
        var renderCalls: Int = 0
        var lastViewport: FloatArray? = null
        var lastProps: ByteArray? = null
        var propsChangedResult: Boolean = true
        var propsStatus: Int = NvRuntimeAbi.STATUS_OK
        var nextMeasure: SurfaceMeasure? = SurfaceMeasure(120f, 44f, Float.NaN, Float.NaN)
        var measureStatus: Int = NvRuntimeAbi.STATUS_OK
        var lastMeasureArgs: FloatArray? = null
        var lastMeasureFlags: Int = 0
        var nextScene: TestScene? = null
        var error: String = ""
        var inFrame: Boolean = false
        var closeDeferred: Boolean = false
        var refuseCloseOffThread: Boolean = false
        val sentRings = ArrayList<EventRingReader>()
        var onSendHook: (() -> Unit)? = null
        var rawPointerEnabled: Boolean = false
        var rawOutcomeHandler: ((EventRingReader) -> Int)? = null
        var focusTraverseCalls: Int = 0
        var lastFocusTraverseFlags: Int = 0
        var focusTraverseHandler: ((Int, Int, Int) -> Pair<Int, Int>)? = null
        val memoryPressureLevels = ArrayList<Int>()
        val reducedMotionHistory = ArrayList<Boolean>()

        override fun setReducedMotion(reduced: Boolean): Int {
            reducedMotionHistory.add(reduced)
            return NvRuntimeAbi.STATUS_OK
        }

        override fun setFrameListener(listener: NvAndroidViewSurface.SurfaceBackend.FrameListener?) {
            activeFrameListener = listener
        }

        override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {
            emittedConsumer = consumer
        }

        override fun attachApp(libraryPath: String?, carryState: Boolean): Int {
            attachedPath = libraryPath
            attachedSymbol = "nv_get_interface"
            attachedCarryState = carryState
            paired = false
            return NvRuntimeAbi.STATUS_OK
        }

        override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int {
            attachedPath = libraryPath
            attachedSymbol = symbolName
            attachedCarryState = carryState
            paired = false
            return NvRuntimeAbi.STATUS_OK
        }

        override fun detachApp(): Int {
            attachedPath = null
            attachedSymbol = null
            return NvRuntimeAbi.STATUS_OK
        }

        override fun pair(uri: String?, token: String?): Int {
            pairedUri = uri
            pairedToken = token
            paired = true
            return NvRuntimeAbi.STATUS_OK
        }

        override fun unpair(): Int {
            paired = false
            return NvRuntimeAbi.STATUS_OK
        }

        override fun isPaired(): Boolean = paired

        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int {
            lastViewport = floatArrayOf(widthDp, heightDp, density)
            return NvRuntimeAbi.STATUS_OK
        }

        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
            if (inFrame) throw IllegalStateException("setTextMeasurer inside onFrame")
            activeTextMeasurer = measurer
            return NvRuntimeAbi.STATUS_OK
        }

        override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int {
            lastProps = binMap?.copyOf()
            if (outChanged != null && outChanged.isNotEmpty()) {
                outChanged[0] = propsStatus == NvRuntimeAbi.STATUS_OK && propsChangedResult
            }
            return propsStatus
        }

        override fun drainEmittedEvents(): ByteArray? = null

        override fun measureSurface(
            minWidthDp: Float,
            minHeightDp: Float,
            maxWidthDp: Float,
            maxHeightDp: Float,
            flags: Int,
            outMeasure: FloatArray,
        ): Int {
            lastMeasureArgs = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
            lastMeasureFlags = flags
            if (measureStatus != NvRuntimeAbi.STATUS_OK) return measureStatus
            val m = nextMeasure ?: return NvRuntimeAbi.STATUS_UNSUPPORTED
            outMeasure[0] = m.width
            outMeasure[1] = m.height
            outMeasure[2] = m.firstBaseline
            outMeasure[3] = m.lastBaseline
            return NvRuntimeAbi.STATUS_OK
        }

        override fun measureSurface(
            minWidthDp: Float,
            minHeightDp: Float,
            maxWidthDp: Float,
            maxHeightDp: Float,
            flags: Int,
        ): SurfaceMeasure? {
            lastMeasureArgs = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
            lastMeasureFlags = flags
            return nextMeasure
        }

        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int {
            if (inFrame) throw IllegalStateException("setIntrinsicSizeInvalidatedListener inside onFrame")
            intrinsicListener = listener
            return NvRuntimeAbi.STATUS_OK
        }

        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK

        override fun notifyMemoryPressure(level: Int): Int {
            memoryPressureLevels.add(level)
            return if (level in NvAbi.MEMORY_PRESSURE_MODERATE..NvAbi.MEMORY_PRESSURE_CRITICAL) {
                NvRuntimeAbi.STATUS_OK
            } else {
                NvRuntimeAbi.STATUS_INVALID_ARG
            }
        }

        override fun render(): Boolean {
            renderCalls++
            val s = nextScene ?: return false
            inFrame = true
            try {
                activeFrameListener?.onFrame(s.reader(), this)
            } finally {
                inFrame = false
                if (closeDeferred) {
                    closeDeferred = false
                    closed = true
                }
            }
            return true
        }

        override fun lastError(): String = error
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun dispatchesSynchronously(): Boolean = !paired
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun focusTraverse(
            currentNodeId: Int,
            direction: Int,
            flags: Int,
            outTarget: IntArray,
            outFlags: IntArray,
        ): Int {
            focusTraverseCalls++
            lastFocusTraverseFlags = flags
            val res = focusTraverseHandler?.invoke(currentNodeId, direction, flags) ?: (0 to 0)
            outTarget[0] = res.first
            outFlags[0] = res.second
            return NvRuntimeAbi.STATUS_OK
        }
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO

        override fun handlesRawPointer(): Boolean = rawPointerEnabled

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            sentRings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
            onSendHook?.invoke()
            return NvRuntimeAbi.STATUS_OK
        }

        override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            sentRings.add(reader)
            val outcome = rawOutcomeHandler?.invoke(reader) ?: 0
            if (outDisposition != null && outDisposition.size >= 2) {
                outDisposition[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
                outDisposition[1] = outcome
            }
            onSendHook?.invoke()
            return NvRuntimeAbi.STATUS_OK
        }

        override fun close() {
            if (refuseCloseOffThread) throw IllegalStateException("close must run on owner thread")
            if (inFrame) {
                closeDeferred = true
                return
            }
            closed = true
        }
    }

    @Test
    fun constructsSafelyWithoutActivityAndRendersFrames() {
        val appContext = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 40f)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 2, NvTables.Text.TEXT, "Embedded NV")
        backend.nextScene = scene

        val view = NvAndroidViewSurface(appContext, 11, backend)
        assertEquals(11, view.surfaceId)
        assertNotNull(backend.activeTextMeasurer)
        assertEquals(NvRuntimeAbi.STATUS_OK, view.attachApp("/data/app/libdemo.so", false))
        assertEquals("/data/app/libdemo.so", backend.attachedPath)
        assertEquals(1, backend.renderCalls)

        val label = view.findNativeViewForNodeId(scene.id(2)) as? TextView
        assertNotNull(label)
        assertEquals("Embedded NV", label!!.text.toString())

        assertEquals(
            NvRuntimeAbi.STATUS_OK,
            view.attachAppSymbol("/data/app/libbundle.so", "nv_get_interface_card", true),
        )
        assertEquals("nv_get_interface_card", backend.attachedSymbol)
        assertTrue(backend.attachedCarryState)

        assertEquals(NvRuntimeAbi.STATUS_OK, view.pair("ws://127.0.0.1:9001", "secret"))
        assertTrue(view.isPaired)
        assertEquals("ws://127.0.0.1:9001", backend.pairedUri)
        assertEquals("secret", backend.pairedToken)

        view.destroy()
        assertTrue(view.isDestroyed)
        assertTrue(backend.closed)
        // Idempotent second destroy.
        view.destroy()
    }

    @Test
    fun constructsWithWrappedActivityContext() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).create().get()
        val wrapped = ContextWrapper(activity)
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(wrapped, 5, backend)
        val container = FrameLayout(activity)
        container.addView(view)
        activity.setContentView(container)
        assertFalse(view.isDestroyed)
        view.destroy()
        assertTrue(backend.closed)
    }

    @Test
    fun onMeasureQueriesMeasureSurfaceForAtMostAndUnspecified() {
        val context = RuntimeEnvironment.getApplication()
        context.resources.displayMetrics.density = 2f
        val backend = FakeSurfaceBackend()
        backend.nextMeasure = SurfaceMeasure(120.5f, 44.25f, Float.NaN, Float.NaN)
        val view = NvAndroidViewSurface(context, 1, backend)

        // EXACTLY x EXACTLY skips measureSurface (zero extra layout pass).
        view.measure(
            MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(600, MeasureSpec.EXACTLY),
        )
        assertNull(backend.lastMeasureArgs)
        assertEquals(400, view.measuredWidth)
        assertEquals(600, view.measuredHeight)

        // EXACTLY width x AT_MOST height converts dp <-> px using density=2.
        view.measure(
            MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(500, MeasureSpec.AT_MOST),
        )
        val argsAtMost = backend.lastMeasureArgs!!
        assertEquals(200f, argsAtMost[0], 0.01f)
        assertEquals(0f, argsAtMost[1], 0.01f)
        assertEquals(200f, argsAtMost[2], 0.01f)
        assertEquals(250f, argsAtMost[3], 0.01f)
        assertEquals(NvRuntimeAbi.MEASURE_FLAG_DRY_RUN, backend.lastMeasureFlags)
        assertEquals(400, view.measuredWidth)
        assertEquals(89, view.measuredHeight) // ceil(44.25 * 2) = 89

        // UNSPECIFIED x UNSPECIFIED passes DRY_RUN | IDEAL with +Infinity bounds.
        view.measure(
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
        )
        val argsIdeal = backend.lastMeasureArgs!!
        assertTrue(argsIdeal[2].isInfinite())
        assertTrue(argsIdeal[3].isInfinite())
        assertEquals(
            NvRuntimeAbi.MEASURE_FLAG_DRY_RUN or NvRuntimeAbi.MEASURE_FLAG_IDEAL,
            backend.lastMeasureFlags,
        )
        assertEquals(241, view.measuredWidth) // ceil(120.5 * 2) = 241
        assertEquals(89, view.measuredHeight)

        view.destroy()
    }

    @Test
    fun intrinsicSizeInvalidationCoalescesAndRequestsLayout() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 1, backend)
        val notifications = AtomicInteger(0)
        view.setOnIntrinsicSizeInvalidated { notifications.incrementAndGet() }

        // Burst of 3 invalidations coalesces to one posted UI-thread invalidation.
        backend.intrinsicListener!!.run()
        backend.intrinsicListener!!.run()
        backend.intrinsicListener!!.run()
        shadowOf(android.os.Looper.getMainLooper()).idle()

        assertEquals(1, notifications.get())
        assertTrue(view.isLayoutRequested)
        view.destroy()
    }

    @Test
    fun binaryPropsAndEmittedEventsRoundTripZeroJson() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 3, backend)

        val pw = BinWriter()
        val pm = pw.beginMap(1)
        pw.writeMapKey("count")
        pw.writeI64(42L)
        pw.end(pm)
        val propBytes = pw.toByteArray()

        assertTrue(view.setPropsBytes(propBytes))
        assertArrayEquals(propBytes, backend.lastProps)
        assertEquals(1, backend.renderCalls)

        backend.propsStatus = NvRuntimeAbi.STATUS_INVALID_ARG
        assertFalse(view.setPropsBytes(byteArrayOf(99)))
        assertEquals(1, backend.renderCalls)

        val received = ArrayList<Pair<String, ByteArray>>()
        view.setOnEmittedEvent { name, payload -> received.add(name to payload) }
        assertNotNull(backend.emittedConsumer)

        val evPayload = BinWriter().apply { writeI64(7L) }.toByteArray()
        val ring = EventRingWriter(ByteBuffer.allocate(512), 3)
        ring.custom(0, 123L, "onCountChanged", evPayload)
        backend.emittedConsumer!!.onEmittedEvents(ring.buffer().array().copyOf(ring.length()))

        assertEquals(1, received.size)
        assertEquals("onCountChanged", received[0].first)
        val reader = BinReader(received[0].second)
        assertEquals(BinTag.I64, reader.peekTag())
        assertEquals(7L, reader.readI64())

        // Imperative custom event command forwarding.
        assertEquals(NvRuntimeAbi.STATUS_OK, view.dispatchCustomEvent("reset", evPayload))
        assertEquals(1, backend.sentRings.size)
        assertEquals("reset", backend.sentRings[0].customName(0))
        assertArrayEquals(evPayload, backend.sentRings[0].customData(0))

        // Clearing listener unhooks emitted consumer.
        view.setOnEmittedEvent(null)
        assertNull(backend.emittedConsumer)
        view.destroy()
    }

    @Test
    fun resizeConfigChangeAndKeysForwardToBackend() {
        val context = RuntimeEnvironment.getApplication()
        context.resources.displayMetrics.density = 2f
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 2, backend)

        view.layout(0, 0, 400, 800)
        val vp = backend.lastViewport!!
        assertEquals(200f, vp[0], 0.01f)
        assertEquals(400f, vp[1], 0.01f)
        assertEquals(2f, vp[2], 0.01f)

        val cfg = Configuration(context.resources.configuration)
        cfg.densityDpi = 480 // 3.0x density
        view.dispatchConfigurationChanged(cfg)
        val vp3 = backend.lastViewport!!
        assertEquals(400f / 3f, vp3[0], 0.01f)
        assertEquals(800f / 3f, vp3[1], 0.01f)
        assertEquals(3f, vp3[2], 0.01f)

        assertTrue(view.isLayoutRequested)
        view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A))
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_KEY_DOWN, backend.sentRings[0].event(0))
        view.destroy()
    }

    @Test
    fun activityKeyDispatchNeverDuplicatesEventIntoViewDispatch() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 4, backend)
        val down = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A)
        val nested = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_B)

        // Simulates NvMainActivity.dispatchKeyEvent -> super.dispatchKeyEvent -> view.dispatchKeyEvent.
        view.dispatchActivityKeyEvent(down) {
            view.dispatchKeyEvent(down)
            // A distinct nested event during superDispatch still delivers once.
            view.dispatchKeyEvent(nested)
            false
        }
        assertEquals(2, backend.sentRings.size)
        assertEquals(KeyEvent.KEYCODE_A, backend.sentRings[0].payloadU32(0, 0))
        assertEquals(KeyEvent.KEYCODE_B, backend.sentRings[1].payloadU32(0, 0))
        view.destroy()
    }

    @Test
    fun destroyInsideOnFrameDefersCleanlyAndOffThreadDestroyPreservesSurface() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 5, backend)

        // Off-thread close failure must not mark the surface destroyed.
        backend.refuseCloseOffThread = true
        var threw = false
        try {
            view.destroy()
        } catch (_: IllegalStateException) {
            threw = true
        }
        assertTrue(threw)
        assertFalse(view.isDestroyed)
        assertFalse(backend.closed)
        backend.refuseCloseOffThread = false

        // Destroy invoked inside onFrame must not throw on non-reentrant setters and must close cleanly.
        val scene = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 100f, 30f)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 2, NvTables.Text.TEXT, "InFrame")
        backend.nextScene = scene
        val origListener = backend.activeFrameListener!!
        backend.setFrameListener { s, h ->
            origListener.onFrame(s, h)
            view.destroy()
        }
        assertTrue(view.render())
        assertTrue(view.isDestroyed)
        assertTrue(backend.closed)
    }

    @Test
    fun detachAppAndUnpairClearViewsAndAllowReattach() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val scene = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 120f, 40f)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 2, NvTables.Text.TEXT, "Live")
        backend.nextScene = scene
        val view = NvAndroidViewSurface(context, 6, backend)

        assertEquals(NvRuntimeAbi.STATUS_OK, view.attachApp("/liba.so", false))
        assertNotNull(view.findNativeViewForNodeId(scene.id(2)))
        assertEquals(NvRuntimeAbi.STATUS_OK, view.detachApp())
        assertNull(view.findNativeViewForNodeId(scene.id(2)))

        // Re-attach + pair + unpair clears views too.
        assertEquals(NvRuntimeAbi.STATUS_OK, view.pair("ws://127.0.0.1:9001", "t"))
        assertNotNull(view.findNativeViewForNodeId(scene.id(2)))
        assertEquals(NvRuntimeAbi.STATUS_OK, view.unpair())
        assertNull(view.findNativeViewForNodeId(scene.id(2)))
        view.destroy()
    }

    @Test
    fun onMeasureHonorsPaddingMinSizeClampingAndMidBatchDestroy() {
        val context = RuntimeEnvironment.getApplication()
        context.resources.displayMetrics.density = 2f
        val backend = FakeSurfaceBackend()
        val view = NvAndroidViewSurface(context, 7, backend)
        view.setPadding(10, 6, 10, 6)
        view.minimumWidth = 100
        view.minimumHeight = 50
        backend.nextMeasure = SurfaceMeasure(10f, 5f, Float.NaN, Float.NaN)
        view.measure(
            MeasureSpec.makeMeasureSpec(400, MeasureSpec.AT_MOST),
            MeasureSpec.makeMeasureSpec(400, MeasureSpec.AT_MOST),
        )
        // Padding subtracted from AT_MOST constraints: (400-20)/2=190, (400-12)/2=194.
        assertEquals(190f, backend.lastMeasureArgs!![2], 0.01f)
        assertEquals(194f, backend.lastMeasureArgs!![3], 0.01f)
        // Minimum width/height respected over small measured size (20+20=40 < 100, 10+12=22 < 50).
        assertEquals(100, view.measuredWidth)
        assertEquals(50, view.measuredHeight)

        // Huge dp measurement clamps cleanly to View.MEASURED_SIZE_MASK without corrupting state bits or overflowing MeasureSpec.
        backend.nextMeasure = SurfaceMeasure(1e12f, 1e12f, Float.NaN, Float.NaN)
        view.measure(
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
        )
        assertEquals(android.view.View.MEASURED_SIZE_MASK, view.measuredWidth)
        assertEquals(android.view.View.MEASURED_SIZE_MASK, view.measuredHeight)

        // Mid-batch destroy stops delivering remaining events in the same NV0V batch.
        val delivered = ArrayList<String>()
        view.setOnEmittedEvent { name, _ ->
            delivered.add(name)
            view.destroy()
        }
        val ring = EventRingWriter(ByteBuffer.allocate(512), 7)
        ring.custom(0, 1L, "first", byteArrayOf(1))
        ring.custom(0, 2L, "second", byteArrayOf(2))
        backend.emittedConsumer!!.onEmittedEvents(ring.buffer().array().copyOf(ring.length()))
        assertEquals(listOf("first"), delivered)
        assertTrue(view.isDestroyed)
    }

    @Test
    fun tabKeyDelegatesToRendererFocusNodeHonorsNoWrapModalTrapAndDestroyGuard() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val customKey = Key64.of("nv.test.focus_component")
        var componentFocusCalls = 0
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = customKey
            override fun clear() = Unit
            override fun mount(
                ctx: android.content.Context,
                nodeId: Int,
                subtag: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
            ): android.view.View = FrameLayout(ctx)
            override fun sync(
                view: android.view.View,
                nodeId: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
                full: Boolean,
            ) = Unit
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
            override fun focus(view: android.view.View): Boolean {
                componentFocusCalls++
                return true
            }
        }
        val scene = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 120f, 40f)
        val t = scene.table(customKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(t, 2, tagField, 1).primary(2, 0)
        backend.nextScene = scene
        val view = NvAndroidViewSurface(context, 8, backend)
        view.registerComponent(comp)
        assertTrue(view.render())

        val node2 = scene.id(2)
        // 1. Tab delegates to NvAndroidNativeViewComponent.focus via renderer.focusNode.
        backend.focusTraverseHandler = { _, _, _ -> node2 to 0 }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(
            NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
            backend.lastFocusTraverseFlags,
        )
        assertEquals(1, componentFocusCalls)

        // 2. Boundary exit (target == 0, !trapped) returns false so Android moves focus outside.
        backend.focusTraverseHandler = { _, _, _ -> 0 to 0 }
        assertFalse(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))

        // 3. Modal trap (target == 0, TRAPPED) consumes Tab.
        backend.focusTraverseHandler = { _, _, _ -> 0 to NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))

        // 3b. Inline focusable node (no dedicated native view) gets virtual focus and feeds its id into next Tab.
        val inlineNodeId = (7 shl 8) or 1
        var seenCurrent = -1
        backend.focusTraverseHandler = { cur, _, _ ->
            seenCurrent = cur
            if (cur == 0) inlineNodeId to 0 else node2 to 0
        }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(0, seenCurrent)
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(inlineNodeId, seenCurrent)
        assertEquals(2, componentFocusCalls)

        // 4. Destroy triggered during sendKey aborts before focusTraverse.
        val callsBefore = backend.focusTraverseCalls
        backend.onSendHook = { view.destroy() }
        assertFalse(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertTrue(view.isDestroyed)
        assertEquals(callsBefore, backend.focusTraverseCalls)
    }

    @Test
    fun memoryPressureForwardsToBackendAndComponents() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(context, 9, backend)
        val received = ArrayList<Int>()
        surface.registerComponent(object : NvAndroidComponent {
            override fun tableKey(): Key64 = Key64.of(0x5044_0001L)
            override fun clear() = Unit
            override fun onMemoryPressure(level: Int) {
                received.add(level)
            }
        })

        // Direct canonical level forwards to both runtime backend and registered components.
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE))
        assertEquals(listOf(NvAbi.MEMORY_PRESSURE_MODERATE), backend.memoryPressureLevels)
        assertEquals(listOf(NvAbi.MEMORY_PRESSURE_MODERATE), received)

        // Android ComponentCallbacks2 trim constants map cleanly; below-threshold is ignored.
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(0))
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(40))
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(80))
        assertEquals(
            listOf(
                NvAbi.MEMORY_PRESSURE_MODERATE,
                NvAbi.MEMORY_PRESSURE_BACKGROUND,
                NvAbi.MEMORY_PRESSURE_CRITICAL,
            ),
            backend.memoryPressureLevels,
        )
        assertEquals(backend.memoryPressureLevels, received)

        // Destroyed surface rejects pressure notifications without touching components.
        surface.destroy()
        assertEquals(NvRuntimeAbi.STATUS_INVALID_ARG, surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL))
        assertEquals(3, received.size)
    }

    @Test
    fun rawPointerForwardingScopedReleaseTerminalCancelAndMouseButtons() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 50f, 100f, 40f)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interaction, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 3, NvTables.Text.TEXT, "Action")
        backend.nextScene = scene

        val surface = NvAndroidViewSurface(context, 7, backend)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(100, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 100)

        // 1. Raw touch release over a non-pressable area returning TARGETED must NOT block a subsequent performClick().
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        val down = MotionEvent.obtain(100L, 100L, MotionEvent.ACTION_DOWN, 10f, 10f, 0)
        val up = MotionEvent.obtain(100L, 125L, MotionEvent.ACTION_UP, 10f, 10f, 0)
        surface.dispatchTouchEvent(down)
        surface.dispatchTouchEvent(up)
        down.recycle()
        up.recycle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(100_000L, backend.sentRings[0].timestamp(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(125_000L, backend.sentRings[1].timestamp(0))

        // Immediately clicking the pressable view programmatically / via TalkBack must still emit PRESS.
        backend.sentRings.clear()
        val buttonView = findTextView(surface, "Action")
        assertNotNull(buttonView)
        assertTrue(buttonView!!.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))

        // 2. Terminal ACTION_UP claimed/consumed after ACTION_DOWN reached children must dispatch ACTION_CANCEL to children.
        var childSawCancel = false
        buttonView.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_CANCEL) childSawCancel = true
            ev.actionMasked == MotionEvent.ACTION_DOWN
        }
        backend.rawOutcomeHandler = { reader ->
            if (reader.event(0) == NvAbi.INTERACTION_EVENT_POINTER_UP) NvRuntimeAbi.POINTER_OUTCOME_CONSUMED else 0
        }
        val d2 = MotionEvent.obtain(200L, 200L, MotionEvent.ACTION_DOWN, 20f, 60f, 0)
        val u2 = MotionEvent.obtain(200L, 230L, MotionEvent.ACTION_UP, 20f, 60f, 0)
        surface.dispatchTouchEvent(d2)
        surface.dispatchTouchEvent(u2)
        d2.recycle()
        u2.recycle()
        assertTrue("swallowed terminal UP must cancel child touch state", childSawCancel)

        // 3. Mouse ACTION_BUTTON_PRESS / ACTION_BUTTON_RELEASE via dispatchGenericMotionEvent forwards button=2.
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { 0 }
        val props = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE })
        val coords = arrayOf(MotionEvent.PointerCoords().apply { x = 15f; y = 15f })
        val btnDown = MotionEvent.obtain(300L, 300L, MotionEvent.ACTION_BUTTON_PRESS, 1, props, coords, 0, MotionEvent.BUTTON_SECONDARY, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_MOUSE, 0)
        val btnUp = MotionEvent.obtain(300L, 310L, MotionEvent.ACTION_BUTTON_RELEASE, 1, props, coords, 0, 0, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_MOUSE, 0)
        surface.dispatchGenericMotionEvent(btnDown)
        surface.dispatchGenericMotionEvent(btnUp)
        btnDown.recycle()
        btnUp.recycle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(2, (backend.sentRings[0].flags(0) and NvAbi.EVENT_FLAG_BUTTON_MASK) ushr NvAbi.EVENT_FLAG_BUTTON_SHIFT)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(2, (backend.sentRings[1].flags(0) and NvAbi.EVENT_FLAG_BUTTON_MASK) ushr NvAbi.EVENT_FLAG_BUTTON_SHIFT)
    }

    @Test
    fun attachedWindowDeferredPerformClickDoesNotDoubleEmitPressAfterRawTouchUp() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 20f, 100f, 40f)
            .node(4, 2, 0f, 70f, 100f, 40f)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interaction, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        scene.setEvents(interaction, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 3, NvTables.Text.TEXT, "Action")
        scene.set(text, 4, NvTables.Text.TEXT, "Other")
        backend.nextScene = scene

        val surface = NvAndroidViewSurface(activity, 9, backend)
        activity.setContentView(surface)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(120, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 120)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue(surface.isAttachedToWindow)

        val buttonView = findTextView(surface, "Action")!!
        val otherView = findTextView(surface, "Other")!!

        // 1. Touch DOWN + UP directly on the attached pressable View: AOSP queues View.post(mPerformClick).
        //    Raw pointer UP already targeted core (POINTER_OUTCOME_TARGETED), so running the Looper
        //    must suppress the deferred OnClickListener instead of emitting a duplicate PRESS.
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        val d1 = MotionEvent.obtain(100L, 100L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val u1 = MotionEvent.obtain(100L, 120L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(d1)
        surface.dispatchTouchEvent(u1)
        d1.recycle()
        u1.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))

        // 2. Rapid double-tap (d1, u1, d2, u2 before Looper.idle()): Tap 2 ACTION_DOWN must NOT wipe
        //    Tap 1's pending per-target suppression; ZERO duplicate PRESS events may fire.
        backend.sentRings.clear()
        val rd1 = MotionEvent.obtain(150L, 150L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val ru1 = MotionEvent.obtain(150L, 160L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        val rd2 = MotionEvent.obtain(170L, 170L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val ru2 = MotionEvent.obtain(170L, 180L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(rd1)
        surface.dispatchTouchEvent(ru1)
        surface.dispatchTouchEvent(rd2)
        surface.dispatchTouchEvent(ru2)
        rd1.recycle(); ru1.recycle(); rd2.recycle(); ru2.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(4, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[2].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[3].event(0))

        // 3. Cross-view isolation: tapping Action must NOT suppress Other.performClick() before idle(),
        //    and Action's own deferred mPerformClick is still suppressed when idle() runs.
        backend.sentRings.clear()
        val cd = MotionEvent.obtain(200L, 200L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val cu = MotionEvent.obtain(200L, 210L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(cd)
        surface.dispatchTouchEvent(cu)
        cd.recycle(); cu.recycle()
        backend.sentRings.clear()
        assertTrue(otherView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))
        assertEquals(scene.id(4), backend.sentRings[0].node(0))
        backend.sentRings.clear()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(0, backend.sentRings.size)

        // 4. Subsequent programmatic / TalkBack performClick() on Action must still emit PRESS.
        backend.sentRings.clear()
        assertTrue(buttonView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))

        // 5. Detach while a deferred suppression callback is queued must cancel cleanly without leaks.
        backend.sentRings.clear()
        val dd = MotionEvent.obtain(300L, 300L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val du = MotionEvent.obtain(300L, 310L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(dd)
        surface.dispatchTouchEvent(du)
        dd.recycle(); du.recycle()
        val parent = surface.parent as android.view.ViewGroup
        parent.removeView(surface)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        backend.sentRings.clear()
        assertTrue(buttonView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))
        surface.destroy()
    }

    @Test
    fun nativeControlFocusableWithoutTouchModeReceivesTabFocusNodeAndTalkBackFocusInTouchMode() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val customKey = Key64.of("nv.test.touch_mode_native_btn")
        val nativeBtnRef = arrayOfNulls<android.widget.Button>(1)
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = customKey
            override fun clear() {}
            override fun mount(
                context: android.content.Context,
                nodeId: Int,
                subtag: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
            ): android.view.View {
                val b = android.widget.Button(context)
                b.text = "NativeBtn"
                b.isFocusable = true
                b.isFocusableInTouchMode = false
                nativeBtnRef[0] = b
                return b
            }
            override fun sync(
                view: android.view.View,
                nodeId: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
                full: Boolean,
            ) {}
            override fun unmount(view: android.view.View, nodeId: Int) {}
        }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 10f, 10f, 120f, 40f)
        val compTable = scene.table(customKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(compTable, 3, tagField, 1).primary(3, 0)
        val node3 = scene.id(3)
        val backend = FakeSurfaceBackend().apply {
            nextScene = scene
            focusTraverseHandler = { _, _, _ -> node3 to 0 }
        }

        val surface = NvAndroidViewSurface(activity, 11, backend)
        surface.registerComponent(comp)
        activity.setContentView(surface)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(100, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 100)
        shadowOf(android.os.Looper.getMainLooper()).idle()

        fun enterTouchMode(v: android.view.View) {
            val attachField = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }
            val attachInfo = attachField.get(v)!!
            val inTouchField = attachInfo.javaClass.getDeclaredField("mInTouchMode").apply { isAccessible = true }
            inTouchField.setBoolean(attachInfo, true)
        }

        val nativeBtn = nativeBtnRef[0]!!
        assertTrue(nativeBtn.isFocusable)
        assertFalse(nativeBtn.isFocusableInTouchMode)
        enterTouchMode(nativeBtn)
        assertTrue(nativeBtn.isInTouchMode)
        assertFalse("plain requestFocus() fails in touch mode when focusableInTouchMode=false", nativeBtn.requestFocus())

        // Programmatic focusNode & Tab key navigation must succeed via requestFocusFromTouch() fallback.
        assertTrue(surface.renderer().focusNode(node3))
        assertTrue(nativeBtn.hasFocus())
        enterTouchMode(nativeBtn)
        nativeBtn.clearFocus()
        assertFalse(nativeBtn.hasFocus())

        assertTrue(surface.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertTrue(nativeBtn.hasFocus())
        enterTouchMode(nativeBtn)
        nativeBtn.clearFocus()
        assertFalse(nativeBtn.hasFocus())

        // TalkBack ACTION_FOCUS must also focus the native control in touch mode.
        assertTrue(nativeBtn.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_FOCUS, null))
        assertTrue(nativeBtn.hasFocus())
        surface.destroy()
    }

    @Test
    fun liveReducedMotionContentObserverUpdatesAndUnregistersCleanly() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val cr = activity.contentResolver
        val uri = android.provider.Settings.Global.getUriFor(android.provider.Settings.Global.ANIMATOR_DURATION_SCALE)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        activity.setContentView(surface)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(false, backend.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(true, backend.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(false, backend.reducedMotionHistory.last())

        val countBeforeDestroy = backend.reducedMotionHistory.size
        surface.destroy()
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("observer must unregister on destroy", countBeforeDestroy, backend.reducedMotionHistory.size)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
    }

    @Test
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun liveFontScaleAndMemoryPressureInvalidateTextCachesInputsAndTopLayerModals() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(context, 14, backend)
        var textInputSyncCalls = 0
        val inputKey = Key64.of("nv.test.font_scale_input")
        surface.registerComponent(object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = inputKey
            override fun watchesTypography(): Boolean = true
            override fun clear() = Unit
            override fun mount(
                ctx: android.content.Context, nodeId: Int, subtag: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float,
            ): android.view.View = android.widget.EditText(ctx)
            override fun sync(
                view: android.view.View, nodeId: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float, full: Boolean,
            ) { textInputSyncCalls++ }
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
        })

        // Mount text, text input, and an open top-layer modal containing text.
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(1, 0, 0f, 0f, 360f, 640f)
            .node(2, 1, 10f, 10f, 120f, 32f)
            .node(3, 1, 10f, 50f, 200f, 40f)
            .node(4, 1, 20f, 100f, 240f, 140f)
            .node(5, 4, 30f, 120f, 160f, 32f)
        val txt = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(txt, 2, NvTables.Text.TEXT, "Body copy")
            .set(txt, 5, NvTables.Text.TEXT, "Modal title")
        val inp = scene.table(inputKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(inp, 3, tagField, 1).primary(3, 1)
        scene.overlay(4, 20f, 100f, 240f, 140f, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 1)
            .facts(closeTarget = 4, topmostModal = 4)
        backend.nextScene = scene
        assertTrue(surface.render())

        // Populate measurer cache & handoff, then verify memory pressure clears caches & pinned layouts.
        val measurer = surface.textMeasurer()
        val out = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 120f, out)
        measurer.measure("Modal title", 16f, 400, 160f, out)
        assertTrue(measurer.measureCacheSize() >= 2)
        val epochBeforeTrim = measurer.cacheEpoch()
        surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE)
        assertEquals("memory pressure clears NvTextMeasurer cache", 0, measurer.measureCacheSize())
        assertTrue(measurer.cacheEpoch() > epochBeforeTrim)

        // Repopulate cache and capture 1.0x measured text metrics + rendered TextView size before fontScale change.
        val metrics1x = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 240f, metrics1x)
        assertEquals(1, measurer.measureCacheSize())
        val bodyTv = surface.findNativeViewForNodeId(scene.id(2)) as TextView
        val textSize1x = bodyTv.textSize
        val syncsBefore = textInputSyncCalls
        val rendersBefore = backend.renderCalls
        val epochBeforeScale = measurer.cacheEpoch()
        val cfg = Configuration(context.resources.configuration).apply { fontScale = 1.5f }
        surface.onConfigurationChanged(cfg)

        assertEquals("live fontScale change flushes stale text measurement cache", 0, measurer.measureCacheSize())
        assertTrue("cacheEpoch advances on live fontScale change", measurer.cacheEpoch() > epochBeforeScale)
        assertEquals(1.5f, measurer.fontScale(), 1e-4f)
        assertTrue("backend.render() triggered on fontScale change", backend.renderCalls > rendersBefore)
        assertTrue("mounted text input re-synced on fontScale change", textInputSyncCalls > syncsBefore)
        assertTrue(
            "mounted TextView textSize must actually scale up after fontScale=1.5 (was $textSize1x, now ${bodyTv.textSize})",
            bodyTv.textSize > textSize1x * 1.4f,
        )
        val metrics15x = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 240f, metrics15x)
        assertTrue(
            "NvTextMeasurer width/height must actually grow at fontScale=1.5 (${metrics1x[0]}x${metrics1x[1]} -> ${metrics15x[0]}x${metrics15x[1]})",
            metrics15x[0] > metrics1x[0] || metrics15x[1] > metrics1x[1],
        )
        assertNotNull("top-layer modal remains mounted and re-placed", surface.findNativeViewForNodeId(scene.id(4)))
        assertNotNull("text inside top-layer modal remains mounted", surface.findNativeViewForNodeId(scene.id(5)))
        surface.destroy()
    }

    @Test
    fun nativePointerOwningComponentYieldsRawTouchWhilePreservingTopLayerOverlays() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val compKey = Key64.of("nv.test.native_pointer_ctrl")
        var nativeClicks = 0
        var modalClicks = 0
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = compKey
            override fun clear() = Unit
            override fun ownsClickListener(subtag: Int): Boolean = subtag == 0
            override fun ownsNativePointer(view: android.view.View, subtag: Int): Boolean =
                subtag == 0 && view.isEnabled
            override fun mount(
                ctx: android.content.Context, nodeId: Int, subtag: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float,
            ): android.view.View {
                val row = android.widget.LinearLayout(ctx)
                val btn = android.widget.Button(ctx).apply {
                    isFocusableInTouchMode = false
                    setOnClickListener {
                        if (scene.nodeId(6) == nodeId) modalClicks++ else nativeClicks++
                    }
                }
                row.addView(btn, android.widget.LinearLayout.LayoutParams(
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                ))
                return row
            }
            override fun sync(
                view: android.view.View, nodeId: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float, full: Boolean,
            ) = Unit
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
        }
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        fun buildScene(frameId: Long, overlayFlags: Int, topmostModal: Int, modalCtrl: Boolean): TestScene {
            val s = TestScene(capacity = 10, frameId = frameId)
                .node(1, 0, 0f, 0f, 300f, 400f)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 20f, 220f, 120f, 40f)
                .node(4, 1, 180f, 20f, 100f, 60f)
                .node(5, 2, 0f, 500f, 300f, 100f)
            val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
            s.scroll(2, 0f, 200f)
            val ct = s.table(compKey, 1)
            s.set(ct, 3, tagField, 1).primary(3, 1)
            if (modalCtrl) {
                s.node(6, 4, 190f, 30f, 80f, 40f)
                s.set(ct, 6, tagField, 1).primary(6, 1)
            }
            if (overlayFlags != 0) {
                s.overlay(4, 180f, 20f, 100f, 60f, overlayFlags, 1)
                    .facts(closeTarget = if (topmostModal != 0) 4 else 0, topmostModal = topmostModal)
            }
            return s
        }

        val surface = NvAndroidViewSurface(activity, 15, backend)
        surface.registerComponent(comp)
        activity.setContentView(surface)

        // 1. Scrolled native pointer owner yields raw touch (zero POINTER_DOWN/MOVE/UP) and receives native click.
        backend.nextScene = buildScene(1L, 0, 0, false)
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        val ctrlView = surface.findNativeViewForNodeId(backend.nextScene!!.id(3))!!

        backend.sentRings.clear()
        val d1 = MotionEvent.obtain(10L, 10L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val m1 = MotionEvent.obtain(10L, 15L, MotionEvent.ACTION_MOVE, 61f, 35f, 0)
        val u1 = MotionEvent.obtain(10L, 20L, MotionEvent.ACTION_UP, 61f, 35f, 0)
        surface.dispatchTouchEvent(d1); surface.dispatchTouchEvent(m1); surface.dispatchTouchEvent(u1)
        d1.recycle(); m1.recycle(); u1.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("enabled ownsNativePointer control must suppress raw pointer forwarding", 0, backend.sentRings.size)
        assertEquals("native child OnClickListener must still fire", 1, nativeClicks)

        // 2. Disabled native control returns ownsNativePointer=false -> raw pointer forwarding resumes.
        ctrlView.isEnabled = false
        (ctrlView as android.view.ViewGroup).getChildAt(0).isEnabled = false
        backend.sentRings.clear()
        val d2 = MotionEvent.obtain(30L, 30L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u2 = MotionEvent.obtain(30L, 40L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d2); surface.dispatchTouchEvent(u2)
        d2.recycle(); u2.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(1, nativeClicks)
        ctrlView.isEnabled = true
        ctrlView.getChildAt(0).isEnabled = true

        // 3. Non-modal light-dismiss popover open: tapping native control outside still closes popover without firing POINTER_DOWN.
        backend.nextScene = buildScene(2L, NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS, 0, false)
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        backend.sentRings.clear()
        val d3 = MotionEvent.obtain(50L, 50L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u3 = MotionEvent.obtain(50L, 60L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d3); surface.dispatchTouchEvent(u3)
        d3.recycle(); u3.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(1, backend.sentRings.size)
        assertEquals("close", backend.sentRings[0].customName(0))
        assertEquals(2, nativeClicks)

        // 4. Modal overlay open: tapping background native control is blocked by modal barrier (no native click),
        //    while tapping a native control INSIDE the modal still yields raw pointer and triggers its click.
        val modalScene = buildScene(3L, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 4, true)
        backend.nextScene = modalScene
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()

        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER }
        val d4 = MotionEvent.obtain(70L, 70L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u4 = MotionEvent.obtain(70L, 80L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d4); surface.dispatchTouchEvent(u4)
        d4.recycle(); u4.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue("modal barrier must forward raw touch instead of yielding to background native control", backend.sentRings.isNotEmpty())
        assertEquals("background native control must not click through modal", 2, nativeClicks)

        backend.sentRings.clear()
        backend.rawOutcomeHandler = { 0 }
        val d5 = MotionEvent.obtain(90L, 90L, MotionEvent.ACTION_DOWN, 220f, 50f, 0)
        val u5 = MotionEvent.obtain(90L, 100L, MotionEvent.ACTION_UP, 220f, 50f, 0)
        surface.dispatchTouchEvent(d5); surface.dispatchTouchEvent(u5)
        d5.recycle(); u5.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("native control inside open modal must suppress raw pointer forwarding", 0, backend.sentRings.size)
        assertEquals("native control inside open modal must still receive click", 1, modalClicks)
        surface.destroy()
    }

    private fun findTextView(root: android.view.View, label: String): TextView? {
        if (root is TextView && root.text.toString() == label) return root
        if (root is android.view.ViewGroup) {
            for (i in 0 until root.childCount) {
                val found = findTextView(root.getChildAt(i), label)
                if (found != null) return found
            }
        }
        return null
    }
}
