package io.github.nativeview.android

import android.view.MotionEvent
import android.view.View.MeasureSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Robolectric unit tests for raw pointer forwarding, deferred click suppression, and native pointer ownership on [NvAndroidViewSurface]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SurfacePointerTest {
    @Test
    fun rawPointerForwardingScopedReleaseTerminalCancelAndMouseButtons() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 50f, 100f, 40f)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interaction, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 3, NvTables.Text.TEXT, "Action")
        backend.nextScene = scene

        val surface = NvAndroidViewSurface(context, 7, backend)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(100, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 100)

        // 1. Raw touch release over a non-pressable area returning TARGETED must NOT block a subsequent performClick().
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        val down = MotionEvent.obtain(100L, 100L, MotionEvent.ACTION_DOWN, 10f, 10f, 0)
        val up = MotionEvent.obtain(100L, 125L, MotionEvent.ACTION_UP, 10f, 10f, 0)
        surface.dispatchTouchEvent(down)
        surface.dispatchTouchEvent(up)
        down.recycle()
        up.recycle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(100_000L, backend.sentRings[0].timestamp(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(125_000L, backend.sentRings[1].timestamp(0))

        // Immediately clicking the pressable view programmatically / via TalkBack must still emit PRESS.
        backend.sentRings.clear()
        val buttonView = findTextView(surface, "Action")
        assertNotNull(buttonView)
        assertTrue(buttonView!!.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))

        // 2. Terminal ACTION_UP claimed/consumed after ACTION_DOWN reached children must dispatch ACTION_CANCEL to children.
        var childSawCancel = false
        buttonView.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_CANCEL) childSawCancel = true
            ev.actionMasked == MotionEvent.ACTION_DOWN
        }
        backend.rawOutcomeHandler = { reader ->
            if (reader.event(0) == NvAbi.INTERACTION_EVENT_POINTER_UP) NvRuntimeAbi.POINTER_OUTCOME_CONSUMED else 0
        }
        val d2 = MotionEvent.obtain(200L, 200L, MotionEvent.ACTION_DOWN, 20f, 60f, 0)
        val u2 = MotionEvent.obtain(200L, 230L, MotionEvent.ACTION_UP, 20f, 60f, 0)
        surface.dispatchTouchEvent(d2)
        surface.dispatchTouchEvent(u2)
        d2.recycle()
        u2.recycle()
        assertTrue("swallowed terminal UP must cancel child touch state", childSawCancel)

        // 3. Mouse ACTION_BUTTON_PRESS / ACTION_BUTTON_RELEASE via dispatchGenericMotionEvent forwards button=2.
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { 0 }
        val props = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE })
        val coords = arrayOf(MotionEvent.PointerCoords().apply { x = 15f; y = 15f })
        val btnDown = MotionEvent.obtain(300L, 300L, MotionEvent.ACTION_BUTTON_PRESS, 1, props, coords, 0, MotionEvent.BUTTON_SECONDARY, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_MOUSE, 0)
        val btnUp = MotionEvent.obtain(300L, 310L, MotionEvent.ACTION_BUTTON_RELEASE, 1, props, coords, 0, 0, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_MOUSE, 0)
        surface.dispatchGenericMotionEvent(btnDown)
        surface.dispatchGenericMotionEvent(btnUp)
        btnDown.recycle()
        btnUp.recycle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(2, (backend.sentRings[0].flags(0) and NvAbi.EVENT_FLAG_BUTTON_MASK) ushr NvAbi.EVENT_FLAG_BUTTON_SHIFT)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(2, (backend.sentRings[1].flags(0) and NvAbi.EVENT_FLAG_BUTTON_MASK) ushr NvAbi.EVENT_FLAG_BUTTON_SHIFT)
    }

    @Test
    fun attachedWindowDeferredPerformClickDoesNotDoubleEmitPressAfterRawTouchUp() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 20f, 100f, 40f)
            .node(4, 2, 0f, 70f, 100f, 40f)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interaction, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        scene.setEvents(interaction, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val text = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(text, 3, NvTables.Text.TEXT, "Action")
        scene.set(text, 4, NvTables.Text.TEXT, "Other")
        backend.nextScene = scene

        val surface = NvAndroidViewSurface(activity, 9, backend)
        activity.setContentView(surface)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(120, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 120)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue(surface.isAttachedToWindow)

        val buttonView = findTextView(surface, "Action")!!
        val otherView = findTextView(surface, "Other")!!

        // 1. Touch DOWN + UP directly on the attached pressable View: AOSP queues View.post(mPerformClick).
        //    Raw pointer UP already targeted core (POINTER_OUTCOME_TARGETED), so running the Looper
        //    must suppress the deferred OnClickListener instead of emitting a duplicate PRESS.
        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        val d1 = MotionEvent.obtain(100L, 100L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val u1 = MotionEvent.obtain(100L, 120L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(d1)
        surface.dispatchTouchEvent(u1)
        d1.recycle()
        u1.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))

        // 2. Rapid double-tap (d1, u1, d2, u2 before Looper.idle()): Tap 2 ACTION_DOWN must NOT wipe
        //    Tap 1's pending per-target suppression; ZERO duplicate PRESS events may fire.
        backend.sentRings.clear()
        val rd1 = MotionEvent.obtain(150L, 150L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val ru1 = MotionEvent.obtain(150L, 160L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        val rd2 = MotionEvent.obtain(170L, 170L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val ru2 = MotionEvent.obtain(170L, 180L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(rd1)
        surface.dispatchTouchEvent(ru1)
        surface.dispatchTouchEvent(rd2)
        surface.dispatchTouchEvent(ru2)
        rd1.recycle(); ru1.recycle(); rd2.recycle(); ru2.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(4, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[1].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[2].event(0))
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_UP, backend.sentRings[3].event(0))

        // 3. Cross-view isolation: tapping Action must NOT suppress Other.performClick() before idle(),
        //    and Action's own deferred mPerformClick is still suppressed when idle() runs.
        backend.sentRings.clear()
        val cd = MotionEvent.obtain(200L, 200L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val cu = MotionEvent.obtain(200L, 210L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(cd)
        surface.dispatchTouchEvent(cu)
        cd.recycle(); cu.recycle()
        backend.sentRings.clear()
        assertTrue(otherView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))
        assertEquals(scene.id(4), backend.sentRings[0].node(0))
        backend.sentRings.clear()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(0, backend.sentRings.size)

        // 4. Subsequent programmatic / TalkBack performClick() on Action must still emit PRESS.
        backend.sentRings.clear()
        assertTrue(buttonView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))

        // 5. Detach while a deferred suppression callback is queued must cancel cleanly without leaks.
        backend.sentRings.clear()
        val dd = MotionEvent.obtain(300L, 300L, MotionEvent.ACTION_DOWN, 20f, 40f, 0)
        val du = MotionEvent.obtain(300L, 310L, MotionEvent.ACTION_UP, 20f, 40f, 0)
        surface.dispatchTouchEvent(dd)
        surface.dispatchTouchEvent(du)
        dd.recycle(); du.recycle()
        val parent = surface.parent as android.view.ViewGroup
        parent.removeView(surface)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        backend.sentRings.clear()
        assertTrue(buttonView.performClick())
        assertEquals(1, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, backend.sentRings[0].event(0))
        surface.destroy()
    }

    @Test
    fun nativePointerOwningComponentYieldsRawTouchWhilePreservingTopLayerOverlays() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val compKey = Key64.of("nv.test.native_pointer_ctrl")
        var nativeClicks = 0
        var modalClicks = 0
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = compKey
            override fun clear() = Unit
            override fun ownsClickListener(subtag: Int): Boolean = subtag == 0
            override fun ownsNativePointer(view: android.view.View, subtag: Int): Boolean =
                subtag == 0 && view.isEnabled
            override fun mount(
                ctx: android.content.Context, nodeId: Int, subtag: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float,
            ): android.view.View {
                val row = android.widget.LinearLayout(ctx)
                val btn = android.widget.Button(ctx).apply {
                    isFocusableInTouchMode = false
                    setOnClickListener {
                        if (scene.nodeId(6) == nodeId) modalClicks++ else nativeClicks++
                    }
                }
                row.addView(btn, android.widget.LinearLayout.LayoutParams(
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                ))
                return row
            }
            override fun sync(
                view: android.view.View, nodeId: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float, full: Boolean,
            ) = Unit
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
        }
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        fun buildScene(frameId: Long, overlayFlags: Int, topmostModal: Int, modalCtrl: Boolean): TestScene {
            val s = TestScene(capacity = 10, frameId = frameId)
                .node(1, 0, 0f, 0f, 300f, 400f)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(3, 2, 20f, 220f, 120f, 40f)
                .node(4, 1, 180f, 20f, 100f, 60f)
                .node(5, 2, 0f, 500f, 300f, 100f)
            val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
            s.scroll(2, 0f, 200f)
            val ct = s.table(compKey, 1)
            s.set(ct, 3, tagField, 1).primary(3, 1)
            if (modalCtrl) {
                s.node(6, 4, 190f, 30f, 80f, 40f)
                s.set(ct, 6, tagField, 1).primary(6, 1)
            }
            if (overlayFlags != 0) {
                s.overlay(4, 180f, 20f, 100f, 60f, overlayFlags, 1)
                    .facts(closeTarget = if (topmostModal != 0) 4 else 0, topmostModal = topmostModal)
            }
            return s
        }

        val surface = NvAndroidViewSurface(activity, 15, backend)
        surface.registerComponent(comp)
        activity.setContentView(surface)

        // 1. Scrolled native pointer owner yields raw touch (zero POINTER_DOWN/MOVE/UP) and receives native click.
        backend.nextScene = buildScene(1L, 0, 0, false)
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        val ctrlView = surface.findNativeViewForNodeId(backend.nextScene!!.id(3))!!

        backend.sentRings.clear()
        val d1 = MotionEvent.obtain(10L, 10L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val m1 = MotionEvent.obtain(10L, 15L, MotionEvent.ACTION_MOVE, 61f, 35f, 0)
        val u1 = MotionEvent.obtain(10L, 20L, MotionEvent.ACTION_UP, 61f, 35f, 0)
        surface.dispatchTouchEvent(d1); surface.dispatchTouchEvent(m1); surface.dispatchTouchEvent(u1)
        d1.recycle(); m1.recycle(); u1.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("enabled ownsNativePointer control must suppress raw pointer forwarding", 0, backend.sentRings.size)
        assertEquals("native child OnClickListener must still fire", 1, nativeClicks)

        // 2. Disabled native control returns ownsNativePointer=false -> raw pointer forwarding resumes.
        ctrlView.isEnabled = false
        (ctrlView as android.view.ViewGroup).getChildAt(0).isEnabled = false
        backend.sentRings.clear()
        val d2 = MotionEvent.obtain(30L, 30L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u2 = MotionEvent.obtain(30L, 40L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d2); surface.dispatchTouchEvent(u2)
        d2.recycle(); u2.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(2, backend.sentRings.size)
        assertEquals(NvAbi.INTERACTION_EVENT_POINTER_DOWN, backend.sentRings[0].event(0))
        assertEquals(1, nativeClicks)
        ctrlView.isEnabled = true
        ctrlView.getChildAt(0).isEnabled = true

        // 3. Non-modal light-dismiss popover open: tapping native control outside still closes popover without firing POINTER_DOWN.
        backend.nextScene = buildScene(2L, NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS, 0, false)
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        backend.sentRings.clear()
        val d3 = MotionEvent.obtain(50L, 50L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u3 = MotionEvent.obtain(50L, 60L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d3); surface.dispatchTouchEvent(u3)
        d3.recycle(); u3.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(1, backend.sentRings.size)
        assertEquals("close", backend.sentRings[0].customName(0))
        assertEquals(2, nativeClicks)

        // 4. Modal overlay open: tapping background native control is blocked by modal barrier (no native click),
        //    while tapping a native control INSIDE the modal still yields raw pointer and triggers its click.
        val modalScene = buildScene(3L, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 4, true)
        backend.nextScene = modalScene
        assertTrue(surface.render())
        surface.measure(MeasureSpec.makeMeasureSpec(300, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(400, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 300, 400)
        shadowOf(android.os.Looper.getMainLooper()).idle()

        backend.sentRings.clear()
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER }
        val d4 = MotionEvent.obtain(70L, 70L, MotionEvent.ACTION_DOWN, 60f, 35f, 0)
        val u4 = MotionEvent.obtain(70L, 80L, MotionEvent.ACTION_UP, 60f, 35f, 0)
        surface.dispatchTouchEvent(d4); surface.dispatchTouchEvent(u4)
        d4.recycle(); u4.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue("modal barrier must forward raw touch instead of yielding to background native control", backend.sentRings.isNotEmpty())
        assertEquals("background native control must not click through modal", 2, nativeClicks)

        backend.sentRings.clear()
        backend.rawOutcomeHandler = { 0 }
        val d5 = MotionEvent.obtain(90L, 90L, MotionEvent.ACTION_DOWN, 220f, 50f, 0)
        val u5 = MotionEvent.obtain(90L, 100L, MotionEvent.ACTION_UP, 220f, 50f, 0)
        surface.dispatchTouchEvent(d5); surface.dispatchTouchEvent(u5)
        d5.recycle(); u5.recycle()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("native control inside open modal must suppress raw pointer forwarding", 0, backend.sentRings.size)
        assertEquals("native control inside open modal must still receive click", 1, modalClicks)
        surface.destroy()
    }

    /**
     * Android only sends the rest of a gesture to a view that took its first press. The app has to
     * hear how a press ends that hit one of its nodes, also where no view is clickable; a press
     * that hit nothing belongs to what is behind the surface.
     */
    @Test
    fun aPressThatHitANodeStaysWithTheSurfaceAlsoWhereNoViewTakesIt() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 100f)
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.set(interaction, 3, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
        backend.nextScene = scene
        val surface = NvAndroidViewSurface(activity, 11, backend)
        val behind = android.view.View(activity)
        var pressesBehind = 0
        behind.setOnTouchListener { _, ev -> if (ev.actionMasked == MotionEvent.ACTION_DOWN) pressesBehind++; true }
        val window = android.widget.FrameLayout(activity).apply { addView(behind); addView(surface) }
        activity.setContentView(window)
        surface.attachApp("/libnv_app.so", false)
        window.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY))
        window.layout(0, 0, 200, 200)
        shadowOf(android.os.Looper.getMainLooper()).idle()

        fun swipe(end: Int, y: Float): List<Int> {
            backend.sentRings.clear()
            for ((i, action) in intArrayOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, end).withIndex()) {
                val ev = MotionEvent.obtain(100L, 100L + 16L * i, action, 50f, y + 10f * i, 0)
                window.dispatchTouchEvent(ev)
                ev.recycle()
            }
            return backend.sentRings.map { it.event(0) }
        }

        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        for (y in floatArrayOf(20f, 150f)) {
            assertEquals(
                "at $y",
                listOf(NvAbi.INTERACTION_EVENT_POINTER_DOWN, NvAbi.INTERACTION_EVENT_POINTER_MOVE, NvAbi.INTERACTION_EVENT_POINTER_UP),
                swipe(MotionEvent.ACTION_UP, y),
            )
            assertEquals(
                "at $y",
                listOf(NvAbi.INTERACTION_EVENT_POINTER_DOWN, NvAbi.INTERACTION_EVENT_POINTER_MOVE, NvAbi.INTERACTION_EVENT_POINTER_CANCEL),
                swipe(MotionEvent.ACTION_CANCEL, y),
            )
        }
        assertEquals(0, pressesBehind)

        backend.rawOutcomeHandler = { 0 }
        assertEquals(listOf(NvAbi.INTERACTION_EVENT_POINTER_DOWN), swipe(MotionEvent.ACTION_UP, 20f))
        assertEquals("what is behind gets it", 1, pressesBehind)
        surface.destroy()
    }
}
