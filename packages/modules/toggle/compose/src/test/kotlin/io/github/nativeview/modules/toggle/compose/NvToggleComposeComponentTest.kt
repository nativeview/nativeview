package io.github.nativeview.modules.toggle.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsToggleable
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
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
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.toggle.generated.NvToggleTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Full Robolectric Compose UI tests for [NvToggleComposeComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvToggleComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(
        var scene: TestScene,
        override val handlesRawPointer: Boolean = false,
        var rawPointerOutcome: Int = 0,
    ) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val presses = ArrayList<Triple<Int, Float, Float>>()
        val rawPointerUpCount = IntArray(1)
        var nextFrame = 1L

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NvSource): Int = 0
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0

        override fun render(): Boolean {
            scene.frameId = nextFrame++
            listener?.invoke(scene.reader(), NvResourceLookup { null })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int = sendEx(write, null)

        override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            for (i in 0 until reader.count()) {
                if (reader.isRawPointer(i)) {
                    if (reader.event(i) == NvAbi.INTERACTION_EVENT_POINTER_UP) {
                        rawPointerUpCount[0]++
                        if (outDisposition != null && outDisposition.size > 1) {
                            outDisposition[1] = rawPointerOutcome
                        }
                    }
                } else if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i)) {
                    presses.add(Triple(reader.node(i), reader.payloadF32(i, 0), reader.payloadF32(i, 1)))
                }
            }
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
        override val dispatchIsSynchronous: Boolean = true
        override val lastError: String = ""
        override fun close() {}
    }

    private fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun registry() = NvComposeComponentRegistry().register(NvToggleComposeComponent())

    @Test
    fun mountsMaterial3SwitchDispatchesPressAndHonorsDisabledStates() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 60f, 36f) // checked + tint + label
            .node(3, 1, 0f, 44f, 60f, 36f) // unchecked
            .node(4, 1, 0f, 88f, 60f, 36f) // own disabled
            .node(5, 1, 0f, 132f, 100f, 44f) // disabled parent
            .node(6, 5, 0f, 132f, 60f, 36f) // ancestor-disabled child (surface-absolute coords)

        val tbl = scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
        tbl.set(2, NvToggleTables.Toggle.CHECKED, true)
            .set(2, NvToggleTables.Toggle.LABEL, "Wi-Fi")
            .set(2, NvToggleTables.Toggle.TINT, packRgba(34, 197, 94))
        tbl.set(3, NvToggleTables.Toggle.CHECKED, false)
        tbl.set(4, NvToggleTables.Toggle.CHECKED, true)
            .set(4, NvToggleTables.Toggle.DISABLED, true)
        tbl.set(6, NvToggleTables.Toggle.CHECKED, false)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(5, NvTables.Interaction.DISABLED, true)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sw-on")
            .set(3, NvTables.DebugId.TEST_ID, "sw-off")
            .set(4, NvTables.DebugId.TEST_ID, "sw-disabled")
            .set(6, NvTables.DebugId.TEST_ID, "sw-ancestor-disabled")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 220.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sw-on").assertIsToggleable().assertIsOn().assertIsEnabled()
        compose.onNodeWithContentDescription("Wi-Fi").assertIsDisplayed()
        compose.onNodeWithTag("sw-off").assertIsToggleable().assertIsOff().assertIsEnabled()
        compose.onNodeWithTag("sw-disabled").assertIsToggleable().assertIsOn().assertIsNotEnabled()
        compose.onNodeWithTag("sw-ancestor-disabled").assertIsToggleable().assertIsOff().assertIsNotEnabled()

        compose.onNodeWithTag("sw-on").performClick()
        compose.onNodeWithTag("sw-off").performClick()
        compose.waitForIdle()

        assertEquals(2, host.presses.size)
        assertEquals(Triple(scene.id(2), 30f, 18f), host.presses[0])
        assertEquals(Triple(scene.id(3), 30f, 18f), host.presses[1])
    }

    @Test
    fun liveRawPointerTargetedSuppressesDuplicateComposePress() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 64f, 40f)
        scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, false)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sw-live")

        val host = FakeRuntimeHost(
            scene = scene,
            handlesRawPointer = true,
            rawPointerOutcome = NvRuntimeAbi.POINTER_OUTCOME_TARGETED,
        )
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 100.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sw-live").performTouchInput { click() }
        compose.waitForIdle()

        assertEquals("raw pointer UP dispatched once", 1, host.rawPointerUpCount[0])
        assertEquals("clickFromNative suppressed duplicate native Press", 0, host.presses.size)
    }

    @Test
    fun respectsPointerEventsNoneAndClipsTightRects() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 60f, 36f) // pointerEvents = NONE
            .node(3, 1, 0f, 44f, 32f, 20f) // tight rect smaller than 52x32
        scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, true)
            .set(3, NvToggleTables.Toggle.CHECKED, false)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(2, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sw-pe-none")
            .set(3, NvTables.DebugId.TEST_ID, "sw-tight")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 100.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sw-pe-none").performTouchInput { click() }
        compose.onNodeWithTag("sw-tight").assertIsDisplayed().performClick()
        compose.waitForIdle()

        assertEquals("pointerEvents=NONE blocks press; tight rect dispatches press", listOf(scene.id(3)), host.presses.map { it.first })
    }

    @Test
    fun defersVisualChildrenToUnstyledBoxAndHandlesChildAndLayoutDeltas() {
        // 1. Live Compose render with visual child defers to unstyled Box and dispatches click.
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 120f, 40f)
            .node(3, 2, 8f, 6f, 90f, 24f)
        scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, true)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomSwitchChild")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sw-composite")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 100.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("CustomSwitchChild").assertIsDisplayed()
        compose.onNodeWithTag("sw-composite").assertIsOn().performClick()
        compose.waitForIdle()
        assertEquals(listOf(scene.id(2)), host.presses.map { it.first })

        // 2. Capture delta verification: non-visual children keep hasVisualChildren=false;
        // child-only dirty and Layout.DISPLAY table-only deltas toggle hasVisualChildren cleanly.
        val reg = registry()
        val state = NvSceneState()
        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
            .node(4, 2, 0f, 0f, 10f, 10f)
            .node(5, 2, 0f, 0f, 10f, 10f)
            .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
            .inline(4)
            .overlay(5, 0f, 0f, 10f, 10f)
        s1.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, true)
        s1.primary(2, 0)
        NvSceneCapture.capture(s1.reader(), { null }, state, reg)
        val snap1 = state[s1.id(2)]?.component as? NvToggleSnapshot
        assertNotNull(snap1)
        assertFalse(snap1!!.hasVisualChildren)

        val s2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
        s2.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, true)
        s2.primary(2, 0)
        s2.dirty = intArrayOf(3)
        NvSceneCapture.capture(s2.reader(), { null }, state, reg)
        assertTrue((state[s2.id(2)]?.component as NvToggleSnapshot).hasVisualChildren)

        val s3 = TestScene(frameId = 3L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
            .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
        s3.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
            .set(2, NvToggleTables.Toggle.CHECKED, false)
        s3.primary(2, 0)
        s3.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
            .set(3, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE)
            .dirtyOwners(s3.id(3))
        s3.dirty = intArrayOf()
        NvSceneCapture.capture(s3.reader(), { null }, state, reg)
        assertFalse((state[s3.id(2)]?.component as NvToggleSnapshot).hasVisualChildren)
    }
}
