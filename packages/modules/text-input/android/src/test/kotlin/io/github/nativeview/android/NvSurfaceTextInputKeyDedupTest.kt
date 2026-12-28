package io.github.nativeview.android

import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import android.widget.EditText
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
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/**
 * Verifies symmetric single-dispatch key deduplication when [NvEditText] is mounted inside a real
 * [NvAndroidViewSurface] across hardware (`onKeyPreIme -> surface.dispatchKeyEvent`) and soft IME
 * (`InputConnection.sendKeyEvent -> cloned KeyEvent -> surface.dispatchKeyEvent`) paths.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvSurfaceTextInputKeyDedupTest {
    private class StubBackend : SurfaceBackend {
        val rings = ArrayList<EventRingReader>()
        var disposition: Int = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        var nextScene: TestScene? = null
        private var listener: SurfaceBackend.FrameListener? = null

        override fun setFrameListener(listener: SurfaceBackend.FrameListener?) { this.listener = listener }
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
        override fun drainEmittedEvents(): ByteArray = ByteArray(0)
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int, out: FloatArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun measureSurface(minW: Float, minH: Float, maxW: Float, maxH: Float, flags: Int): SurfaceMeasure = SurfaceMeasure(0f, 0f, 0f, 0f)
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
        override fun render(): Boolean {
            val s = nextScene ?: return false
            listener?.onFrame(s.reader(), this)
            listener?.afterFrame(this)
            return true
        }
        override fun lastError(): String = ""
        override fun runtimeSurface(): RuntimeSurface? = null
        override fun close() {}
        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            rings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
            return NvRuntimeAbi.STATUS_OK
        }
        override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val st = send(writer)
            if (outDisposition != null && outDisposition.isNotEmpty()) outDisposition[0] = disposition
            return st
        }
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
    }

    private fun countEvents(backend: StubBackend, table: Key64, kind: Int): Int =
        backend.rings.count { it.isEvent(table, kind) }

    @Test
    fun mountedEditTextInsideSurfaceDispatchesEveryKeyExactlyOnce() {
        val ctx = RuntimeEnvironment.getApplication()
        val backend = StubBackend()
        val s = TestScene(capacity = 8, frameId = 1L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 10f, 10f, 200f, 44f)
            .overlay(2, 0f, 0f, 300f, 200f, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 2)
            .facts(closeTarget = 2, topmostModal = 2)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.VALUE, "hello")
        backend.nextScene = s

        val surface = NvAndroidViewSurface(ctx, 99, backend)
        surface.renderer().registerComponent(NvTextInputAndroidComponent())
        assertTrue(backend.render())

        val edit = surface.findNativeViewForNodeId(s.id(4)) as EditText
        assertNotNull(edit)
        edit.requestFocus()
        val ic = edit.onCreateInputConnection(EditorInfo())
        assertNotNull(ic)

        val prevent = NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
        val pass = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH

        // 1. Hardware unprevented key: onKeyPreIme -> surface.dispatchKeyEvent -> edit.dispatchKeyEvent == 1 KEY_DOWN.
        backend.disposition = pass
        backend.rings.clear()
        val hwUnprevented = KeyEvent(100L, 100L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A, 0)
        assertFalse(edit.onKeyPreIme(KeyEvent.KEYCODE_A, hwUnprevented))
        surface.dispatchKeyEvent(hwUnprevented)
        assertEquals(1, countEvents(backend, NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN))

        // 2. Hardware prevented keys (Tab, Shift+Tab, Enter, Ctrl+Z): consumed in onKeyPreIme, 1 KEY_DOWN each.
        backend.disposition = prevent
        backend.rings.clear()
        val tab = KeyEvent(200L, 200L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB, 0)
        assertTrue(edit.onKeyPreIme(KeyEvent.KEYCODE_TAB, tab))
        val shiftTab = KeyEvent(201L, 201L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB, 0, KeyEvent.META_SHIFT_ON)
        assertTrue(edit.onKeyPreIme(KeyEvent.KEYCODE_TAB, shiftTab))
        val enter = KeyEvent(202L, 202L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0)
        assertTrue(edit.onKeyPreIme(KeyEvent.KEYCODE_ENTER, enter))
        val ctrlZ = KeyEvent(203L, 203L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_Z, 0, KeyEvent.META_CTRL_ON)
        assertTrue(edit.onKeyPreIme(KeyEvent.KEYCODE_Z, ctrlZ))
        assertEquals(4, countEvents(backend, NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertEquals(0, countEvents(backend, TextInput.KEY, TextInput.Event.SUBMIT))

        // 3. Soft IME InputConnection.sendKeyEvent followed by cloned KeyEvent in ViewRootImpl -> surface.dispatchKeyEvent == 1 KEY_DOWN.
        backend.disposition = pass
        backend.rings.clear()
        val imeOrig = KeyEvent(300L, 300L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0)
        val imeClone = KeyEvent(imeOrig)
        ic!!.sendKeyEvent(imeOrig)
        surface.dispatchKeyEvent(imeClone)
        assertEquals(1, countEvents(backend, NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN))

        // 4. Composing key: onKeyPreIme -> surface.dispatchKeyEvent dispatches once with COMPOSING and never swallows.
        backend.disposition = prevent
        backend.rings.clear()
        assertTrue(ic.setComposingText("ni", 1))
        val compEnter = KeyEvent(400L, 400L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0)
        assertFalse(edit.onKeyPreIme(KeyEvent.KEYCODE_ENTER, compEnter))
        surface.dispatchKeyEvent(compEnter)
        val compDowns = backend.rings.filter { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        assertEquals(1, compDowns.size)
        assertTrue((compDowns.first().flags(0) and NvAbi.EVENT_FLAG_COMPOSING) != 0)
        assertTrue(ic.finishComposingText())

        // 5. Close key (KEYCODE_BACK) routes cleanly via NvBackCloseRequest (exactly 1 KEY_DOWN via KeySink, no duplicate).
        backend.rings.clear()
        val back = KeyEvent(500L, 500L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 0)
        assertTrue(edit.onKeyPreIme(KeyEvent.KEYCODE_BACK, back))
        assertTrue(surface.dispatchKeyEvent(back))
        val backDowns = backend.rings.filter { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        assertEquals(1, backDowns.size)
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, backDowns.first().key(0))
        assertEquals(s.id(4), backDowns.first().node(0))

        // 6. Disabled EditText: late InputConnection.sendKeyEvent dispatches 0 KEY_DOWN events.
        backend.rings.clear()
        edit.isEnabled = false
        ic.sendKeyEvent(KeyEvent(600L, 600L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0))
        assertEquals(0, countEvents(backend, NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN))

        surface.destroy()
    }
}
