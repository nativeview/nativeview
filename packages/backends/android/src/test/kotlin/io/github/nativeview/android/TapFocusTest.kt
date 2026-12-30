package io.github.nativeview.android

import android.app.Activity
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.EditText
import android.widget.LinearLayout
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * A tap focuses what it hits before the app hears of the release, as in a browser: the field that the app opens and focuses
 * in answer to a press keeps the focus. `Interaction.keep_focus_on_press` is for buttons that leave the focus where it is, such
 * as those of a toolbar: only keys and the app focus them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TapFocusTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val field = EditText(activity)
    private val backend = FakeSurfaceBackend().apply { rawPointerEnabled = true }
    private val surface = NvAndroidViewSurface(activity, 11, backend)
    private val scene = scene(frameId = 1L, keeps = true)

    /** The node with the focus at each release, in the order of the releases. */
    private val focusAtRelease = ArrayList<Int>()

    /** What the app does in answer to a release. */
    private var answer: () -> Unit = {}

    /** Three buttons: a box, a text, and a box that [keeps] the focus where it is. */
    private fun scene(frameId: Long, keeps: Boolean): TestScene {
        val s = TestScene(frameId = frameId)
            .node(2, 1, 0f, 0f, 300f, 120f)
            .node(BOX, 2, 10f, 10f, 80f, 40f)
            .node(TEXT, 2, 100f, 10f, 80f, 40f)
            .node(KEEPER, 2, 200f, 10f, 80f, 40f)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        for (i in intArrayOf(BOX, TEXT, KEEPER)) {
            s.focusable(i)
            s.setEvents(inter, i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.set(inter, i, NvTables.Interaction.FOCUSABLE, 1)
        }
        s.set(inter, KEEPER, NvTables.Interaction.KEEP_FOCUS_ON_PRESS, if (keeps) 1 else 0)
        s.set(s.table(NvTables.Text.KEY, NvTables.Text.WORDS), TEXT, NvTables.Text.TEXT, "Add")
        return s
    }

    @Before
    fun show() {
        backend.nextScene = scene
        val column = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        column.addView(field, LinearLayout.LayoutParams(300, 60))
        column.addView(surface, LinearLayout.LayoutParams(300, 120))
        activity.setContentView(column)
        assertTrue(surface.render())
        idle()
        backend.rawOutcomeHandler = { sent ->
            if (sent.event(0) == NvAbi.INTERACTION_EVENT_POINTER_UP) {
                focusAtRelease.add(surface.renderer().focusedNodeId(surface.findFocus()))
                answer()
            }
            NvRuntimeAbi.POINTER_OUTCOME_TARGETED
        }
        touchMode()
        assertTrue(viewOf(BOX).isInTouchMode)
        assertTrue(viewOf(BOX).isFocusableInTouchMode && viewOf(TEXT).isFocusableInTouchMode)
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun touchMode() {
        val info = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(surface)!!
        info.javaClass.getDeclaredField("mInTouchMode").apply { isAccessible = true }.setBoolean(info, true)
    }

    private fun viewOf(index: Int): View = surface.findNativeViewForNodeId(scene.id(index))!!

    /** The middle of node [index] in the surface. */
    private fun middleOf(index: Int): Pair<Float, Float> {
        val v = viewOf(index)
        assertTrue(v.width > 0 && v.height > 0)
        val at = IntArray(2).also { v.getLocationInWindow(it) }
        val origin = IntArray(2).also { surface.getLocationInWindow(it) }
        return (at[0] - origin[0] + v.width / 2f) to (at[1] - origin[1] + v.height / 2f)
    }

    /** One event with [fingers]: the pointer id and where it is. */
    private fun send(action: Int, vararg fingers: Pair<Int, Pair<Float, Float>>) {
        val t = SystemClock.uptimeMillis()
        val props = Array(fingers.size) { i ->
            MotionEvent.PointerProperties().apply { id = fingers[i].first; toolType = MotionEvent.TOOL_TYPE_FINGER }
        }
        val coords = Array(fingers.size) { i ->
            MotionEvent.PointerCoords().apply { x = fingers[i].second.first; y = fingers[i].second.second; pressure = 0.5f }
        }
        val ev = MotionEvent.obtain(t, t, action, fingers.size, props, coords, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0)
        surface.dispatchTouchEvent(ev)
        ev.recycle()
    }

    private fun second(action: Int, index: Int) = action or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)

    private fun tap(index: Int) {
        val at = middleOf(index)
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_UP, 0 to at)
        idle()
    }

    /** The nodes whose press Android told the app itself. */
    private fun presses(): List<Int> =
        backend.sentRings.filter { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }.map { it.node(0) }

    @Test
    fun theFocusComesBeforeTheApp() {
        for (index in intArrayOf(BOX, TEXT)) {
            assertTrue(field.requestFocus())
            focusAtRelease.clear()
            tap(index)
            assertEquals("node $index", listOf(scene.id(index)), focusAtRelease)
            assertTrue(viewOf(index).isFocused)
            assertFalse(field.isFocused)
        }
    }

    @Test
    fun whatTheAppFocusesInAnswerKeepsTheFocus() {
        answer = { assertTrue(field.requestFocus()) }
        for (index in intArrayOf(BOX, TEXT)) {
            viewOf(if (index == BOX) TEXT else BOX).requestFocus()
            tap(index)
            assertTrue("node $index took the focus back", field.isFocused)
            assertFalse(viewOf(index).isFocused)
            assertFalse(viewOf(index).isPressed)
            assertTrue("the next tap focuses it again", viewOf(index).isFocusableInTouchMode)
            // The same for a press on what has the focus already.
            assertTrue(viewOf(index).requestFocus())
            tap(index)
            assertTrue(field.isFocused)
        }
        answer = {}
        tap(BOX)
        assertTrue(viewOf(BOX).isFocused)
    }

    @Test
    fun onlyKeysAndTheAppFocusAButtonThatKeepsTheFocus() {
        val keeper = viewOf(KEEPER)
        assertTrue(keeper.isFocusable)
        assertFalse(keeper.isFocusableInTouchMode)
        backend.rawPointerEnabled = false
        assertTrue(field.requestFocus())
        repeat(2) { times ->
            backend.sentRings.clear()
            tap(KEEPER)
            assertEquals("press ${times + 1}", listOf(scene.id(KEEPER)), presses())
            assertTrue("the field keeps the focus and its keyboard", field.isFocused)
        }

        assertTrue(surface.renderer().focusNode(scene.id(KEEPER)))
        assertTrue(keeper.isFocused)
        touchMode()

        // Without the flag it is a button like the others.
        backend.nextScene = scene(frameId = 2L, keeps = false)
        assertTrue(surface.render())
        idle()
        assertTrue(keeper.isFocusableInTouchMode)
        assertTrue(field.requestFocus())
        tap(KEEPER)
        assertTrue(keeper.isFocused)
    }

    @Test
    fun aFingerThatLeavesTheButtonDoesNotFocusIt() {
        assertTrue(field.requestFocus())
        val at = middleOf(BOX)
        val away = at.first to at.second + 200f
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_MOVE, 0 to away)
        send(MotionEvent.ACTION_UP, 0 to away)
        idle()
        assertTrue(field.isFocused)

        // Android does not press a button again when the finger comes back.
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_MOVE, 0 to away)
        send(MotionEvent.ACTION_MOVE, 0 to at)
        send(MotionEvent.ACTION_UP, 0 to at)
        idle()
        assertTrue(field.isFocused)

        // As far as Android still takes it for a press.
        val v = viewOf(BOX)
        val near = at.first to at.second + v.height / 2f + ViewConfiguration.get(activity).scaledTouchSlop / 2f
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_MOVE, 0 to near)
        send(MotionEvent.ACTION_UP, 0 to near)
        idle()
        assertTrue(v.isFocused)
    }

    @Test
    fun aGestureThatEndsOtherwiseDoesNotFocus() {
        val at = middleOf(BOX)
        assertTrue(field.requestFocus())
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_CANCEL, 0 to at)
        idle()
        assertTrue(field.isFocused)

        // The app takes the gesture for itself, such as for a drag.
        backend.rawOutcomeHandler = { sent ->
            if (sent.event(0) == NvAbi.INTERACTION_EVENT_POINTER_DOWN) 0 else NvRuntimeAbi.POINTER_OUTCOME_CLAIMED
        }
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_MOVE, 0 to (at.first + 3f to at.second))
        send(MotionEvent.ACTION_UP, 0 to (at.first + 3f to at.second))
        idle()
        assertTrue(field.isFocused)
    }

    @Test
    fun theFingerThatPressesDecides() {
        val at = middleOf(BOX)
        val other = middleOf(KEEPER).let { it.first to it.second + 50f }
        assertTrue(field.requestFocus())
        send(MotionEvent.ACTION_DOWN, 4 to at)
        send(second(MotionEvent.ACTION_POINTER_DOWN, 1), 4 to at, 7 to other)
        send(second(MotionEvent.ACTION_POINTER_UP, 1), 4 to at, 7 to other)
        assertTrue("another finger ends", field.isFocused)
        send(MotionEvent.ACTION_UP, 4 to at)
        idle()
        assertTrue(viewOf(BOX).isFocused)

        assertTrue(field.requestFocus())
        focusAtRelease.clear()
        send(MotionEvent.ACTION_DOWN, 4 to at)
        send(second(MotionEvent.ACTION_POINTER_DOWN, 1), 4 to at, 7 to other)
        send(second(MotionEvent.ACTION_POINTER_UP, 0), 4 to at, 7 to other)
        send(MotionEvent.ACTION_UP, 7 to other)
        idle()
        assertEquals(scene.id(BOX), focusAtRelease.first())
    }

    @Test
    fun withoutPointersInTheAppTheTapStillFocusesAndPresses() {
        backend.rawPointerEnabled = false
        assertTrue(field.requestFocus())
        backend.sentRings.clear()
        tap(BOX)
        assertTrue(viewOf(BOX).isFocused)
        assertEquals(listOf(scene.id(BOX)), presses())
    }

    @Test
    fun aViewThatIsGoneOrOffAtTheReleaseStaysWithoutTheFocus() {
        val at = middleOf(BOX)
        val v = viewOf(BOX)
        assertTrue(field.requestFocus())
        send(MotionEvent.ACTION_DOWN, 0 to at)
        v.isEnabled = false
        send(MotionEvent.ACTION_UP, 0 to at)
        idle()
        assertTrue(field.isFocused)
        v.isEnabled = true

        send(MotionEvent.ACTION_DOWN, 0 to at)
        (v.parent as android.view.ViewGroup).removeView(v)
        send(MotionEvent.ACTION_UP, 0 to at)
        idle()
        assertTrue(field.isFocused)
        assertFalse(v.isFocused)
    }

    private companion object {
        const val BOX = 3
        const val TEXT = 4
        const val KEEPER = 5
    }
}
