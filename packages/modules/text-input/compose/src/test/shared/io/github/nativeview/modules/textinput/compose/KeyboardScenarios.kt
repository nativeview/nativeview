package io.github.nativeview.modules.textinput.compose

import android.content.Context
import android.view.KeyEvent
import android.view.View
import android.widget.EditText
import android.view.inputmethod.EditorInfo
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.performTouchInput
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
import org.junit.Assert.assertNull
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

    private fun start(
        s: TestScene, focus: Int = 2, keyboard: Boolean = true, sibling: @Composable () -> Unit = {},
    ) {
        host = FakeRuntimeHost(s)
        controller = NvSurfaceController(host, registry)
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        lateinit var input: InputModeManager
        compose.setContent {
            view = LocalView.current
            input = LocalInputModeManager.current
            Column {
                NvSurface(controller, Modifier.size(300.dp, 280.dp))
                sibling()
            }
        }
        if (keyboard) compose.runOnIdle { input.requestInputMode(InputMode.Keyboard) }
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

    private fun registerEditor(created: (EditText) -> Unit) {
        val factory = object : NvNativeComponentFactory {
            override fun create(context: Context, props: ByteArray, emit: NvNativeComponentFactory.Emitter): View =
                EditText(context).also(created)
            override fun update(view: View, props: ByteArray) {}
        }
        registry.register(NvNativeComponentComposeComponent(NvNativeComponentRegistry().register("Editor", factory)))
    }

    @Test
    fun aHostedEditTextKeepsBareShortcutCharacters() {
        lateinit var field: EditText
        registerEditor { field = it }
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

    @Test
    fun centerOnAnInlineTargetCannotFallThroughToTheFirstButton() {
        start(TestScene().target(2).press(2).target(9).inline(9))
        host.next = scene.id(9)
        keys(KeyEvent.KEYCODE_TAB)
        host.rings.clear()
        keys(KeyEvent.KEYCODE_DPAD_CENTER)
        keys(KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER)
        assertEquals(List(3) { scene.id(9) }, nodes(NvAbi.INTERACTION_EVENT_KEY_UP))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_BLUR))
    }

    @Test
    fun centerActivatesARoleOnlyButton() {
        val s = TestScene().target(2)
        s.set(s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS),
            2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
        start(s)
        keys(KeyEvent.KEYCODE_DPAD_CENTER)
        assertEquals(listOf(s.id(2)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
    }

    @Test
    fun centerCannotPressTheParentOfAFocusedChild() {
        start(TestScene().target(2).press(2).target(3, 2), 3)
        keys(KeyEvent.KEYCODE_DPAD_CENTER)
        assertEquals(listOf(scene.id(3)), nodes(NvAbi.INTERACTION_EVENT_KEY_UP))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_PRESS))
    }

    @Test
    fun redirectedNativeFocusReturnsToTheFirstFieldBeforeTyping() {
        start(fields())
        host.onSend = { r ->
            if ((0 until r.count()).any { r.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS, it) &&
                    r.node(it) == scene.id(3) }) {
                host.onSend = null
                host.scene = fields().focusMove(2, 1)
                host.render()
            }
        }
        compose.onNodeWithTag("node3").requestFocus()
        compose.waitForIdle()
        assertEquals(scene.id(2), controller.focusedNodeId)
        keys(KeyEvent.KEYCODE_X)
        compose.onNodeWithTag("node2").assertTextEquals("x").assertIsFocused()
        compose.onNodeWithTag("node3").assertTextEquals("")
        assertEquals(listOf(scene.id(2)), nodes(NvAbi.INTERACTION_EVENT_KEY_DOWN))
    }

    @Test
    fun updatingAMaterialLabelDuringEnterKeepsTheSamePress() {
        registry.register(NvButtonComposeComponent())
        fun button(label: String): TestScene {
            val s = TestScene().target(2).press(2).target(4).press(4)
            s.table(Button.KEY, Button.WORDS).set(4, Button.LABEL, label)
            return s
        }
        start(button("Send"), 4)
        compose.runOnIdle { view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)) }
        compose.runOnIdle { host.scene = button("Send now"); host.render() }
        compose.onNodeWithTag("node4").assertIsFocused()
        compose.runOnIdle { view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)) }
        assertEquals(listOf(scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_BLUR))
    }

    @Test
    fun enterCannotLeaveALoadingMaterialButton() = suspendActivation(true, KeyEvent.KEYCODE_ENTER)

    @Test
    fun centerCannotLeaveALoadingMaterialButton() = suspendActivation(true, KeyEvent.KEYCODE_DPAD_CENTER)

    @Test
    fun removingThePressHandlerDoesNotHandEnterToTheFirstButton() = suspendActivation(false, KeyEvent.KEYCODE_ENTER)

    private fun suspendActivation(material: Boolean, activation: Int) {
        if (material) registry.register(NvButtonComposeComponent())
        fun buttons(busy: Boolean): TestScene {
            val s = TestScene().target(2).press(2).target(4)
            if (material || !busy) s.press(4)
            if (material) s.table(Button.KEY, Button.WORDS)
                .set(4, Button.LABEL, "Submit").set(4, Button.LOADING, busy)
            return s
        }
        start(buttons(false), 4)
        host.onSend = { r ->
            if (r.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) && r.node(0) == scene.id(4)) {
                host.onSend = null
                host.scene = buttons(true)
                host.render()
            }
        }
        keys(activation)
        keys(activation, KeyEvent.KEYCODE_ENTER)
        assertEquals(listOf(scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(scene.id(4), controller.focusedNodeId)
        assertEquals(List(3) { scene.id(4) }, nodes(NvAbi.INTERACTION_EVENT_KEY_DOWN))
        compose.runOnIdle { host.scene = buttons(false); host.render() }
        keys(KeyEvent.KEYCODE_ENTER)
        assertEquals(List(2) { scene.id(4) }, nodes(NvAbi.INTERACTION_EVENT_PRESS))
    }

    @Test
    fun aModalButtonInTouchModeReleasesTheBackgroundEditor() = touchTransfer(modal = true, material = false)

    @Test
    fun aMaterialButtonInTouchModeReleasesTheBackgroundEditor() = touchTransfer(modal = false, material = true)

    @Test
    fun aPressableInTouchModeReleasesTheBackgroundEditor() = touchTransfer(modal = false, material = false)

    private fun touchTransfer(modal: Boolean, material: Boolean) {
        if (material) registry.register(NvButtonComposeComponent())
        fun frame(moved: Boolean): TestScene {
            val s = TestScene()
            s.target(2).set(s.table(TextInput.KEY, TextInput.WORDS), 2, TextInput.VALUE, "")
            if (modal && moved) s.node(5, 1, 0f, 60f, 260f, 200f)
                .overlay(5, 0f, 60f, 260f, 200f, NvRuntimeAbi.OVERLAY_FLAG_MODAL)
                .facts(closeTarget = 5, topmostModal = 5)
            if (!modal || moved) {
                s.target(4, if (modal) 5 else 1).press(4)
                if (material) s.table(Button.KEY, Button.WORDS).set(4, Button.LABEL, "Continue")
            }
            return if (moved) s.focusMove(4, 1) else s
        }
        start(frame(false), focus = 0, keyboard = false)
        compose.onNodeWithTag("node2").performTouchInput { click() }
        compose.onNodeWithTag("node2").assertIsFocused()
        val connection = compose.runOnIdle {
            assertTrue("field must be tapped in touch mode", view.isInTouchMode)
            requireNotNull(view.onCreateInputConnection(EditorInfo()))
        }
        checkIme(view, true)
        compose.runOnIdle { host.scene = frame(true); host.render() }
        compose.waitForIdle()
        assertEquals(scene.id(4), controller.focusedNodeId)
        compose.runOnIdle {
            connection.commitText("secret", 1)
            view.onCreateInputConnection(EditorInfo())?.commitText("secret", 1)
        }
        compose.waitForIdle()
        assertTrue("stale connection wrote to background field", host.rings.none {
            it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) && it.node(0) == scene.id(2)
        })
        assertEquals(0, controller.activeTextInputNodeId)
        compose.runOnIdle { assertNull(view.onCreateInputConnection(EditorInfo())) }
        assertEquals(listOf(scene.id(2)), nodes(NvAbi.INTERACTION_EVENT_BLUR))
        checkIme(view, false)
    }

    /** The cell of a table ends its edit when people press elsewhere, and its editor goes with it. */
    @Test
    fun aFieldThatGoesAwayTakesTheKeyboardWithIt() {
        fun frame(edits: Boolean): TestScene {
            val s = TestScene().target(4).press(4)
            return if (edits) s.target(2).set(s.table(TextInput.KEY, TextInput.WORDS), 2, TextInput.VALUE, "") else s
        }
        start(frame(true), focus = 0, keyboard = false)
        compose.onNodeWithTag("node2").performTouchInput { click() }
        checkIme(view, true)
        compose.runOnIdle { host.scene = frame(false); host.render() }
        compose.waitForIdle()
        checkIme(view, false)
    }

    protected open fun checkIme(view: View, visible: Boolean) {
        // Robolectric has no system input method. Both runners check the actual input connection.
        compose.runOnIdle { assertEquals(visible, view.onCheckIsTextEditor()) }
    }

    @Test
    fun aHostedEditorKeepsTouchFocusWhenSendChanges() = editBesideSend(hosted = true, touch = true)

    @Test
    fun aHostedEditorKeepsFocusWhenSendFinishesLoading() = editBesideSend(hosted = true, touch = false)

    @Test
    fun anOutsideComposeEditorKeepsFocusWhenSendFinishesLoading() = editBesideSend(hosted = false, touch = false)

    @Test
    fun anOutsideComposeEditorKeepsTouchFocusWhenSendChanges() = editBesideSend(hosted = false, touch = true)

    private fun editBesideSend(hosted: Boolean, touch: Boolean) {
        registry.register(NvButtonComposeComponent())
        lateinit var editor: EditText
        if (hosted) registerEditor { editor = it }
        fun controls(label: String, loading: Boolean): TestScene {
            val s = TestScene()
            if (hosted) {
                s.target(2).set(s.table(NativeComponent.KEY, NativeComponent.WORDS), 2, NativeComponent.COMPONENT, "Editor")
            }
            s.target(4).press(4)
            s.table(Button.KEY, Button.WORDS).set(4, Button.LABEL, label).set(4, Button.LOADING, loading)
            return if (touch) s.focusMove(4, 1) else s
        }
        var outside by mutableStateOf("")
        start(controls("Send", false), focus = if (touch) 0 else 4, keyboard = !touch) {
            if (!hosted) BasicTextField(outside, { outside = it }, Modifier.testTag("external").size(220.dp, 48.dp))
        }
        if (!touch) {
            host.onSend = { r ->
                if (r.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS)) {
                    host.onSend = null
                    host.scene = controls("Sending", true)
                    host.render()
                }
            }
            keys(KeyEvent.KEYCODE_ENTER)
            assertEquals(listOf(scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        }
        val field = compose.onNodeWithTag(if (hosted) "node2" else "external")
        field.performTouchInput { click() }
        fun assertEditor() {
            if (hosted) compose.runOnIdle { assertTrue("hosted editor lost focus", editor.hasFocus()) }
            else field.assertIsFocused()
        }
        assertEditor()
        if (touch) {
            compose.runOnIdle { assertTrue(view.isInTouchMode) }
            checkIme(if (hosted) editor else view, true)
        }
        keys(KeyEvent.KEYCODE_A)
        compose.runOnIdle { host.scene = controls("Queued", true); host.render() }
        assertEditor()
        keys(KeyEvent.KEYCODE_B)
        compose.runOnIdle { host.scene = controls("Send again", false); host.render() }
        assertEditor()
        keys(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_D)
        assertEquals("abcd", if (hosted) editor.text.toString() else outside)
        keys(KeyEvent.KEYCODE_ENTER)
        assertEquals(if (touch) 0 else 1, nodes(NvAbi.INTERACTION_EVENT_PRESS).size)
    }

    @Test
    fun animatedButtonLabelsDoNotBlockDpadNavigation() {
        registry.register(NvButtonComposeComponent())
        fun buttons(frame: Int): TestScene {
            val s = TestScene()
            val table = s.table(Button.KEY, Button.WORDS)
            for (id in 2..4) {
                s.target(id).press(id)
                table.set(id, Button.LABEL, "Item $id ($frame)")
            }
            return s
        }
        start(buttons(0), 4)
        var from = 4
        for ((i, target) in listOf(3, 2, 3, 4, 3).withIndex()) {
            compose.runOnIdle {
                host.scene = buttons(i + 1)
                host.render()
                stroke(if (target < from) KeyEvent.KEYCODE_DPAD_UP else KeyEvent.KEYCODE_DPAD_DOWN)
            }
            compose.waitForIdle()
            assertEquals("move $i", scene.id(target), controller.focusedNodeId)
            compose.onNodeWithTag("node$target").assertIsFocused()
            from = target
        }
    }

    @Test
    fun pointerEventsNoneCannotLeakActivationToTheFirstButton() {
        fun buttons(blocked: Boolean): TestScene {
            val s = TestScene().target(2).press(2).target(4).press(4)
            if (blocked) s.set(s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS),
                4, NvTables.Interaction.POINTER_EVENTS, NvTables.Values.PointerEvents.NONE)
            return s
        }
        start(buttons(false), 4)
        host.onSend = { r ->
            if (r.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS)) {
                host.onSend = null
                host.scene = buttons(true)
                host.render()
            }
        }
        keys(KeyEvent.KEYCODE_ENTER)
        keys(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_DPAD_CENTER)
        assertEquals(listOf(scene.id(4)), nodes(NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(emptyList<Int>(), nodes(NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(scene.id(4), controller.focusedNodeId)
        compose.runOnIdle { host.scene = buttons(false); host.render() }
        keys(KeyEvent.KEYCODE_ENTER)
        assertEquals(List(2) { scene.id(4) }, nodes(NvAbi.INTERACTION_EVENT_PRESS))
    }
}
