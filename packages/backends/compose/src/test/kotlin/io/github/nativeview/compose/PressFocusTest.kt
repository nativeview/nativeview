package io.github.nativeview.compose

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.MouseButton
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A press outside of what people edit ends the edit, as in a browser ([INV:press-focus-conformance]). */
@OptIn(ExperimentalTestApi::class)  // performMouseInput
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PressFocusTest {
    @get:Rule
    val compose = createComposeRule()

    private data class FieldSnapshot(val node: Int) : NvComponentSnapshot

    /** A field as the text input module makes one: it has its own focus target, and tells the surface of it. */
    private object Fields : NvComposeNativeViewComponent {
        override val tableKey: Key64 = Key64.of("nv.test.compose_field")
        val PRESENT = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
        override val ownsFocusAndClick: Boolean get() = true

        override fun capture(
            scene: SceneReader, table: TableReader, nodeIndex: Int, resources: NvResourceLookup, prev: NvComponentSnapshot?,
            reusable: (Int) -> Boolean,
        ): NvComponentSnapshot = FieldSnapshot(nodeIndex)

        @Composable
        override fun Content(
            node: NvNode, snapshot: NvComponentSnapshot, modifier: Modifier, controller: NvSurfaceController, visible: Boolean,
            children: @Composable () -> Unit,
        ) {
            var text by remember { mutableStateOf("draft") }
            var focused by remember { mutableStateOf(false) }
            val tracked = modifier.testTag("node${(snapshot as FieldSnapshot).node}").onFocusChanged {
                if (it.isFocused != focused) {
                    focused = it.isFocused
                    controller.focusChanged(node.id, focused)
                }
            }
            BasicTextField(text, { text = it }, tracked, enabled = visible && !node.semantics.disabled)
        }
    }

    private fun boxOf(node: Int): FloatArray = when (node) {
        BUTTON_LABEL -> floatArrayOf(14f, 104f, 60f, 20f)
        KEEPER_LABEL -> floatArrayOf(14f, 148f, 60f, 20f)
        else -> floatArrayOf(10f, 10f + 44f * ROWS.indexOf(node), 280f, 32f)
    }

    private fun middleOf(node: Int): Offset = boxOf(node).let { (x, y, w, h) -> Offset(x + w / 2f, y + h / 2f) }

    private fun scene(rows: List<Int> = ROWS): TestScene {
        val s = TestScene()
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        val fields = s.table(Fields.tableKey, 1)
        for (node in rows) boxOf(node).let { (x, y, w, h) -> s.node(node, 1, x, y, w, h) }
        for (button in intArrayOf(BUTTON, KEEPER)) {
            s.node(button + 1, button, 4f, 6f, 60f, 20f).focusable(button)
            s.set(text, button + 1, NvTables.Text.TEXT, "Label").set(inter, button, NvTables.Interaction.FOCUSABLE, 1)
            s.setEvents(inter, button, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        }
        s.set(inter, KEEPER, NvTables.Interaction.KEEP_FOCUS_ON_PRESS, 1)
        for (field in listOf(FIELD, OTHER, DISABLED).filter { it in rows }) {
            s.set(fields, field, Fields.PRESENT, 1)
            if (field != DISABLED) s.focusable(field).set(inter, field, NvTables.Interaction.FOCUSABLE, 1)
        }
        s.set(inter, DISABLED, NvTables.Interaction.DISABLED, 1)
        return s
    }

    private val ids = TestScene()
    private val host = FakeRuntimeHost(scene())
    private val controller = NvSurfaceController(host, NvComposeComponentRegistry().register(Fields))

    @Before
    fun show() {
        host.rawPointerEnabled = true
        host.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        controller.start(NvSource.App("/libnv_app.so"))
        lateinit var input: InputModeManager
        compose.setContent {
            input = LocalInputModeManager.current
            Column(Modifier.testTag("page")) {
                NvSurface(controller, Modifier.size(300.dp, 400.dp))
                BasicTextField("", {}, Modifier.size(300.dp, 40.dp).testTag("outside"))
            }
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Touch) }
    }

    /** What the app hears of the focus and of presses, in this order. */
    private fun heard(): List<String> = host.rings.flatMap { sent ->
        (0 until sent.count()).mapNotNull { i ->
            val node = sent.node(i) and INDEX_MASK
            when {
                sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS, i) -> "focus $node"
                sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR, i) -> "blur $node"
                sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i) -> "press $node"
                sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_POINTER_UP, i) -> "release"
                else -> null
            }
        }
    }

    private fun focusedNode(): Int = compose.runOnIdle { controller.focusedNodeId and INDEX_MASK }

    private fun edit(node: Int) {
        compose.onNodeWithTag("node$node", useUnmergedTree = true).requestFocus()
        compose.onNodeWithTag("node$node", useUnmergedTree = true).assertIsFocused()
        assertEquals(node, focusedNode())
        host.rings.clear()
    }

    private fun touch(block: TouchInjectionScope.() -> Unit) {
        compose.onNodeWithTag("page").performTouchInput(block)
        compose.waitForIdle()
    }

    private fun assertStillEditing(why: String) {
        assertEquals(why, FIELD, focusedNode())
        compose.onNodeWithTag("node$FIELD", useUnmergedTree = true).assertIsFocused()
    }

    private val away = middleOf(EMPTY)

    @Test
    fun everyPlace() {
        class Case(val name: String, val press: Offset, val focus: Int)
        for (case in listOf(
            Case("an empty place", middleOf(EMPTY), 0),
            Case("the page behind everything", Offset(295f, 395f), 0),
            Case("a button", middleOf(BUTTON), BUTTON),
            Case("the label in a button", middleOf(BUTTON_LABEL), BUTTON),
            Case("a button that keeps the focus", middleOf(KEEPER), FIELD),
            Case("the label in a button that keeps the focus", middleOf(KEEPER_LABEL), FIELD),
            Case("a disabled field", middleOf(DISABLED), 0),
            Case("the field itself", middleOf(FIELD), FIELD),
            Case("another field", middleOf(OTHER), OTHER),
        )) {
            edit(FIELD)
            touch { click(case.press) }
            assertEquals(case.name, case.focus, focusedNode())
            val moved = mutableListOf<String>()
            if (case.focus != FIELD) moved.add("blur $FIELD")
            if (case.focus != FIELD && case.focus != 0) moved.add("focus ${case.focus}")
            assertEquals(case.name, moved + "release", heard())
            val field = compose.onNodeWithTag("node$FIELD", useUnmergedTree = true)
            if (case.focus == FIELD) field.assertIsFocused() else field.assertIsNotFocused()
        }
    }

    @Test
    fun whatIsNoTapLeavesTheFocus() {
        edit(FIELD)
        touch { down(away); moveBy(Offset(0f, -80f)); moveTo(away); up() }
        assertStillEditing("a drag")
        touch { down(away); advanceEventTime(viewConfiguration.longPressTimeoutMillis); up() }
        assertStillEditing("a long press")
        for (first in 0..1) {
            touch { down(0, away); down(1, away - Offset(60f, 0f)); up(first); up(1 - first) }
            assertStillEditing("two fingers")
        }
        touch { down(away); cancel() }
        assertStillEditing("a cancelled press")

        host.rawOutcomeHandler = { sent ->
            if (sent.event(0) == NvAbi.INTERACTION_EVENT_POINTER_MOVE) NvRuntimeAbi.POINTER_OUTCOME_CLAIMED else 0
        }
        touch { down(away); moveBy(Offset(1f, 0f)); up() }
        assertStillEditing("a gesture of the app")
        for (outcome in intArrayOf(NvRuntimeAbi.POINTER_OUTCOME_CONSUMED, NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER)) {
            host.rawOutcomeHandler = { outcome }
            touch { click(away) }
            assertStillEditing("outcome $outcome")
        }

        host.rawOutcomeHandler = { NvRuntimeAbi.POINTER_OUTCOME_TARGETED }
        touch { click(away) }
        assertEquals(0, focusedNode())
    }

    @Test
    fun aMouseMovesTheFocusOnTheWayDown() {
        edit(FIELD)
        val page = compose.onNodeWithTag("page")
        page.performMouseInput { moveTo(away); press(MouseButton.Secondary); release(MouseButton.Secondary) }
        assertStillEditing("the other button")
        page.performMouseInput { moveTo(middleOf(KEEPER)); press(); release() }
        assertStillEditing("a button that keeps the focus")
        page.performMouseInput { moveTo(away); press() }
        assertEquals("before the release", 0, focusedNode())
        page.performMouseInput { release() }
        assertEquals(0, focusedNode())
    }

    /** The app closes the editor when it is done, and the page changes under the finger. */
    @Test
    fun aFieldMayGoAwayBecauseOfTheBlur() {
        edit(FIELD)
        host.onSend = { sent ->
            if (sent.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR)) {
                host.scene = scene(ROWS - FIELD).apply {
                    removed.add(ids.id(FIELD))
                    dirty = intArrayOf(1)
                }
                host.render()
            }
        }
        touch { click(away) }
        assertEquals(0, focusedNode())
        assertEquals(listOf("blur $FIELD", "release"), heard())
        compose.onNodeWithTag("node$FIELD", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithTag("node$OTHER", useUnmergedTree = true).assertIsNotFocused()
    }

    @Test
    fun aFieldOfTheAppAroundTheSurfaceKeepsItsFocus() {
        compose.onNodeWithTag("outside").requestFocus()
        host.rings.clear()
        touch { click(away) }
        compose.onNodeWithTag("outside").assertIsFocused()
        assertEquals(listOf("release"), heard())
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
        const val INDEX_MASK = 0xFF_FFFF
        val ROWS = listOf(FIELD, OTHER, BUTTON, KEEPER, DISABLED, EMPTY)
    }
}
