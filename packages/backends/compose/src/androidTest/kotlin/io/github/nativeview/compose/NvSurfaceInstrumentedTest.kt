package io.github.nativeview.compose

import android.os.Build
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.ParagraphRunsBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.ByteBuffer
import kotlin.math.abs

/**
 * Live Android Emulator / on-device instrumentation tests for Jetpack Compose [NvSurface]
 * executing on real ART + Skia/HWUI (not Robolectric).
 */
@RunWith(AndroidJUnit4::class)
class NvSurfaceInstrumentedTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    @Before
    fun keepWindowAwake() {
        compose.runOnUiThread {
            if (Build.VERSION.SDK_INT >= 27) {
                compose.activity.setShowWhenLocked(true)
                compose.activity.setTurnScreenOn(true)
            }
            compose.activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private class RecordingRuntimeHost(var builder: PackedSceneBuilder) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val rings = ArrayList<EventRingReader>()
        val scrollDeltas = ArrayList<Triple<Int, Float, Float>>()
        val topLayerPresses = ArrayList<Pair<Float, Float>>()
        var measurer: NativeRuntime.TextMeasurer? = null
        var nextFrame = 1L

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}
        override fun start(source: NvSource): Int = 0
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
            this.measurer = measurer
            return 0
        }

        override fun render(): Boolean {
            builder.frame(nextFrame++, 1)
            val reader = SceneReader().attach(builder.header(), builder.slabs())
            listener?.invoke(reader, NvResourceLookup { null })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            rings.add(EventRingReader().attach(w.buffer().array().copyOf(w.length())))
            return 0
        }

        var tabTarget = 0
        override fun focusTraverse(
            currentFocused: Int, direction: Int, flags: Int, outTarget: IntArray, outFlags: IntArray,
        ): Int {
            outTarget[0] = tabTarget
            return if (tabTarget == 0) NvRuntimeAbi.STATUS_UNSUPPORTED else NvRuntimeAbi.STATUS_OK
        }

        override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int {
            scrollDeltas.add(Triple(nodeId, dxDp, dyDp))
            return 0
        }

        override fun pressHit(xDp: Float, yDp: Float): Long {
            topLayerPresses.add(xDp to yDp)
            return 0L
        }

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
        override val dispatchIsSynchronous: Boolean get() = true
        override val lastError: String = ""
        override fun close() {}
    }

    @Test
    fun hardwareTabThenEnterAndSpaceUseTheSecondNativeTargetOnArt() {
        val b = PackedSceneBuilder(8, 1L, 1)
        val inter = b.table(NvTables.Interaction.KEY, 0, NvTables.Interaction.WORDS, false)
        val debug = b.table(NvTables.DebugId.KEY, 1, NvTables.DebugId.WORDS, false)
        for (i in 2..3) {
            b.node(i, 1, 0f, (i - 2) * 56f, 180f, 48f).focusable(i)
            inter.setEvents(i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            debug.set(i, NvTables.DebugId.TEST_ID, "button-$i")
        }
        val host = RecordingRuntimeHost(b).apply { tabTarget = b.nodeId(3) }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_compose_e2e.so"))
        lateinit var input: InputModeManager
        compose.setContent {
            input = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(240.dp, 160.dp))
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithTag("button-2").requestFocus()
        compose.runOnIdle {
            for (key in listOf(KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_SPACE)) {
                compose.activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, key))
                compose.activity.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, key))
            }
        }
        compose.onNodeWithTag("button-3").assertIsFocused()
        fun events(kind: Int) = host.rings.filter { it.table(0) == NvAbi.TABLE_INTERACTION && it.event(0) == kind }
        assertEquals(listOf("Tab", "Enter", "Space"), events(NvAbi.INTERACTION_EVENT_KEY_DOWN).map { it.code(0) })
        assertEquals(List(3) { b.nodeId(3) }, events(NvAbi.INTERACTION_EVENT_KEY_UP).map { it.node(0) })
        assertEquals(List(2) { b.nodeId(3) }, events(NvAbi.INTERACTION_EVENT_PRESS).map { it.node(0) })
    }

    @Test
    fun rendersTextMixedContainerLayoutRectsParagraphMeasurementAndClickOnArt() {
        val b = PackedSceneBuilder(12, 1L, 1)
            .node(2, 1, 0f, 0f, 320f, 400f)
            .node(3, 2, 12f, 12f, 240f, 32f)
            .node(4, 2, 12f, 52f, 240f, 88f)
            .node(5, 4, 22f, 88f, 120f, 44f)
            .node(6, 2, 12f, 150f, 120f, 28f)
        val text = b.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false)
        text.set(3, NvTables.Text.TEXT, "Live Compose ART")
            .set(4, NvTables.Text.TEXT, "Mixed Parent Text")
            .set(5, NvTables.Text.TEXT, "Submit")
            .set(6, NvTables.Text.TEXT, "hidden-secret")
        val inter = b.table(NvTables.Interaction.KEY, 1, NvTables.Interaction.WORDS, false)
        inter.setEvents(5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val a11y = b.table(NvTables.Accessibility.KEY, 2, NvTables.Accessibility.WORDS, false)
        a11y.set(5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(5, NvTables.Accessibility.LABEL, "Submit action")
            .set(6, NvTables.Accessibility.HIDDEN, 1)
        val dbg = b.table(NvTables.DebugId.KEY, 3, NvTables.DebugId.WORDS, false)
        dbg.set(5, NvTables.DebugId.TEST_ID, "submit-btn")

        val host = RecordingRuntimeHost(b)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_compose_e2e.so"))

        compose.setContent { NvSurface(controller, Modifier.size(320.dp, 400.dp)) }
        compose.waitForIdle()

        // 1. Live text, mixed text-with-child rendering, and hidden semantics exclusion.
        compose.onNodeWithText("Live Compose ART").assertIsDisplayed()
        compose.onNodeWithText("Mixed Parent Text").assertIsDisplayed()
        compose.onNodeWithContentDescription("Submit action").assertIsDisplayed()
        assertEquals(0, compose.onAllNodesWithText("hidden-secret").fetchSemanticsNodes().size)

        // 1b. Delta update to mixed container ownText updates live in place.
        val bDelta = PackedSceneBuilder(12, 2L, 1)
            .node(2, 1, 0f, 0f, 320f, 400f)
            .node(3, 2, 12f, 12f, 240f, 32f)
            .node(4, 2, 12f, 52f, 240f, 88f)
            .node(5, 4, 22f, 88f, 120f, 44f)
            .node(6, 2, 12f, 150f, 120f, 28f)
        bDelta.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false)
            .set(3, NvTables.Text.TEXT, "Live Compose ART")
            .set(4, NvTables.Text.TEXT, "Mixed Parent Updated")
            .set(5, NvTables.Text.TEXT, "Submit")
            .set(6, NvTables.Text.TEXT, "hidden-secret")
        bDelta.table(NvTables.Interaction.KEY, 1, NvTables.Interaction.WORDS, false)
            .setEvents(5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        bDelta.table(NvTables.Accessibility.KEY, 2, NvTables.Accessibility.WORDS, false)
            .set(5, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(5, NvTables.Accessibility.LABEL, "Submit action")
            .set(6, NvTables.Accessibility.HIDDEN, 1)
        bDelta.table(NvTables.DebugId.KEY, 3, NvTables.DebugId.WORDS, false)
            .set(5, NvTables.DebugId.TEST_ID, "submit-btn")
        bDelta.dirty(4)
        host.builder = bDelta
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        compose.onNodeWithText("Mixed Parent Updated").assertIsDisplayed()

        // 2. Real layout rect verification on ART DisplayMetrics (node 5 is at (12+10, 52+36), 120x44 dp).
        val bounds = compose.onNodeWithTag("submit-btn").getUnclippedBoundsInRoot()
        assertTrue("left=${bounds.left}", abs(bounds.left.value - 22f) <= 2f)
        assertTrue("top=${bounds.top}", abs(bounds.top.value - 88f) <= 2f)
        assertTrue("width=${bounds.right.value - bounds.left.value}", abs((bounds.right.value - bounds.left.value) - 120f) <= 2f)
        assertTrue("height=${bounds.bottom.value - bounds.top.value}", abs((bounds.bottom.value - bounds.top.value) - 44f) <= 2f)

        // 3. Real Compose pointer click dispatch -> NV0V PRESS event.
        compose.onNodeWithTag("submit-btn").performClick()
        compose.waitForIdle()
        val pressRing = host.rings.lastOrNull {
            it.table(0) == NvAbi.TABLE_INTERACTION && it.event(0) == NvAbi.INTERACTION_EVENT_PRESS
        }
        assertTrue("expected PRESS event on submit-btn", pressRing != null && pressRing.node(0) == b.nodeId(5))

        // 4. Real ART HarfBuzz/Skia Compose text & multi-run paragraph measurement + hit-testing.
        val measurer = host.measurer
        assertTrue("NvComposeTextMeasurer installed", measurer is NvComposeTextMeasurer)
        val singleOut = FloatArray(2)
        measurer!!.measure("Live Compose ART", 16f, 400, Float.POSITIVE_INFINITY, singleOut)
        assertTrue("positive text metrics ${singleOut.toList()}", singleOut[0] > 40f && singleOut[1] > 10f)

        val paraOut = FloatArray(2)
        val textRuns = "Hello Compose"
        val runs = ParagraphRunsBuilder(textRuns)
            .run(0, 6, 16f).node(101)
            .run(6, 13, 20f).node(102).weight(700).family("sans-serif")
            .baseDirection(NvRuntimeAbi.BASE_DIR_LTR).build()
        measurer.measureParagraph(runs, 320f, paraOut)
        assertTrue("paragraph metrics ${paraOut.toList()}", paraOut[0] > 40f && paraOut[1] > 14f)
        val hitFirst = measurer.hitTestParagraph(runs, 320f, 4f, paraOut[1] * 0.5f)
        assertEquals(101, hitFirst)
        val hitSecond = measurer.hitTestParagraph(runs, 320f, paraOut[0] - 4f, paraOut[1] * 0.5f)
        assertEquals(102, hitSecond)
    }

    @Test
    fun scrollOffsetsLiveSwipeAndOverlayCloseRequestWorkOnArt() {
        val modalFlags = NvRuntimeAbi.OVERLAY_FLAG_MODAL or
            NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS

        val b1 = PackedSceneBuilder(10, 1L, 1)
            .node(2, 1, 0f, 0f, 300f, 160f)
            .node(3, 2, 0f, 0f, 300f, 600f)
            .node(4, 1, 40f, 40f, 200f, 120f)
            .node(5, 4, 52f, 52f, 160f, 32f)
        val scroll = b1.table(NvTables.Scroll.KEY, 0, NvTables.Scroll.WORDS, false)
        scroll.set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val text = b1.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false)
        text.set(2, NvTables.Text.TEXT, "Scroll Own Heading")
            .set(3, NvTables.Text.TEXT, "Scrollable Content")
            .set(5, NvTables.Text.TEXT, "Modal Sheet")
        val dbg = b1.table(NvTables.DebugId.KEY, 2, NvTables.DebugId.WORDS, false)
        dbg.set(2, NvTables.DebugId.TEST_ID, "scroll-box")
            .set(3, NvTables.DebugId.TEST_ID, "scroll-child")
        b1.table(NvTables.Overlay.KEY, 3, NvTables.Overlay.WORDS, false).set(4, NvTables.Overlay.OPTIONS, 0)
        b1.hiddenOverlay(4)
        b1.scroll(b1.nodeId(2), 0f, 24f)

        val host = RecordingRuntimeHost(b1)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_compose_scroll.so"))

        compose.setContent {
            Box(Modifier.testTag("surface-root").size(300.dp, 300.dp)) {
                NvSurface(controller, Modifier.size(300.dp, 300.dp))
            }
        }
        compose.waitForIdle()

        // Verify SCROLL ownText renders and initial programmatic scroll offset (24dp) shifts child bounds.
        compose.onNodeWithText("Scroll Own Heading").assertIsDisplayed()
        val scrollBoxBounds = compose.onNodeWithTag("scroll-box").getUnclippedBoundsInRoot()
        val scrollChildBounds = compose.onNodeWithTag("scroll-child").getUnclippedBoundsInRoot()
        val initialShift = scrollBoxBounds.top.value - scrollChildBounds.top.value
        assertTrue("expected initial scroll offset ~24dp, got $initialShift", abs(initialShift - 24f) <= 2f)

        // Swipe up on the live Compose scroll container -> dispatches scroll delta + SCROLL event.
        compose.onNodeWithTag("scroll-box").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("expected live scrollBy delta", host.scrollDeltas.any { it.first == b1.nodeId(2) && it.third > 0f })

        // Open top-layer modal overlay -> verifies hoisted display, inert background, scrim light-dismiss & Back close.
        val b2 = PackedSceneBuilder(10, 2L, 1)
            .node(2, 1, 0f, 0f, 300f, 160f)
            .node(3, 2, 0f, 0f, 300f, 600f)
            .node(4, 1, 40f, 40f, 200f, 120f)
            .node(5, 4, 52f, 52f, 160f, 32f)
        b2.table(NvTables.Scroll.KEY, 0, NvTables.Scroll.WORDS, false)
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        b2.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false)
            .set(2, NvTables.Text.TEXT, "Scroll Own Heading")
            .set(3, NvTables.Text.TEXT, "Scrollable Content")
            .set(5, NvTables.Text.TEXT, "Modal Sheet")
        b2.table(NvTables.DebugId.KEY, 2, NvTables.DebugId.WORDS, false)
            .set(2, NvTables.DebugId.TEST_ID, "scroll-box")
            .set(3, NvTables.DebugId.TEST_ID, "scroll-child")
        b2.table(NvTables.Overlay.KEY, 3, NvTables.Overlay.WORDS, false)
            .set(4, NvTables.Overlay.OPTIONS, 1 or 16 or 64 or 128)
        b2.overlay(4, 40f, 40f, 200f, 120f, modalFlags, 1)
            .closeTarget(4)
            .topmostModal(4)

        host.builder = b2
        compose.runOnIdle { host.render() }
        compose.waitForIdle()

        compose.onNodeWithText("Modal Sheet").assertIsDisplayed()
        assertEquals("background beneath modal is inert", 0, compose.onAllNodesWithText("Scrollable Content").fetchSemanticsNodes().size)

        // Tap outside modal bounds -> forwards top-layer press for light-dismiss.
        compose.onNodeWithTag("surface-root").performTouchInput { click(Offset(5f, 5f)) }
        compose.waitForIdle()
        assertTrue("expected top-layer scrim press", host.topLayerPresses.isNotEmpty())

        // Back close-request via real Activity OnBackPressedDispatcher (exercises NvSurface BackHandler).
        host.rings.clear()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertTrue(
            "expected Back key event dispatched via BackHandler",
            host.rings.any { it.table(0) == NvAbi.TABLE_INTERACTION && it.event(0) == NvAbi.INTERACTION_EVENT_KEY_DOWN },
        )
    }
}
