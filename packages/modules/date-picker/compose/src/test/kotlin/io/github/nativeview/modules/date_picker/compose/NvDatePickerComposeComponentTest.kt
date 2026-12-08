package io.github.nativeview.modules.date_picker.compose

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
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.date_picker.DatePickerModel
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables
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
@Config(sdk = [34], qualifiers = "w411dp-h891dp")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvDatePickerComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedDateEvent(
        val eventId: Int,
        val nodeId: Int,
        val packed: Int,
    )

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val dateEvents = ArrayList<RecordedDateEvent>()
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
                if (reader.table(i) == NvDatePickerTables.DatePicker.KEY) {
                    dateEvents.add(
                        RecordedDateEvent(
                            eventId = reader.event(i),
                            nodeId = reader.node(i),
                            packed = reader.payloadU32(i, 0),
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

    private fun registry() = NvComposeComponentRegistry().register(NvDatePickerComposeComponent())

    @Test
    fun opensMaterial3DatePickerDialogEnforcesBoundsAndDispatchesChangeOnConfirm() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 180f, 40f)
            .node(4, 1, 0f, 96f, 180f, 40f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        val tbl = scene.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
        tbl.set(2, NvDatePickerTables.DatePicker.VALUE, 20260615)
            .set(2, NvDatePickerTables.DatePicker.MIN, 20260601)
            .set(2, NvDatePickerTables.DatePicker.MAX, 20260620)
            .set(2, NvDatePickerTables.DatePicker.LABEL, "Travel date")
        tbl.set(3, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
            .set(3, NvDatePickerTables.DatePicker.PLACEHOLDER, "Disabled date")
            .set(3, NvDatePickerTables.DatePicker.DISABLED, true)
        tbl.set(4, NvDatePickerTables.DatePicker.VALUE, 20260618)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(4, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "dp-main")
            .set(3, NvTables.DebugId.TEST_ID, "dp-disabled")
            .set(4, NvTables.DebugId.TEST_ID, "dp-pe-none")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(360.dp, 640.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("dp-main").assertIsDisplayed().assertIsEnabled()
        compose.onNodeWithText("2026-06-15").assertIsDisplayed()
        compose.onNodeWithContentDescription("Travel date").assertIsDisplayed()
        compose.onNodeWithTag("dp-disabled").assertIsNotEnabled()
        compose.onNodeWithText("Disabled date").assertIsDisplayed()

        // Open dialog and confirm initial selected date (2026-06-15) -> emits CHANGE(20260615).
        compose.onNodeWithTag("dp-main").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").assertIsDisplayed().performClick()
        compose.waitForIdle()

        assertEquals(1, host.dateEvents.size)
        assertEquals(NvDatePickerTables.DatePicker.Event.CHANGE, host.dateEvents[0].eventId)
        assertEquals(scene.id(2), host.dateEvents[0].nodeId)
        assertEquals(20260615, host.dateEvents[0].packed)

        // Disabled & pointerEventsNone do not open dialog or emit events.
        host.dateEvents.clear()
        compose.onNodeWithTag("dp-disabled").performClick()
        compose.onNodeWithTag("dp-pe-none").performClick()
        compose.waitForIdle()
        assertTrue(host.dateEvents.isEmpty())
    }

    @Test
    fun defersVisualChildrenToBox() {
        val scene = TestScene(capacity = 10, frameId = 1L)
            .node(2, 1, 0f, 0f, 160f, 36f)
            .node(3, 2, 4f, 4f, 100f, 24f)
        scene.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
            .set(2, NvDatePickerTables.DatePicker.VALUE, 20261207)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomDateChild")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 80.dp))
        }
        compose.waitForIdle()
        compose.onNodeWithText("CustomDateChild").assertIsDisplayed()

        val state = NvSceneState()
        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 160f, 36f)
        s1.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
            .set(2, NvDatePickerTables.DatePicker.VALUE, 20261207)
        s1.primary(2, 0)
        NvSceneCapture.capture(s1.reader(), { null }, state, registry())
        val snap = state[s1.id(2)]?.component as? NvDatePickerSnapshot
        assertNotNull(snap)
        assertFalse(snap!!.hasVisualChildren)
        assertEquals(20261207, snap.value)
    }

    @Test
    fun supportsYearsOutside1900To2100InvertedBoundsValueZeroSelectableDatesRejectionAndLiveBoundUpdates() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 180f, 40f)
            .node(4, 1, 0f, 96f, 180f, 40f)
        val tbl = scene.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
        // Year < 1900 (1850)
        tbl.set(2, NvDatePickerTables.DatePicker.VALUE, 18500510)
            .set(2, NvDatePickerTables.DatePicker.MIN, 18500501)
            .set(2, NvDatePickerTables.DatePicker.MAX, 18500520)
        // Year > 2100 (2150)
        tbl.set(3, NvDatePickerTables.DatePicker.VALUE, 21500820)
            .set(3, NvDatePickerTables.DatePicker.MIN, 21500801)
            .set(3, NvDatePickerTables.DatePicker.MAX, 21500831)
        // value == 0 + inverted bounds [20260620, 20260610] -> normalized [20260610, 20260620]
        tbl.set(4, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
            .set(4, NvDatePickerTables.DatePicker.MIN, 20260620)
            .set(4, NvDatePickerTables.DatePicker.MAX, 20260610)
            .set(4, NvDatePickerTables.DatePicker.PLACEHOLDER, "Inverted")
        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "dp-1850")
            .set(3, NvTables.DebugId.TEST_ID, "dp-2150")
            .set(4, NvTables.DebugId.TEST_ID, "dp-inv")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(360.dp, 640.dp))
        }
        compose.waitForIdle()

        // Open 1850 dialog (no IllegalArgumentException!) and confirm -> emits 18500510.
        compose.onNodeWithTag("dp-1850").performClick()
        compose.waitForIdle()
        // Out-of-bounds day 25 (past max 1850-05-20) is disabled by SelectableDates.
        compose.onNodeWithText("May 25, 1850", substring = true).assertIsNotEnabled()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(18500510, host.dateEvents.last().packed)

        // Open 2150 dialog (no IllegalArgumentException!) and confirm -> emits 21500820.
        compose.onNodeWithTag("dp-2150").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(21500820, host.dateEvents.last().packed)

        // Open inverted value==0 dialog, then live-update bounds while open -> key(lo, hi, yearRange) refreshes.
        host.dateEvents.clear()
        compose.onNodeWithTag("dp-inv").performClick()
        compose.waitForIdle()
        // Day 5 is outside [2026-06-10, 2026-06-20] -> disabled.
        compose.onNodeWithText("June 5, 2026", substring = true).assertIsNotEnabled()

        // Live-update bounds to [2026-06-01, 2026-06-25] while dialog is open -> day 5 becomes enabled!
        val updated = TestScene(capacity = 12, frameId = 2L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 180f, 40f)
            .node(4, 1, 0f, 96f, 180f, 40f)
        val tbl2 = updated.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
        tbl2.set(2, NvDatePickerTables.DatePicker.VALUE, 18500510)
        tbl2.set(3, NvDatePickerTables.DatePicker.VALUE, 21500820)
        tbl2.set(4, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
            .set(4, NvDatePickerTables.DatePicker.MIN, 20260601)
            .set(4, NvDatePickerTables.DatePicker.MAX, 20260625)
            .set(4, NvDatePickerTables.DatePicker.PLACEHOLDER, "Inverted")
        updated.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "dp-1850")
            .set(3, NvTables.DebugId.TEST_ID, "dp-2150")
            .set(4, NvTables.DebugId.TEST_ID, "dp-inv")
        compose.runOnIdle {
            host.scene = updated
            host.render()
        }
        compose.waitForIdle()
        compose.onNodeWithText("June 5, 2026", substring = true)
            .assertIsEnabled()
            .performClick()
        compose.waitForIdle()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(1, host.dateEvents.size)
        assertEquals(20260605, host.dateEvents[0].packed)
    }
}
