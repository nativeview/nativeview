package io.github.nativeview.compose

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Nobody has the focus after a control gave it up, also where a window without touch mode looks for somebody at once. */
@OptIn(ExperimentalTestApi::class)  // performKeyInput
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvFocusHolderComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private val holder = NvFocusHolder()
    private lateinit var focus: FocusManager
    private lateinit var input: InputModeManager
    private val keys = ArrayList<Key>()
    private val outside = FocusRequester()
    /** Gives the focus to "outside" when "second" loses it. */
    private var isRestless = false

    @Before
    fun controls() {
        compose.setContent {
            focus = LocalFocusManager.current
            input = LocalInputModeManager.current
            Column {
                Column(Modifier.onPreviewKeyEvent { keys.add(it.key); false }.nvFocusHolder(holder)) {
                    Column(Modifier.size(20.dp).testTag("first").focusable()) {}
                    val restless = Modifier.onFocusChanged { if (isRestless && !it.isFocused) outside.requestFocus() }
                    Column(restless.size(20.dp).testTag("second").focusable()) {}
                }
                Column(Modifier.focusRequester(outside).size(20.dp).testTag("outside").focusable()) {}
            }
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
    }

    private fun focused(): List<String> = listOf("first", "second", "outside").filter { name ->
        runCatching { compose.onNodeWithTag(name).assertIsFocused() }.isSuccess
    }

    private fun take() {
        compose.runOnIdle { holder.take() }
        compose.waitForIdle()
    }

    @Test
    fun takingTheFocusLeavesNoControlWithIt() {
        compose.onNodeWithTag("second").requestFocus()
        assertEquals(listOf("second"), focused())
        take()
        assertEquals(emptyList<String>(), focused())

        // Keys go to what is around the controls.
        compose.onRoot().performKeyInput { pressKey(Key.A) }
        assertEquals(setOf(Key.A), keys.toSet())

        // A second time changes nothing, and a control can have it again.
        take()
        assertEquals(emptyList<String>(), focused())
        compose.onNodeWithTag("first").requestFocus()
        assertEquals(listOf("first"), focused())
        take()
        assertEquals(emptyList<String>(), focused())
    }

    @Test
    fun theFocusOfSomebodyElseStaysWhereItIs() {
        compose.onNodeWithTag("outside").requestFocus()
        take()
        assertEquals(listOf("outside"), focused())
    }

    /** The control gives the focus to another one while the holder takes it. */
    @Test
    fun aHolderThatDidNotGetTheFocusIsNoStopEither() {
        compose.onNodeWithTag("second").requestFocus()
        compose.runOnIdle { isRestless = true }
        take()
        assertEquals(listOf("outside"), focused())
        compose.runOnIdle { isRestless = false }
        repeat(4) {
            compose.runOnIdle { focus.moveFocus(FocusDirection.Next) }
            compose.waitForIdle()
            assertTrue("a control has it after step $it", focused().isNotEmpty())
        }
    }

    @Test
    fun peopleNeverMoveToTheHolder() {
        compose.onNodeWithTag("first").requestFocus()
        val seen = ArrayList<List<String>>()
        repeat(3) {
            compose.runOnIdle { focus.moveFocus(FocusDirection.Next) }
            compose.waitForIdle()
            seen.add(focused())
        }
        assertEquals(listOf(listOf("second"), listOf("outside"), listOf("first")), seen)
    }
}

/** What is below a modal loses the focus, and nothing in the modal gets it by itself: the engine decides. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvModalFocusComposeTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun aModalTakesTheFocusFromTheElementsBelowIt() {
        fun scene(open: Boolean): TestScene {
            val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 0f, 0f, 100f, 40f).node(4, 2, 0f, 50f, 100f, 40f)
            val names = mutableListOf(3 to "below", 4 to "other")
            if (open) {
                s.node(5, 1, 0f, 0f, 200f, 120f).node(6, 5, 0f, 0f, 100f, 40f)
                    .overlay(5, 40f, 60f, 200f, 120f, NvRuntimeAbi.OVERLAY_FLAG_MODAL)
                names.add(6 to "inside")
            }
            val interaction = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            val debug = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            for ((button, name) in names) {
                s.setEvents(interaction, button, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
                s.set(debug, button, NvTables.DebugId.TEST_ID, name)
            }
            return s.facts(closeTarget = 0, topmostModal = if (open) 5 else 0)
        }
        val host = FakeRuntimeHost(scene(open = false))
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        lateinit var input: InputModeManager
        compose.setContent {
            input = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithTag("other").requestFocus()
        compose.onNodeWithTag("other").assertIsFocused()

        host.scene = scene(open = true)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("inside").assertIsNotFocused()
        assertEquals(0, controller.focusedNodeId)
    }
}
