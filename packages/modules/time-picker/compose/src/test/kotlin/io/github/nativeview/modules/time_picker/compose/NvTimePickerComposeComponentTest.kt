package io.github.nativeview.modules.time_picker.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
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
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.time_picker.TimePickerModel
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w411dp-h891dp")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTimePickerComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedTimeEvent(val eventId: Int, val nodeId: Int, val payload: Int)

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val timeEvents = ArrayList<RecordedTimeEvent>()
        var nextFrame = 1L

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) { this.listener = listener }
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
                if (reader.table(i) == NvTimePickerTables.TimePicker.KEY) {
                    timeEvents.add(RecordedTimeEvent(reader.event(i), reader.node(i), reader.payloadU32(i, 0)))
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

    @Test
    fun suppressesUnchangedEmitsFromUnsetAndHonorsDarkLightDialogTheme() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 160f, 36f)
            .node(3, 1, 0f, 44f, 160f, 36f)
            .node(4, 1, 0f, 88f, 160f, 36f)
        val tbl = scene.table(NvTimePickerTables.TimePicker.KEY, NvTimePickerTables.TimePicker.WORDS)
        // Node 2: dark scheme, set to 14:30 (52_200) -> confirming unchanged suppresses CHANGE.
        tbl.set(2, NvTimePickerTables.TimePicker.VALUE, 52_200)
            .set(2, NvTimePickerTables.TimePicker.MIN, 32_400)
            .set(2, NvTimePickerTables.TimePicker.MAX, 61_200)
            .set(2, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
            .set(2, NvTimePickerTables.TimePicker.USE_24H, true)
            .set(2, NvTimePickerTables.TimePicker.LABEL, "Alarm")
        // Node 3: disabled.
        tbl.set(3, NvTimePickerTables.TimePicker.VALUE, TimePickerModel.TIME_NONE)
            .set(3, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
            .set(3, NvTimePickerTables.TimePicker.PLACEHOLDER, "Disabled time")
            .set(3, NvTimePickerTables.TimePicker.DISABLED, true)
        // Node 4: light scheme, unset (TIME_NONE), bounded to [0, 0] -> confirming emits CHANGE(0).
        tbl.set(4, NvTimePickerTables.TimePicker.VALUE, TimePickerModel.TIME_NONE)
            .set(4, NvTimePickerTables.TimePicker.MIN, 0)
            .set(4, NvTimePickerTables.TimePicker.MAX, 0)
            .set(4, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
            .set(4, NvTimePickerTables.TimePicker.USE_24H, true)
            .set(4, NvTimePickerTables.TimePicker.PLACEHOLDER, "Unset midnight")
        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK)
            .set(4, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.LIGHT)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "tp-main")
            .set(3, NvTables.DebugId.TEST_ID, "tp-disabled")
            .set(4, NvTables.DebugId.TEST_ID, "tp-unset")

        val host = FakeRuntimeHost(scene)
        val reg = NvComposeComponentRegistry().register(NvTimePickerComposeComponent())
        val controller = NvSurfaceController(host, reg)
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent { NvSurface(controller, Modifier.size(360.dp, 640.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("tp-main").assertIsDisplayed().assertIsEnabled()
        compose.onNodeWithText("14:30").assertIsDisplayed()
        compose.onNodeWithContentDescription("Alarm").assertIsDisplayed()
        compose.onNodeWithTag("tp-disabled").assertIsNotEnabled()

        // Confirming unchanged value (52_200 == 52_200) under dark theme suppresses redundant CHANGE.
        compose.onNodeWithTag("tp-main").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(0, host.timeEvents.size)

        // Confirming 00:00 (0) from TIME_NONE (-1) under light theme emits CHANGE(0).
        compose.onNodeWithTag("tp-unset").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()

        assertEquals(1, host.timeEvents.size)
        assertEquals(NvTimePickerTables.TimePicker.Event.CHANGE, host.timeEvents[0].eventId)
        assertEquals(0, host.timeEvents[0].payload)
    }
}
