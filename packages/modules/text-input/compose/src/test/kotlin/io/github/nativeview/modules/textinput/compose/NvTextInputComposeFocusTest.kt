package io.github.nativeview.modules.textinput.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@OptIn(ExperimentalTestApi::class)  // performKeyInput
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTextInputComposeFocusTest {
    @get:Rule
    val compose = createComposeRule()

    private fun registry() = NvComposeComponentRegistry().register(NvTextInputComposeComponent())

    private lateinit var host: FakeRuntimeHost
    private lateinit var controller: NvSurfaceController

    /**
     * Root(1) → page(2) → the fields 3 and 4 and button 5, and [modals] with one field each (8 in 6, 9 in 7), which are only
     * popovers unless [isModal]; the engine gave [focused] the focus with its move number [moves].
     */
    private fun frame(
        focused: Int, moves: Int, without: Int = 0, disabled: Int = 0, modals: Int = 0, isModal: Boolean = true, epoch: Int = 0,
    ): TestScene {
        val s = TestScene(epoch = epoch).node(2, 1, 0f, 0f, 300f, 400f)
        for (modal in 6 until 6 + modals) {
            val flags = if (isModal) NvRuntimeAbi.OVERLAY_FLAG_MODAL else 0
            s.node(modal, 1, 0f, 200f, 300f, 200f).overlay(modal, 0f, 200f, 300f, 200f, flags).focusable(modal)
        }
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        for ((field, name) in listOf(3 to "first", 4 to "second", 8 to "inner", 9 to "innermost").take(2 + modals)) {
            if (field == without) continue
            s.node(field, if (field >= 8) field - 2 else 2, 0f, (field % 5) * 40f, 200f, 40f)
            s.set(inp, field, TextInput.VALUE, name).set(dbg, field, NvTables.DebugId.TEST_ID, name)
            if (field == disabled) s.set(inter, field, NvTables.Interaction.DISABLED, 1) else s.focusable(field)
        }
        if (modals != 0 && isModal) s.facts(closeTarget = 0, topmostModal = 5 + modals)
        return s.node(5, 2, 0f, 150f, 200f, 40f).focusable(5).focusMove(focused, moves)
    }

    private fun start(s: TestScene, mode: InputMode? = null) {
        host = FakeRuntimeHost(s)
        controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        lateinit var input: InputModeManager
        compose.setContent {
            input = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        if (mode != null) compose.runOnIdle { input.requestInputMode(mode) }
        compose.waitForIdle()
    }

    private fun show(s: TestScene) {
        host.rings.clear()
        host.scene = s
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
    }

    /** How often the app heard of [kind] at element [index] since the last [show]. */
    private fun events(kind: Int, index: Int) = host.rings.sumOf { ring ->
        (0 until ring.count()).count { ring.isEvent(NvAbi.TABLE_INTERACTION, kind, it) && ring.node(it) == host.scene.id(index) }
    }

    /** The field follows the focus of the surface, which follows the engine; the app hears of each move once. */
    @Test
    fun aFieldThatAsksForTheFocusTakesItAndGivesItUpAgain() {
        start(frame(3, 3))
        compose.onNodeWithTag("first").assertIsFocused()

        show(frame(4, 5))
        compose.onNodeWithTag("second").assertIsFocused()
        compose.onNodeWithTag("first").assertIsNotFocused()
        assertEquals("one focus for the app", 1, events(NvAbi.INTERACTION_EVENT_FOCUS, 4))
        assertEquals("one blur for the app", 1, events(NvAbi.INTERACTION_EVENT_BLUR, 3))

        // Back to a field before it, whose effect runs first.
        show(frame(3, 7))
        compose.onNodeWithTag("first").assertIsFocused()

        // People tap the second field: a frame with the same move leaves them there.
        compose.onNodeWithTag("second").requestFocus()
        show(frame(3, 7))
        compose.onNodeWithTag("second").assertIsFocused()

        // An element without a native field gets the focus: the field gives it up.
        show(frame(5, 9))
        compose.onNodeWithTag("second").assertIsNotFocused()
        compose.onNodeWithTag("first").assertIsNotFocused()
        assertEquals(host.scene.id(5), controller.focusedNodeId)
        host.rings.clear()
        compose.onRoot().performKeyInput { pressKey(Key.A) }
        assertEquals("no key for the field", 0, events(NvAbi.INTERACTION_EVENT_KEY_DOWN, 4))

        // And back again.
        show(frame(4, 11))
        compose.onNodeWithTag("second").assertIsFocused()
        host.rings.clear()
        compose.onNodeWithTag("second").performKeyInput { pressKey(Key.A) }
        assertEquals("a key for the field", 1, events(NvAbi.INTERACTION_EVENT_KEY_DOWN, 4))
    }

    /** Without touch mode, a window looks for somebody else at once. The app hears only of the one that the engine names. */
    @Test
    fun aFieldThatGoesAwayOrIsDisabledLeavesItsFocusToTheNextOne() {
        start(frame(4, 3), InputMode.Keyboard)
        var moves = 3
        for (next in listOf(0, 5)) for ((without, disabled) in listOf(4 to 0, 0 to 4)) {
            moves = (moves or 1) + 2
            show(frame(4, moves))
            compose.onNodeWithTag("second").assertIsFocused()
            moves += 1
            show(frame(next, moves, without, disabled))
            val case = "next $next, without $without, disabled $disabled"
            compose.onNodeWithTag("first").assertIsNotFocused()
            assertEquals(case, 0, events(NvAbi.INTERACTION_EVENT_FOCUS, 3))
            assertEquals(case, if (next == 0) 0 else host.scene.id(next), controller.focusedNodeId)
        }
    }

    /** A modal takes the focus from what is below it, but not from the field in it that the engine gave it to. */
    @Test
    fun aFieldInAModalKeepsTheFocusThatItGetsWhenThatOpens() {
        start(frame(3, 3), InputMode.Keyboard)
        for ((modals, name) in listOf(1 to "inner", 2 to "innermost")) {
            show(frame(7 + modals, 3 + 2 * modals, modals = modals))
            compose.onNodeWithTag(name).assertIsFocused()
            assertEquals(host.scene.id(7 + modals), controller.focusedNodeId)
            assertEquals(name, 1, events(NvAbi.INTERACTION_EVENT_FOCUS, 7 + modals))
            assertEquals(name, 0, events(NvAbi.INTERACTION_EVENT_BLUR, 7 + modals))
        }
    }

    /** Tab leaves no modal. Still, the field in it gives the focus up when the engine moves it on, and with it the keys. */
    @Test
    fun aFieldInAModalGivesTheFocusUp() {
        start(frame(8, 3, modals = 1), InputMode.Keyboard)
        var moves = 3
        for ((next, disabled) in listOf(6 to 0, 0 to 8)) {
            val case = "next $next, disabled $disabled"
            moves += 2
            show(frame(8, moves, modals = 1))
            compose.onNodeWithTag("inner").assertIsFocused()
            moves += 2
            show(frame(next, moves, disabled = disabled, modals = 1))
            compose.onNodeWithTag("inner").assert(isFocused().not())  // A disabled one says nothing about its focus.
            // Nobody finds what is behind a modal, but the app would hear of it.
            for (field in listOf(3, 4, 8)) assertEquals("$case, $field", 0, events(NvAbi.INTERACTION_EVENT_FOCUS, field))
            assertEquals(case, if (next == 0) 0 else host.scene.id(next), controller.focusedNodeId)
            host.rings.clear()
            compose.onRoot().performKeyInput { pressKey(Key.A) }
            assertEquals("$case, no key for the field", 0, events(NvAbi.INTERACTION_EVENT_KEY_DOWN, 8))
        }
    }

    /** The field is there already and has the focus when the popover around it becomes a modal. */
    @Test
    fun aFieldKeepsTheFocusWhenThePopoverAroundItBecomesAModal() {
        for (mode in listOf(InputMode.Keyboard, InputMode.Touch)) {
            if (mode == InputMode.Keyboard) start(frame(8, 3, modals = 1, isModal = false), mode)
            else show(frame(8, 7, modals = 1, isModal = false))
            compose.onNodeWithTag("inner").assertIsFocused()
            show(frame(8, if (mode == InputMode.Keyboard) 3 else 7, modals = 1))
            compose.onNodeWithTag("inner").assertIsFocused()
            assertEquals("$mode", host.scene.id(8), controller.focusedNodeId)
            assertEquals("$mode", 0, events(NvAbi.INTERACTION_EVENT_BLUR, 8))
        }
    }

    /** The elements of a new scene can have the same numbers. */
    @Test
    fun aNewSceneTakesTheFocusFromTheFieldOfTheOldOne() {
        start(frame(4, 3, epoch = 1), InputMode.Keyboard)
        compose.onNodeWithTag("second").assertIsFocused()
        show(frame(0, 0, epoch = 2))
        for ((field, name) in listOf(3 to "first", 4 to "second")) {
            compose.onNodeWithTag(name).assertIsNotFocused()
            assertEquals(name, 0, events(NvAbi.INTERACTION_EVENT_FOCUS, field))
        }
        assertEquals(0, controller.focusedNodeId)
    }
}
