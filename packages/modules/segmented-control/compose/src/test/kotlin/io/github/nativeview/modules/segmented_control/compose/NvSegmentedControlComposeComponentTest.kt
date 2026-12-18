package io.github.nativeview.modules.segmented_control.compose

import androidx.compose.foundation.layout.size
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.segmented_control.SegmentedControlModel
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
class NvSegmentedControlComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedEvent(
        val eventId: Int,
        val nodeId: Int,
        val index: Int,
    )

    private class FakeRuntimeHost(
        var scene: TestScene,
        val resources: Map<Int, NvResource> = emptyMap(),
    ) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val events = ArrayList<RecordedEvent>()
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
            listener?.invoke(scene.reader(), NvResourceLookup { id -> resources[id] })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int = sendEx(write, null)

        override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            for (i in 0 until reader.count()) {
                if (reader.table(i) == NvSegmentedControlTables.SegmentedControl.KEY) {
                    events.add(
                        RecordedEvent(
                            eventId = reader.event(i),
                            nodeId = reader.node(i),
                            index = reader.payloadU32(i, 0),
                        ),
                    )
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

    @OptIn(ExperimentalMaterial3Api::class)
    @Test
    fun leafMeasurerReportsTheHeightMaterialDrawsSegmentedButtonsAt() {
        // The real Material3 row of segmented buttons, unconstrained, draws the measurer's height
        // (its 48 dp minimum touch target only pads the hit area around the drawn button).
        compose.setContent {
            CompositionLocalProvider(LocalMinimumInteractiveComponentSize provides Dp.Unspecified) {
                SingleChoiceSegmentedButtonRow(Modifier.testTag("row")) {
                    SegmentedButton(selected = true, onClick = {}, shape = RectangleShape, icon = {}, label = { Text("Day") })
                    SegmentedButton(selected = false, onClick = {}, shape = RectangleShape, icon = {}, label = { Text("Week") })
                }
            }
        }
        val drawnH = compose.onNodeWithTag("row").getUnclippedBoundsInRoot().height
        assertEquals(ButtonDefaults.MinHeight.value, drawnH.value, 0.5f)

        val labels = "Day\nWeek".toByteArray()
        val row = IntArray(NvSegmentedControlTables.SegmentedControl.WORDS)
        row[NvSegmentedControlTables.SegmentedControl.SIZING_LABELS.word + 1] = labels.size
        val measurer = NvSegmentedControlComposeComponent().createLeafMeasurer { null }
        val wh = FloatArray(2)
        val measure = { flags: Int ->
            measurer.measure(2, flags, Float.NaN, Float.NaN, Float.NaN, Float.NaN,
                NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, 13f, 500, row, ByteBuffer.wrap(labels), wh)
        }
        assertTrue(measure(0))
        assertEquals(drawnH.value, wh[1], 0.5f)
        assertEquals(2f * SegmentedControlModel.minSegmentWidthDp() + 2f * SegmentedControlModel.innerInsetDp(), wh[0], 0.01f)
        assertFalse(measure(NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN))
    }

    @Test
    fun rendersSingleChoiceSegmentedButtonsEmitsChangeSkipsNoOpAndDisabled() {
        val optBytes = SegmentedControlModel.encodeOptions(
            listOf(
                SegmentedControlModel.Option("day", "Day", false),
                SegmentedControlModel.Option("week", "Week", true),
                SegmentedControlModel.Option("month", "Month", false),
            ),
        )!!
        val resMap = mapOf(
            10 to NvResource(
                NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND,
                ByteBuffer.wrap(optBytes),
            ),
        )

        val peOptBytes = SegmentedControlModel.encodeOptions(
            listOf(
                SegmentedControlModel.Option("p1", "PeOne", false),
                SegmentedControlModel.Option("p2", "PeTwo", false),
            ),
        )!!
        val unselOptBytes = SegmentedControlModel.encodeOptions(
            listOf(
                SegmentedControlModel.Option("u1", "UnselA", false),
                SegmentedControlModel.Option("u2", "UnselB", false),
            ),
        )!!
        val fullRes = resMap + mapOf(
            11 to NvResource(NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(peOptBytes)),
            12 to NvResource(NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(unselOptBytes)),
        )

        val scene = TestScene(capacity = 14, frameId = 1L)
            .node(2, 1, 0f, 0f, 240f, 36f)
            .node(3, 1, 0f, 44f, 240f, 36f)
            .node(4, 1, 0f, 88f, 240f, 36f)
            .node(5, 1, 0f, 132f, 240f, 36f)
            .node(6, 5, 4f, 4f, 120f, 24f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        scene.table(NvSegmentedControlTables.SegmentedControl.KEY, NvSegmentedControlTables.SegmentedControl.WORDS)
            .set(2, NvSegmentedControlTables.SegmentedControl.OPTIONS, 10)
            .set(2, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 0)
            .set(2, NvSegmentedControlTables.SegmentedControl.LABEL, "Range")
            .set(2, NvSegmentedControlTables.SegmentedControl.TINT, 0xFFEB6325.toInt())
            .set(3, NvSegmentedControlTables.SegmentedControl.OPTIONS, 11)
            .set(3, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 0)
            .set(4, NvSegmentedControlTables.SegmentedControl.OPTIONS, 12)
            .set(4, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, -1)
            .set(5, NvSegmentedControlTables.SegmentedControl.OPTIONS, 10)
            .set(5, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 0)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(3, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(6, NvTables.Text.TEXT, "DeferredSegChild")
        scene.primary(2, 0).primary(3, 0).primary(4, 0).primary(5, 0)

        val host = FakeRuntimeHost(scene, fullRes)
        val controller = NvSurfaceController(
            host,
            NvComposeComponentRegistry().register(NvSegmentedControlComposeComponent()),
        )
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(300.dp, 220.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("Day").assertIsDisplayed().assertIsSelected().assertIsEnabled()
        compose.onNodeWithText("Week").assertIsDisplayed().assertIsNotEnabled()
        compose.onNodeWithText("Month").assertIsDisplayed().assertIsEnabled()
        compose.onNodeWithText("DeferredSegChild").assertIsDisplayed()

        // pointerEventsNone keeps segments visually/semantically enabled while suppressing CHANGE.
        compose.onNodeWithText("PeTwo").assertIsDisplayed().assertIsEnabled().performClick()
        compose.waitForIdle()
        assertTrue(host.events.isEmpty())

        // selectedIndex == -1 with non-empty options has no selected segment; clicking emits CHANGE.
        compose.onNodeWithText("UnselA").assertIsDisplayed().assertIsNotSelected()
        compose.onNodeWithText("UnselB").assertIsDisplayed().assertIsNotSelected().performClick()
        compose.waitForIdle()
        assertEquals(1, host.events.size)
        assertEquals(scene.id(4), host.events[0].nodeId)
        assertEquals(1, SegmentedControlModel.decodeSegmentIndex(host.events[0].index))
        host.events.clear()

        // No-op click on already-selected Day.
        compose.onNodeWithText("Day").performClick()
        compose.waitForIdle()
        assertTrue(host.events.isEmpty())

        // Click Month -> emits CHANGE(2).
        compose.onNodeWithText("Month").performClick()
        compose.waitForIdle()
        assertEquals(1, host.events.size)
        assertEquals(NvSegmentedControlTables.SegmentedControl.Event.CHANGE, host.events[0].eventId)
        assertEquals(scene.id(2), host.events[0].nodeId)
        assertEquals(2, SegmentedControlModel.decodeSegmentIndex(host.events[0].index))
    }
}
