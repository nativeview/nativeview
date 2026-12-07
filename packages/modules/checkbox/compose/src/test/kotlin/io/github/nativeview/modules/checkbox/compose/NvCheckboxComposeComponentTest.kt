package io.github.nativeview.modules.checkbox.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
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
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvCheckboxComposeComponentTest {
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

    private fun registry() = NvComposeComponentRegistry().register(NvCheckboxComposeComponent())

    @Test
    fun mountsTriStateCheckboxDispatchesPressAndHonorsDisabledStates() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 36f, 36f)
            .node(3, 1, 0f, 44f, 36f, 36f)
            .node(4, 1, 0f, 88f, 36f, 36f)
            .node(5, 1, 0f, 132f, 36f, 36f)
            .node(6, 1, 0f, 176f, 80f, 44f)
            .node(7, 6, 0f, 176f, 36f, 36f)

        val tbl = scene.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
        tbl.set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
            .set(2, NvCheckboxTables.Checkbox.LABEL, "Accept terms")
            .set(2, NvCheckboxTables.Checkbox.TINT, packRgba(16, 185, 129))
        tbl.set(3, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
        tbl.set(4, NvCheckboxTables.Checkbox.STATE, CheckboxState.INDETERMINATE)
        tbl.set(5, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
            .set(5, NvCheckboxTables.Checkbox.DISABLED, true)
        tbl.set(7, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(6, NvTables.Interaction.DISABLED, true)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "cb-on")
            .set(3, NvTables.DebugId.TEST_ID, "cb-off")
            .set(4, NvTables.DebugId.TEST_ID, "cb-mixed")
            .set(5, NvTables.DebugId.TEST_ID, "cb-disabled")
            .set(7, NvTables.DebugId.TEST_ID, "cb-ancestor-disabled")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 240.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("cb-on").assertIsToggleable().assertIsOn().assertIsEnabled()
        compose.onNodeWithContentDescription("Accept terms").assertIsDisplayed()
        compose.onNodeWithTag("cb-off").assertIsToggleable().assertIsOff().assertIsEnabled()
        compose.onNodeWithTag("cb-mixed").assert(
            SemanticsMatcher.expectValue(
                SemanticsProperties.ToggleableState,
                ToggleableState.Indeterminate,
            ),
        )
        compose.onNodeWithTag("cb-disabled").assertIsToggleable().assertIsOn().assertIsNotEnabled()
        compose.onNodeWithTag("cb-ancestor-disabled").assertIsToggleable().assertIsOff().assertIsNotEnabled()

        compose.onNodeWithTag("cb-on").performClick()
        compose.onNodeWithTag("cb-mixed").performClick()
        compose.waitForIdle()

        assertEquals(2, host.presses.size)
        assertEquals(Triple(scene.id(2), 18f, 18f), host.presses[0])
        assertEquals(Triple(scene.id(4), 18f, 18f), host.presses[1])
    }

    @Test
    fun liveRawPointerTargetedSuppressesDuplicateComposePress() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 36f, 36f)
        scene.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
            .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "cb-live")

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

        compose.onNodeWithTag("cb-live").performTouchInput { click() }
        compose.waitForIdle()

        assertEquals("raw pointer UP dispatched once", 1, host.rawPointerUpCount[0])
        assertEquals("clickFromNative suppressed duplicate native Press", 0, host.presses.size)
    }

    @Test
    fun respectsPointerEventsNoneClipsTightRectsAndAppliesStandaloneVisualBackground() {
        val scene = TestScene(capacity = 10, frameId = 1L)
            .node(2, 1, 0f, 0f, 36f, 36f)
            .node(3, 1, 0f, 44f, 16f, 16f)
            .node(4, 1, 48f, 44f, 36f, 36f)
        scene.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
            .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
            .set(3, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
            .set(4, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(2, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(4, NvTables.Visual.BACKGROUND, packRgba(240, 180, 90))
            .set(4, NvTables.Visual.BORDER_COLOR, packRgba(30, 41, 59))
            .set(4, NvTables.Visual.BORDER_WIDTH, 2f)
            .set(4, NvTables.Visual.BORDER_RADIUS, 6f)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "cb-pe-none")
            .set(3, NvTables.DebugId.TEST_ID, "cb-tight")
            .set(4, NvTables.DebugId.TEST_ID, "cb-styled")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 120.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("cb-pe-none").performTouchInput { click() }
        compose.onNodeWithTag("cb-tight").assertIsDisplayed().performClick()
        compose.onNodeWithTag("cb-styled").assertIsDisplayed().performClick()
        compose.waitForIdle()

        assertEquals(listOf(scene.id(3), scene.id(4)), host.presses.map { it.first })
    }

    @Test
    fun defersVisualChildrenToUnstyledBoxAndHandlesChildDeltas() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 120f, 36f)
            .node(3, 2, 8f, 6f, 90f, 24f)
        scene.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
            .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomCheckChild")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "cb-composite")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 100.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("CustomCheckChild").assertIsDisplayed()
        compose.onNodeWithTag("cb-composite").assertIsOn().performClick()
        compose.waitForIdle()
        assertEquals(listOf(scene.id(2)), host.presses.map { it.first })

        val reg = registry()
        val state = NvSceneState()
        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 24f, 24f)
            .node(3, 2, 0f, 0f, 8f, 8f)
            .node(4, 2, 0f, 0f, 8f, 8f)
            .node(5, 2, 0f, 0f, 8f, 8f)
            .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
            .inline(4)
            .overlay(5, 0f, 0f, 8f, 8f)
        s1.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
            .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
        s1.primary(2, 0)
        NvSceneCapture.capture(s1.reader(), { null }, state, reg)
        val snap1 = state[s1.id(2)]?.component as? NvCheckboxSnapshot
        assertNotNull(snap1)
        assertFalse(snap1!!.hasVisualChildren)

        val s2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 24f, 24f)
            .node(3, 2, 0f, 0f, 8f, 8f)
        s2.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
            .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
        s2.primary(2, 0)
        s2.dirty = intArrayOf(3)
        NvSceneCapture.capture(s2.reader(), { null }, state, reg)
        assertTrue((state[s2.id(2)]?.component as NvCheckboxSnapshot).hasVisualChildren)
    }
}
