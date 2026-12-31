package io.github.nativeview.modules.textinput

import android.app.Activity
import android.app.Instrumentation
import android.os.Looper
import android.view.Choreographer
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.FakeFrameHost
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowChoreographer

/** A text field that the app or the engine gives the focus to takes it, and on a touch screen it opens the keyboard. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvTextInputAndroidFocusTest {
    private val controller = Robolectric.buildActivity(Activity::class.java).setup().windowFocusChanged(true)
    private val activity: Activity = controller.get()
    private val root = FrameLayout(activity).also { activity.setContentView(it) }
    private val renderer = NvSceneRenderer(activity, root, 1f).apply { registerComponent(NvTextInputAndroidComponent()) }
    private val host = FakeFrameHost()
    private val keyboard get() = shadowOf(activity.getSystemService(InputMethodManager::class.java))

    /** Root(1) → page(2) → [fields]; the engine gave [focused] the focus with its move number [moves]. */
    private fun frame(id: Long, focused: Int, moves: Int, vararg fields: Int = intArrayOf(3, 4)) =
        frameWithout(0, id, focused, moves, fields)

    /** The same, but what is around the field [disabled] is disabled, or it is one that the engine does not know as a field. */
    private fun frameWithout(disabled: Int, id: Long, focused: Int, moves: Int, fields: IntArray, epoch: Int = 0): TestScene {
        val s = TestScene(frameId = id, epoch = epoch).node(2, 1, 0f, 0f, 300f, 100f)
        for (field in fields) s.node(field, 2, 0f, (field - 3) * 40f, 200f, 30f).apply { if (field != disabled) focusable(field) }
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val text = s.table(TextInput.KEY, TextInput.WORDS)
        for (field in fields) {
            s.set(inter, field, NvTables.Interaction.FOCUSABLE, 1).set(text, field, TextInput.VALUE, "v")
        }
        return s.focusMove(focused, moves)
    }

    private fun apply(s: TestScene) {
        renderer.apply(s.reader(), host)
        shadowOf(Looper.getMainLooper()).idle()
    }

    /** The window manager decides this. A layout of the window asks it again, so the window alone is not enough. */
    private fun touchMode(on: Boolean) {
        Instrumentation().setInTouchMode(on)
        tellWindow("mInTouchMode", on)
    }

    private fun tellWindow(what: String, on: Boolean) {
        val attachInfo = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(root)!!
        attachInfo.javaClass.getDeclaredField(what).apply { isAccessible = true }.setBoolean(attachInfo, on)
    }

    private fun field(s: TestScene, index: Int) = renderer.viewOf(s.id(index)) as EditText

    /** How often the app heard that field [index] got ([NvAbi.INTERACTION_EVENT_FOCUS]) or lost the focus. */
    private fun heard(s: TestScene, index: Int, event: Int) =
        host.rings.sumOf { ring ->
            (0 until ring.count()).count { ring.isEvent(NvAbi.TABLE_INTERACTION, event, it) && ring.node(it) == s.id(index) }
        }

    @Test
    fun aFieldThatAsksForTheFocusOpensTheKeyboard() {
        touchMode(true)
        val s = frame(1, 0, 0)
        apply(s)
        assertFalse(keyboard.isSoftInputVisible)

        apply(frame(2, 4, 3))
        assertTrue(field(s, 4).isFocused)
        assertTrue(keyboard.isSoftInputVisible)
        assertEquals("the app hears of it once", 1, heard(s, 4, NvAbi.INTERACTION_EVENT_FOCUS))

        // People go to the other field: a frame with the same move leaves them there.
        field(s, 3).requestFocus()
        apply(frame(3, 4, 3))
        assertTrue(field(s, 3).isFocused)
        assertTrue("from one field to the other, the keyboard stays", keyboard.isSoftInputVisible)

        // A new move goes back to a field before this one, and the app hears of both sides.
        host.rings.clear()
        apply(frame(4, 4, 5))
        assertTrue(field(s, 4).isFocused)
        assertEquals(1, heard(s, 3, NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(1, heard(s, 4, NvAbi.INTERACTION_EVENT_FOCUS))
    }

    @Test
    fun theKeyboardClosesWithTheField() {
        touchMode(true)
        val s = frame(1, 3, 3)
        apply(s)
        assertTrue(keyboard.isSoftInputVisible)
        renderer.blurNode(s.id(3))
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(field(s, 3).isFocused)
        assertFalse(keyboard.isSoftInputVisible)
    }

    /** The cell of a table ends its edit as soon as it hears that the focus is gone, and its editor is gone with it. */
    @Test
    fun theKeyboardClosesWithAFieldThatTheAppRemovesAtOnce() {
        touchMode(true)
        val s = frame(1, 3, 3)
        apply(s)
        assertTrue(keyboard.isSoftInputVisible)
        val field = field(s, 3)
        field.setOnFocusChangeListener { _, hasFocus -> if (!hasFocus) (field.parent as ViewGroup).removeView(field) }
        renderer.viewOf(s.id(2))!!.apply { isFocusableInTouchMode = true }.requestFocus()
        assertFalse(field.isAttachedToWindow)
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(keyboard.isSoftInputVisible)
    }

    /** People send a message with Enter, and the field goes without another element getting the focus. */
    @Test
    fun theKeyboardClosesWithAFieldThatIsTakenAway() {
        touchMode(true)
        val s = frame(1, 3, 3, 3)
        apply(s)
        assertTrue(keyboard.isSoftInputVisible)
        val field = field(s, 3)
        (field.parent as ViewGroup).removeView(field)
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(keyboard.isSoftInputVisible)
    }

    /** A dialog opens while the field gives up the focus, and has a field of its own. The keyboard is up to that window. */
    @Test
    fun aWindowThatOpensInTheMeantimeKeepsTheKeyboard() {
        touchMode(true)
        val s = frame(1, 3, 3)
        apply(s)
        renderer.blurNode(s.id(3))
        tellWindow("mHasWindowFocus", false)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(keyboard.isSoftInputVisible)
    }

    /** The app answers a press with a field that it draws in the next frame: the cell of a table becomes its editor. */
    @Test
    fun theKeyboardStaysForAFieldInTheNextFrame() {
        touchMode(true)
        val s = frame(1, 3, 3)
        apply(s)
        ShadowChoreographer.setPaused(true)
        ShadowChoreographer.setFrameDelay(Duration.ofMillis(16))
        val main = shadowOf(Looper.getMainLooper())

        renderer.blurNode(s.id(3))
        Choreographer.getInstance().postFrameCallback { renderer.apply(frame(2, 4, 5).reader(), host) }
        main.idle()
        assertFalse(field(s, 3).isFocused || field(s, 4).isFocused)
        assertTrue("the keyboard goes before the app has answered", keyboard.isSoftInputVisible)
        main.idleFor(Duration.ofMillis(32))
        assertTrue(field(s, 4).isFocused)
        assertTrue(keyboard.isSoftInputVisible)

        renderer.blurNode(s.id(4))
        main.idleFor(Duration.ofMillis(32))
        assertFalse("nobody opened a field", keyboard.isSoftInputVisible)
    }

    /** On a touch screen, a button takes no native focus. The field that had it does not keep it, and the screen stays one. */
    @Test
    fun aButtonThatAsksTakesTheFocusFromTheField() {
        touchMode(true)
        val s = frame(1, 3, 3)
        apply(s)
        assertTrue(field(s, 3).isFocused)
        renderer.viewOf(s.id(4))!!.isFocusableInTouchMode = false
        apply(frame(2, 4, 5))
        assertFalse(field(s, 3).isFocused)
        assertTrue(root.isInTouchMode)
    }

    @Test
    fun withARemoteControlOrAKeyboardItStaysClosed() {
        touchMode(false)
        val s = frame(1, 0, 0)
        apply(s)
        apply(frame(2, 4, 3))
        assertTrue(field(s, 4).isFocused)
        assertEquals(1, heard(s, 4, NvAbi.INTERACTION_EVENT_FOCUS))
        assertFalse(keyboard.isSoftInputVisible)
    }

    /** A window without touch mode looks for somebody else at once. The app hears only of the one that the engine names. */
    @Test
    fun aFieldThatGoesAwayLeavesItsFocusToTheNextOne() {
        for (next in intArrayOf(5, 0)) {
            touchMode(false)
            val s = frame(1, 4, 3 + 10 * next, 3, 4, 5)
            apply(s)
            assertTrue(field(s, 4).isFocused)
            host.rings.clear()
            apply(frame(2, next, 6 + 10 * next, 3, 5))
            assertFalse("not the first one", field(s, 3).isFocused)
            assertEquals(next == 5, field(s, 5).isFocused)
            assertEquals(0, heard(s, 3, NvAbi.INTERACTION_EVENT_FOCUS))
            assertEquals(if (next == 5) 1 else 0, heard(s, 5, NvAbi.INTERACTION_EVENT_FOCUS))
            renderer.clear()
        }
    }

    /** No frame says that people went to the field. It is still the one that has to give the focus up. */
    @Test
    fun aFieldThatIsDisabledAfterPeopleWentThereGivesItUp() {
        val fields = intArrayOf(3, 4, 5)
        for (touch in booleanArrayOf(false, true)) for (next in intArrayOf(5, 0)) {
            touchMode(touch)
            val s = frame(1, 0, 0, *fields)
            apply(s)
            field(s, 4).requestFocus()
            host.rings.clear()
            apply(frameWithout(4, 2, next, 6 + 10 * next, fields))
            val case = "touch: $touch, next: $next"
            assertFalse(case, field(s, 4).isFocused)
            assertFalse("$case, not the first one", field(s, 3).isFocused)
            assertEquals(case, next == 5, field(s, 5).isFocused)
            assertEquals(case, 0, heard(s, 3, NvAbi.INTERACTION_EVENT_FOCUS))
            assertEquals(case, touch && next == 5, keyboard.isSoftInputVisible)
            renderer.clear()
            shadowOf(Looper.getMainLooper()).idle()
        }
    }

    /** Like a page in a web view: the engine never said that it can have the focus, so it does not take it away. */
    @Test
    fun whatTheEngineDoesNotKnowKeepsTheFocus() {
        val fields = intArrayOf(3, 4)
        for (touch in booleanArrayOf(false, true)) {
            touchMode(touch)
            val s = frameWithout(4, 1, 0, 0, fields)
            apply(s)
            field(s, 4).requestFocus()
            apply(frameWithout(4, 2, 0, 0, fields))
            assertTrue("$touch", field(s, 4).isFocused)
            renderer.clear()
        }
    }

    /** The elements of a new scene can have the same numbers. */
    @Test
    fun aNewSceneTakesTheFocusFromTheFieldOfTheOldOne() {
        val outside = EditText(activity)
        (root.parent as ViewGroup).addView(outside, 0)
        touchMode(false)
        val heardOutside = intArrayOf(0)
        val s = frameWithout(0, 1, 4, 3, intArrayOf(3, 4), epoch = 1)
        apply(s)
        assertTrue(field(s, 4).isFocused)
        outside.setOnFocusChangeListener { _, hasFocus -> if (hasFocus) heardOutside[0]++ }
        host.rings.clear()
        apply(frameWithout(0, 1, 0, 0, intArrayOf(3, 4), epoch = 2))
        assertEquals("nobody outside gets it in between", 0, heardOutside[0])
        for (index in intArrayOf(3, 4)) {
            assertFalse(field(s, index).isFocused)
            assertEquals(0, heard(s, index, NvAbi.INTERACTION_EVENT_FOCUS))
        }
    }

    /** An app in the same process answers at once, so that its frame comes inside of the one that moved the focus. */
    @Test
    fun anAppThatMovesTheFocusOnInsideOfAFrameIsFollowed() {
        for (touch in booleanArrayOf(false, true)) {
            touchMode(touch)
            val fields = intArrayOf(3, 4, 5)
            val s = frame(1, 3, 3, *fields)
            apply(s)
            var isAnswered = false
            host.answer = {
                if (!isAnswered && field(s, 4).isFocused) {
                    isAnswered = true
                    renderer.apply(frame(3, 5, 7, *fields).reader(), host)
                }
            }
            apply(frame(2, 4, 5, *fields))
            host.answer = null
            assertTrue("$touch", isAnswered && field(s, 5).isFocused)
            // Everything is as before for the next one.
            apply(frame(4, 3, 9, *fields))
            assertTrue("$touch", field(s, 3).isFocused)
            renderer.clear()
        }
    }

    /** A link in a text has no view of its own. The text takes the native focus for it, and the app hears once of each side. */
    @Test
    fun aLinkInATextTakesTheFocusFromTheField() {
        touchMode(false)
        fun page(id: Long, focused: Int, moves: Int) = frame(id, focused, moves)
            .node(6, 2, 0f, 80f, 200f, 30f).node(5, 6, 0f, 80f, 50f, 20f).inline(5).focusable(5)
        val s = page(1, 3, 3)
        apply(s)
        assertTrue(field(s, 3).isFocused)
        host.rings.clear()
        apply(page(2, 5, 5))
        assertFalse(field(s, 3).isFocused)
        assertEquals(1, heard(s, 3, NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(1, heard(s, 5, NvAbi.INTERACTION_EVENT_FOCUS))
    }

    @Test
    fun aFieldInAWindowWithoutFocusWaitsForIt() {
        touchMode(true)
        val s = frame(1, 0, 0)
        apply(s)
        controller.windowFocusChanged(false)
        apply(frame(2, 3, 3))
        assertTrue(field(s, 3).isFocused)
        assertFalse(keyboard.isSoftInputVisible)

        controller.windowFocusChanged(true)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(keyboard.isSoftInputVisible)
    }
}
