package io.github.nativeview.modules.textinput.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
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
import io.github.nativeview.android.isEvent
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.generated.NvAbi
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

    /** The field follows the focus of the surface, which follows the engine; the app hears of each move once. */
    @Test
    fun aFieldThatAsksForTheFocusTakesItAndGivesItUpAgain() {
        fun frame(focused: Int, moves: Int): TestScene {
            val s = TestScene().node(2, 1, 0f, 0f, 300f, 400f)
            val inp = s.table(TextInput.KEY, TextInput.WORDS)
            val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            for ((field, name) in listOf(3 to "first", 4 to "second")) {
                s.node(field, 2, 0f, (field - 3) * 50f, 200f, 40f).focusable(field)
                s.set(inp, field, TextInput.VALUE, name).set(dbg, field, NvTables.DebugId.TEST_ID, name)
            }
            return s.node(5, 2, 0f, 150f, 200f, 40f).focusable(5).focusMove(focused, moves)
        }
        val host = FakeRuntimeHost(frame(3, 3))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        compose.onNodeWithTag("first").assertIsFocused()

        fun show(s: TestScene) {
            host.rings.clear()
            host.scene = s
            compose.runOnIdle { controller.render() }
            compose.waitForIdle()
        }
        fun events(kind: Int, s: TestScene, index: Int) =
            host.rings.sumOf { ring -> (0 until ring.count()).count { ring.isEvent(NvAbi.TABLE_INTERACTION, kind, it) && ring.node(it) == s.id(index) } }

        val second = frame(4, 5)
        show(second)
        compose.onNodeWithTag("second").assertIsFocused()
        compose.onNodeWithTag("first").assertIsNotFocused()
        assertEquals("one focus for the app", 1, events(NvAbi.INTERACTION_EVENT_FOCUS, second, 4))
        assertEquals("one blur for the app", 1, events(NvAbi.INTERACTION_EVENT_BLUR, second, 3))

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
        assertEquals(frame(5, 9).id(5), controller.focusedNodeId)
        host.rings.clear()
        compose.onRoot().performKeyInput { pressKey(Key.A) }
        assertEquals("no key for the field", 0, events(NvAbi.INTERACTION_EVENT_KEY_DOWN, second, 4))

        // And back again.
        show(frame(4, 11))
        compose.onNodeWithTag("second").assertIsFocused()
        host.rings.clear()
        compose.onNodeWithTag("second").performKeyInput { pressKey(Key.A) }
        assertEquals("a key for the field", 1, events(NvAbi.INTERACTION_EVENT_KEY_DOWN, second, 4))
    }
}
