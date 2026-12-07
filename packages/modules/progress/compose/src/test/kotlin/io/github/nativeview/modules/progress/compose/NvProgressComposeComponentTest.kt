package io.github.nativeview.modules.progress.compose

import android.os.Looper
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasProgressBarRangeInfo
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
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
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.progress.generated.NvProgressTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Duration

/** Full Robolectric Compose UI tests for [NvProgressComposeComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvProgressComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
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

        override fun send(write: FrameHost.EventWriter): Int = 0
        override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int = 0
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

    @Test
    fun mountsMaterial3LinearProgressIndicatorForDeterminateCountsDownIndeterminateTimerAndTint() {
        var nowMs = 1_025_200L // t = 1025s (25% of [1000, 1100]), 800ms to next second boundary
        val comp = NvProgressComposeComponent({ nowMs }, liveClock = true)
        val registry = NvComposeComponentRegistry().register(comp)
        val blue = packRgba(59, 130, 246)
        val purple = packRgba(168, 85, 247)
        val green = packRgba(16, 185, 129)

        val scene = TestScene(capacity = 16, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 120f, 12f) // timer interval [1000, 1100] with tint
            .node(3, 1, 0f, 24f, 120f, 12f) // indeterminate
            .node(4, 1, 0f, 48f, 120f, 12f) // determinate 50% with inherited typography color
            .node(5, 1, 0f, 72f, 120f, 12f) // countsDown 25% -> 75% filled
        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, purple)
        val p = scene.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS)
        p.set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
            .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L)
            .set(2, NvProgressTables.Progress.TINT, blue)
        p.set(3, NvProgressTables.Progress.INDETERMINATE, true)
            .set(3, NvProgressTables.Progress.TINT, blue)
        p.set(4, NvProgressTables.Progress.VALUE, 50f)
            .set(4, NvProgressTables.Progress.TOTAL, 100f)
        p.set(5, NvProgressTables.Progress.VALUE, 25f)
            .set(5, NvProgressTables.Progress.TOTAL, 100f)
            .set(5, NvProgressTables.Progress.COUNTS_DOWN, true)
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "prog-timer")
            .set(3, NvTables.DebugId.TEST_ID, "prog-indet")
            .set(4, NvTables.DebugId.TEST_ID, "prog-det")
            .set(5, NvTables.DebugId.TEST_ID, "prog-cd")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(host, registry)
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 120.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("prog-timer").assertIsDisplayed().assert(
            SemanticsMatcher.expectValue(
                SemanticsProperties.ProgressBarRangeInfo,
                ProgressBarRangeInfo(0.25f, 0f..1f),
            ),
        )
        compose.onNodeWithTag("prog-indet").assertIsDisplayed()
            .assert(hasProgressBarRangeInfo(ProgressBarRangeInfo.Indeterminate))
        compose.onNodeWithTag("prog-det").assertIsDisplayed()
            .assert(hasProgressBarRangeInfo(ProgressBarRangeInfo(0.50f, 0f..1f)))
        compose.onNodeWithTag("prog-cd").assertIsDisplayed()
            .assert(hasProgressBarRangeInfo(ProgressBarRangeInfo(0.75f, 0f..1f)))

        // Advance clock by 800ms to hit next 1 Hz boundary (t = 1026s -> 0.26f).
        nowMs += 800L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(800))
        compose.waitForIdle()
        compose.onNodeWithTag("prog-timer").assert(hasProgressBarRangeInfo(ProgressBarRangeInfo(0.26f, 0f..1f)))

        // Advance past timerEndS=1100: reaches 1.0f and stops scheduling further ticks cleanly.
        nowMs = 1_100_000L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1000))
        compose.waitForIdle()
        compose.onNodeWithTag("prog-timer").assert(hasProgressBarRangeInfo(ProgressBarRangeInfo(1.0f, 0f..1f)))

        // Ancestor-only Typography delta updates inherited color of clean node 4.
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), { null }, state, registry)
        val detSnap1 = state[scene.id(4)]?.component as? NvProgressSnapshot
        assertNotNull(detSnap1)
        assertEquals(purple, detSnap1!!.inheritedColorRgba)

        val f2 = TestScene(frameId = 2L, epoch = 1).node(4, 1, 0f, 48f, 120f, 12f)
        f2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, green)
            .dirtyOwners(f2.id(1))
        f2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS)
            .set(4, NvProgressTables.Progress.VALUE, 50f)
            .set(4, NvProgressTables.Progress.TOTAL, 100f)
        f2.primary(4, 1)
        f2.dirty = intArrayOf()

        NvSceneCapture.capture(f2.reader(), { null }, state, registry)
        val detSnap2 = state[f2.id(4)]?.component as NvProgressSnapshot
        assertEquals(green, detSnap2.inheritedColorRgba)
    }

    @Test
    fun defersVisualChildrenToUnstyledBox() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 140f, 24f)
            .node(3, 2, 4f, 2f, 80f, 20f)
        scene.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS)
            .set(2, NvProgressTables.Progress.VALUE, 60f)
            .set(2, NvProgressTables.Progress.TOTAL, 100f)
        scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(3, NvTables.Text.TEXT, "CustomBar60%")
        scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            .set(2, NvTables.DebugId.TEST_ID, "prog-composite")

        val host = FakeRuntimeHost(scene)
        val controller = NvSurfaceController(
            host,
            NvComposeComponentRegistry().register(NvProgressComposeComponent.withFixedNow(1000L)),
        )
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(200.dp, 80.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("CustomBar60%").assertIsDisplayed()
        assertNull(
            compose.onNodeWithTag("prog-composite")
                .fetchSemanticsNode()
                .config
                .getOrNull(SemanticsProperties.ProgressBarRangeInfo),
        )
    }
}
