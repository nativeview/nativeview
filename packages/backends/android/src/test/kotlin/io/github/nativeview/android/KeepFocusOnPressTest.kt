package io.github.nativeview.android

import android.app.Activity
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * `Interaction.keep_focus_on_press` on Android Views: a tap on a keep-focus button (a toolbar
 * button) leaves an editing `EditText` focused, while D-pad / keyboard and programmatic focus still
 * reach the button; a plain focusable button, and the same button once the flag clears, take focus.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class KeepFocusOnPressTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val edit = EditText(activity)
    private val root = FrameLayout(activity)
    private val renderer = NvSceneRenderer(activity, root, 1f)
    private val host = FakeFrameHost()

    /** Root(1) → bar(2) → [keeper(3), plain(4)]: two focusable 80x30 press targets. */
    private fun scene(frameId: Long, keep: Boolean): TestScene {
        val s = TestScene(frameId = frameId)
            .node(2, 1, 0f, 0f, 300f, 60f)
            .node(3, 2, 10f, 10f, 80f, 30f)
            .node(4, 2, 100f, 10f, 80f, 30f)
            .focusable(3)
            .focusable(4)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        for (i in intArrayOf(3, 4)) {
            s.setEvents(inter, i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.set(inter, i, NvTables.Interaction.FOCUSABLE, 1)
        }
        s.set(inter, 3, NvTables.Interaction.KEEP_FOCUS_ON_PRESS, if (keep) 1 else 0)
        return s
    }

    private fun enterTouchMode() {
        val attachInfo = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(root)!!
        attachInfo.javaClass.getDeclaredField("mInTouchMode").apply { isAccessible = true }.setBoolean(attachInfo, true)
    }

    private fun tap(v: View) {
        val t = SystemClock.uptimeMillis()
        val x = v.width / 2f
        val y = v.height / 2f
        for ((action, at) in listOf(MotionEvent.ACTION_DOWN to t, MotionEvent.ACTION_UP to t + 10L)) {
            val ev = MotionEvent.obtain(t, at, action, x, y, 0)
            v.dispatchTouchEvent(ev)
            ev.recycle()
        }
        shadowOf(Looper.getMainLooper()).idle()
    }

    private fun presses(s: TestScene, index: Int): Int =
        host.rings.count { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) && it.node(0) == s.id(index) }

    @Test
    fun tappingAKeepFocusOnPressButtonLeavesTheEditTextFocused() {
        val column = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        column.addView(edit, LinearLayout.LayoutParams(300, 60))
        column.addView(root, LinearLayout.LayoutParams(300, 60))
        activity.setContentView(column)
        val s = scene(1L, keep = true)
        renderer.apply(s.reader(), host)
        shadowOf(Looper.getMainLooper()).idle()
        val keeper = renderer.viewOf(s.id(3))!!
        val plain = renderer.viewOf(s.id(4))!!
        assertTrue(keeper.width > 0 && plain.width > 0)

        // Keyboard / D-pad focusable, never touch-focusable; the plain button is both.
        assertTrue(keeper.isFocusable)
        assertFalse(keeper.isFocusableInTouchMode)
        assertTrue(plain.isFocusable && plain.isFocusableInTouchMode)

        enterTouchMode()
        assertTrue(root.isInTouchMode)
        assertTrue(edit.requestFocus())
        tap(keeper)
        assertEquals("the tap still presses the button", 1, presses(s, 3))
        assertTrue("the editor keeps focus (and its IME)", edit.isFocused)
        assertFalse(keeper.isFocused)
        tap(keeper)
        assertEquals(2, presses(s, 3))
        assertTrue(edit.isFocused)

        // Programmatic (runtime / Tab) focus still reaches the button, even in touch mode.
        assertTrue(renderer.focusNode(s.id(3)))
        assertTrue(keeper.isFocused)
        enterTouchMode()
        assertTrue(edit.requestFocus())

        // The first tap on a plain focusable button focuses it and presses it.
        tap(plain)
        assertEquals("the tap that focuses the button also presses it", 1, presses(s, 4))
        assertTrue(plain.isFocused)
        assertFalse(edit.isFocused)

        // Clearing the flag makes the same button touch-focusable again.
        val cleared = scene(2L, keep = false)
        renderer.apply(cleared.reader(), host)
        assertTrue(keeper.isFocusableInTouchMode)
        enterTouchMode()
        assertTrue(edit.requestFocus())
        tap(keeper)
        assertTrue(keeper.isFocused)
        assertFalse(edit.isFocused)
    }

    @Test
    fun aReleaseOutsideTheButtonNeitherFocusesNorPressesIt() {
        activity.setContentView(root)
        val s = scene(1L, keep = false)
        renderer.apply(s.reader(), host)
        shadowOf(Looper.getMainLooper()).idle()
        val plain = renderer.viewOf(s.id(4))!!
        enterTouchMode()
        val t = SystemClock.uptimeMillis()
        for ((action, x) in listOf(
            MotionEvent.ACTION_DOWN to 10f,
            MotionEvent.ACTION_MOVE to plain.width + 100f,
            MotionEvent.ACTION_UP to plain.width + 100f,
        )) {
            val ev = MotionEvent.obtain(t, t + 10L, action, x, 10f, 0)
            plain.dispatchTouchEvent(ev)
            ev.recycle()
        }
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(plain.isFocused)
        assertEquals(0, presses(s, 4))

        tap(plain)
        assertTrue(plain.isFocused)
        assertEquals(1, presses(s, 4))
    }
}
