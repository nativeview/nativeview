package io.github.nativeview.modules.color_picker.compose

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
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.color_picker.ColorPickerModel
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables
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
class NvColorPickerComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedColorEvent(
        val eventId: Int,
        val nodeId: Int,
        val colorWord: Int,
    )

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val events = ArrayList<RecordedColorEvent>()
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
                if (reader.table(i) == NvColorPickerTables.ColorPicker.KEY) {
                    events.add(
                        RecordedColorEvent(
                            eventId = reader.event(i),
                            nodeId = reader.node(i),
                            colorWord = reader.payloadU32(i, 0),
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

    @Test
    fun opensDialogTogglesAlphaSliderEmitsChangeAndCommitAndHonorsDisabled() {
        val translucentBlue = ColorPickerModel.packRgba(0x25, 0x63, 0xEB, 0x80)
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 140f, 36f)
            .node(3, 1, 0f, 44f, 140f, 36f)
            .node(4, 1, 0f, 88f, 140f, 36f)
            .node(5, 1, 0f, 132f, 140f, 36f)
            .node(6, 5, 4f, 4f, 100f, 24f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        val tbl = scene.table(NvColorPickerTables.ColorPicker.KEY, NvColorPickerTables.ColorPicker.WORDS)
        tbl.set(2, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
            .set(2, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, false)
            .set(2, NvColorPickerTables.ColorPicker.LABEL, "Opaque Fill")
        tbl.set(3, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
            .set(3, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, true)
            .set(3, NvColorPickerTables.ColorPicker.LABEL, "Alpha Fill")
        tbl.set(4, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
            .set(4, NvColorPickerTables.ColorPicker.DISABLED, true)
        tbl.set(5, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(6, NvTables.Text.TEXT, "DeferredCpChild")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "cp-opaque")
            .set(3, NvTables.DebugId.TEST_ID, "cp-alpha")
            .set(4, NvTables.DebugId.TEST_ID, "cp-disabled")
        scene.primary(2, 0).primary(3, 0).primary(4, 0).primary(5, 0)

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(
            host,
            NvComposeComponentRegistry().register(NvColorPickerComposeComponent()),
        )
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(360.dp, 640.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("cp-opaque").assertIsDisplayed().assertIsEnabled()
        compose.onNodeWithTag("cp-disabled").assertIsDisplayed().assertIsNotEnabled()

        // Visual child deferred cleanly.
        compose.onNodeWithText("DeferredCpChild").assertIsDisplayed()

        // Open opaque dark+RTL picker -> Alpha slider absent; preset has hex contentDescription and deduplicates taps.
        compose.onNodeWithTag("cp-opaque").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("cp-slider-R").assertIsDisplayed()
        compose.onNodeWithTag("cp-slider-A").assertDoesNotExist()
        compose.onNodeWithContentDescription(ColorPickerModel.formatHexRgb(ColorPickerModel.PRESET_SWATCHES[0]))
            .assertIsDisplayed()
        compose.onNodeWithTag("cp-preset-0").performClick()
        compose.onNodeWithTag("cp-preset-0").performClick()
        compose.waitForIdle()
        assertEquals(1, host.events.size)
        assertEquals(NvColorPickerTables.ColorPicker.Event.CHANGE, host.events[0].eventId)
        assertEquals(ColorPickerModel.PRESET_SWATCHES[0], host.events[0].colorWord)

        // External controlled color update while dialog is open syncs draft before OK commit.
        val externalGreen = ColorPickerModel.packRgba(0x10, 0xB9, 0x81, 0xFF)
        tbl.set(2, NvColorPickerTables.ColorPicker.VALUE, externalGreen)
        host.render()
        compose.waitForIdle()
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(2, host.events.size)
        assertEquals(NvColorPickerTables.ColorPicker.Event.COMMIT, host.events[1].eventId)
        assertEquals(externalGreen, host.events[1].colorWord)

        // Reopen and tap Cancel -> emits zero COMMIT.
        host.events.clear()
        compose.onNodeWithTag("cp-opaque").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Cancel").performClick()
        compose.waitForIdle()
        assertEquals(0, host.events.size)

        // Open alpha-enabled picker -> Alpha slider displayed and alpha 0x80 preserved.
        host.events.clear()
        compose.onNodeWithTag("cp-alpha").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("cp-slider-A").assertIsDisplayed()
        compose.onNodeWithTag("cp-preset-0").performClick()
        compose.waitForIdle()
        val expectedAlphaRed = ColorPickerModel.packRgba(0xDC, 0x26, 0x26, 0x80)
        assertEquals(1, host.events.size)
        assertEquals(expectedAlphaRed, host.events[0].colorWord)
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertEquals(2, host.events.size)
        assertEquals(NvColorPickerTables.ColorPicker.Event.COMMIT, host.events[1].eventId)
        assertEquals(expectedAlphaRed, host.events[1].colorWord)
    }
}
