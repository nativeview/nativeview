package io.github.nativeview.android

import android.app.Activity
import android.os.Bundle
import android.view.KeyEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/**
 * Robolectric Activity-level tests for Android TV Back / Escape / Gamepad-B forwarding through
 * [NvAndroidViewSurface] (`[INV:close-request-single-path]`).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TvBackForwardingTest {
    /** Minimal hosting Activity matching `NvMainActivity`'s `dispatchKeyEvent`, `onBackPressed`, and API 33+ `OnBackInvokedDispatcher`. */
    class HostActivity : Activity() {
        var surface: NvAndroidViewSurface? = null
        var superBackCount: Int = 0
        val backCallbacks = ArrayList<android.window.OnBackInvokedCallback>()
        private val testBackDispatcher = object : android.window.OnBackInvokedDispatcher {
            override fun registerOnBackInvokedCallback(priority: Int, callback: android.window.OnBackInvokedCallback) {
                backCallbacks.add(callback)
            }
            override fun unregisterOnBackInvokedCallback(callback: android.window.OnBackInvokedCallback) {
                backCallbacks.remove(callback)
            }
        }

        override fun getOnBackInvokedDispatcher(): android.window.OnBackInvokedDispatcher = testBackDispatcher

        override fun onCreate(savedInstanceState: Bundle?) {
            super.onCreate(savedInstanceState)
        }

        fun attach(view: NvAndroidViewSurface) {
            surface = view
            setContentView(view)
        }

        override fun dispatchKeyEvent(event: KeyEvent): Boolean {
            val s = surface
            if (s != null) {
                return s.dispatchActivityKeyEvent(event) { super.dispatchKeyEvent(event) }
            }
            return super.dispatchKeyEvent(event)
        }

        @Suppress("DEPRECATION")
        override fun onBackPressed() {
            val s = surface
            if (s != null && s.handleBackPressed()) return
            superBackCount++
            super.onBackPressed()
        }
    }

    private class RecordingBackend : SurfaceBackend {
        var activeFrameListener: SurfaceBackend.FrameListener? = null
        var nextScene: TestScene? = null
        var dispositionForEvent: ((EventRingReader) -> Int)? = null
        val sent = ArrayList<EventRingReader>()

        override fun setFrameListener(listener: SurfaceBackend.FrameListener?) {
            activeFrameListener = listener
        }
        override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {}
        override fun attachApp(libraryPath: String?, carryState: Boolean): Int = NvRuntimeAbi.STATUS_OK
        override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int =
            NvRuntimeAbi.STATUS_OK
        override fun detachApp(): Int = NvRuntimeAbi.STATUS_OK
        override fun pair(uri: String?, token: String?): Int = NvRuntimeAbi.STATUS_OK
        override fun unpair(): Int = NvRuntimeAbi.STATUS_OK
        override fun isPaired(): Boolean = false
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = NvRuntimeAbi.STATUS_OK
        override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun drainEmittedEvents(): ByteArray? = null
        override fun measureSurface(
            minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float,
            flags: Int, outMeasure: FloatArray?,
        ): Int = NvRuntimeAbi.STATUS_UNSUPPORTED
        override fun measureSurface(
            minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int,
        ): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun render(): Boolean {
            val s = nextScene ?: return false
            activeFrameListener?.onFrame(s.reader(), this)
            activeFrameListener?.afterFrame(this)
            return true
        }
        override fun lastError(): String = ""
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun dispatchesSynchronously(): Boolean = true
        override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun send(writer: FrameHost.EventWriter): Int = sendEx(writer, null)
        override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            sent.add(reader)
            val disp = dispositionForEvent?.invoke(reader) ?: NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
            if (outDisposition != null && outDisposition.isNotEmpty()) outDisposition[0] = disp
            return NvRuntimeAbi.STATUS_OK
        }
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
        override fun close() {}
    }

    private fun plainScene(frameId: Long): TestScene =
        TestScene(capacity = 8, frameId = frameId).node(1, 0, 0f, 0f, 960f, 540f)

    private fun modalScene(frameId: Long): TestScene =
        TestScene(capacity = 8, frameId = frameId)
            .node(1, 0, 0f, 0f, 960f, 540f)
            .node(4, 1, 100f, 80f, 400f, 240f)
            .overlay(4, 100f, 80f, 400f, 240f, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 2)
            .facts(closeTarget = 4, topmostModal = 4)

    private fun mountHost(backend: RecordingBackend): Pair<HostActivity, NvAndroidViewSurface> {
        val controller = Robolectric.buildActivity(HostActivity::class.java).setup()
        val activity = controller.get()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        activity.attach(surface)
        return activity to surface
    }

    @Test
    fun backClosesOpenOverlayAndKeepsActivityAlive() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)
        backend.nextScene = modalScene(1L)
        surface.render()

        // Closing the modal synchronously on KeyDown still keeps repeat + UP consumed.
        backend.dispositionForEvent = { reader ->
            if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN)) {
                backend.nextScene = plainScene(2L)
                surface.render()
            }
            NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        }

        val down = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)
        val repeat = KeyEvent(0L, 10L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 1)
        val up = KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK)

        assertTrue("overlay Back DOWN must be consumed", activity.dispatchKeyEvent(down))
        assertTrue("overlay Back repeat must remain consumed after overlay closes", activity.dispatchKeyEvent(repeat))
        assertTrue("overlay Back UP must remain consumed", activity.dispatchKeyEvent(up))
        assertFalse("Activity must stay alive when Back closes an overlay", activity.isFinishing)
        assertEquals(0, activity.superBackCount)

        assertEquals(3, backend.sent.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        assertTrue(backend.sent[0].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertTrue((backend.sent[1].flags(0) and NvAbi.EVENT_FLAG_MOD_REPEAT) != 0)
        assertTrue(backend.sent[2].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_UP))
        // Hosts never synthesize a host-side Overlay.close event for Back.
        assertTrue(backend.sent.none { it.tableBits(0) == NvTables.Overlay.KEY.value() })
        surface.destroy()
    }

    @Test
    fun backConsumedByRuntimeWithoutOverlayKeepsActivityAlive() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)
        backend.nextScene = plainScene(1L)
        surface.render()

        // Simulates TvRuntimeInput::run (on_back) returning Disposition::ConsumedPreventDefault.
        backend.dispositionForEvent = { reader ->
            if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN)
                && reader.key(0) == NvSceneFacts.CLOSE_KEY_GO_BACK
                && (reader.flags(0) and NvAbi.EVENT_FLAG_MOD_REPEAT) == 0
            ) {
                NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED
            } else {
                NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
            }
        }

        val down = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)
        val repeat = KeyEvent(0L, 10L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 1)
        val up = KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK)

        assertTrue("runtime-consumed TV Back DOWN must not leak to Activity", activity.dispatchKeyEvent(down))
        assertTrue("repeat of runtime-consumed TV Back must stay consumed", activity.dispatchKeyEvent(repeat))
        assertTrue("UP of runtime-consumed TV Back must stay consumed", activity.dispatchKeyEvent(up))
        assertFalse("Activity must stay alive when TV router consumes Back", activity.isFinishing)
        assertEquals(0, activity.superBackCount)
        assertEquals(3, backend.sent.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        surface.destroy()
    }

    @Test
    fun unhandledBackFallsThroughToActivityFinishWithoutDuplicateDispatch() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)
        backend.nextScene = plainScene(1L)
        surface.render()

        val down = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)
        val up = KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK)

        // Dispatch DOWN then UP through Activity; super.dispatchKeyEvent invokes onBackPressed() on UP.
        activity.dispatchKeyEvent(down)
        activity.dispatchKeyEvent(up)

        assertTrue("unhandled Back must finish Activity", activity.isFinishing)
        assertEquals("super.onBackPressed() must run once", 1, activity.superBackCount)
        assertEquals(
            "unhandled Back must forward GoBack DOWN + UP once (zero duplicate dispatch from onBackPressed)",
            2,
            backend.sent.size,
        )
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        assertTrue(backend.sent[0].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[1].key(0))
        assertTrue(backend.sent[1].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_UP))
        surface.destroy()
    }

    @Test
    @Suppress("DEPRECATION")
    fun directActivityOnBackPressedForwardsGoBackAndRespectsDisposition() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)
        backend.nextScene = plainScene(1L)
        surface.render()

        // 1. Runtime consumes Back -> Activity stays alive.
        backend.dispositionForEvent = { NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED }
        activity.onBackPressed()
        assertFalse("Activity stays alive when direct onBackPressed is consumed", activity.isFinishing)
        assertEquals(0, activity.superBackCount)
        assertEquals(2, backend.sent.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        assertTrue(backend.sent[0].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertTrue(backend.sent[1].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_UP))

        // 2. Runtime passes through -> Activity calls super.onBackPressed() and finishes.
        backend.sent.clear()
        backend.dispositionForEvent = { NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH }
        activity.onBackPressed()
        assertTrue("Activity finishes when direct onBackPressed is unhandled", activity.isFinishing)
        assertEquals(1, activity.superBackCount)
        assertEquals(2, backend.sent.size)
        surface.destroy()
    }

    @Test
    fun tvGamepadButtonBAndEscapeRouteThroughCloseRequestSinglePath() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)
        backend.nextScene = plainScene(1L)
        surface.render()

        backend.dispositionForEvent = { reader ->
            if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN)
                && (reader.key(0) == NvSceneFacts.CLOSE_KEY_GO_BACK || reader.key(0) == NvSceneFacts.CLOSE_KEY_ESCAPE)
            ) {
                NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED
            } else {
                NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
            }
        }

        // Gamepad B button maps to GoBack and is consumed when runtime handles Back.
        assertTrue(activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BUTTON_B)))
        assertTrue(activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_B)))
        // Lone UP without a prior DOWN is dropped.
        assertFalse(activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BUTTON_B)))

        // Hardware Escape maps to Escape and is consumed when runtime handles it.
        assertTrue(activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ESCAPE)))
        assertTrue(activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ESCAPE)))

        assertFalse(activity.isFinishing)
        assertEquals(4, backend.sent.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[1].key(0))
        assertEquals(NvSceneFacts.CLOSE_KEY_ESCAPE, backend.sent[2].key(0))
        assertEquals(NvSceneFacts.CLOSE_KEY_ESCAPE, backend.sent[3].key(0))
        surface.destroy()
    }

    @Test
    fun api33PredictiveBackRegistersOnBackInvokedForBackHandlerFactAndRespectsDisposition() {
        val backend = RecordingBackend()
        val (activity, surface) = mountHost(backend)

        // 1. Plain scene with neither overlay nor back handler -> no callback registered (predictive back intact).
        backend.nextScene = plainScene(1L)
        surface.render()
        assertTrue(
            "no OnBackInvokedCallback when closeTarget == 0 && !backHandler",
            activity.backCallbacks.isEmpty(),
        )

        // 2. Runtime publishes back_handler = 1 (e.g. TvRuntimeInput::with_on_back) with closeTarget == 0.
        backend.nextScene = plainScene(2L).facts(closeTarget = 0, topmostModal = 0, backHandler = true)
        surface.render()
        assertEquals(
            "OnBackInvokedCallback must register on API 33+ when backHandler fact is set",
            1,
            activity.backCallbacks.size,
        )

        // 2a. Runtime consumes GoBack -> Activity stays alive and callback stays registered.
        backend.dispositionForEvent = { NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED }
        activity.backCallbacks.last().onBackInvoked()
        assertFalse("Activity must stay alive when API 33+ OnBackInvokedCallback is consumed by runtime", activity.isFinishing)
        assertEquals(1, activity.backCallbacks.size)
        assertEquals(2, backend.sent.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backend.sent[0].key(0))
        assertTrue(backend.sent[0].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertTrue(backend.sent[1].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_UP))

        // 2a'. Runtime prevents default on GoBack (e.g. Router SystemBackBridge) -> Activity stays alive too.
        backend.sent.clear()
        backend.dispositionForEvent = { NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT }
        activity.backCallbacks.last().onBackInvoked()
        assertFalse("Activity must stay alive when GoBack returns CONSUMED_PREVENT_DEFAULT", activity.isFinishing)
        assertEquals(1, activity.backCallbacks.size)
        assertEquals(2, backend.sent.size)

        // 2b. Runtime passes through (e.g. TV root route) -> callback unregisters and Activity finishes cleanly.
        backend.sent.clear()
        backend.dispositionForEvent = { NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH }
        activity.backCallbacks.last().onBackInvoked()
        assertTrue("Activity must finish when API 33+ OnBackInvokedCallback passes Back through at root", activity.isFinishing)
        assertTrue("OnBackInvokedCallback must unregister after unhandled root Back", activity.backCallbacks.isEmpty())
        assertEquals(2, backend.sent.size)
        surface.destroy()
    }
}
