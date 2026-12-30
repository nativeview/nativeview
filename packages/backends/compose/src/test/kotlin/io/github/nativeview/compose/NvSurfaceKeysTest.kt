package io.github.nativeview.compose

import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Hardware events enter at AndroidComposeView, the app sees the resulting NV0V batches. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvSurfaceKeysTest {
    @get:Rule val compose = createComposeRule()

    private val scene = TestScene()
    private val host = FakeRuntimeHost(scene)
    private lateinit var view: View
    private lateinit var controller: NvSurfaceController
    private val moves = mutableListOf<Pair<Int, Int>>()
    private var next = 0
    private var trapped = false

    private fun start(modal: Boolean = false, cardRole: Int? = null) {
        if (modal) {
            scene.node(5, 1, 0f, 0f, 240f, 160f)
                .overlay(5, 0f, 0f, 240f, 160f, NvRuntimeAbi.OVERLAY_FLAG_MODAL)
                .facts(closeTarget = 5, topmostModal = 5)
        }
        val interaction = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val debug = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        val a11y = scene.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        for ((i, tag) in listOf(2 to "first", 3 to "second", 4 to "card")) {
            scene.node(i, if (modal && i > 2) 5 else 1, 0f, (i - 2) * 44f, 120f, 40f).focusable(i)
                .set(debug, i, NvTables.DebugId.TEST_ID, tag)
            if (i == 4) {
                if (cardRole != null) scene.set(a11y, i, NvTables.Accessibility.ROLE, cardRole)
                scene.setEvents(interaction, i, NvTables.Interaction.EVENTS_WORD,
                    NvTables.Values.InteractionEventSet.KEY_DOWN or NvTables.Values.InteractionEventSet.KEY_UP)
            } else {
                scene.setEvents(interaction, i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
                    .set(a11y, i, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            }
        }
        if (modal) scene.focusMove(3, 1)
        controller = NvSurfaceController(object : NvRuntimeHost by host {
            // Kotlin delegation inherits the Java default (pass-through) unless sendEx is explicit.
            override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?) =
                host.sendEx(writer, outDisposition)

            override fun focusTraverse(
                currentFocused: Int, direction: Int, flags: Int, outTarget: IntArray, outFlags: IntArray,
            ): Int {
                moves.add(currentFocused to direction)
                assertEquals(NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW, flags)
                outTarget[0] = next
                outFlags[0] = if (trapped) NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED else 0
                return NvRuntimeAbi.STATUS_OK
            }
        })
        controller.start(NvSource.App("/libnv_app.so"))
        lateinit var input: InputModeManager
        compose.setContent {
            view = LocalView.current
            input = LocalInputModeManager.current
            Column {
                Box(Modifier.size(20.dp).testTag("before").focusable())
                NvSurface(controller, Modifier.size(240.dp, 160.dp))
                Box(Modifier.size(20.dp).testTag("after").focusable())
            }
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
        if (!modal) compose.onNodeWithTag("first").requestFocus()
        compose.waitForIdle()
        host.rings.clear()
    }

    private fun send(code: Int, action: Int, meta: Int = 0, repeat: Int = 0): Boolean =
        compose.runOnIdle { view.dispatchKeyEvent(KeyEvent(1L, 10L + repeat, action, code, repeat, meta)) }

    private fun stroke(code: Int, meta: Int = 0) {
        send(code, KeyEvent.ACTION_DOWN, meta)
        send(code, KeyEvent.ACTION_UP, meta)
    }

    private fun events(kind: Int) = host.rings.filter { it.isEvent(NvAbi.TABLE_INTERACTION, kind) }

    @Test
    fun tabMovesBothFociAndEachActivationPressesOnlyTheNewButton() {
        start()
        next = scene.id(3)
        stroke(KeyEvent.KEYCODE_TAB)
        stroke(KeyEvent.KEYCODE_ENTER)
        stroke(KeyEvent.KEYCODE_SPACE)
        stroke(KeyEvent.KEYCODE_NUMPAD_ENTER)
        assertEquals(List(3) { next }, events(NvAbi.INTERACTION_EVENT_PRESS).map { it.node(0) })
        assertEquals(listOf(scene.id(2) to NvRuntimeAbi.FOCUS_DIR_NEXT), moves)
        assertEquals(listOf("Tab", "Enter", " ", "Enter"), events(NvAbi.INTERACTION_EVENT_KEY_DOWN).map { it.key(0) })
        assertEquals(listOf("Tab", "Enter", "Space", "NumpadEnter"), events(NvAbi.INTERACTION_EVENT_KEY_UP).map { it.code(0) })
        for (down in events(NvAbi.INTERACTION_EVENT_KEY_DOWN)) {
            assertTrue(down.flags(0) and NvAbi.EVENT_FLAG_IN_INTERACTIVE_CONTROL != 0)
        }
        compose.onNodeWithTag("second").assertIsFocused()
        next = scene.id(2)
        stroke(KeyEvent.KEYCODE_TAB, KeyEvent.META_SHIFT_ON)
        assertEquals(scene.id(3) to NvRuntimeAbi.FOCUS_DIR_PREV, moves.last())
        compose.onNodeWithTag("first").assertIsFocused()
    }

    @Test
    fun preventionStopsTabPasteAndActivationButNeverLosesTheirKeyUps() {
        start()
        next = scene.id(3)
        host.keyDispositionHandler = { NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT }
        stroke(KeyEvent.KEYCODE_TAB)
        stroke(KeyEvent.KEYCODE_ENTER)
        stroke(KeyEvent.KEYCODE_SPACE)
        stroke(KeyEvent.KEYCODE_V, KeyEvent.META_CTRL_ON)
        assertTrue(moves.isEmpty())
        assertTrue(events(NvAbi.INTERACTION_EVENT_PASTE).isEmpty())
        assertTrue(events(NvAbi.INTERACTION_EVENT_PRESS).isEmpty())
        assertEquals(4, events(NvAbi.INTERACTION_EVENT_KEY_DOWN).size)
        assertEquals(4, events(NvAbi.INTERACTION_EVENT_KEY_UP).size)
        compose.onNodeWithTag("first").assertIsFocused()
    }

    @Test
    fun aCardGetsNativeCodesPrintableTextNavigationShortcutsAndRepeats() {
        start()
        next = scene.id(4)
        stroke(KeyEvent.KEYCODE_TAB)
        compose.onNodeWithTag("card").assertIsFocused()
        val modifiers = NvAbi.EVENT_FLAG_MOD_CTRL or NvAbi.EVENT_FLAG_MOD_ALT or NvAbi.EVENT_FLAG_MOD_META or
            NvAbi.EVENT_FLAG_MOD_SHIFT or NvAbi.EVENT_FLAG_MOD_REPEAT or NvAbi.EVENT_FLAG_IN_INTERACTIVE_CONTROL
        fun check(code: Int, key: String, physical: String = key, meta: Int = 0, flags: Int = 0) {
            host.rings.clear()
            stroke(code, meta)
            for (event in listOf(NvAbi.INTERACTION_EVENT_KEY_DOWN, NvAbi.INTERACTION_EVENT_KEY_UP)) {
                val ring = events(event).single()
                assertEquals(physical, scene.id(4), ring.node(0))
                assertEquals(physical, key, ring.key(0))
                assertEquals(physical, ring.code(0))
                assertEquals(code, ring.payloadU32(0, 0))
                assertEquals(physical, flags, ring.flags(0) and modifiers)
            }
        }
        // Keep arrow defaults from moving native focus during this input sequence.
        host.keyDispositionHandler = { NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT }
        check(KeyEvent.KEYCODE_A, "a", "KeyA")
        check(KeyEvent.KEYCODE_A, "A", "KeyA", KeyEvent.META_SHIFT_ON, NvAbi.EVENT_FLAG_MOD_SHIFT)
        check(KeyEvent.KEYCODE_7, "7", "Digit7")
        check(KeyEvent.KEYCODE_DPAD_LEFT, "ArrowLeft")
        check(KeyEvent.KEYCODE_DPAD_RIGHT, "ArrowRight")
        check(KeyEvent.KEYCODE_DPAD_UP, "ArrowUp")
        check(KeyEvent.KEYCODE_DPAD_DOWN, "ArrowDown")
        check(KeyEvent.KEYCODE_MOVE_HOME, "Home")
        check(KeyEvent.KEYCODE_MOVE_END, "End")
        check(KeyEvent.KEYCODE_PAGE_UP, "PageUp")
        check(KeyEvent.KEYCODE_PAGE_DOWN, "PageDown")
        check(KeyEvent.KEYCODE_DEL, "Backspace")
        check(KeyEvent.KEYCODE_FORWARD_DEL, "Delete")
        check(KeyEvent.KEYCODE_ESCAPE, "Escape", meta = KeyEvent.META_ALT_ON, flags = NvAbi.EVENT_FLAG_MOD_ALT)
        check(KeyEvent.KEYCODE_ENTER, "Enter", meta = KeyEvent.META_SHIFT_ON, flags = NvAbi.EVENT_FLAG_MOD_SHIFT)
        check(KeyEvent.KEYCODE_K, "k", "KeyK", KeyEvent.META_CTRL_ON, NvAbi.EVENT_FLAG_MOD_CTRL)
        check(KeyEvent.KEYCODE_TAB, "Tab", meta = KeyEvent.META_META_ON, flags = NvAbi.EVENT_FLAG_MOD_META)
        host.rings.clear()
        send(KeyEvent.KEYCODE_B, KeyEvent.ACTION_DOWN)
        send(KeyEvent.KEYCODE_B, KeyEvent.ACTION_DOWN, repeat = 2)
        send(KeyEvent.KEYCODE_B, KeyEvent.ACTION_UP)
        assertEquals(listOf(0, NvAbi.EVENT_FLAG_MOD_REPEAT, 0), host.rings.map { it.flags(0) and modifiers })
    }

    @Test
    fun aModalKeepsTheKeysOnItsOwnNodeAndTrapsAnEmptyTraversal() {
        start(modal = true)
        trapped = true
        stroke(KeyEvent.KEYCODE_TAB)
        stroke(KeyEvent.KEYCODE_ENTER)
        stroke(KeyEvent.KEYCODE_ESCAPE)
        assertEquals(listOf("Tab", "Enter", "Escape"), events(NvAbi.INTERACTION_EVENT_KEY_DOWN).map { it.key(0) })
        assertEquals(List(3) { scene.id(3) }, events(NvAbi.INTERACTION_EVENT_KEY_UP).map { it.node(0) })
        assertEquals(scene.id(3), events(NvAbi.INTERACTION_EVENT_PRESS).single().node(0))
        compose.onNodeWithTag("second").assertIsFocused()
    }

    @Test
    fun tabAtTheBoundaryLeavesAnEmbeddedSurfaceInEitherDirection() {
        start()
        stroke(KeyEvent.KEYCODE_TAB, KeyEvent.META_SHIFT_ON)
        compose.onNodeWithTag("before").assertIsFocused()
        assertEquals(0, controller.focusedNodeId)
        compose.onNodeWithTag("card").requestFocus()
        stroke(KeyEvent.KEYCODE_TAB)
        compose.onNodeWithTag("after").assertIsFocused()
        assertEquals(0, controller.focusedNodeId)
    }

    @Test
    fun clipboardShortcutsHaveOneKeyPairAndOnlyPasteAddsAClipboardEvent() {
        start()
        for (key in listOf(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_X, KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_V)) {
            stroke(key, KeyEvent.META_CTRL_ON)
        }
        assertEquals(listOf("KeyC", "KeyX", "KeyA", "KeyV"), events(NvAbi.INTERACTION_EVENT_KEY_DOWN).map { it.code(0) })
        assertEquals(4, events(NvAbi.INTERACTION_EVENT_KEY_UP).size)
        assertEquals(scene.id(2), events(NvAbi.INTERACTION_EVENT_PASTE).single().node(0))
    }

    @Test
    fun focusableRoleWithoutAPointerHandlerHasKeyboardActivation() {
        start(cardRole = NvTables.Values.AriaRole.LINK)
        next = scene.id(4)
        stroke(KeyEvent.KEYCODE_TAB)
        stroke(KeyEvent.KEYCODE_ENTER)
        stroke(KeyEvent.KEYCODE_SPACE)
        assertEquals(listOf(next, next), events(NvAbi.INTERACTION_EVENT_PRESS).map { it.node(0) })
    }

    @Test
    fun repeatedAndInterruptedActivationCannotPressAnotherControl() {
        start()
        send(KeyEvent.KEYCODE_ENTER, KeyEvent.ACTION_DOWN)
        send(KeyEvent.KEYCODE_ENTER, KeyEvent.ACTION_DOWN, repeat = 1)
        send(KeyEvent.KEYCODE_ENTER, KeyEvent.ACTION_UP)
        send(KeyEvent.KEYCODE_SPACE, KeyEvent.ACTION_DOWN)
        next = scene.id(3)
        stroke(KeyEvent.KEYCODE_TAB)
        send(KeyEvent.KEYCODE_SPACE, KeyEvent.ACTION_UP)
        assertEquals(listOf(scene.id(2)), events(NvAbi.INTERACTION_EVENT_PRESS).map { it.node(0) })
        assertEquals(4, events(NvAbi.INTERACTION_EVENT_KEY_DOWN).size)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun nativeEditorOwnsTypingAndCompositionAndCanVetoAnEditOnce() {
        val value = mutableStateOf(TextFieldValue())
        val editor = object : NvComposeNativeViewComponent {
            override val tableKey = Key64.of("nv.test.editor")
            override fun capture(
                scene: SceneReader, table: TableReader, nodeIndex: Int, resources: NvResourceLookup,
                prev: NvComponentSnapshot?, reusable: (Int) -> Boolean,
            ) = object : NvComponentSnapshot {}

            @Composable
            override fun Content(
                node: NvNode, snapshot: NvComponentSnapshot, modifier: Modifier, controller: NvSurfaceController,
                visible: Boolean, children: @Composable () -> Unit,
            ) {
                BasicTextField(value.value, {
                    value.value = it
                    controller.activeTextInputComposing = it.composition != null
                }, modifier.onFocusChanged {
                    controller.activeTextInputNodeId = if (it.isFocused) node.id else 0
                    controller.focusChanged(node.id, it.isFocused)
                }.onPreviewKeyEvent {
                    val e = it.nativeKeyEvent
                    controller.dispatchKeyPreventDefault(node.id, e.action == KeyEvent.ACTION_DOWN,
                        AndroidKeys.key(e.keyCode, e.unicodeChar), AndroidKeys.code(e.keyCode),
                        keyCode = e.keyCode, composing = value.value.composition != null)
                })
            }
        }
        scene.node(2, 1, 0f, 0f, 200f, 48f).focusable(2)
        scene.table(editor.tableKey, 1, false)
        scene.primary(2, 0)
        scene.set(scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 2, NvTables.DebugId.TEST_ID, "field")
        controller = NvSurfaceController(host, NvComposeComponentRegistry().register(editor))
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent {
            view = LocalView.current
            NvSurface(controller, Modifier.size(240.dp, 160.dp))
        }
        compose.onNodeWithTag("field").requestFocus()
        host.keyDispositionHandler = {
            if (it.code(0) == "KeyB") NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
            else NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        }
        stroke(KeyEvent.KEYCODE_A)
        stroke(KeyEvent.KEYCODE_B)
        assertEquals("a", value.value.text)
        compose.runOnIdle { requireNotNull(view.onCreateInputConnection(EditorInfo())).setComposingText("字", 1) }
        compose.waitForIdle()
        assertTrue(controller.activeTextInputComposing)
        stroke(KeyEvent.KEYCODE_F2)
        assertEquals("a字", value.value.text)
        for (kind in listOf(NvAbi.INTERACTION_EVENT_KEY_DOWN, NvAbi.INTERACTION_EVENT_KEY_UP)) {
            val keys = events(kind)
            assertEquals(listOf("KeyA", "KeyB", "F2"), keys.map { it.code(0) })
            assertTrue(keys.all { it.flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT != 0 })
            assertTrue(keys.last().flags(0) and NvAbi.EVENT_FLAG_COMPOSING != 0)
        }
    }

    @Test
    fun aVirtualTargetCannotActivateThePreviousNativeButton() {
        start()
        next = scene.id(8)
        stroke(KeyEvent.KEYCODE_TAB)
        host.rings.clear()
        repeat(2) { stroke(KeyEvent.KEYCODE_ENTER) }
        assertEquals(List(2) { next }, events(NvAbi.INTERACTION_EVENT_KEY_DOWN).map { it.node(0) })
        assertEquals(List(2) { next }, events(NvAbi.INTERACTION_EVENT_KEY_UP).map { it.node(0) })
        assertTrue(events(NvAbi.INTERACTION_EVENT_BLUR).isEmpty())
        assertTrue(events(NvAbi.INTERACTION_EVENT_FOCUS).isEmpty())
        assertTrue(events(NvAbi.INTERACTION_EVENT_PRESS).isEmpty())
    }
}
