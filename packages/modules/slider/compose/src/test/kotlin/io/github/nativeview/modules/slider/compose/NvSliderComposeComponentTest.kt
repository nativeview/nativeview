package io.github.nativeview.modules.slider.compose

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertRangeInfoEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.unit.LayoutDirection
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
import io.github.nativeview.modules.slider.generated.NvSliderPolicy
import io.github.nativeview.modules.slider.generated.NvSliderTables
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
class NvSliderComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedSliderEvent(
        val tableKey: Long,
        val eventId: Int,
        val nodeId: Int,
        val value: Float,
    )

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val sliderEvents = ArrayList<RecordedSliderEvent>()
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
                if (reader.table(i) == NvSliderTables.Slider.KEY) {
                    sliderEvents.add(
                        RecordedSliderEvent(
                            tableKey = reader.tableBits(i),
                            eventId = reader.event(i),
                            nodeId = reader.node(i),
                            value = reader.payloadF32(i, 0),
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

    private fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun registry() = NvComposeComponentRegistry().register(NvSliderComposeComponent())

    @Test
    fun mountsSliderDispatchesChangeAndCommitAndHonorsDisabledAndPointerEventsNone() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 180f, 40f)
            .node(4, 1, 0f, 96f, 180f, 40f)
            .node(5, 1, 0f, 144f, 40f, 120f)

        val tbl = scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
        tbl.set(2, NvSliderTables.Slider.VALUE, 20f)
            .set(2, NvSliderTables.Slider.MIN, 0f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
            .set(2, NvSliderTables.Slider.STEP, 10f)
            .set(2, NvSliderTables.Slider.LABEL, "Brightness")
            .set(2, NvSliderTables.Slider.TINT, packRgba(37, 99, 235))
        tbl.set(3, NvSliderTables.Slider.VALUE, 50f)
            .set(3, NvSliderTables.Slider.MIN, 0f)
            .set(3, NvSliderTables.Slider.MAX, 100f)
            .set(3, NvSliderTables.Slider.DISABLED, true)
        tbl.set(4, NvSliderTables.Slider.VALUE, 30f)
            .set(4, NvSliderTables.Slider.MIN, 0f)
            .set(4, NvSliderTables.Slider.MAX, 100f)
        tbl.set(5, NvSliderTables.Slider.VALUE, 60f)
            .set(5, NvSliderTables.Slider.MIN, 0f)
            .set(5, NvSliderTables.Slider.MAX, 100f)
            .set(5, NvSliderTables.Slider.VERTICAL, true)
        scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(4, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sl-main")
            .set(3, NvTables.DebugId.TEST_ID, "sl-disabled")
            .set(4, NvTables.DebugId.TEST_ID, "sl-pe-none")
            .set(5, NvTables.DebugId.TEST_ID, "sl-vertical")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 280.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sl-main")
            .assertIsEnabled()
            .assertRangeInfoEquals(ProgressBarRangeInfo(20f, 0f..100f, 9))
        compose.onNodeWithContentDescription("Brightness").assertIsDisplayed()
        compose.onNodeWithTag("sl-disabled").assertIsNotEnabled()
        compose.onNodeWithTag("sl-vertical").assertIsDisplayed().assertIsEnabled()

        // Drag active slider -> Change + Commit with quantized values.
        compose.onNodeWithTag("sl-main").performTouchInput { swipeRight() }
        compose.waitForIdle()

        assertTrue(
            "expected at least one Change event",
            host.sliderEvents.any { it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.CHANGE },
        )
        assertTrue(
            "expected Commit event at drag end",
            host.sliderEvents.any { it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT },
        )
        val commitVal = host.sliderEvents.last {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT
        }.value
        assertEquals(0f, commitVal % 10f, 0.001f)
        assertTrue("dragged right past initial value ($commitVal)", commitVal > 20f)

        // Disabled & pointerEvents=NONE emit zero slider events.
        host.sliderEvents.clear()
        compose.onNodeWithTag("sl-disabled").performTouchInput { swipeRight() }
        compose.onNodeWithTag("sl-pe-none").performTouchInput { swipeRight() }
        compose.waitForIdle()
        assertTrue(host.sliderEvents.isEmpty())

        // Semantics SetProgress action also dispatches Change + Commit.
        compose.onNodeWithTag("sl-main").performSemanticsAction(SemanticsActions.SetProgress) { it(73f) }
        compose.waitForIdle()
        assertTrue(
            host.sliderEvents.any {
                it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.CHANGE && it.value == 70f
            },
        )
    }

    @Test
    fun verticalSliderDragCoversFullHeightAndSurvivesRtlHost() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 20f, 10f, 40f, 180f)
        scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(2, NvSliderTables.Slider.VALUE, 20f)
            .set(2, NvSliderTables.Slider.MIN, 0f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
            .set(2, NvSliderTables.Slider.VERTICAL, true)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sl-vert-full")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        // Host under RTL locale: vertical slider must force LTR so upward drag still increases.
        compose.setContent {
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Rtl) {
                NvSurface(controller, Modifier.size(120.dp, 220.dp))
            }
        }
        compose.waitForIdle()

        // Drag from bottom 85% up to top 10% — previously rejected when .graphicsLayer preceded .layout.
        compose.onNodeWithTag("sl-vert-full").performTouchInput {
            down(Offset(width * 0.5f, height * 0.85f))
            moveTo(Offset(width * 0.5f, height * 0.10f))
            up()
        }
        compose.waitForIdle()

        assertTrue(
            "expected vertical CHANGE",
            host.sliderEvents.any { it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.CHANGE },
        )
        val commit = host.sliderEvents.lastOrNull {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT
        }
        assertNotNull("expected vertical COMMIT", commit)
        assertTrue("upward drag near top reaches >= 75 (got ${commit!!.value})", commit.value >= 75f)
    }

    @Test
    fun midDragRecompositionPreservesDraggedValueOnCommit() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 44f)
        scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(2, NvSliderTables.Slider.VALUE, 20f)
            .set(2, NvSliderTables.Slider.MIN, 0f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sl-recomp")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 80.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("sl-recomp").performTouchInput {
            down(Offset(width * 0.2f, height * 0.5f))
            moveTo(Offset(width * 0.85f, height * 0.5f))
        }
        compose.waitForIdle()

        // Re-render scene with unchanged initial value (20f) mid-drag before pointer release.
        compose.runOnIdle { host.render() }
        compose.waitForIdle()

        compose.onNodeWithTag("sl-recomp").performTouchInput { up() }
        compose.waitForIdle()

        val commit = host.sliderEvents.lastOrNull {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT
        }
        assertNotNull("expected COMMIT after mid-drag recomposition", commit)
        assertTrue("COMMIT must preserve dragged value, not stale 20f (got ${commit!!.value})", commit.value >= 70f)
    }

    @Test
    fun rtlHorizontalMirrorsDirectionAndDegenerateRangesEmitZeroEvents() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 44f)
            .node(3, 1, 0f, 52f, 200f, 44f)
            .node(4, 1, 0f, 104f, 200f, 44f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        val tbl = scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
        tbl.set(2, NvSliderTables.Slider.VALUE, 20f)
            .set(2, NvSliderTables.Slider.MIN, 0f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
        tbl.set(3, NvSliderTables.Slider.VALUE, 10f)
            .set(3, NvSliderTables.Slider.MIN, 10f)
            .set(3, NvSliderTables.Slider.MAX, 10f)
        tbl.set(4, NvSliderTables.Slider.VALUE, Float.NaN)
            .set(4, NvSliderTables.Slider.MIN, Float.NaN)
            .set(4, NvSliderTables.Slider.MAX, Float.NaN)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "sl-rtl")
            .set(3, NvTables.DebugId.TEST_ID, "sl-degen-eq")
            .set(4, NvTables.DebugId.TEST_ID, "sl-degen-nan")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(220.dp, 180.dp))
        }
        compose.waitForIdle()

        // Swiping left on RTL slider moves from right (min) toward left (max).
        compose.onNodeWithTag("sl-rtl").performTouchInput { swipeLeft() }
        compose.waitForIdle()
        val rtlCommit = host.sliderEvents.lastOrNull {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT
        }
        assertNotNull("expected RTL COMMIT", rtlCommit)
        assertTrue("RTL swipeLeft increases value past 20f (got ${rtlCommit!!.value})", rtlCommit.value > 20f)

        // Degenerate min == max and NaN ranges render safely, stay disabled, and emit 0 events.
        host.sliderEvents.clear()
        compose.onNodeWithTag("sl-degen-eq").assertIsDisplayed().assertIsNotEnabled().performTouchInput { swipeRight() }
        compose.onNodeWithTag("sl-degen-nan").assertIsDisplayed().assertIsNotEnabled().performTouchInput { swipeRight() }
        compose.waitForIdle()
        assertTrue(host.sliderEvents.isEmpty())
    }

    @Test
    fun defersVisualChildrenToUnstyledBoxAndHandlesChildDeltas() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 160f, 36f)
            .node(3, 2, 8f, 6f, 100f, 24f)
        scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(2, NvSliderTables.Slider.VALUE, 40f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomSliderChild")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 80.dp))
        }
        compose.waitForIdle()
        compose.onNodeWithText("CustomSliderChild").assertIsDisplayed()

        val reg = registry()
        val state = NvSceneState()
        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 160f, 28f)
            .node(3, 2, 0f, 0f, 8f, 8f)
            .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
        s1.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(2, NvSliderTables.Slider.VALUE, 40f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
        s1.primary(2, 0)
        NvSceneCapture.capture(s1.reader(), { null }, state, reg)
        val snap1 = state[s1.id(2)]?.component as? NvSliderSnapshot
        assertNotNull(snap1)
        assertFalse(snap1!!.hasVisualChildren)

        val s2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 160f, 28f)
            .node(3, 2, 0f, 0f, 8f, 8f)
        s2.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(2, NvSliderTables.Slider.VALUE, 40f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
        s2.primary(2, 0)
        s2.dirty = intArrayOf(3)
        NvSceneCapture.capture(s2.reader(), { null }, state, reg)
        assertTrue((state[s2.id(2)]?.component as NvSliderSnapshot).hasVisualChildren)
    }

    @Test
    fun fluidSliderDispatchesStretchTicksNeutralVerticalRtlAndSemantics() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 180f, 40f)
            .node(3, 1, 0f, 48f, 40f, 140f)
            .node(4, 1, 60f, 48f, 160f, 40f)
            .node(5, 1, 60f, 96f, 160f, 40f)
            .layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)

        val tbl = scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
        tbl.set(2, NvSliderTables.Slider.VALUE, 50f)
            .set(2, NvSliderTables.Slider.MIN, 0f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
            .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
            .set(2, NvSliderTables.Slider.NEUTRAL_VALUE, 50f)
            .set(2, NvSliderTables.Slider.TICK_COUNT, 5)
            .set(2, NvSliderTables.Slider.SNAP_TO_TICKS, true)
            .set(2, NvSliderTables.Slider.LABEL, "Fluid Balance")
        tbl.set(3, NvSliderTables.Slider.VALUE, 25f)
            .set(3, NvSliderTables.Slider.MIN, 0f)
            .set(3, NvSliderTables.Slider.MAX, 100f)
            .set(3, NvSliderTables.Slider.VERTICAL, true)
            .set(3, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
        tbl.set(4, NvSliderTables.Slider.VALUE, 20f)
            .set(4, NvSliderTables.Slider.MIN, 0f)
            .set(4, NvSliderTables.Slider.MAX, 100f)
            .set(4, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
        tbl.set(5, NvSliderTables.Slider.VALUE, 50f)
            .set(5, NvSliderTables.Slider.MIN, 0f)
            .set(5, NvSliderTables.Slider.MAX, 100f)
            .set(5, NvSliderTables.Slider.TICK_COUNT, 5)
            .set(5, NvSliderTables.Slider.SNAP_TO_TICKS, true)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "fl-horiz")
            .set(3, NvTables.DebugId.TEST_ID, "fl-vert")
            .set(4, NvTables.DebugId.TEST_ID, "fl-rtl")
            .set(5, NvTables.DebugId.TEST_ID, "def-ticks")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(240.dp, 220.dp))
        }
        compose.waitForIdle()

        // Semantics RangeInfo honors tickCount steps (5 ticks => 3 intermediate stops).
        compose.onNodeWithTag("fl-horiz")
            .assertIsDisplayed()
            .assertIsEnabled()
            .assertRangeInfoEquals(ProgressBarRangeInfo(50f, 0f..100f, 3))
        compose.onNodeWithTag("def-ticks")
            .assertIsDisplayed()
            .assertRangeInfoEquals(ProgressBarRangeInfo(50f, 0f..100f, 3))
        compose.onNodeWithContentDescription("Fluid Balance").assertIsDisplayed()

        // Drag past right edge -> positive STRETCH then 0f on release + tick-snapped COMMIT 100f.
        compose.onNodeWithTag("fl-horiz").performTouchInput {
            down(Offset(width * 0.5f, height * 0.5f))
            moveTo(Offset(width + 40f, height * 0.5f))
            up()
        }
        compose.waitForIdle()

        val stretchEvs = host.sliderEvents.filter {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.STRETCH
        }
        assertTrue("expected >= 2 STRETCH events", stretchEvs.size >= 2)
        assertTrue("overscroll STRETCH > 0", stretchEvs.first().value > 0f)
        assertEquals("release STRETCH == 0", 0f, stretchEvs.last().value, 1e-4f)
        val commitEv = host.sliderEvents.last {
            it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT
        }
        assertEquals(100f, commitEv.value, 1e-4f)

        // Vertical fluid slider dragged past top -> positive STRETCH.
        host.sliderEvents.clear()
        compose.onNodeWithTag("fl-vert").performTouchInput {
            down(Offset(width * 0.5f, height * 0.5f))
            moveTo(Offset(width * 0.5f, -35f))
            up()
        }
        compose.waitForIdle()
        assertTrue(
            "vertical fluid top overscroll emits positive STRETCH",
            host.sliderEvents.any {
                it.nodeId == scene.id(3) && it.eventId == NvSliderTables.Slider.Event.STRETCH && it.value > 0f
            },
        )
        assertEquals(
            "vertical fluid release resets STRETCH to 0",
            0f,
            host.sliderEvents.last {
                it.nodeId == scene.id(3) && it.eventId == NvSliderTables.Slider.Event.STRETCH
            }.value,
            1e-4f,
        )

        // RTL fluid slider dragged past left -> positive STRETCH toward max.
        host.sliderEvents.clear()
        compose.onNodeWithTag("fl-rtl").performTouchInput {
            down(Offset(width * 0.5f, height * 0.5f))
            moveTo(Offset(-35f, height * 0.5f))
            up()
        }
        compose.waitForIdle()
        assertTrue(
            "RTL fluid left overscroll emits positive STRETCH",
            host.sliderEvents.any {
                it.nodeId == scene.id(4) && it.eventId == NvSliderTables.Slider.Event.STRETCH && it.value > 0f
            },
        )

        // Semantics SetProgress snaps to ticks (37 -> 25).
        host.sliderEvents.clear()
        compose.onNodeWithTag("fl-horiz").performSemanticsAction(SemanticsActions.SetProgress) { it(37f) }
        compose.waitForIdle()
        assertTrue(
            "SetProgress snaps 37 -> tick 25",
            host.sliderEvents.any {
                it.nodeId == scene.id(2) && it.eventId == NvSliderTables.Slider.Event.COMMIT && it.value == 25f
            },
        )
    }

    @Test
    fun fluidSliderHandlesTinyBoxMaxU16TicksAndMidDragDisableSettlesStretch() {
        val scene = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 0.5f, 0.5f)
            .node(3, 1, 0f, 4f, 160f, 2f)
            .node(4, 1, 0f, 12f, 160f, 36f)
            .node(5, 1, 0f, 56f, 160f, 36f)

        val tbl = scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
        tbl.set(2, NvSliderTables.Slider.VALUE, 50f)
            .set(2, NvSliderTables.Slider.MAX, 100f)
            .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
            .set(2, NvSliderTables.Slider.TICK_COUNT, 65535)
        tbl.set(3, NvSliderTables.Slider.VALUE, 50f)
            .set(3, NvSliderTables.Slider.MAX, 100f)
            .set(3, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
            .set(3, NvSliderTables.Slider.TICK_COUNT, 65535)
        tbl.set(4, NvSliderTables.Slider.VALUE, 50f)
            .set(4, NvSliderTables.Slider.MAX, 100f)
            .set(4, NvSliderTables.Slider.TICK_COUNT, 65535)
            .set(4, NvSliderTables.Slider.SNAP_TO_TICKS, true)
        tbl.set(5, NvSliderTables.Slider.VALUE, 50f)
            .set(5, NvSliderTables.Slider.MAX, 100f)
            .set(5, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
            .set(5, NvSliderTables.Slider.TICK_COUNT, 65535)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(4, NvTables.DebugId.TEST_ID, "def-u16-ticks")
            .set(5, NvTables.DebugId.TEST_ID, "fl-disable-mid")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 120.dp))
        }
        compose.waitForIdle()

        // Default slider steps capped to SLIDER_MAX_RENDERED_TICKS - 2 (126).
        compose.onNodeWithTag("def-u16-ticks")
            .assertRangeInfoEquals(ProgressBarRangeInfo(50f, 0f..100f, NvSliderPolicy.SLIDER_MAX_RENDERED_TICKS - 2))

        // Drag fluid slider past right edge, then disable mid-drag -> STRETCH must settle to 0f.
        compose.onNodeWithTag("fl-disable-mid").performTouchInput {
            down(Offset(width * 0.5f, height * 0.5f))
            moveTo(Offset(width + 40f, height * 0.5f))
        }
        compose.waitForIdle()
        assertTrue(
            "overscroll STRETCH > 0 before disable",
            host.sliderEvents.any {
                it.nodeId == scene.id(5) && it.eventId == NvSliderTables.Slider.Event.STRETCH && it.value > 0f
            },
        )

        val disabledScene = TestScene(capacity = 12, frameId = 2L)
            .node(5, 1, 0f, 56f, 160f, 36f)
        disabledScene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
            .set(5, NvSliderTables.Slider.VALUE, 50f)
            .set(5, NvSliderTables.Slider.MAX, 100f)
            .set(5, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
            .set(5, NvSliderTables.Slider.DISABLED, true)
        disabledScene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(5, NvTables.DebugId.TEST_ID, "fl-disable-mid")
        host.scene = disabledScene
        compose.runOnIdle { host.render() }
        compose.waitForIdle()

        val lastStretch = host.sliderEvents.last {
            it.nodeId == scene.id(5) && it.eventId == NvSliderTables.Slider.Event.STRETCH
        }
        assertEquals("mid-drag disable settles STRETCH to 0f", 0f, lastStretch.value, 1e-4f)
    }
}
