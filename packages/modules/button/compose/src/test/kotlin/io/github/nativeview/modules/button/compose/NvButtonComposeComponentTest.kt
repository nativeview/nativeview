package io.github.nativeview.modules.button.compose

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
import io.github.nativeview.android.isEvent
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
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonRole
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonSize
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonVariant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Full Robolectric Compose UI tests for [NvButtonComposeComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvButtonComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val presses = ArrayList<Triple<Int, Float, Float>>()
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

        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            for (i in 0 until reader.count()) {
                if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i)) {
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

    @Test
    fun mountsAllFiveVariantsDispatchesPressAndHonorsDisabledAndLoading() {
        val scene = TestScene(capacity = 16, frameId = 1L)
            .node(2, 1, 0f, 0f, 140f, 38f) // Primary
            .node(3, 1, 0f, 44f, 140f, 38f) // Secondary
            .node(4, 1, 0f, 88f, 140f, 38f) // Outline
            .node(5, 1, 0f, 132f, 140f, 38f) // Ghost
            .node(6, 1, 0f, 176f, 140f, 38f) // Destructive + disabled
            .node(7, 1, 0f, 220f, 140f, 38f) // Loading

        val btn = scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
        btn.set(2, NvButtonTables.Button.LABEL, "Primary")
            .set(2, NvButtonTables.Button.VARIANT, ButtonVariant.PRIMARY)
            .set(2, NvButtonTables.Button.SIZE, ButtonSize.MD)
            .set(2, NvButtonTables.Button.ROLE, ButtonRole.SUBMIT)
        btn.set(3, NvButtonTables.Button.LABEL, "Secondary")
            .set(3, NvButtonTables.Button.VARIANT, ButtonVariant.SECONDARY)
            .set(3, NvButtonTables.Button.SIZE, ButtonSize.SM)
        btn.set(4, NvButtonTables.Button.LABEL, "Outline")
            .set(4, NvButtonTables.Button.VARIANT, ButtonVariant.OUTLINE)
            .set(4, NvButtonTables.Button.SIZE, ButtonSize.LG)
            .set(4, NvButtonTables.Button.TINT, packRgba(37, 99, 235))
        btn.set(5, NvButtonTables.Button.LABEL, "Ghost")
            .set(5, NvButtonTables.Button.VARIANT, ButtonVariant.GHOST)
        btn.set(6, NvButtonTables.Button.LABEL, "Delete")
            .set(6, NvButtonTables.Button.VARIANT, ButtonVariant.DESTRUCTIVE)
            .set(6, NvButtonTables.Button.DISABLED, true)
        btn.set(7, NvButtonTables.Button.LABEL, "Saving")
            .set(7, NvButtonTables.Button.VARIANT, ButtonVariant.PRIMARY)
            .set(7, NvButtonTables.Button.LOADING, true)

        val dbg = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        dbg.set(2, NvTables.DebugId.TEST_ID, "btn-primary")
            .set(3, NvTables.DebugId.TEST_ID, "btn-secondary")
            .set(4, NvTables.DebugId.TEST_ID, "btn-outline")
            .set(5, NvTables.DebugId.TEST_ID, "btn-ghost")
            .set(6, NvTables.DebugId.TEST_ID, "btn-disabled")
            .set(7, NvTables.DebugId.TEST_ID, "btn-loading")

        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(2, NvTables.Visual.BACKGROUND, packRgba(124, 58, 237))
            .set(2, NvTables.Visual.BORDER_RADIUS, 16f)
        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(2, NvTables.Typography.COLOR, packRgba(255, 255, 255))
            .set(2, NvTables.Typography.FONT_SIZE, 18f)
            .set(2, NvTables.Typography.FONT_WEIGHT, 700)

        val host = FakeRuntimeHost(scene)
        val registry = NvComposeComponentRegistry().register(NvButtonComposeComponent())
        val controller = NvSurfaceController(host, registry)
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent {
            NvSurface(controller, Modifier.size(300.dp, 300.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithText("Primary").assertIsDisplayed()
        compose.onNodeWithText("Secondary").assertIsDisplayed()
        compose.onNodeWithText("Outline").assertIsDisplayed()
        compose.onNodeWithText("Ghost").assertIsDisplayed()
        compose.onNodeWithTag("btn-disabled").assertIsNotEnabled()
        compose.onNodeWithTag("btn-loading").assertIsNotEnabled()
        // Loading button renders CircularProgressIndicator with contentDescription = label.
        compose.onNodeWithContentDescription("Saving").assertIsDisplayed()

        compose.onNodeWithTag("btn-primary").assertIsEnabled().performClick()
        compose.onNodeWithTag("btn-secondary").performClick()
        compose.onNodeWithTag("btn-outline").performClick()
        compose.onNodeWithTag("btn-ghost").performClick()
        compose.waitForIdle()

        assertEquals(4, host.presses.size)
        assertEquals(Triple(scene.id(2), 70f, 19f), host.presses[0])
        assertEquals(scene.id(3), host.presses[1].first)
        assertEquals(scene.id(4), host.presses[2].first)
        assertEquals(scene.id(5), host.presses[3].first)

        // Verify snapshot captured explicit visual/typography overrides accurately.
        val primarySnap = controller.scene[scene.id(2)]?.component as? NvButtonSnapshot
        assertTrue(primarySnap != null && primarySnap.hasExplicitColor && primarySnap.hasExplicitFontSize && primarySnap.hasExplicitFontWeight)
        assertEquals(18f, primarySnap!!.explicitFontSizeDp, 0.001f)
        assertEquals(700, primarySnap.explicitFontWeight)
    }
}
