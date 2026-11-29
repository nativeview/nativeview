package dev.nve.compose

import dev.nve.host.EventRingReader
import dev.nve.host.EventRingWriter
import dev.nve.host.generated.NveAbi
import java.nio.ByteBuffer
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** Unit tests for ABI v9 top-layer portal capture, modal isolation, and Back/Escape dismissal in Compose. */
class NveTopLayerPortalComposeTest {
    private val noResources = NveResourceLookup { null }

    @Test
    fun closedOverlayIsOmittedAndOpenOverlayHoistsWithLifecycleAndCloseDispatch() {
        // Frame 1: clipped card (2) has background child (3) and CLOSED overlay (4) with child (5).
        val closed = TestScene(capacity = 8, frameId = 1L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
        val ovTable1 = closed.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS)
        closed.set(ovTable1, 4, NveTables.Overlay.OPTIONS, 0)
        val state = capture(closed, noResources)
        assertNotNull(state[closed.id(2)])
        assertNotNull(state[closed.id(3)])
        assertEquals(listOf(closed.id(3)), state.at(closed.id(2)).children)
        assertNull(state[closed.id(4)], "closed overlay must not be realized")
        assertNull(state[closed.id(5)], "descendant of closed overlay must not be realized")
        assertTrue(state.overlays.isEmpty())
        assertFalse(state.hasModalOverlay)

        // Frame 2 (chained delta): overlay 4 opens as modal + scrim + light-dismiss at viewport (40, 60).
        val modalFlags = NveRuntimeAbi.OVERLAY_FLAG_MODAL or
            NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val open = TestScene(capacity = 8, frameId = 2L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
            .overlay(4, 40f, 60f, 200f, 120f, modalFlags, 1)
        val ovTable2 = open.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS)
        open.set(ovTable2, 4, NveTables.Overlay.OPTIONS, 1 or 2 or 4 or 64)
        open.dirty = intArrayOf(4)
        capture(open, noResources, state)

        assertEquals(listOf(open.id(3)), state.at(open.id(2)).children, "DOM parent still omits overlay")
        assertNotNull(state[open.id(4)], "open overlay realized")
        assertNotNull(state[open.id(5)], "open overlay descendant realized on closed -> open")
        assertEquals(1, state.overlays.size)
        assertEquals(40f, state.overlays[0].x)
        assertEquals(60f, state.overlays[0].y)
        assertTrue(state.hasModalOverlay)
        assertEquals(open.id(4), state.topmostDismissibleOverlayId)

        // Frame 3: MANUAL toast (flags == 0) is open & hoisted, not modal, not Escape-dismissible.
        val toast = TestScene(capacity = 8, frameId = 3L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 40f)
            .node(5, 4, 10f, 10f, 180f, 20f)
            .overlay(4, 190f, 250f, 200f, 40f, 0, 0)
        val ovTable3 = toast.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS)
        toast.set(ovTable3, 4, NveTables.Overlay.OPTIONS, 1 or 32)
        toast.dirty = intArrayOf(4)
        capture(toast, noResources, state)
        assertFalse(state.hasModalOverlay)
        assertEquals(0, state.topmostDismissibleOverlayId)

        // Frame 4: closing overlay removes both overlay 4 and descendant 5 cleanly.
        val closedAgain = TestScene(capacity = 8, frameId = 4L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 40f)
            .node(5, 4, 10f, 10f, 180f, 20f)
        val ovTable4 = closedAgain.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS)
        closedAgain.set(ovTable4, 4, NveTables.Overlay.OPTIONS, 0)
        closedAgain.dirty = intArrayOf(4)
        capture(closedAgain, noResources, state)
        assertNull(state[closedAgain.id(4)], "closed overlay torn down")
        assertNull(state[closedAgain.id(5)], "closed overlay descendant torn down")
        assertTrue(state.overlays.isEmpty())
    }

    @Test
    fun controllerHandleBackOrEscapeSendsNonBubblingClose() {
        val sent = ArrayList<ByteArray>()
        val fake = object : NveRuntimeHost {
            private var listener: ((dev.nve.host.SceneReader, NveResourceLookup) -> Unit)? = null
            override fun setFrameListener(listener: (dev.nve.host.SceneReader, NveResourceLookup) -> Unit) {
                this.listener = listener
            }
            override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) = Unit
            override fun start(source: NveSource): Int = NveRuntimeAbi.STATUS_OK
            override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NveRuntimeAbi.STATUS_OK
            override fun setTextMeasurer(measurer: dev.nve.host.NativeRuntime.TextMeasurer?): Int = NveRuntimeAbi.STATUS_OK
            override fun render(): Boolean {
                val modal = TestScene(capacity = 8, frameId = 1L)
                    .node(1, 0, 0f, 0f, 400f, 300f)
                    .node(4, 1, 0f, 0f, 200f, 120f)
                    .overlay(4, 40f, 60f, 200f, 120f, NveRuntimeAbi.OVERLAY_FLAG_MODAL, 1)
                val ovT = modal.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS)
                modal.set(ovT, 4, NveTables.Overlay.OPTIONS, 1 or 2)
                listener?.invoke(modal.reader(), noResources)
                return true
            }
            override fun send(write: dev.nve.host.FrameHost.EventWriter): Int {
                val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
                write.write(w)
                sent.add(w.buffer().array().copyOf(w.length()))
                return NveRuntimeAbi.STATUS_OK
            }
            override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = NveRuntimeAbi.STATUS_OK
            override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = NveRuntimeAbi.STATUS_OK
            override fun drainEmittedEvents(): ByteArray? = null
            override fun snapshotState(): ByteArray? = null
            override fun restoreState(state: ByteArray): Int = NveRuntimeAbi.STATUS_OK
            override fun saveStateFile(path: String, schemaVersion: Int): Int = NveRuntimeAbi.STATUS_OK
            override fun restoreStateFile(path: String, schemaVersion: Int): Int = NveRuntimeAbi.STATUS_OK
            override fun clearStateFile(path: String): Int = NveRuntimeAbi.STATUS_OK
            override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NveRuntimeAbi.STATUS_OK
            override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NveRuntimeAbi.STATUS_OK
            override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = NveRuntimeAbi.STATUS_OK
            override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = NveRuntimeAbi.STATUS_OK
            override fun measureSurface(
                minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int,
            ): dev.nve.host.RuntimeSurface.SurfaceMeasure? = null
            override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NveRuntimeAbi.STATUS_OK
            override fun setHostCallbackBridge(bridge: NveHostBridge?): Int = NveRuntimeAbi.STATUS_OK
            override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = NveRuntimeAbi.STATUS_OK
            override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NveRuntimeAbi.STATUS_OK
            override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = NveRuntimeAbi.STATUS_OK
            override val dispatchIsSynchronous: Boolean = true
            override val lastError: String = ""
            override fun close() = Unit
        }
        val ctrl = NveSurfaceController(fake)
        ctrl.render()
        assertTrue(ctrl.handleBackOrEscape())
        assertEquals(1, sent.size)
        val r = EventRingReader().attach(sent[0])
        assertEquals(1, r.count())
        assertEquals(NveAbi.TABLE_CUSTOM, r.table(0))
        assertEquals("close", r.customName(0))
        assertEquals((1 shl 24) or 4, r.node(0))
        assertTrue((r.flags(0) and NveAbi.EVENT_FLAG_NO_BUBBLE) != 0)
    }
}
