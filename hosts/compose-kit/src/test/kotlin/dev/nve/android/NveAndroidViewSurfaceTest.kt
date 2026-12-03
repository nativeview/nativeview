package dev.nve.android

import android.content.ContextWrapper
import android.content.res.Configuration
import android.view.KeyEvent
import android.view.View.MeasureSpec
import android.widget.FrameLayout
import android.widget.TextView
import dev.nve.compose.TestScene
import dev.nve.host.BinReader
import dev.nve.host.BinTag
import dev.nve.host.BinWriter
import dev.nve.host.EventRingReader
import dev.nve.host.EventRingWriter
import dev.nve.host.FrameHost
import dev.nve.host.Key64
import dev.nve.host.NativeRuntime
import dev.nve.host.RuntimeSurface
import dev.nve.host.SurfaceMeasure
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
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

/** Robolectric unit tests for the reusable zero-Compose [NveAndroidViewSurface]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveAndroidViewSurfaceTest {
    private class FakeSurfaceBackend : NveAndroidViewSurface.SurfaceBackend {
        var activeFrameListener: NveAndroidViewSurface.SurfaceBackend.FrameListener? = null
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
        var propsStatus: Int = NveRuntimeAbi.STATUS_OK
        var nextMeasure: SurfaceMeasure? = SurfaceMeasure(120f, 44f, Float.NaN, Float.NaN)
        var lastMeasureArgs: FloatArray? = null
        var lastMeasureFlags: Int = 0
        var nextScene: TestScene? = null
        var error: String = ""
        val sentRings = ArrayList<EventRingReader>()

        override fun setFrameListener(listener: NveAndroidViewSurface.SurfaceBackend.FrameListener?) {
            activeFrameListener = listener
        }

        override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {
            emittedConsumer = consumer
        }

        override fun attachApp(libraryPath: String?, carryState: Boolean): Int {
            attachedPath = libraryPath
            attachedSymbol = "nve_get_interface"
            attachedCarryState = carryState
            paired = false
            return NveRuntimeAbi.STATUS_OK
        }

        override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int {
            attachedPath = libraryPath
            attachedSymbol = symbolName
            attachedCarryState = carryState
            paired = false
            return NveRuntimeAbi.STATUS_OK
        }

        override fun detachApp(): Int {
            attachedPath = null
            attachedSymbol = null
            return NveRuntimeAbi.STATUS_OK
        }

        override fun pair(uri: String?, token: String?): Int {
            pairedUri = uri
            pairedToken = token
            paired = true
            return NveRuntimeAbi.STATUS_OK
        }

        override fun unpair(): Int {
            paired = false
            return NveRuntimeAbi.STATUS_OK
        }

        override fun isPaired(): Boolean = paired

        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int {
            lastViewport = floatArrayOf(widthDp, heightDp, density)
            return NveRuntimeAbi.STATUS_OK
        }

        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
            activeTextMeasurer = measurer
            return NveRuntimeAbi.STATUS_OK
        }

        override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int {
            lastProps = binMap?.copyOf()
            if (outChanged != null && outChanged.isNotEmpty()) {
                outChanged[0] = propsStatus == NveRuntimeAbi.STATUS_OK && propsChangedResult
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
        ): SurfaceMeasure? {
            lastMeasureArgs = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
            lastMeasureFlags = flags
            return nextMeasure
        }

        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int {
            intrinsicListener = listener
            return NveRuntimeAbi.STATUS_OK
        }

        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NveRuntimeAbi.STATUS_OK

        override fun render(): Boolean {
            renderCalls++
            val s = nextScene ?: return false
            activeFrameListener?.onFrame(s.reader(), this)
            return true
        }

        override fun lastError(): String = error
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun dispatchesSynchronously(): Boolean = !paired
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NveRuntimeAbi.STATUS_OK
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            sentRings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
            return NveRuntimeAbi.STATUS_OK
        }

        override fun close() {
            closed = true
        }
    }

    @Test
    fun constructsSafelyWithoutActivityAndRendersFrames() {
        val appContext = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 40f)
        val text = scene.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        scene.set(text, 2, NveTables.Text.TEXT, "Embedded NVE")
        backend.nextScene = scene

        val view = NveAndroidViewSurface(appContext, 11, backend)
        assertEquals(11, view.surfaceId)
        assertNotNull(backend.activeTextMeasurer)
        assertEquals(NveRuntimeAbi.STATUS_OK, view.attachApp("/data/app/libdemo.so", false))
        assertEquals("/data/app/libdemo.so", backend.attachedPath)
        assertEquals(1, backend.renderCalls)

        val label = view.findNativeViewForNodeId(scene.id(2)) as? TextView
        assertNotNull(label)
        assertEquals("Embedded NVE", label!!.text.toString())

        assertEquals(
            NveRuntimeAbi.STATUS_OK,
            view.attachAppSymbol("/data/app/libbundle.so", "nve_get_interface_card", true),
        )
        assertEquals("nve_get_interface_card", backend.attachedSymbol)
        assertTrue(backend.attachedCarryState)

        assertEquals(NveRuntimeAbi.STATUS_OK, view.pair("ws://127.0.0.1:9001", "secret"))
        assertTrue(view.isPaired)
        assertEquals("ws://127.0.0.1:9001", backend.pairedUri)
        assertEquals("secret", backend.pairedToken)

        view.destroy()
        assertTrue(view.isDestroyed)
        assertTrue(backend.closed)
        assertNull(backend.activeTextMeasurer)
        assertNull(backend.intrinsicListener)
        // Idempotent second destroy.
        view.destroy()
    }

    @Test
    fun constructsWithWrappedActivityContext() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).create().get()
        val wrapped = ContextWrapper(activity)
        val backend = FakeSurfaceBackend()
        val view = NveAndroidViewSurface(wrapped, 5, backend)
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
        val view = NveAndroidViewSurface(context, 1, backend)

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
        assertEquals(NveRuntimeAbi.MEASURE_FLAG_DRY_RUN, backend.lastMeasureFlags)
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
            NveRuntimeAbi.MEASURE_FLAG_DRY_RUN or NveRuntimeAbi.MEASURE_FLAG_IDEAL,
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
        val view = NveAndroidViewSurface(context, 1, backend)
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
        val view = NveAndroidViewSurface(context, 3, backend)

        val pw = BinWriter()
        val pm = pw.beginMap(1)
        pw.writeMapKey("count")
        pw.writeI64(42L)
        pw.end(pm)
        val propBytes = pw.toByteArray()

        assertTrue(view.setPropsBytes(propBytes))
        assertArrayEquals(propBytes, backend.lastProps)
        assertEquals(1, backend.renderCalls)

        backend.propsStatus = NveRuntimeAbi.STATUS_INVALID_ARG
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
        assertEquals(NveRuntimeAbi.STATUS_OK, view.dispatchCustomEvent("reset", evPayload))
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
        val view = NveAndroidViewSurface(context, 2, backend)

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

        view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A))
        assertEquals(1, backend.sentRings.size)
        assertEquals(NveAbi.INTERACTION_EVENT_KEY_DOWN, backend.sentRings[0].event(0))
        view.destroy()
    }
}
