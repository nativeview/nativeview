package io.github.nativeview.android

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.EditText
import android.widget.LinearLayout
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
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
 * A press outside of what people edit ends the edit, as in a browser ([INV:press-focus-conformance]). Before Android 9 a window
 * gives a focus that is lost to its first field, also in touch mode.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [24, 34])
class PressFocusTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val outside = EditText(activity)
    private val backend = FakeSurfaceBackend()
    private val surface = NvAndroidViewSurface(activity, 12, backend)
    private var now = 1_000L

    /** What the app hears of the focus and of presses, in this order. */
    private val heard = ArrayList<String>()

    /** What the app does when it hears that a node lost the focus. */
    private var onBlur: (Int) -> Unit = {}

    /** A field as the text input module makes one: the view has its own touches, and tells the app of its focus. */
    private inner class Fields : NvAndroidNativeViewComponent {
        override fun tableKey(): Key64 = FIELD_KEY
        override fun clear() = Unit
        override fun ownsNativePointer(view: View, subtag: Int) = true
        override fun mount(
            context: Context, nodeId: Int, subtag: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float,
        ): View = EditText(context).apply {
            setOnFocusChangeListener { _, focused ->
                host.send { r -> if (focused) r.focus(nodeId, 0L) else r.blur(nodeId, 0L) }
            }
        }

        override fun sync(
            view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean,
        ) = Unit

        override fun unmount(view: View, nodeId: Int) = Unit
    }

    private fun boxOf(node: Int): FloatArray = when (node) {
        BUTTON_LABEL -> floatArrayOf(14f, 104f, 60f, 20f)
        KEEPER_LABEL -> floatArrayOf(14f, 148f, 60f, 20f)
        else -> floatArrayOf(10f, 10f + 44f * ROWS.indexOf(node), 280f, 32f)
    }

    private fun middleOf(node: Int): Pair<Float, Float> = boxOf(node).let { (x, y, w, h) -> (x + w / 2f) to (y + h / 2f) }

    private fun scene(frame: Long, rows: List<Int> = ROWS): TestScene {
        val s = TestScene(frameId = frame)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        val fields = s.table(FIELD_KEY, 1)
        for (node in rows) boxOf(node).let { (x, y, w, h) -> s.node(node, 1, x, y, w, h) }
        for (button in intArrayOf(BUTTON, KEEPER)) {
            s.node(button + 1, button, 4f, 6f, 60f, 20f)
            s.set(text, button + 1, NvTables.Text.TEXT, "Label")
            s.focusable(button).set(inter, button, NvTables.Interaction.FOCUSABLE, 1)
            s.setEvents(inter, button, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        }
        s.set(inter, KEEPER, NvTables.Interaction.KEEP_FOCUS_ON_PRESS, 1)
        for (field in FIELDS.filter { it in rows }) {
            s.set(fields, field, PRESENT, 1).primary(field, FIELD_SLOT)
            if (field != DISABLED) s.focusable(field).set(inter, field, NvTables.Interaction.FOCUSABLE, 1)
        }
        s.set(inter, DISABLED, NvTables.Interaction.DISABLED, 1)
        return s
    }

    /** The scene has the ids: a node keeps it as long as it lives. */
    private val ids = TestScene()

    private fun viewOf(node: Int): View = surface.findNativeViewForNodeId(ids.id(node))!!
    private fun focusedNode(): Int = surface.renderer().focusedNodeId(surface.findFocus()) and INDEX_MASK

    @Before
    fun show() {
        backend.nextScene = scene(1L)
        backend.rawPointerEnabled = true
        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        backend.onSendHook = {
            val sent = backend.sentRings.last()
            for (i in 0 until sent.count()) {
                val node = sent.node(i) and INDEX_MASK
                when {
                    sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS, i) -> heard.add("focus $node")
                    sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i) -> heard.add("press $node")
                    sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR, i) -> {
                        heard.add("blur $node")
                        onBlur(node)
                    }
                }
            }
        }
        surface.registerComponent(Fields())
        val column = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        column.addView(outside, LinearLayout.LayoutParams(300, 60))
        column.addView(surface, LinearLayout.LayoutParams(300, 400))
        activity.setContentView(column)
        assertTrue(surface.render())
        idle()
        val info = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(surface)!!
        info.javaClass.getDeclaredField("mInTouchMode").apply { isAccessible = true }.setBoolean(info, true)
        assertTrue(viewOf(FIELD).isInTouchMode)
        assertTrue(viewOf(FIELD).width > 0)
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun edit(node: Int) {
        assertTrue(viewOf(node).requestFocus())
        assertEquals(node, focusedNode())
        heard.clear()
    }

    private fun send(
        action: Int, vararg contacts: Pair<Int, Pair<Float, Float>>, tool: Int = MotionEvent.TOOL_TYPE_FINGER, buttons: Int = 0,
    ) {
        val props = Array(contacts.size) { i ->
            MotionEvent.PointerProperties().apply { id = contacts[i].first; toolType = tool }
        }
        val coords = Array(contacts.size) { i ->
            MotionEvent.PointerCoords().apply { x = contacts[i].second.first; y = contacts[i].second.second; pressure = 0.5f }
        }
        val source = if (tool == MotionEvent.TOOL_TYPE_MOUSE) InputDevice.SOURCE_MOUSE else InputDevice.SOURCE_TOUCHSCREEN
        val ev = MotionEvent.obtain(now, now, action, contacts.size, props, coords, 0, buttons, 1f, 1f, 0, 0, source, 0)
        surface.dispatchTouchEvent(ev)
        ev.recycle()
    }

    private fun second(action: Int, index: Int) = action or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)

    private fun tap(at: Pair<Float, Float>, tool: Int = MotionEvent.TOOL_TYPE_FINGER) {
        send(MotionEvent.ACTION_DOWN, 0 to at, tool = tool)
        now += 50L
        send(MotionEvent.ACTION_UP, 0 to at, tool = tool)
        idle()
    }

    private val away = middleOf(EMPTY)

    @Test
    fun everyPlace() {
        class Case(val name: String, val press: Pair<Float, Float>, val focus: Int)
        for (tool in intArrayOf(MotionEvent.TOOL_TYPE_FINGER, MotionEvent.TOOL_TYPE_STYLUS)) for (case in listOf(
            Case("an empty place", middleOf(EMPTY), 0),
            Case("the page behind everything", 295f to 395f, 0),
            Case("a button", middleOf(BUTTON), BUTTON),
            Case("the label in a button", middleOf(BUTTON_LABEL), BUTTON),
            Case("a button that keeps the focus", middleOf(KEEPER), FIELD),
            Case("the label in a button that keeps the focus", middleOf(KEEPER_LABEL), FIELD),
            Case("a disabled field", middleOf(DISABLED), 0),
            Case("the field itself", middleOf(FIELD), FIELD),
            Case("another field", middleOf(OTHER), OTHER),
        )) {
            edit(FIELD)
            tap(case.press, tool)
            assertEquals(case.name, case.focus, focusedNode())
            assertEquals(case.name, case.focus == FIELD, viewOf(FIELD).isFocused)
            // The blur of the old one comes first.
            val moved = if (case.focus == FIELD) emptyList() else listOf("blur $FIELD")
            assertEquals(case.name, moved + if (case.focus == FIELD || case.focus == 0) emptyList() else listOf("focus ${case.focus}"), heard)
        }
    }

    @Test
    fun theAppHearsOfTheFocusBeforeTheRelease() {
        edit(FIELD)
        val order = ArrayList<String>()
        onBlur = { order.add("blur") }
        backend.rawOutcomeHandler = { sent ->
            if (sent.event(0) == NvAbi.INTERACTION_EVENT_POINTER_UP) order.add("release")
            NvRuntimeAbi.POINTER_OUTCOME_TARGETED
        }
        tap(middleOf(BUTTON))
        assertEquals(listOf("blur", "release"), order)
    }

    @Test
    fun whatIsNoTapLeavesTheFocus() {
        val slop = ViewConfiguration.get(activity).scaledTouchSlop
        edit(FIELD)

        // A drag, also one that comes back.
        send(MotionEvent.ACTION_DOWN, 0 to away)
        send(MotionEvent.ACTION_MOVE, 0 to (away.first to away.second - 4f * slop))
        send(MotionEvent.ACTION_MOVE, 0 to away)
        send(MotionEvent.ACTION_UP, 0 to away)
        assertEquals("a drag", FIELD, focusedNode())

        // A finger that rests.
        send(MotionEvent.ACTION_DOWN, 0 to away)
        now += ViewConfiguration.getLongPressTimeout().toLong()
        send(MotionEvent.ACTION_UP, 0 to away)
        assertEquals("a long press", FIELD, focusedNode())

        // Two fingers, whichever lifts first.
        for (first in 0..1) {
            val other = away.first - 60f to away.second
            send(MotionEvent.ACTION_DOWN, 0 to away)
            send(second(MotionEvent.ACTION_POINTER_DOWN, 1), 0 to away, 1 to other)
            send(second(MotionEvent.ACTION_POINTER_UP, first), 0 to away, 1 to other)
            send(MotionEvent.ACTION_UP, (1 - first) to if (first == 0) other else away)
            assertEquals("two fingers", FIELD, focusedNode())
        }

        // The system took the finger away.
        send(MotionEvent.ACTION_DOWN, 0 to away)
        send(MotionEvent.ACTION_CANCEL, 0 to away)
        assertEquals("a cancelled press", FIELD, focusedNode())

        // A gesture of the app took it.
        backend.rawOutcomeHandler = { sent ->
            if (sent.event(0) == NvAbi.INTERACTION_EVENT_POINTER_MOVE) NvRuntimeAbi.POINTER_OUTCOME_CLAIMED else 0
        }
        send(MotionEvent.ACTION_DOWN, 0 to away)
        send(MotionEvent.ACTION_MOVE, 0 to (away.first + 1f to away.second))
        send(MotionEvent.ACTION_UP, 0 to (away.first + 1f to away.second))
        assertEquals("a gesture", FIELD, focusedNode())

        // The app keeps the press for itself (`prevent_default`), or a dialog is in front.
        for (outcome in intArrayOf(NvRuntimeAbi.POINTER_OUTCOME_CONSUMED, NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER)) {
            backend.rawOutcomeHandler = { outcome }
            tap(away)
            assertEquals("outcome $outcome", FIELD, focusedNode())
        }
        assertEquals(emptyList<String>(), heard)

        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        tap(away)
        assertEquals("a tap", 0, focusedNode())
    }

    @Test
    fun aFieldThatScrollsKeepsTheFocus() {
        edit(FIELD)
        // The other field has its own touches: the core never hears of these.
        val at = middleOf(OTHER)
        send(MotionEvent.ACTION_DOWN, 0 to at)
        send(MotionEvent.ACTION_MOVE, 0 to (at.first to at.second + 100f))
        send(MotionEvent.ACTION_CANCEL, 0 to (at.first to at.second + 100f))
        assertEquals(FIELD, focusedNode())
        assertEquals(emptyList<String>(), heard)
    }

    @Test
    fun aMouseMovesTheFocusOnTheWayDown() {
        fun down(button: Int, at: Pair<Float, Float>) =
            send(MotionEvent.ACTION_DOWN, 0 to at, tool = MotionEvent.TOOL_TYPE_MOUSE, buttons = button)
        fun up(at: Pair<Float, Float>) = send(MotionEvent.ACTION_UP, 0 to at, tool = MotionEvent.TOOL_TYPE_MOUSE)

        edit(FIELD)
        down(MotionEvent.BUTTON_SECONDARY, away)
        up(away)
        assertEquals("the other button", FIELD, focusedNode())

        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_CONSUMED }
        down(MotionEvent.BUTTON_PRIMARY, away)
        up(away)
        assertEquals("the app keeps the press", FIELD, focusedNode())

        backend.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        down(MotionEvent.BUTTON_PRIMARY, middleOf(KEEPER))
        up(middleOf(KEEPER))
        assertEquals("a button that keeps the focus", FIELD, focusedNode())

        down(MotionEvent.BUTTON_PRIMARY, away)
        assertEquals("before the release", 0, focusedNode())
        assertEquals(listOf("blur $FIELD"), heard)
        up(away)
        assertEquals(listOf("blur $FIELD"), heard)
    }

    /** The app closes the editor when it is done, and the page changes under the finger. */
    @Test
    fun aFieldMayGoAwayBecauseOfTheBlur() {
        edit(FIELD)
        onBlur = { node ->
            if (node == FIELD) {
                backend.nextScene = scene(2L, ROWS - FIELD).apply { removed.add(ids.id(FIELD)) }
                assertTrue(surface.render())
            }
        }
        tap(away)
        assertEquals(0, focusedNode())
        assertEquals(listOf("blur $FIELD"), heard)
        assertEquals(null, surface.findNativeViewForNodeId(ids.id(FIELD)))
    }

    @Test
    fun aFieldOfTheAppAroundTheSurfaceKeepsItsFocus() {
        assertTrue(outside.requestFocus())
        heard.clear()
        tap(away)
        assertTrue(outside.isFocused)
        assertEquals(emptyList<String>(), heard)
    }

    @Test
    fun aSurfaceWithoutRawPointersFollowsTheSameRule() {
        backend.rawPointerEnabled = false
        edit(FIELD)
        tap(middleOf(KEEPER))
        assertEquals(FIELD, focusedNode())
        assertEquals("the press happens once", listOf("press $KEEPER"), heard)
        tap(away)
        assertEquals(0, focusedNode())
        assertFalse(viewOf(FIELD).isFocused)
        assertEquals(listOf("press $KEEPER", "blur $FIELD"), heard)
    }

    private companion object {
        const val FIELD = 2
        const val OTHER = 3
        const val BUTTON = 4
        const val BUTTON_LABEL = 5
        const val KEEPER = 6
        const val KEEPER_LABEL = 7
        const val DISABLED = 8
        const val EMPTY = 9
        /** The third table of the scene. */
        const val FIELD_SLOT = 2
        const val INDEX_MASK = 0xFF_FFFF
        val ROWS = listOf(FIELD, OTHER, BUTTON, KEEPER, DISABLED, EMPTY)
        val FIELDS = listOf(FIELD, OTHER, DISABLED)
        val FIELD_KEY: Key64 = Key64.of("nv.test.field")
        val PRESENT = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
    }
}
