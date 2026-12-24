package io.github.nativeview.compose

import android.view.KeyEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.generated.NvAbi
import java.nio.ByteBuffer
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.host.generated.NvTables
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** Unit tests for ABI v9 top-layer portal capture, modal isolation, and Back/Escape forwarding and light dismiss in Compose. */
class NvTopLayerPortalComposeTest {
    private val noResources = NvResourceLookup { null }

    @Test
    fun closedOverlayStaysCapturedButUnrenderedAndOpenOverlayHoists() {
        // Frame 1: clipped card (2) has background child (3) and CLOSED overlay (4) with child (5).
        val closed = TestScene(capacity = 8, frameId = 1L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
        val ovTable1 = closed.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS)
        closed.set(ovTable1, 4, NvTables.Overlay.OPTIONS, 0)
        closed.hiddenOverlay(4)
        val state = capture(closed, noResources)
        assertNotNull(state[closed.id(2)])
        assertNotNull(state[closed.id(3)])
        assertEquals(listOf(closed.id(3), closed.id(4)), state.at(closed.id(2)).children)
        // Keep-alive: the closed subtree is captured, nested in its parent but invisible (its box
        // kind is NONE), and no overlay renders it.
        val keptDialog = state.at(closed.id(4))
        assertEquals(listOf(closed.id(5)), keptDialog.children)
        assertFalse(keptDialog.box.visible)
        assertTrue(state.overlays.isEmpty())
        assertEquals(0, state.topmostModal)
        assertEquals(0, state.closeTarget)

        // Frame 2 (chained delta): overlay 4 opens as modal + scrim + light-dismiss at viewport (40, 60).
        val modalFlags = NvRuntimeAbi.OVERLAY_FLAG_MODAL or
            NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val open = TestScene(capacity = 8, frameId = 2L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
            .overlay(4, 40f, 60f, 200f, 120f, modalFlags, 1)
            .facts(closeTarget = 4, topmostModal = 4)
        val ovTable2 = open.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS)
        open.set(ovTable2, 4, NvTables.Overlay.OPTIONS, 1 or 2 or 4 or 64)
        open.dirty = intArrayOf(2, 4)  // the runtime dirties a node and its parent when it (un)hoists
        capture(open, noResources, state)

        assertEquals(listOf(open.id(3)), state.at(open.id(2)).children, "the hoisted overlay leaves its DOM parent")
        assertNotNull(state[open.id(4)], "open overlay realized")
        assertNotNull(state[open.id(5)], "open overlay descendant kept from the closed frame")
        assertEquals(1, state.overlays.size)
        assertEquals(40f, state.overlays[0].x)
        assertEquals(60f, state.overlays[0].y)
        assertEquals(open.id(4), state.topmostModal, "topmost_modal fact, never derived from flags")
        assertEquals(open.id(4), state.closeTarget)

        // Frame 3: MANUAL toast (flags == 0) is open & hoisted, not modal, not Escape-dismissible.
        val toast = TestScene(capacity = 8, frameId = 3L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 40f)
            .node(5, 4, 10f, 10f, 180f, 20f)
            .overlay(4, 190f, 250f, 200f, 40f, 0, 0)
        val ovTable3 = toast.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS)
        toast.set(ovTable3, 4, NvTables.Overlay.OPTIONS, 1 or 32)
        toast.dirty = intArrayOf(4)
        capture(toast, noResources, state)
        assertEquals(0, state.topmostModal)
        assertEquals(0, state.closeTarget)

        // Frame 4: closing keeps overlay 4 and descendant 5 captured; nothing renders them.
        val closedAgain = TestScene(capacity = 8, frameId = 4L)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 40f)
            .node(5, 4, 10f, 10f, 180f, 20f)
        val ovTable4 = closedAgain.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS)
        closedAgain.set(ovTable4, 4, NvTables.Overlay.OPTIONS, 0)
        closedAgain.hiddenOverlay(4)
        closedAgain.dirty = intArrayOf(2, 4)
        capture(closedAgain, noResources, state)
        assertNotNull(state[closedAgain.id(4)], "closed overlay kept alive")
        assertNotNull(state[closedAgain.id(5)], "closed overlay descendant kept alive")
        assertEquals(
            listOf(closedAgain.id(3), closedAgain.id(4)),
            state.at(closedAgain.id(2)).children,
            "closed again: nested back in its parent (invisible)",
        )
        assertFalse(state.at(closedAgain.id(4)).box.visible)
        assertTrue(state.overlays.isEmpty())
        assertEquals(0, state.topmostModal)
    }

    @Test
    fun closeKeysAreForwardedAsPlainKeysAndLightDismissResolvesOnDown() {
        val sent = ArrayList<ByteArray>()
        val ctrl = NvSurfaceController(fakeHost(sent))
        ctrl.render()
        assertEquals(open4(), ctrl.scene.closeTarget, "close_target fact read from the frame")

        // Back / Escape: a plain key down + up to the focused node, never a host-side `close`.
        ctrl.focusChanged(open4(), true)
        sent.clear()
        ctrl.forwardCloseKey(KeyEvent.KEYCODE_BACK, down = true)
        ctrl.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down = true, repeat = true)
        assertEquals(2, sent.size)
        val back = EventRingReader().attach(sent[0])
        assertEquals(NvSceneFacts.CLOSE_KEY_GO_BACK, back.key(0))
        assertEquals(open4(), back.node(0))
        assertEquals(0, back.flags(0) and NvAbi.EVENT_FLAG_MOD_REPEAT)
        assertTrue(back.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN))
        val esc = EventRingReader().attach(sent[1])
        assertEquals(NvSceneFacts.CLOSE_KEY_ESCAPE, esc.key(0))
        assertTrue((esc.flags(0) and NvAbi.EVENT_FLAG_MOD_REPEAT) != 0, "auto-repeat flagged, the runtime ignores it")

        // Modal light-dismiss overlay at (40, 60, 200, 120): inside stops, outside closes it.
        sent.clear()
        ctrl.pressTopLayer(50f, 70f)
        assertTrue(sent.isEmpty(), "press inside the overlay closes nothing")
        ctrl.pressTopLayer(5f, 5f)
        assertEquals(1, sent.size)
        val close = EventRingReader().attach(sent[0])
        assertEquals("close", close.customName(0))
        assertEquals(open4(), close.node(0))
        assertTrue((close.flags(0) and NvAbi.EVENT_FLAG_NO_BUBBLE) != 0)

        // An unknown press hit (the runtime could not answer) skips the policy: nothing closes.
        sent.clear()
        NvSurfaceController(fakeHost(sent, hit = { io.github.nativeview.host.FrameHost.PRESS_HIT_UNKNOWN })).apply {
            render()
            pressTopLayer(5f, 5f)
        }
        assertTrue(sent.isEmpty(), "an unknown hit is never 'outside every overlay'")
    }

    @Test
    fun aCloseKeyPressIsConsumedAsItsFirstDownDecided() {
        val sent = ArrayList<ByteArray>()
        var open = true
        var frame = 0L
        val ctrl = NvSurfaceController(fakeHost(sent) {
            frame++
            if (open) modalScene() else TestScene(capacity = 8, frameId = frame).node(1, 0, 0f, 0f, 400f, 300f)
        })
        ctrl.render()
        assertTrue(ctrl.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down = true), "an owned DOWN is consumed")
        open = false // the runtime closed the overlay on that DOWN
        ctrl.render()
        assertEquals(0, ctrl.scene.closeTarget)
        assertTrue(ctrl.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down = false), "its UP follows the DOWN, not the current fact")
        assertFalse(ctrl.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down = false), "a lone UP is not consumed")
        open = true
        ctrl.render()
        assertEquals(open4(), ctrl.scene.closeTarget)
        assertFalse(ctrl.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down = false), "nor while an overlay is open: its DOWN went elsewhere")
        assertEquals(2, sent.size, "the press's DOWN and UP reach the runtime; the lone UPs are dropped")
    }

    @Test
    fun lightDismissSkipsTheAnchorAndManualOverlaysNeverStopIt() {
        val sent = ArrayList<ByteArray>()
        // Manual toast (2) on top of an anchored light-dismiss popover (4, anchor 3).
        var hit = 0L
        val ctrl = NvSurfaceController(fakeHost(sent, { hit }) {
            TestScene(capacity = 8, frameId = 1L)
                .node(1, 0, 0f, 0f, 400f, 300f)
                .node(2, 1, 0f, 0f, 50f, 20f)
                .node(3, 1, 0f, 0f, 80f, 20f)
                .node(4, 1, 0f, 0f, 100f, 50f)
                .overlay(4, 100f, 100f, 100f, 50f, NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS, 0, anchor = 3)
                .overlay(2, 300f, 250f, 50f, 20f, 0, 0)
                .facts(closeTarget = 4, topmostModal = 0)
        })
        ctrl.render()
        assertEquals(0, ctrl.scene.topmostModal)
        sent.clear()
        hit = (1L shl 24) or 3L
        ctrl.pressTopLayer(10f, 10f)
        assertTrue(sent.isEmpty(), "a press on the anchor's node never light-dismisses (the anchor toggles)")
        hit = (1L shl 24) or 2L
        ctrl.pressTopLayer(310f, 255f)
        assertEquals(1, sent.size, "a press inside the manual toast never stops the walk: the popover closes")
        assertEquals((1 shl 24) or 4, EventRingReader().attach(sent[0]).node(0))
        hit = 0L
        ctrl.pressTopLayer(10f, 200f)
        assertEquals(2, sent.size, "press outside, off the anchor, closes the popover")
    }

    private fun open4() = (1 shl 24) or 4

    private fun modalScene() = TestScene(capacity = 8, frameId = 1L)
        .node(1, 0, 0f, 0f, 400f, 300f)
        .node(4, 1, 0f, 0f, 200f, 120f)
        .overlay(
            4, 40f, 60f, 200f, 120f,
            NvRuntimeAbi.OVERLAY_FLAG_MODAL or NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS or
                NvRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE,
            1,
        )
        .facts(closeTarget = 4, topmostModal = 4)

    @Test
    fun tabTraversalBlursOnNoWrapExitTrapsModalAndPrunesStaleFocusOnFrame() {
        val sent = ArrayList<ByteArray>()
        var focusable2 = true
        var frame = 1L
        var traverseFn: (Int, Int, Int) -> Pair<Int, Int> = { _, _, _ -> 0 to 0 }
        val node2 = (1 shl 24) or 2
        val ctrl = NvSurfaceController(
            fakeHost(
                sent,
                focusTraverseFn = { cur, dir, flags -> traverseFn(cur, dir, flags) },
            ) {
                TestScene(capacity = 8, frameId = frame++)
                    .node(1, 0, 0f, 0f, 400f, 300f)
                    .node(2, 1, 0f, 0f, 100f, 40f)
                    .also { if (focusable2) it.focusable(2) }
            },
        )
        ctrl.render()

        // 1. Tab enters node2 and emits Focus.
        traverseFn = { cur, dir, flags ->
            assertEquals(
                NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
                flags,
            )
            if (cur == 0 && dir == NvRuntimeAbi.FOCUS_DIR_NEXT) node2 to 0 else 0 to 0
        }
        assertTrue(ctrl.traverseFocus(reverse = false))
        assertEquals(node2, ctrl.focusedNodeId)

        // 2. Tab past boundary outside modal returns false, clears focusedNodeId, and emits Blur.
        sent.clear()
        assertFalse(ctrl.traverseFocus(reverse = false))
        assertEquals(0, ctrl.focusedNodeId)
        assertEquals(1, sent.size)
        val blurReader = EventRingReader().attach(sent[0])
        assertEquals(NvAbi.INTERACTION_EVENT_BLUR, blurReader.event(0))
        assertEquals(node2, blurReader.node(0))

        // 3. Empty modal (target == 0, TRAPPED) consumes Tab.
        traverseFn = { _, _, _ -> 0 to NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED }
        assertTrue(ctrl.traverseFocus(reverse = false))

        // 4. Frame capture prunes stale focusedNodeId when node stops being focusable.
        ctrl.focusChanged(node2, true)
        assertEquals(node2, ctrl.focusedNodeId)
        focusable2 = false
        ctrl.render()
        assertEquals(0, ctrl.focusedNodeId, "unfocusable node must be pruned from focusedNodeId on frame capture")
    }

    @Test
    fun overlayFocusContractHandlesNestedModalsPopoverInsideModalAndRemovedOpener() {
        val sent = ArrayList<ByteArray>()
        val modalFlags = NvRuntimeAbi.OVERLAY_FLAG_MODAL or
            NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val popFlags = NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        var frame = 0L
        var outerOpen = false
        var innerOpen = false
        var popOpen = false
        var removeOpener = false
        var traverseTarget = 0

        val id = { idx: Int -> (1 shl 24) or idx }
        val opener = id(2)
        val outerBtn = id(4)
        val innerBtn = id(6)
        val popBtn = id(8)

        val ctrl = NvSurfaceController(
            fakeHost(
                sent,
                focusTraverseFn = { _, dir, _ ->
                    if (dir == NvRuntimeAbi.FOCUS_DIR_FIRST) traverseTarget to 0 else 0 to NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED
                },
            ) {
                val s = TestScene(capacity = 12, frameId = ++frame)
                    .node(1, 0, 0f, 0f, 400f, 300f)
                if (!removeOpener) s.node(2, 1, 10f, 10f, 80f, 30f).focusable(2)
                s.node(3, 1, 40f, 40f, 280f, 200f)
                    .node(4, 3, 10f, 10f, 100f, 30f)
                    .node(5, 3, 40f, 40f, 160f, 100f)
                    .node(6, 5, 10f, 10f, 100f, 30f)
                    .node(7, 3, 120f, 20f, 100f, 60f)
                    .node(8, 7, 10f, 10f, 80f, 24f)
                if (outerOpen) s.overlay(3, 40f, 40f, 280f, 200f, modalFlags, 2).focusable(4) else s.hiddenOverlay(3)
                if (innerOpen) s.overlay(5, 80f, 80f, 160f, 100f, modalFlags, 2).focusable(6) else s.hiddenOverlay(5)
                if (popOpen) s.overlay(7, 160f, 60f, 100f, 60f, popFlags, 1).focusable(8) else s.hiddenOverlay(7)
                val topModal = if (innerOpen) 5 else if (outerOpen) 3 else 0
                s.facts(closeTarget = if (popOpen) 7 else topModal, topmostModal = topModal)
                s
            },
        )
        ctrl.render()
        ctrl.focusChanged(opener, true)
        assertEquals(opener, ctrl.focusedNodeId)

        // 1. Open outer modal -> traps into outerBtn.
        outerOpen = true
        traverseTarget = outerBtn
        ctrl.render()
        assertEquals(outerBtn, ctrl.focusedNodeId, "opening outer modal traps focus")

        // 2. Open nested inner modal -> traps into innerBtn; closing inner restores outerBtn.
        innerOpen = true
        traverseTarget = innerBtn
        ctrl.render()
        assertEquals(innerBtn, ctrl.focusedNodeId, "nested modal traps focus into itself")
        innerOpen = false
        ctrl.render()
        assertEquals(outerBtn, ctrl.focusedNodeId, "closing nested modal restores opener in outer modal")

        // 3. Popover inside outer modal stays in active layer; focusing popBtn and closing restores outerBtn.
        popOpen = true
        ctrl.render()
        ctrl.focusChanged(popBtn, true)
        assertEquals(popBtn, ctrl.focusedNodeId)
        popOpen = false
        ctrl.render()
        assertEquals(outerBtn, ctrl.focusedNodeId, "closing popover inside modal restores modal opener")

        // 4. Closing both nested modals at once restores background opener.
        innerOpen = true
        traverseTarget = innerBtn
        ctrl.render()
        assertEquals(innerBtn, ctrl.focusedNodeId)
        outerOpen = false
        innerOpen = false
        ctrl.render()
        assertEquals(opener, ctrl.focusedNodeId, "closing both nested modals at once restores background opener")

        // 5. Reopen outer modal, remove background opener, close outer modal -> blurs cleanly with Blur event.
        outerOpen = true
        traverseTarget = outerBtn
        ctrl.render()
        assertEquals(outerBtn, ctrl.focusedNodeId)
        sent.clear()
        outerOpen = false
        removeOpener = true
        ctrl.render()
        assertEquals(0, ctrl.focusedNodeId, "closing modal whose opener was removed blurs")
        assertEquals(1, sent.size)
        val blur = EventRingReader().attach(sent[0])
        assertEquals(NvAbi.INTERACTION_EVENT_BLUR, blur.event(0))
        assertEquals(outerBtn, blur.node(0))
    }

    @Test
    fun sceneEpochAndLifecycleResetsClearOverlayFocus() {
        val sent = ArrayList<ByteArray>()
        var epoch = 1
        var frame = 1L
        var modalOpen = false
        val opener = (1 shl 24) or 2
        val modalBtn = (1 shl 24) or 4
        val ctrl = NvSurfaceController(
            fakeHost(
                sent,
                focusTraverseFn = { _, _, _ -> if (modalOpen) modalBtn to 0 else 0 to 0 },
            ) {
                val s = TestScene(capacity = 8, frameId = frame++, epoch = epoch)
                    .node(1, 0, 0f, 0f, 400f, 300f)
                    .node(2, 1, 10f, 10f, 80f, 30f)
                    .node(3, 1, 40f, 40f, 200f, 120f)
                    .node(4, 3, 50f, 50f, 80f, 30f)
                    .focusable(2).focusable(4)
                if (modalOpen) {
                    s.overlay(3, 40f, 40f, 200f, 120f, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 1)
                        .facts(closeTarget = 3, topmostModal = 3)
                }
                s
            },
        )
        // Epoch 1: focus opener, open modal (records opener).
        ctrl.render()
        ctrl.focusChanged(opener, true)
        assertEquals(opener, ctrl.focusedNodeId)
        modalOpen = true
        ctrl.render()
        assertEquals(modalBtn, ctrl.focusedNodeId)

        // Epoch 2 starts with modal already open: epoch change must clear epoch-1 opener so closing blurs to 0.
        epoch = 2
        frame = 1L
        ctrl.render()
        assertEquals(modalBtn, ctrl.focusedNodeId)
        modalOpen = false
        ctrl.render()
        assertEquals(0, ctrl.focusedNodeId, "epoch change must clear stale opener from previous epoch")

        // Lifecycle resets (start, restoreState, bootFrame0Bytes, close) also clear focused/overlay state.
        modalOpen = false
        ctrl.focusChanged(opener, true)
        assertTrue(ctrl.start(NvSource.App("libdummy.so")))
        assertEquals(0, ctrl.focusedNodeId, "start() resets focus/overlay state")
        ctrl.focusChanged(opener, true)
        assertTrue(ctrl.restoreState(byteArrayOf(1)))
        assertEquals(0, ctrl.focusedNodeId, "restoreState() resets focus/overlay state")
        ctrl.focusChanged(opener, true)
        assertTrue(ctrl.bootFrame0Bytes(byteArrayOf(1), 1L, 2L))
        assertEquals(0, ctrl.focusedNodeId, "bootFrame0Bytes() resets focus/overlay state")
        ctrl.focusChanged(opener, true)
        ctrl.close()
        assertEquals(0, ctrl.focusedNodeId, "close() resets focus/overlay state")
    }

    private fun fakeHost(
        sent: MutableList<ByteArray>,
        hit: () -> Long = { 0L },
        focusTraverseFn: (Int, Int, Int) -> Pair<Int, Int> = { _, _, _ -> 0 to 0 },
        scene: () -> TestScene = ::modalScene,
    ): NvRuntimeHost =
        object : NvRuntimeHost {
            private var listener: ((io.github.nativeview.host.SceneReader, NvResourceLookup) -> Unit)? = null
            override fun setFrameListener(listener: (io.github.nativeview.host.SceneReader, NvResourceLookup) -> Unit) {
                this.listener = listener
            }
            override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) = Unit
            override fun start(source: NvSource): Int = NvRuntimeAbi.STATUS_OK
            override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NvRuntimeAbi.STATUS_OK
            override fun setTextMeasurer(measurer: io.github.nativeview.host.NativeRuntime.TextMeasurer?): Int = NvRuntimeAbi.STATUS_OK
            override fun render(): Boolean {
                listener?.invoke(scene().reader(), noResources)
                return true
            }
            override fun send(write: io.github.nativeview.host.FrameHost.EventWriter): Int {
                val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
                write.write(w)
                sent.add(w.buffer().array().copyOf(w.length()))
                return NvRuntimeAbi.STATUS_OK
            }
            override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = NvRuntimeAbi.STATUS_OK
            override fun pressHit(xDp: Float, yDp: Float): Long = hit()
            override fun focusTraverse(
                currentNodeId: Int, direction: Int, flags: Int, outTarget: IntArray, outFlags: IntArray,
            ): Int {
                val (t, f) = focusTraverseFn(currentNodeId, direction, flags)
                outTarget[0] = t
                outFlags[0] = f
                return NvRuntimeAbi.STATUS_OK
            }
            override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun drainEmittedEvents(): ByteArray? = null
            override fun snapshotState(): ByteArray? = null
            override fun restoreState(state: ByteArray): Int = NvRuntimeAbi.STATUS_OK
            override fun saveStateFile(path: String, schemaVersion: Int): Int = NvRuntimeAbi.STATUS_OK
            override fun restoreStateFile(path: String, schemaVersion: Int): Int = NvRuntimeAbi.STATUS_OK
            override fun clearStateFile(path: String): Int = NvRuntimeAbi.STATUS_OK
            override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
            override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
            override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
            override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun measureSurface(
                minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int,
            ): io.github.nativeview.host.SurfaceMeasure? = null
            override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
            override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = NvRuntimeAbi.STATUS_OK
            override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
            override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
            override val dispatchIsSynchronous: Boolean = true
            override val lastError: String = ""
            override fun close() = Unit
        }
}
