package io.github.nativeview.modules.textinput.compose

import android.view.View
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputSelectionPolicy
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Robolectric Compose UI tests for `nv.text_input` selection tracking and controlled `selection_gen` sync. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTextInputComposeSelectionTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val rings = ArrayList<EventRingReader>()
        var synchronous = true
        var nextFrame = 1L
        var onSend: ((EventRingReader) -> Unit)? = null

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}

        override fun start(source: NvSource): Int {
            synchronous = source is NvSource.App
            return 0
        }

        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0

        override fun render(): Boolean {
            scene.frameId = nextFrame++
            listener?.invoke(scene.reader(), NvResourceLookup { null })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            rings.add(reader)
            onSend?.invoke(reader)
            return 0
        }

        override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = 0
        override fun pressHit(xDp: Float, yDp: Float): Long = 0L
        override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun drainEmittedEvents(): ByteArray? = null
        override fun snapshotState(): ByteArray? = null
        override fun restoreState(state: ByteArray): Int = 0
        override fun saveStateFile(path: String, schemaVersion: Int): Int = 0
        override fun restoreStateFile(path: String, schemaVersion: Int): Int = 0
        override fun clearStateFile(path: String): Int = 0
        override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = 0
        override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun measureSurface(minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = 0
        override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = 0
        override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = 0
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = 0
        override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = 0
        override val dispatchIsSynchronous: Boolean get() = synchronous
        override val lastError: String = ""
        override fun close() {}
    }

    private fun registry() = NvComposeComponentRegistry().register(NvTextInputComposeComponent())

    private fun fieldScene(
        value: String,
        valueGen: Int = 0,
        selectionStart: Int = 0,
        selectionEnd: Int = 0,
        selectionGen: Int = 0,
        listeners: Int = TextInput.Listeners.CHANGE or TextInput.Listeners.SELECTION_CHANGE,
        frameDirty: IntArray? = null,
    ): TestScene {
        val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 10f, 10f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, value)
        if (valueGen != 0) s.set(inp, 3, TextInput.VALUE_GEN, valueGen)
        if (selectionStart != 0) s.set(inp, 3, TextInput.SELECTION_START, selectionStart)
        if (selectionEnd != 0) s.set(inp, 3, TextInput.SELECTION_END, selectionEnd)
        if (selectionGen != 0) s.set(inp, 3, TextInput.SELECTION_GEN, selectionGen)
        if (listeners != 0) s.setEvents(inp, 3, TextInput.EVENTS_WORD, listeners)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "field")
        s.dirty = frameDirty
        return s
    }

    private fun currentSelectionRange(): TextRange? =
        compose.onNodeWithTag("field")
            .fetchSemanticsNode()
            .config
            .getOrNull(SemanticsProperties.TextSelectionRange)

    @Test
    fun snapshotCapturesSelectionFields() {
        val s = fieldScene(
            value = "hello",
            valueGen = 2,
            selectionStart = 1,
            selectionEnd = 4,
            selectionGen = 3,
        )
        val state = NvSceneState()
        NvSceneCapture.capture(s.reader(), NvResourceLookup { null }, state, registry())
        val snap = state[s.id(3)]!!.component as NvTextInputSnapshot
        assertEquals(1, snap.selectionStart)
        assertEquals(4, snap.selectionEnd)
        assertEquals(3, snap.selectionGen)
    }

    @Test
    fun controlledSelectionGenSyncsAfterValueClampsSurrogatesSupportsDirectionAndSuppressesEcho() {
        // "a😀b": bytes a=0..1, 😀=1..5, b=5..6; u16: a=0..1, 😀=1..3, b=3..4
        val host = FakeRuntimeHost(
            fieldScene(
                value = "a\uD83D\uDE00b",
                selectionStart = 1,
                selectionEnd = 5,
                selectionGen = 1,
            ),
        )
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        assertEquals(TextRange(1, 3), currentSelectionRange())
        assertTrue("controlled mount selection must not echo", host.rings.isEmpty())

        // Same-frame value update + backward selection_gen with mid-emoji & past-end UTF-8 clamping.
        // "x😀y": start=99 -> u16 4 (6 bytes), end=3 (mid-emoji) -> u16 1 (1 byte).
        host.scene = fieldScene(
            value = "x\uD83D\uDE00y",
            valueGen = 1,
            selectionStart = 99,
            selectionEnd = 3,
            selectionGen = 2,
            frameDirty = intArrayOf(3),
        )
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()

        compose.onNodeWithTag("field").assertTextEquals("x\uD83D\uDE00y")
        assertEquals(TextRange(4, 1), currentSelectionRange())
        assertTrue("controlled value + selection_gen must not echo", host.rings.isEmpty())

        // User changes selection via semantics -> emits SelectionChange with directional UTF-8 offsets.
        compose.onNodeWithTag("field").performSemanticsAction(SemanticsActions.SetSelection) { action ->
            action(3, 1, false)
        }
        compose.waitForIdle()
        val selEvents = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) }
        assertEquals(1, selEvents.size)
        assertEquals(5, selEvents.single().payloadU32(0, 0)) // u16 3 -> byte 5 (after emoji)
        assertEquals(1, selEvents.single().payloadU32(0, 1)) // u16 1 -> byte 1 (after 'x')
        assertEquals(NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, selEvents.single().payloadU32(0, 2))
        assertEquals(0, selEvents.single().bytesLen(0))

        // Unchanged selection_gen leaves user selection intact.
        host.scene = fieldScene(
            value = "x\uD83D\uDE00y",
            valueGen = 1,
            selectionStart = 0,
            selectionEnd = 0,
            selectionGen = 2,
            frameDirty = intArrayOf(3),
        )
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        assertEquals(TextRange(3, 1), currentSelectionRange())
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })

        // Repeating identical user selection does not emit duplicate SelectionChange.
        compose.onNodeWithTag("field").performSemanticsAction(SemanticsActions.SetSelection) { action ->
            action(3, 1, false)
        }
        compose.waitForIdle()
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun userEditAttachesSelectionPayloadOnChangeAndListenerBitGatesSelectionChange() {
        val host = FakeRuntimeHost(
            fieldScene(
                value = "a\uD83D\uDE00",
                listeners = TextInput.Listeners.CHANGE,
            ),
        )
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        // Without SELECTION_CHANGE listener, selection changes emit nothing.
        compose.onNodeWithTag("field").performSemanticsAction(SemanticsActions.SetSelection) { action ->
            action(0, 1, false)
        }
        compose.waitForIdle()
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })

        // User edit attaches post-edit UTF-8 caret on CHANGE payload.
        host.rings.clear()
        compose.onNodeWithTag("field").performTextReplacement("a\uD83D\uDE00!")
        compose.waitForIdle()
        val change = host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }
        assertEquals("a\uD83D\uDE00!", change.text(0))
        assertEquals(6, change.payloadU32(0, 0))
        assertEquals(6, change.payloadU32(0, 1))
        assertEquals(NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, change.payloadU32(0, 2))
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun imeCompositionSuppressesSelectionChangeAndReplaysDeferredSelectionGenOnCancel() {
        val host = FakeRuntimeHost(
            fieldScene(
                value = "hello",
                valueGen = 1,
                selectionStart = 5,
                selectionEnd = 5,
                selectionGen = 1,
            ),
        )
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("field").requestFocus()
        compose.waitForIdle()
        host.rings.clear()

        // Active IME composition suppresses SelectionChange.
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())!!
            ic.setComposingText("world", 1)
        }
        compose.waitForIdle()
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        // App bumps selection_gen mid-composition -> deferred.
        host.scene = fieldScene(
            value = "hello",
            valueGen = 1,
            selectionStart = 1,
            selectionEnd = 4,
            selectionGen = 2,
            frameDirty = intArrayOf(3),
        )
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("helloworld")

        // Cancel composition -> deferred selection_gen replays cleanly with zero echo.
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())!!
            ic.beginBatchEdit()
            ic.setComposingText("", 1)
            ic.finishComposingText()
            ic.endBatchEdit()
        }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("hello")
        assertEquals(TextRange(1, 4), currentSelectionRange())
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun synchronousVerdictAppliesTransformedValueAndSelectionGenAtomically() {
        val host = FakeRuntimeHost(fieldScene(value = "ab"))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))
        host.onSend = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                host.scene = fieldScene(
                    value = "[${ring.text(0)}]",
                    valueGen = 1,
                    selectionStart = 1,
                    selectionEnd = 4,
                    selectionGen = 1,
                    frameDirty = intArrayOf(3),
                )
                host.render()
            }
        }
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("field").performTextInput("c")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("[abc]")
        assertEquals(TextRange(1, 4), currentSelectionRange())
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun imeCommitConsumesDeferredSelectionGenWithAsyncDispatch() =
        assertImeCommitDoesNotYankCaret(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))

    @Test
    fun imeCommitConsumesDeferredSelectionGenWithSynchronousVerdict() =
        assertImeCommitDoesNotYankCaret(NvSource.App("/libnv_app.so"))

    private fun assertImeCommitDoesNotYankCaret(source: NvSource) {
        val host = FakeRuntimeHost(fieldScene(value = "hello"))
        val controller = NvSurfaceController(host, registry())
        controller.start(source)
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()
        compose.onNodeWithTag("field").requestFocus()
        compose.waitForIdle()
        host.rings.clear()

        compose.runOnIdle { hostView!!.onCreateInputConnection(EditorInfo())!!.setComposingText("world", 1) }
        compose.waitForIdle()

        // App requests caret (1, 1) with selection_gen = 1 while the IME is composing -> deferred.
        host.scene = fieldScene(value = "hello", selectionStart = 1, selectionEnd = 1, selectionGen = 1, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("helloworld")

        // Accepting app: its verdict frame echoes the committed text and still carries selection_gen = 1.
        host.onSend = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                host.scene = fieldScene(
                    value = ring.text(0),
                    selectionStart = 1,
                    selectionEnd = 1,
                    selectionGen = 1,
                    frameDirty = intArrayOf(3),
                )
                if (host.synchronous) host.render()
            }
        }
        compose.runOnIdle { hostView!!.onCreateInputConnection(EditorInfo())!!.finishComposingText() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("helloworld")
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals("commit keeps the user's caret", TextRange(10), currentSelectionRange())

        // The next frame still carrying selection_gen = 1 must not yank the caret back to (1, 1).
        host.onSend = null
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        assertEquals("stale selection_gen must not yank the caret", TextRange(10), currentSelectionRange())

        // A fresh generation still applies, without echoing a SelectionChange.
        host.scene = fieldScene(value = "helloworld", selectionStart = 2, selectionEnd = 7, selectionGen = 2, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        assertEquals(TextRange(2, 7), currentSelectionRange())
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }
}
