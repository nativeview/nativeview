package io.github.nativeview.modules.select.compose

import io.github.nativeview.host.OptionList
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
import io.github.nativeview.compose.NvResource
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
import io.github.nativeview.modules.select.SelectModel
import io.github.nativeview.modules.select.generated.NvSelectTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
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
class NvSelectComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedSelectEvent(
        val eventId: Int,
        val nodeId: Int,
        val index: Int,
    )

    private class FakeRuntimeHost(
        var scene: TestScene,
        val resources: Map<Int, NvResource> = emptyMap(),
    ) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val selectEvents = ArrayList<RecordedSelectEvent>()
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
                if (reader.table(i) == NvSelectTables.Select.KEY) {
                    selectEvents.add(
                        RecordedSelectEvent(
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

    private fun registry() = NvComposeComponentRegistry().register(NvSelectComposeComponent())

    @Test
    fun opensExposedDropdownEmitsChangeForEnabledSkipsDisabledAndHonorsDisabledAndPointerEventsNone() {
        val optBytes = SelectModel.encodeOptions(
            listOf(
                OptionList.Option("a", "Alpha", false),
                OptionList.Option("b", "Beta", true),
                OptionList.Option("c", "Gamma", false),
            ),
        )!!
        val resMap = mapOf(
            10 to NvResource(NvSelectTables.Select.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(optBytes)),
        )

        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 180f, 40f)
            .node(4, 1, 0f, 96f, 180f, 40f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        val tbl = scene.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
        tbl.set(2, NvSelectTables.Select.OPTIONS, 10)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, -1)
            .set(2, NvSelectTables.Select.PLACEHOLDER, "Pick letter")
            .set(2, NvSelectTables.Select.LABEL, "Letter")
        tbl.set(3, NvSelectTables.Select.OPTIONS, 10)
            .set(3, NvSelectTables.Select.SELECTED_INDEX, 0)
            .set(3, NvSelectTables.Select.DISABLED, true)
        tbl.set(4, NvSelectTables.Select.OPTIONS, 10)
            .set(4, NvSelectTables.Select.SELECTED_INDEX, 0)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(4, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sel-main")
            .set(3, NvTables.DebugId.TEST_ID, "sel-disabled")
            .set(4, NvTables.DebugId.TEST_ID, "sel-pe-none")

        val host = FakeRuntimeHost(scene, resMap)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 200.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sel-main").assertIsDisplayed().assertIsEnabled()
        compose.onNodeWithText("Pick letter").assertIsDisplayed()
        compose.onNodeWithContentDescription("Letter").assertIsDisplayed()
        compose.onNodeWithTag("sel-disabled").assertIsNotEnabled()

        // Open menu, verify Beta is disabled, click Gamma -> emits CHANGE(2), stays controlled ("Pick letter").
        compose.onNodeWithTag("sel-main").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Beta").assertIsDisplayed().assertIsNotEnabled()
        compose.onNodeWithText("Gamma").assertIsDisplayed().assertIsEnabled().performClick()
        compose.waitForIdle()

        assertEquals(1, host.selectEvents.size)
        assertEquals(NvSelectTables.Select.Event.CHANGE, host.selectEvents[0].eventId)
        assertEquals(scene.id(2), host.selectEvents[0].nodeId)
        assertEquals(2, host.selectEvents[0].index)
        compose.onNodeWithText("Pick letter").assertIsDisplayed()

        // Disabled & pointerEventsNone do not open or emit events.
        host.selectEvents.clear()
        compose.onNodeWithTag("sel-disabled").performClick()
        compose.onNodeWithTag("sel-pe-none").performClick()
        compose.waitForIdle()
        assertTrue(host.selectEvents.isEmpty())
    }

    @Test
    fun defersVisualChildrenToBoxAndReusesCachedOptions() {
        val optBytes = SelectModel.encodeOptions(listOf(OptionList.Option("x", "One", false)))!!
        val res = NvResource(NvSelectTables.Select.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(optBytes))

        val scene = TestScene(capacity = 10, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 36f)
            .node(3, 2, 4f, 4f, 100f, 24f)
        scene.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
            .set(2, NvSelectTables.Select.OPTIONS, 10)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, 0)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomSelectChild")

        val host = FakeRuntimeHost(scene, mapOf(10 to res))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 80.dp))
        }
        compose.waitForIdle()
        compose.onNodeWithText("CustomSelectChild").assertIsDisplayed()

        val state = NvSceneState()
        var resourceFetches = 0
        var activeRes = res
        val reg = registry()
        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 180f, 36f)
        s1.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
            .set(2, NvSelectTables.Select.OPTIONS, 10)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, 0)
        s1.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
        s1.primary(2, 0)
        NvSceneCapture.capture(
            s1.reader(),
            { id ->
                if (id == 10) {
                    resourceFetches++
                    activeRes
                } else {
                    null
                }
            },
            state,
            reg,
        )
        val snap1 = state[s1.id(2)]?.component as? NvSelectSnapshot
        assertNotNull(snap1)
        assertFalse(snap1!!.hasVisualChildren)
        assertEquals(1, snap1.options.size)
        assertEquals("One", snap1.options[0].label())
        assertEquals(1, resourceFetches)

        // Frame 2 with same resId and empty dirty_resources reuses cached options without refetching.
        val s2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 180f, 36f)
        s2.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
            .set(2, NvSelectTables.Select.OPTIONS, 10)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, 0)
        s2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
        s2.primary(2, 0)
        s2.dirty = intArrayOf(2)
        NvSceneCapture.capture(
            s2.reader(),
            { id ->
                if (id == 10) {
                    resourceFetches++
                    activeRes
                } else {
                    null
                }
            },
            state,
            reg,
        )
        val snap2 = state[s2.id(2)]?.component as? NvSelectSnapshot
        assertSame("frame 2 reuses cached options list instance", snap1.options, snap2!!.options)
        assertEquals("no redundant resource decode on clean frame 2", 1, resourceFetches)

        // Frame 3 with in-place dirty_resources = [10] reloads options under the same resId.
        val optBytes2 = SelectModel.encodeOptions(
            listOf(
                OptionList.Option("x", "ReloadedA", false),
                OptionList.Option("y", "ReloadedB", false),
            ),
        )!!
        activeRes = NvResource(NvSelectTables.Select.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(optBytes2))
        val s3 = TestScene(frameId = 3L, epoch = 1)
            .node(2, 1, 0f, 0f, 180f, 36f)
        s3.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
            .set(2, NvSelectTables.Select.OPTIONS, 10)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, 1)
        s3.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
        s3.primary(2, 0)
        s3.dirtyResources.add(10)
        NvSceneCapture.capture(
            s3.reader(),
            { id ->
                if (id == 10) {
                    resourceFetches++
                    activeRes
                } else {
                    null
                }
            },
            state,
            reg,
        )
        val snap3 = state[s3.id(2)]?.component as? NvSelectSnapshot
        assertEquals(2, snap3!!.options.size)
        assertEquals("ReloadedB", snap3.options[1].label())
        assertEquals(2, resourceFetches)
    }

    @Test
    fun emptyOptionsDoesNotOpenEmptyPopup() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
        scene.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
            .set(2, NvSelectTables.Select.OPTIONS, 0)
            .set(2, NvSelectTables.Select.SELECTED_INDEX, -1)
            .set(2, NvSelectTables.Select.PLACEHOLDER, "No items")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sel-empty")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 100.dp))
        }
        compose.waitForIdle()
        compose.onNodeWithTag("sel-empty").assertIsDisplayed().performClick()
        compose.waitForIdle()
        assertTrue(host.selectEvents.isEmpty())
    }
}
