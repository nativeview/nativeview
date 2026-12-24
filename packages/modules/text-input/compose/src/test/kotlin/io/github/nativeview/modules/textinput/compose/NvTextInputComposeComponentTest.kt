package io.github.nativeview.modules.textinput.compose

import android.view.View
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvSource
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.NvTextInputHints
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.AutofillHint
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Full Robolectric Compose UI tests for [NvTextInputComposeComponent] and [NvTextInputComposeHints]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTextInputComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
        private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
        val rings = ArrayList<EventRingReader>()
        var synchronous = true
        var nextFrame = 1L
        var onSend: ((EventRingReader) -> Unit)? = null

        override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
            this.listener = listener
        }

        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}

        override fun start(source: NvSource): Int {
            synchronous = source is NvSource.App
            return 0
        }

        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
        override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0

        override fun render(): Boolean {
            scene.frameId = nextFrame++
            listener?.invoke(scene.reader(), NvResourceLookup { null })
            return true
        }

        override fun send(write: FrameHost.EventWriter): Int {
            val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
            write.write(w)
            val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
            rings.add(reader)
            onSend?.invoke(reader)
            return 0
        }

        override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = 0
        override fun pressHit(xDp: Float, yDp: Float): Long = 0L
        override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun drainEmittedEvents(): ByteArray? = null
        override fun snapshotState(): ByteArray? = null
        override fun restoreState(state: ByteArray): Int = 0
        override fun saveStateFile(path: String, schemaVersion: Int): Int = 0
        override fun restoreStateFile(path: String, schemaVersion: Int): Int = 0
        override fun clearStateFile(path: String): Int = 0
        override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
        override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = 0
        override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = 0
        override fun measureSurface(minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int): SurfaceMeasure? = null
        override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = 0
        override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = 0
        override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = 0
        override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = 0
        override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = 0
        override val dispatchIsSynchronous: Boolean get() = synchronous
        override val lastError: String = ""
        override fun close() {}
    }

    private fun registry() = NvComposeComponentRegistry().register(NvTextInputComposeComponent())

    private fun fieldScene(
        value: String,
        epoch: Int = 0,
        valueGen: Int = 0,
        frameDirty: IntArray? = null,
        configure: (TestScene) -> Unit = {},
    ): TestScene {
        val s = TestScene(epoch = epoch).node(2, 1, 0f, 0f, 300f, 400f).node(3, 2, 10f, 10f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, value)
        if (valueGen != 0) s.set(inp, 3, TextInput.VALUE_GEN, valueGen)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "field")
        configure(s)
        s.dirty = frameDirty
        return s
    }

    @Test
    fun capturesTypographyInheritanceAndSnapshotFields() {
        val s = fieldScene("draft", valueGen = 7) {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_SIZE, 22f)
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 3, TextInput.PLACEHOLDER, "Type")
                .set(inp, 3, TextInput.SECURE, 1)
                .set(inp, 3, TextInput.INPUT_KIND, InputKind.EMAIL)
        }
        val state = NvSceneState()
        NvSceneCapture.capture(s.reader(), NvResourceLookup { null }, state, registry())
        val node = state[s.id(3)]!!
        assertEquals(22f, node.textStyle.fontSize)
        val snap = node.component as NvTextInputSnapshot
        assertEquals("draft", snap.value)
        assertEquals("Type", snap.placeholder)
        assertTrue(snap.secure)
        assertEquals(InputKind.EMAIL, snap.inputKind)
        assertEquals(7, snap.valueGen)
    }

    @Test
    fun rejectedKeystrokesSnapBackTransformedValuesAdoptAndNewEpochResets() {
        val host = FakeRuntimeHost(fieldScene("fixed"))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }

        assertTrue(
            "mounting sends no focus / blur",
            host.rings.none {
                it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS) ||
                    it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR)
            },
        )

        compose.onNodeWithTag("field").performTextInput("!")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("fixed")
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS) })
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        // Synchronous transform: app uppercases the input inside send().
        host.onSend = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                host.scene = fieldScene(ring.text(0).uppercase(), frameDirty = intArrayOf(3))
                host.render()
            }
        }
        compose.onNodeWithTag("field").performTextReplacement("hello")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("HELLO")
        host.onSend = null

        // A new epoch with the same node ids: fresh state, the new value shows.
        host.scene = fieldScene("other", epoch = 1)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("other")
    }

    @Test
    fun pairedFieldsEchoSuppressionCap32AndValueGenerationReset() {
        val host = FakeRuntimeHost(fieldScene("v0", valueGen = 1))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }

        compose.onNodeWithTag("field").performTextReplacement("ab")
        compose.waitForIdle()
        compose.onNodeWithTag("field").performTextReplacement("abc")
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("abc")
        // Late echo of "ab" must not clobber "abc".
        host.scene = fieldScene("ab", valueGen = 1, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("abc")

        // Bumped ValueGeneration forces reset even if value equals an in-flight string!
        host.scene = fieldScene("abc", valueGen = 2, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").performTextReplacement("local")
        compose.waitForIdle()
        host.scene = fieldScene("abc", valueGen = 3, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("abc")

        // Cap at 32 entries: type 35 values, v3 was evicted -> treated as app rewrite; v4 stays in-flight.
        for (k in 1..35) {
            compose.onNodeWithTag("field").performTextReplacement("v$k")
        }
        compose.waitForIdle()
        host.scene = fieldScene("v3", valueGen = 3, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v3")

        for (k in 1..35) {
            compose.onNodeWithTag("field").performTextReplacement("v$k")
        }
        compose.waitForIdle()
        host.scene = fieldScene("v4", valueGen = 3, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("v35")
    }

    @Test
    fun disabledAndHiddenAncestorInputsTakeNoInputAndPlaceholderRenders() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 4, 0f, 0f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, "").set(inp, 3, TextInput.PLACEHOLDER, "Disabled hint")
        s.set(inp, 5, TextInput.VALUE, "hidden-val")
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(inter, 3, NvTables.Interaction.DISABLED, 1)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 4, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN).set(vis, 4, NvTables.Visual.OPACITY, 1f)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "dis").set(dbg, 5, NvTables.DebugId.TEST_ID, "hid")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        compose.onNodeWithTag("dis").assertIsNotEnabled()
        compose.onNodeWithText("Disabled hint").assertExists()
        assertEquals(0, compose.onAllNodesWithTag("hid", useUnmergedTree = true).fetchSemanticsNodes().size)
    }

    @Test
    fun autofillHintsInputModesAndMaxLengthWireIntoComposeSemanticsAndOptions() {
        assertNull(NvTextInputComposeHints.contentType(null))
        assertNull(NvTextInputComposeHints.contentType(AutofillHint.OFF))
        val expectedTypes = mapOf(
            AutofillHint.NAME to ContentType.PersonFullName,
            AutofillHint.GIVEN_NAME to ContentType.PersonFirstName,
            AutofillHint.FAMILY_NAME to ContentType.PersonLastName,
            AutofillHint.EMAIL to ContentType.EmailAddress,
            AutofillHint.USERNAME to ContentType.Username,
            AutofillHint.CURRENT_PASSWORD to ContentType.Password,
            AutofillHint.NEW_PASSWORD to ContentType.NewPassword,
            AutofillHint.ONE_TIME_CODE to ContentType.SmsOtpCode,
            AutofillHint.TEL to ContentType.PhoneNumber,
            AutofillHint.STREET_ADDRESS to ContentType.AddressStreet,
            AutofillHint.POSTAL_CODE to ContentType.PostalCode,
            AutofillHint.COUNTRY to ContentType.AddressCountry,
            AutofillHint.CC_NUMBER to ContentType.CreditCardNumber,
            AutofillHint.CC_EXP to ContentType.CreditCardExpirationDate,
            AutofillHint.CC_CSC to ContentType.CreditCardSecurityCode,
        )
        for ((hint, ct) in expectedTypes) {
            assertEquals("hint=$hint", ct, NvTextInputComposeHints.contentType(hint))
        }

        fun opts(
            mode: Int = InputMode.TEXT,
            kind: Int = InputKind.TEXT,
            secure: Boolean = false,
            multiline: Boolean = false,
            autofill: Int? = null,
        ) = NvTextInputComposeHints.keyboardOptions(
            NvTextInputSnapshot("", secure = secure, multiline = multiline, inputKind = kind, inputMode = mode, autofill = autofill),
        )
        assertEquals(KeyboardType.Email, opts(mode = InputMode.EMAIL).keyboardType)
        assertEquals(KeyboardType.Phone, opts(mode = InputMode.TEL).keyboardType)
        assertEquals(KeyboardType.Uri, opts(mode = InputMode.URL).keyboardType)
        assertEquals(KeyboardType.Number, opts(mode = InputMode.NUMERIC).keyboardType)
        assertEquals(KeyboardType.Decimal, opts(mode = InputMode.DECIMAL).keyboardType)
        assertEquals(KeyboardType.NumberPassword, opts(mode = InputMode.NUMERIC, secure = true).keyboardType)
        assertEquals(KeyboardType.Password, opts(mode = InputMode.TEXT, secure = true).keyboardType)
        assertEquals(ImeAction.Search, opts(mode = InputMode.SEARCH).imeAction)
        assertEquals(ImeAction.Default, opts(mode = InputMode.SEARCH, multiline = true).imeAction)
        assertEquals(KeyboardCapitalization.Words, opts(autofill = AutofillHint.NAME).capitalization)
        assertEquals(KeyboardCapitalization.None, opts(autofill = AutofillHint.ONE_TIME_CODE).capitalization)

        assertEquals("123456", NvTextInputHints.clampGraphemes("12345678", 6))
        assertEquals("a\uD83D\uDC4B\uD83C\uDFFD", NvTextInputHints.clampGraphemes("a\uD83D\uDC4B\uD83C\uDFFDxyz", 2))

        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 2, 0f, 100f, 200f, 40f)
            .node(6, 2, 0f, 150f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, "")
            .set(inp, 3, TextInput.AUTOFILL, AutofillHint.ONE_TIME_CODE)
            .set(inp, 3, TextInput.INPUT_MODE, InputMode.NUMERIC)
            .set(inp, 3, TextInput.MAX_LENGTH, 6)
        s.set(inp, 4, TextInput.VALUE, "").set(inp, 4, TextInput.AUTOFILL, AutofillHint.OFF)
        s.set(inp, 5, TextInput.VALUE, "").set(inp, 5, TextInput.AUTOFILL, AutofillHint.CC_CSC)
        s.set(inp, 6, TextInput.VALUE, "")
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "otp")
            .set(dbg, 4, NvTables.DebugId.TEST_ID, "off")
            .set(dbg, 5, NvTables.DebugId.TEST_ID, "csc")
            .set(dbg, 6, NvTables.DebugId.TEST_ID, "plain")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        assertEquals(ContentType.SmsOtpCode, compose.onNodeWithTag("otp").fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentType))
        assertEquals(ContentDataType.None, compose.onNodeWithTag("off").fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentDataType))
        assertEquals(ContentType.CreditCardSecurityCode, compose.onNodeWithTag("csc").fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentType))
        val plainNode = compose.onNodeWithTag("plain").fetchSemanticsNode()
        assertNull(plainNode.config.getOrNull(SemanticsProperties.ContentType))
        assertFalse(plainNode.config.getOrNull(SemanticsProperties.ContentDataType) == ContentDataType.None)

        compose.onNodeWithTag("otp").performTextReplacement("123456789")
        compose.waitForIdle()
        compose.onNodeWithTag("otp").assertTextEquals("123456")
        val lastChange = host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }
        assertEquals("123456", lastChange.text(0))

        val composing = TextFieldValue(text = "にほんごとてもながい", selection = TextRange(10), composition = TextRange(0, 10))
        val preeditOutcome = reconcileTextFieldValue("ab", composing, maxLength = 4)
        assertEquals("にほんごとてもながい", preeditOutcome.nextValue.text)
        assertEquals(TextRange(0, 10), preeditOutcome.nextValue.composition)
        assertNull(preeditOutcome.committedText)

        val zwj = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"
        val commitOutcome = reconcileTextFieldValue("ab", TextFieldValue("$zwj$zwj${zwj}12", TextRange(17)), maxLength = 4)
        assertEquals("$zwj$zwj${zwj}1", commitOutcome.committedText)
        assertEquals("$zwj$zwj${zwj}1", commitOutcome.nextValue.text)
    }

    @Test
    fun gboardComposingTextFlushesClampsEmitsCompositionEventsAndSubmitsOnDoneSearchAndBlur() {
        val allComp = TextInput.Listeners.COMPOSITION_START or TextInput.Listeners.COMPOSITION_UPDATE or TextInput.Listeners.COMPOSITION_END
        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 2, 0f, 100f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, "").set(inp, 3, TextInput.MAX_LENGTH, 4).setEvents(inp, 3, TextInput.EVENTS_WORD, allComp)
            .set(inp, 4, TextInput.VALUE, "").set(inp, 4, TextInput.INPUT_MODE, InputMode.SEARCH).set(inp, 4, TextInput.MAX_LENGTH, 4)
            .set(inp, 5, TextInput.VALUE, "").set(inp, 5, TextInput.MAX_LENGTH, 4)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "comp-done")
            .set(dbg, 4, NvTables.DebugId.TEST_ID, "comp-search")
            .set(dbg, 5, NvTables.DebugId.TEST_ID, "comp-blur")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()

        compose.onNodeWithTag("comp-done").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            assertTrue(ic != null)
            ic!!.setComposingText("hello", 1)
            ic.setComposingText("helloworld", 1)
        }
        compose.waitForIdle()
        assertTrue(host.rings.none { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_START) })
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_UPDATE) })

        compose.onNodeWithTag("comp-done").performImeAction()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-done").assertTextEquals("hell")
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) })
        assertEquals("hell", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))
        assertEquals("hell", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) }.text(0))

        host.rings.clear()
        compose.onNodeWithTag("comp-search").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            ic!!.setComposingText("searching", 1)
        }
        compose.waitForIdle()
        compose.onNodeWithTag("comp-search").performImeAction()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-search").assertTextEquals("sear")
        assertEquals("sear", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))
        assertEquals("sear", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) }.text(0))

        host.rings.clear()
        compose.onNodeWithTag("comp-blur").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            ic!!.setComposingText("blurredtext", 1)
        }
        compose.waitForIdle()
        compose.onNodeWithTag("comp-done").requestFocus()
        compose.waitForIdle()
        compose.onNodeWithTag("comp-blur").assertTextEquals("blur")
        val blurChangeIdx = host.rings.indexOfLast {
            it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) && it.node(0) == s.id(5)
        }
        val blurEventIdx = host.rings.indexOfLast {
            it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR) && it.node(0) == s.id(5)
        }
        assertTrue("blur flushed clamped change before blur", blurChangeIdx in 0 until blurEventIdx)
        assertEquals("blur", host.rings[blurChangeIdx].text(0))
    }

    @Test
    fun readOnlySecureMultilineCollapsedCompositionAndUnmountWork() {
        // Collapsed composition TextRange(n, n) must commit and clamp (not silently drop).
        val collapsed = reconcileTextFieldValue("ab", TextFieldValue("abcdef", TextRange(6), TextRange(6, 6)), maxLength = 4)
        assertEquals("abcd", collapsed.committedText)
        assertEquals("abcd", collapsed.nextValue.text)
        assertNull(collapsed.nextValue.composition)

        val s = TestScene()
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 200f, 40f)
            .node(4, 2, 0f, 50f, 200f, 40f)
            .node(5, 2, 0f, 100f, 200f, 80f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 3, TextInput.VALUE, "locked").set(inp, 3, TextInput.READ_ONLY, 1)
            .set(inp, 4, TextInput.VALUE, "pw").set(inp, 4, TextInput.SECURE, 1)
            .set(inp, 5, TextInput.VALUE, "line1").set(inp, 5, TextInput.MULTILINE, 1)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 3, NvTables.DebugId.TEST_ID, "ro")
            .set(dbg, 4, NvTables.DebugId.TEST_ID, "sec")
            .set(dbg, 5, NvTables.DebugId.TEST_ID, "ml")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()

        // readOnly field ignores edits and emits no CHANGE.
        compose.onNodeWithTag("ro").assertTextEquals("locked")
        assertTrue(compose.onNodeWithTag("ro").fetchSemanticsNode().config.contains(SemanticsProperties.EditableText))
        runCatching { compose.onNodeWithTag("ro").performTextInput("x") }
        compose.waitForIdle()
        compose.onNodeWithTag("ro").assertTextEquals("locked")
        assertTrue(host.rings.none { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) && it.node(0) == s.id(3) })

        // secure field applies PasswordVisualTransformation (exposes Password semantics).
        assertTrue(compose.onNodeWithTag("sec").fetchSemanticsNode().config.contains(SemanticsProperties.Password))

        // multiline field preserves newline characters in edits.
        compose.onNodeWithTag("ml").performTextReplacement("line1\nline2")
        compose.waitForIdle()
        compose.onNodeWithTag("ml").assertTextEquals("line1\nline2")
        assertEquals("line1\nline2", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))

        // Unmount / detach removes all inputs cleanly without errors.
        val empty = TestScene().node(2, 1, 0f, 0f, 300f, 400f).also {
            it.removed.addAll(listOf(s.id(3), s.id(4), s.id(5)))
            it.dirty = intArrayOf(2)
        }
        host.scene = empty
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTag("ro", useUnmergedTree = true).fetchSemanticsNodes().size)
        assertEquals(0, compose.onAllNodesWithTag("sec", useUnmergedTree = true).fetchSemanticsNodes().size)
        assertEquals(0, compose.onAllNodesWithTag("ml", useUnmergedTree = true).fetchSemanticsNodes().size)
    }

    @Test
    fun valueGenerationResetDuringComposingReplaysOnCancelAndAbaEchoSafe() {
        val host = FakeRuntimeHost(fieldScene("base", valueGen = 1))
        val controller = NvSurfaceController(host, registry())
        controller.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire"))
        var hostView: View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(300.dp, 400.dp))
        }
        compose.waitForIdle()

        // A -> B -> A unrelated-frame race: unchanged frame must not evict in-flight ["B", "base"].
        compose.onNodeWithTag("field").performTextReplacement("B")
        compose.waitForIdle()
        compose.onNodeWithTag("field").performTextReplacement("base")
        compose.waitForIdle()
        host.scene = fieldScene("base", valueGen = 1, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        host.scene = fieldScene("B", valueGen = 1, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("base")
        // Echo of "base" drains in-flight queue so appValue is back at "base".
        host.scene = fieldScene("base", valueGen = 1, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("base")

        // ValueGeneration reset arriving during active IME composition must not clobber preedit,
        // and must replay once composition cancels.
        compose.onNodeWithTag("field").performTextReplacement("local")
        compose.waitForIdle()
        compose.onNodeWithTag("field").requestFocus()
        compose.waitForIdle()
        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            assertTrue(ic != null)
            ic!!.setComposingText("pre", 1)
        }
        compose.waitForIdle()
        host.scene = fieldScene("base", valueGen = 2, frameDirty = intArrayOf(3))
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("localpre")

        compose.runOnIdle {
            val ic = hostView!!.onCreateInputConnection(EditorInfo())
            ic!!.beginBatchEdit()
            ic.setComposingText("", 1)
            ic.finishComposingText()
            ic.endBatchEdit()
        }
        compose.waitForIdle()
        compose.onNodeWithTag("field").assertTextEquals("base")
    }
}
