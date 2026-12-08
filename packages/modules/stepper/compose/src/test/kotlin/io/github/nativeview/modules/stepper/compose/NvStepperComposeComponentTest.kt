package io.github.nativeview.modules.stepper.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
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
import io.github.nativeview.modules.stepper.generated.NvStepperTables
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
class NvStepperComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private data class RecordedStepEvent(val eventId: Int, val nodeId: Int, val bits: Int)

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val stepEvents = ArrayList<RecordedStepEvent>()
        var sendBatchCount = 0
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
            sendBatchCount++
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            for (i in 0 until reader.count()) {
                if (reader.table(i) == NvStepperTables.Stepper.KEY) {
                    stepEvents.add(RecordedStepEvent(reader.event(i), reader.node(i), reader.payloadU32(i, 0)))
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
    fun rendersSplitPillEnforcesBoundariesAndDispatchesChangeAndCommit() {
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 94f, 32f)
        scene.table(NvStepperTables.Stepper.KEY, NvStepperTables.Stepper.WORDS)
            .set(2, NvStepperTables.Stepper.VALUE, 0.0f)
            .set(2, NvStepperTables.Stepper.MIN, 0.0f)
            .set(2, NvStepperTables.Stepper.MAX, 10.0f)
            .set(2, NvStepperTables.Stepper.STEP, 2.0f)
            .set(2, NvStepperTables.Stepper.LABEL, "Copies")

        val host = FakeRuntimeHost(scene)
        val reg = NvComposeComponentRegistry().register(NvStepperComposeComponent())
        val controller = NvSurfaceController(host, reg)
        controller.start(NvSource.App("/libnv_app.so"))

        compose.setContent { NvSurface(controller, Modifier.size(360.dp, 200.dp)) }
        compose.waitForIdle()

        compose.onNodeWithContentDescription("Copies").assertIsDisplayed()
        compose.onNodeWithContentDescription("Decrement").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Increment").assertIsEnabled().performClick()
        compose.waitForIdle()

        assertEquals(1, host.sendBatchCount)
        assertEquals(2, host.stepEvents.size)
        assertEquals(NvStepperTables.Stepper.Event.CHANGE, host.stepEvents[0].eventId)
        assertEquals(NvStepperTables.Stepper.Event.COMMIT, host.stepEvents[1].eventId)
        assertEquals(java.lang.Float.floatToRawIntBits(2.0f), host.stepEvents[0].bits)
        assertEquals(java.lang.Float.floatToRawIntBits(2.0f), host.stepEvents[1].bits)
    }
}
