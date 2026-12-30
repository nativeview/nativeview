package io.github.nativeview.modules.textinput.compose

import android.content.Context
import android.view.KeyEvent
import android.view.View
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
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
import io.github.nativeview.modules.button.compose.NvButtonComposeComponent
import io.github.nativeview.modules.button.compose.NvButtonSnapshot
import io.github.nativeview.modules.button.generated.NvButtonTables.Button
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.compose.NvNativeComponentComposeComponent
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** The same hardware sequences through AndroidComposeView on Robolectric and ART. */
abstract class KeyboardScenarios {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private lateinit var view: View
    private lateinit var controller: NvSurfaceController
    private lateinit var host: FakeRuntimeHost
    private val registry = NvComposeComponentRegistry().register(NvTextInputComposeComponent())
    private val scene get() = host.scene

    private fun start(s: TestScene, focus: Int = 2) {
        host = FakeRuntimeHost(s)
        controller = NvSurfaceController(host, registry)
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        lateinit var input: InputModeManager
        compose.setContent {
            view = LocalView.current
            input = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(300.dp, 280.dp))
        }
        compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
        if (focus != 0) compose.onNodeWithTag("node$focus", useUnmergedTree = true).requestFocus()
        compose.waitForIdle()
        host.rings.clear()
    }

    private fun TestScene.target(i: Int, parent: Int = 1): TestScene {
        node(i, parent, 0f, (i - 2) * 50f, 220f, 48f).focusable(i)
        return set(table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), i, NvTables.DebugId.TEST_ID, "node$i")
    }

    private fun TestScene.press(i: Int) = setEvents(table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS),
        i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)

    private fun fields(pressable: Boolean = false): TestScene {
        val s = TestScene()
        val inputs = s.table(TextInput.KEY, TextInput.WORDS)
        for (i in 2..3) s.target(i).set(inputs, i, TextInput.VALUE, "")
        if (pressable) s.press(3)
        return s.target(4).press(4)
    }

    private fun stroke(key: Int, meta: Int = 0) {
        view.dispatchKeyEvent(KeyEvent(1L, 10L, KeyEvent.ACTION_DOWN, key, 0, meta))
        view.dispatchKeyEvent(KeyEvent(1L, 11L, KeyEvent.ACTION_UP, key, 0, meta))
    }

    private fun keys(vararg keys: Int) {
        compose.runOnIdle { keys.forEach { stroke(it) } }
        compose.waitForIdle()
    }

    private fun nodes(kind: Int) = host.rings.flatMap { r ->
        (0 until r.count()).filter { r.isEvent(NvAbi.TABLE_INTERACTION, kind, it) }.map { r.node(it) }
    }
    private fun downs() = host.rings.filter { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_KEY_DOWN) }

    @Test
    fun aHostedEditTextKeepsBareShortcutCharacters() {
        lateinit var field: EditText
        val factory = object : NvNativeComponentFactory {
            override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View =
                EditText(context).also { field = it }
            override fun update(view: View, props: ByteArray) {}
        }
        registry.register(NvNativeComponentComposeComponent(NvNativeComponentRegistry().register("Editor", factory)))
        val s = TestScene().node(2, 1, 0f, 0f, 220f, 48f)
        s.set(s.table(NativeComponent.KEY, NativeComponent.WORDS), 2, NativeComponent.COMPONENT, "Editor")
        start(s, focus = 0)
        host.prevent = { it.code(0) == "KeyJ" && it.flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT == 0 }
        compose.runOnIdle { assertTrue(field.requestFocus()) }
        keys(KeyEvent.KEYCODE_H, KeyEvent.KEYCODE_J, KeyEvent.KEYCODE_K)
        assertEquals("hjk", field.text.toString())
        assertEquals(listOf("KeyH", "KeyJ", "KeyK"), downs().map { it.code(0) })
        assertTrue(downs().all { it.flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT != 0 })
    }

    @Test
    fun repeatedEnterOnAVirtualTargetNeverEntersTheFirstButton() {
        start(TestScene().target(2).press(2).target(9).inline(9))
        host.next = scene.id(9)
        keys(KeyEvent.KEYCODE_TAB)
        host.rings.clear()
        keys(KeyEvent.KEYCODE_ENTER)
        keys(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_SPACE)
        assertEquals(List(4) { scene.id(9) }, nodes(NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertEquals(List(4) { scene.id(9) }, nodes(NvAbi.INTERACTION_EVENT_KEY_UP))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_PRESS))
    }

    @Test
    fun aTabXYInOneFrameGoesToTwoEditors() {
        start(fields())
        host.next = scene.id(3)
        keys(KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_X, KeyEvent.KEYCODE_Y)
        assertEquals(listOf(2, 2, 3, 3).map(scene::id), nodes(NvAbi.INTERACTION_EVENT_KEY_DOWN))
        assertTrue("every down belongs to an editor", downs().all { it.flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT != 0 })
        compose.onNodeWithTag("node2").assertTextEquals("a")
        compose.onNodeWithTag("node3").assertTextEquals("xy")
    }

    @Test
    fun aFocusableChildCannotPressAClickableAncestor() = checkChild(false)

    @Test
    fun aFocusableChildCannotPressAnAncestorWithOnlyARole() = checkChild(true)

    private fun checkChild(onlyRole: Boolean) {
        val s = TestScene().target(2).target(3, 2)
        if (onlyRole) s.set(s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS),
            2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
        else s.press(2)
        start(s, 3)
        keys(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_NUMPAD_ENTER)
        assertEquals(List(3) { scene.id(3) }, nodes(NvAbi.INTERACTION_EVENT_KEY_UP))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        compose.onNodeWithTag("node3", useUnmergedTree = true).assertIsFocused()
    }

    @Test
    fun disablingAButtonOnPressDoesNotActivateTheFirstButton() = loseButton(false)

    @Test
    fun removingAButtonOnPressDoesNotActivateTheFirstButton() = loseButton(true)

    private fun loseButton(remove: Boolean) {
        start(TestScene().target(2).press(2).target(3).press(3), 3)
        host.onSend = { r ->
            if (r.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) && r.node(0) == scene.id(3)) {
                val s = TestScene().target(2).press(2)
                if (remove) s.removed.add(scene.id(3))
                else s.node(3, 1, 0f, 50f, 220f, 48f).press(3)
                    .set(s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS), 3, NvTables.Interaction.DISABLED, 1)
                host.scene = s
                host.render()
            }
        }
        keys(KeyEvent.KEYCODE_ENTER)
        keys(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_ENTER)
        assertEquals(listOf(scene.id(3)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(listOf(scene.id(3)), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(0, controller.focusedNodeId)
    }

    @Test
    fun tabIntoAPressableFieldMovesFocusExactlyOnce() {
        start(fields(pressable = true))
        host.next = scene.id(3)
        keys(KeyEvent.KEYCODE_TAB)
        assertEquals(listOf(scene.id(3)), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(listOf(scene.id(2)), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(scene.id(3), controller.activeTextInputNodeId)
        keys(KeyEvent.KEYCODE_J)
        compose.onNodeWithTag("node3").assertTextEquals("j")
    }

    @Test
    fun tabFromEditorToEditorThenButtonDoesNotDropNativeFocus() {
        start(fields())
        host.next = scene.id(3)
        keys(KeyEvent.KEYCODE_TAB)
        compose.onNodeWithTag("node3", useUnmergedTree = true).assertIsFocused()
        assertEquals(scene.id(3), controller.focusedNodeId)
        host.next = scene.id(4)
        keys(KeyEvent.KEYCODE_TAB)
        compose.onNodeWithTag("node4").assertIsFocused()
        assertEquals(0, controller.activeTextInputNodeId)
        keys(KeyEvent.KEYCODE_ENTER)
        assertEquals(listOf(scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(listOf(scene.id(2), scene.id(3)), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(listOf(scene.id(3), scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
    }

    @Test
    fun initialEngineFocusThenTabBetweenEditorsAndIntoAMaterialButton() {
        registry.register(NvButtonComposeComponent())
        val s = fields().focusMove(2, 1)
        s.table(Button.KEY, Button.WORDS).set(4, Button.LABEL, "Submit")
        start(s, focus = 0)
        assertTrue(controller.scene[s.id(4)]?.component is NvButtonSnapshot)
        compose.onNodeWithTag("node2").assertIsFocused()
        host.next = s.id(3)
        keys(KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_X)
        compose.onNodeWithTag("node3").assertIsFocused().assertTextEquals("x")
        host.next = s.id(4)
        keys(KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_ENTER)
        compose.onNodeWithTag("node4").assertIsFocused()
        assertEquals(listOf(s.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(listOf(s.id(2), s.id(3)), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(listOf(s.id(3), s.id(4)), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
    }

    @Test
    fun ctrlKInAFieldRetainsThePrintableKey() {
        start(fields())
        compose.runOnIdle { stroke(KeyEvent.KEYCODE_K, KeyEvent.META_CTRL_ON) }
        val down = downs().single()
        assertEquals("k", down.key(0))
        assertEquals("KeyK", down.code(0))
        assertTrue(down.flags(0) and NvAbi.EVENT_FLAG_MOD_CTRL != 0)
        assertTrue(down.flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT != 0)
    }
}
